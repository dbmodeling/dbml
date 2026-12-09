//! Sans-IO P2P WebRTC upgrade and ICE-restart state machines (`GuestUpgrade` & `HostUpgrade`).
//!
//! Pure `on(Event, Instant) -> Vec<Action>` machines with zero network, `tokio`, or UI coupling.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use crate::constants::{
    MAX_PENDING_UPGRADES, MAX_RTC_PEERS, MAX_SEEN_UPGRADE_IDS, RTC_ICE_DISCONNECTED_GRACE_MS,
    RTC_MAX_UPGRADE_ATTEMPTS, RTC_RETRY_BACKOFF_MS, RTC_UPGRADE_TIMEOUT_MS,
};
use crate::protocol::{ControlMessage, TransportVia};
use crate::signal::{AbortReason, HostIdentity, HostPublicKey, SignalMessage, generate_upgrade_id};

/// Lifecycle state of a Guest WebRTC upgrade session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestUpgradeState {
    /// Waiting for `Welcome` or Host availability before attempting an upgrade.
    Idle,
    /// Waiting for local WebRTC adapter to build an SDP offer.
    Offering,
    /// Offer sent via relay; waiting for Host's signed SDP answer.
    WaitingAnswer,
    /// Signed answer verified and applied; waiting for ICE/DTLS/`DataChannel` open.
    Connecting,
    /// Data plane switched to direct WebRTC `DataChannel`s.
    Connected,
    /// Grace period expired on `disconnected`; falling back to WS while renegotiating ICE restart.
    Restarting,
    /// Temporarily or permanently operating on WebSocket fallback.
    Fallback,
    /// P2P disabled by missing `#k=`/`#h=`, missing Host `p2p-v1` capability, `abort{disabled}`, or user toggle.
    Disabled,
}

/// Static and initial configuration for [`GuestUpgrade`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestUpgradeConfig {
    /// Room identifier bound into ECDSA P-256 answer verification.
    pub room_id: String,
    /// Whether `#k=` E2EE key is present in the room invite (D4: required for P2P).
    pub has_room_key: bool,
    /// Pinned Host ECDSA P-256 public key from `#h=` (D4/D12: required for P2P).
    pub host_public_key: Option<HostPublicKey>,
    /// User preference (`collab.p2p.allowAsGuest`).
    pub allow_p2p: bool,
}

/// Inbound events consumed by [`GuestUpgrade::on`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuestEvent {
    /// Room `Welcome` received with assigned `guest_peer_id` and Host capability snapshot.
    Welcome {
        /// Assigned `peer_id` of this guest (bound into P-256 answer verification).
        guest_peer_id: String,
        /// `peer_id` of the Host (usually `"host"` or `"peer-0"`), if currently connected.
        host_peer_id: Option<String>,
        /// Whether the Host advertises `CAP_P2P_V1` (`"p2p-v1"`).
        host_supports_p2p: bool,
    },
    /// Host joined or reconnected after initial `Welcome`.
    HostAvailable {
        /// `peer_id` of the Host.
        host_peer_id: String,
        /// Whether the Host advertises `CAP_P2P_V1`.
        host_supports_p2p: bool,
    },
    /// Relay notified `HostDisconnected`.
    HostDisconnected,
    /// Local WebRTC stack produced the requested SDP offer.
    LocalOfferReady {
        /// Matching upgrade attempt identifier.
        upgrade_id: String,
        /// Full SDP offer string.
        sdp: String,
    },
    /// Local WebRTC stack failed to produce an SDP offer.
    LocalOfferFailed {
        /// Matching upgrade attempt identifier.
        upgrade_id: String,
    },
    /// Local trickle ICE candidate gathered.
    LocalIceCandidate {
        /// Matching upgrade attempt identifier.
        upgrade_id: String,
        /// ICE candidate attribute string.
        candidate: String,
        /// Optional media stream identification tag.
        sdp_mid: Option<String>,
        /// Optional zero-based m-line index.
        sdp_mline_index: Option<u16>,
    },
    /// Local trickle ICE gathering finished.
    LocalIceComplete {
        /// Matching upgrade attempt identifier.
        upgrade_id: String,
    },
    /// Unicast `FRAME_SIGNAL` received from `from_peer_id`.
    RemoteSignal {
        /// Origin `peer_id` unwrapped from `FRAME_ROUTED`.
        from_peer_id: String,
        /// Decrypted [`SignalMessage`].
        message: SignalMessage,
    },
    /// Both `sync` and `presence` `DataChannel`s opened for `upgrade_id`.
    DataChannelsOpen {
        /// Matching upgrade attempt identifier.
        upgrade_id: String,
    },
    /// ICE connection returned to `connected` state.
    IceConnected {
        /// Matching upgrade attempt identifier.
        upgrade_id: String,
    },
    /// ICE connection entered `disconnected` state (starts `RTC_ICE_DISCONNECTED_GRACE_MS`).
    IceDisconnected,
    /// ICE connection entered terminal `failed` state.
    IceFailed,
    /// Either `DataChannel` closed unexpectedly.
    DataChannelClosed,
    /// `Reassembler` detected a `FRAME_CHUNK` protocol violation.
    ChunkProtocolError,
    /// User executed "Forçar via relay" (`Disabled`).
    ForceRelay,
    /// User toggled P2P preference (`true` enables and starts upgrade if prerequisites hold).
    ToggleP2p(bool),
    /// Monotonic clock tick to evaluate pending timeouts/backoffs.
    Tick,
}

/// Side-effect commands emitted by [`GuestUpgrade::on`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuestAction {
    /// Ask local WebRTC stack to create an SDP offer.
    CreateOffer {
        /// Fresh upgrade identifier.
        upgrade_id: String,
        /// `true` when performing an ICE restart.
        ice_restart: bool,
    },
    /// Apply verified remote SDP answer to the local `PeerConnection`.
    ApplyRemoteAnswer {
        /// Matching upgrade identifier.
        upgrade_id: String,
        /// Remote SDP answer string.
        sdp: String,
    },
    /// Forward verified remote ICE candidate to the local `PeerConnection`.
    ApplyRemoteIce {
        /// Matching upgrade identifier.
        upgrade_id: String,
        /// ICE candidate string.
        candidate: String,
        /// Optional media stream identification tag.
        sdp_mid: Option<String>,
        /// Optional zero-based m-line index.
        sdp_mline_index: Option<u16>,
    },
    /// Notify the local `PeerConnection` of remote end-of-candidates.
    ApplyRemoteIceEnd {
        /// Matching upgrade identifier.
        upgrade_id: String,
    },
    /// Encrypt and send a [`SignalMessage`] unicast to `target_peer_id` via WebSocket.
    SendSignal {
        /// Destination Host `peer_id`.
        target_peer_id: String,
        /// Signaling payload.
        message: SignalMessage,
    },
    /// Send a `FRAME_CONTROL` message (such as `TransportSwitched`) via WebSocket.
    SendControl(ControlMessage),
    /// Send `SyncStep1` over the newly opened WebRTC `sync` `DataChannel` for reconciliation.
    SendRtcSyncStep1,
    /// Send `SyncStep1` over WebSocket for convergent fallback reconciliation (§3.1).
    SendWsSyncStep1,
    /// Tear down the local WebRTC `PeerConnection`.
    CloseRtc,
}

#[derive(Debug, Clone, Copy)]
enum IdSource {
    Crypto,
    Sequential(u64),
}

impl IdSource {
    fn next_id(&mut self) -> String {
        match self {
            Self::Crypto => generate_upgrade_id().unwrap_or_else(|_| String::from("upg-fallback")),
            Self::Sequential(seq) => {
                *seq += 1;
                format!("upg-{seq}")
            }
        }
    }
}

/// Pure sans-IO state machine orchestrating Guest WebRTC progressive upgrade, P-256 verification,
/// retry backoff, ICE-disconnected grace, ICE restart, and convergent WebSocket fallback.
#[derive(Debug)]
pub struct GuestUpgrade {
    config: GuestUpgradeConfig,
    state: GuestUpgradeState,
    guest_peer_id: Option<String>,
    host_peer_id: Option<String>,
    host_supports_p2p: bool,
    current_upgrade_id: Option<String>,
    offer_sent: bool,
    answer_applied: bool,
    attempts: u32,
    upgrade_deadline: Option<Instant>,
    retry_at: Option<Instant>,
    disconnected_since: Option<Instant>,
    id_source: IdSource,
}

impl GuestUpgrade {
    /// Creates a new [`GuestUpgrade`] state machine using cryptographic random `upgrade_id`s.
    #[must_use]
    pub fn new(config: GuestUpgradeConfig) -> Self {
        Self::create(config, IdSource::Crypto)
    }

    /// Creates a deterministic [`GuestUpgrade`] with sequential `upg-1`, `upg-2`, ... IDs for tests.
    #[must_use]
    pub fn with_sequential_ids(config: GuestUpgradeConfig) -> Self {
        Self::create(config, IdSource::Sequential(0))
    }

    const fn create(config: GuestUpgradeConfig, id_source: IdSource) -> Self {
        let initial_state =
            if !config.has_room_key || config.host_public_key.is_none() || !config.allow_p2p {
                GuestUpgradeState::Disabled
            } else {
                GuestUpgradeState::Idle
            };
        Self {
            config,
            state: initial_state,
            guest_peer_id: None,
            host_peer_id: None,
            host_supports_p2p: false,
            current_upgrade_id: None,
            offer_sent: false,
            answer_applied: false,
            attempts: 0,
            upgrade_deadline: None,
            retry_at: None,
            disconnected_since: None,
            id_source,
        }
    }

    /// Returns the current [`GuestUpgradeState`].
    #[must_use]
    pub const fn state(&self) -> GuestUpgradeState {
        self.state
    }

    /// Returns how many upgrade/restart attempts have been started in this session.
    #[must_use]
    pub const fn attempts(&self) -> u32 {
        self.attempts
    }

    /// Returns the active `upgrade_id` for the current handshake or connected link, if any.
    #[must_use]
    pub fn current_upgrade_id(&self) -> Option<&str> {
        self.current_upgrade_id.as_deref()
    }

    /// Returns the earliest monotonic deadline that requires a [`GuestEvent::Tick`].
    #[must_use]
    pub fn next_deadline(&self) -> Option<Instant> {
        let grace_deadline = self
            .disconnected_since
            .map(|t| t + Duration::from_millis(RTC_ICE_DISCONNECTED_GRACE_MS));
        [self.upgrade_deadline, self.retry_at, grace_deadline]
            .into_iter()
            .flatten()
            .min()
    }

    /// Advances the state machine by processing `ev` at monotonic timestamp `now`.
    pub fn on(&mut self, ev: GuestEvent, now: Instant) -> Vec<GuestAction> {
        match ev {
            GuestEvent::Welcome {
                guest_peer_id,
                host_peer_id,
                host_supports_p2p,
            } => self.on_welcome(guest_peer_id, host_peer_id, host_supports_p2p, now),
            GuestEvent::HostAvailable {
                host_peer_id,
                host_supports_p2p,
            } => self.on_host_available(host_peer_id, host_supports_p2p, now),
            GuestEvent::HostDisconnected => self.on_host_disconnected(),
            GuestEvent::LocalOfferReady { upgrade_id, sdp } => {
                self.on_local_offer_ready(&upgrade_id, sdp, now)
            }
            GuestEvent::LocalOfferFailed { upgrade_id } => {
                self.on_local_offer_failed(&upgrade_id, now)
            }
            GuestEvent::LocalIceCandidate {
                upgrade_id,
                candidate,
                sdp_mid,
                sdp_mline_index,
            } => self.on_local_ice(&upgrade_id, candidate, sdp_mid, sdp_mline_index),
            GuestEvent::LocalIceComplete { upgrade_id } => self.on_local_ice_complete(&upgrade_id),
            GuestEvent::RemoteSignal {
                from_peer_id,
                message,
            } => self.on_remote_signal(&from_peer_id, message, now),
            GuestEvent::DataChannelsOpen { upgrade_id } => self.on_channels_open(&upgrade_id),
            GuestEvent::IceConnected { upgrade_id } => self.on_ice_connected(&upgrade_id),
            GuestEvent::IceDisconnected => {
                if self.state == GuestUpgradeState::Connected && self.disconnected_since.is_none() {
                    self.disconnected_since = Some(now);
                }
                Vec::new()
            }
            GuestEvent::IceFailed
            | GuestEvent::DataChannelClosed
            | GuestEvent::ChunkProtocolError => self.on_link_lost(now),
            GuestEvent::ForceRelay => self.disable_p2p(),
            GuestEvent::ToggleP2p(enabled) => self.on_toggle_p2p(enabled, now),
            GuestEvent::Tick => self.on_tick(now),
        }
    }

    const fn prerequisites_met(&self) -> bool {
        self.config.has_room_key && self.config.host_public_key.is_some() && self.config.allow_p2p
    }

    fn on_welcome(
        &mut self,
        guest_peer_id: String,
        host_peer_id: Option<String>,
        host_supports_p2p: bool,
        now: Instant,
    ) -> Vec<GuestAction> {
        self.guest_peer_id = Some(guest_peer_id);
        self.host_peer_id = host_peer_id;
        self.host_supports_p2p = host_supports_p2p;

        if !self.prerequisites_met() {
            self.state = GuestUpgradeState::Disabled;
            return Vec::new();
        }
        if self.host_peer_id.is_some() && !host_supports_p2p {
            self.state = GuestUpgradeState::Disabled;
            return Vec::new();
        }
        if self.host_peer_id.is_some() && host_supports_p2p {
            return self.start_attempt(false, now);
        }
        self.state = GuestUpgradeState::Idle;
        Vec::new()
    }

    fn on_host_available(
        &mut self,
        host_peer_id: String,
        host_supports_p2p: bool,
        now: Instant,
    ) -> Vec<GuestAction> {
        self.host_peer_id = Some(host_peer_id);
        self.host_supports_p2p = host_supports_p2p;
        if !self.prerequisites_met() || !host_supports_p2p {
            self.state = GuestUpgradeState::Disabled;
            return Vec::new();
        }
        if matches!(
            self.state,
            GuestUpgradeState::Idle | GuestUpgradeState::Fallback
        ) && self.attempts < RTC_MAX_UPGRADE_ATTEMPTS
        {
            return self.start_attempt(false, now);
        }
        Vec::new()
    }

    fn on_host_disconnected(&mut self) -> Vec<GuestAction> {
        self.host_peer_id = None;
        self.host_supports_p2p = false;
        let mut actions = Vec::new();
        if self.state == GuestUpgradeState::Connected {
            actions.push(GuestAction::SendControl(
                ControlMessage::TransportSwitched {
                    via: TransportVia::Ws,
                },
            ));
            actions.push(GuestAction::SendWsSyncStep1);
        }
        if matches!(
            self.state,
            GuestUpgradeState::Offering
                | GuestUpgradeState::WaitingAnswer
                | GuestUpgradeState::Connecting
                | GuestUpgradeState::Connected
                | GuestUpgradeState::Restarting
        ) {
            actions.push(GuestAction::CloseRtc);
        }
        self.clear_active_attempt();
        if self.prerequisites_met() {
            self.state = GuestUpgradeState::Idle;
        } else {
            self.state = GuestUpgradeState::Disabled;
        }
        actions
    }

    fn start_attempt(&mut self, ice_restart: bool, now: Instant) -> Vec<GuestAction> {
        if self.attempts >= RTC_MAX_UPGRADE_ATTEMPTS
            || self.host_peer_id.is_none()
            || self.guest_peer_id.is_none()
        {
            self.state = GuestUpgradeState::Fallback;
            self.retry_at = None;
            return Vec::new();
        }
        self.attempts += 1;
        let upgrade_id = self.id_source.next_id();
        self.current_upgrade_id = Some(upgrade_id.clone());
        self.offer_sent = false;
        self.answer_applied = false;
        self.retry_at = None;
        self.disconnected_since = None;
        self.upgrade_deadline = Some(now + Duration::from_millis(RTC_UPGRADE_TIMEOUT_MS));
        self.state = if ice_restart {
            GuestUpgradeState::Restarting
        } else {
            GuestUpgradeState::Offering
        };
        vec![GuestAction::CreateOffer {
            upgrade_id,
            ice_restart,
        }]
    }

    fn on_local_offer_ready(
        &mut self,
        upgrade_id: &str,
        sdp: String,
        now: Instant,
    ) -> Vec<GuestAction> {
        if !matches!(
            self.state,
            GuestUpgradeState::Offering | GuestUpgradeState::Restarting
        ) || self.current_upgrade_id.as_deref() != Some(upgrade_id)
        {
            return Vec::new();
        }
        let Some(host_peer_id) = self.host_peer_id.clone() else {
            return Vec::new();
        };
        self.offer_sent = true;
        self.upgrade_deadline = Some(now + Duration::from_millis(RTC_UPGRADE_TIMEOUT_MS));
        if self.state == GuestUpgradeState::Offering {
            self.state = GuestUpgradeState::WaitingAnswer;
        }
        vec![GuestAction::SendSignal {
            target_peer_id: host_peer_id,
            message: SignalMessage::Offer {
                upgrade_id: upgrade_id.to_string(),
                sdp,
            },
        }]
    }

    fn on_local_offer_failed(&mut self, upgrade_id: &str, now: Instant) -> Vec<GuestAction> {
        if self.current_upgrade_id.as_deref() != Some(upgrade_id) {
            return Vec::new();
        }
        self.enter_fallback(true, now);
        vec![GuestAction::CloseRtc]
    }

    fn on_local_ice(
        &self,
        upgrade_id: &str,
        candidate: String,
        sdp_mid: Option<String>,
        sdp_mline_index: Option<u16>,
    ) -> Vec<GuestAction> {
        if !self.is_signaling_active(upgrade_id) {
            return Vec::new();
        }
        let Some(host_peer_id) = self.host_peer_id.clone() else {
            return Vec::new();
        };
        vec![GuestAction::SendSignal {
            target_peer_id: host_peer_id,
            message: SignalMessage::Ice {
                upgrade_id: upgrade_id.to_string(),
                candidate,
                sdp_mid,
                sdp_mline_index,
            },
        }]
    }

    fn on_local_ice_complete(&self, upgrade_id: &str) -> Vec<GuestAction> {
        if !self.is_signaling_active(upgrade_id) {
            return Vec::new();
        }
        let Some(host_peer_id) = self.host_peer_id.clone() else {
            return Vec::new();
        };
        vec![GuestAction::SendSignal {
            target_peer_id: host_peer_id,
            message: SignalMessage::IceEnd {
                upgrade_id: upgrade_id.to_string(),
            },
        }]
    }

    fn on_remote_signal(
        &mut self,
        from_peer_id: &str,
        message: SignalMessage,
        now: Instant,
    ) -> Vec<GuestAction> {
        if self.host_peer_id.as_deref() != Some(from_peer_id) {
            return Vec::new();
        }
        if self.current_upgrade_id.as_deref() != Some(message.upgrade_id()) {
            return Vec::new();
        }
        match message {
            SignalMessage::Answer {
                upgrade_id,
                sdp,
                sig,
            } => self.on_remote_answer(upgrade_id, sdp, &sig, now),
            SignalMessage::Ice {
                upgrade_id,
                candidate,
                sdp_mid,
                sdp_mline_index,
            } => self.on_remote_ice(upgrade_id, candidate, sdp_mid, sdp_mline_index),
            SignalMessage::IceEnd { upgrade_id } => self.on_remote_ice_end(upgrade_id),
            SignalMessage::Abort { reason, .. } => self.on_remote_abort(reason, now),
            SignalMessage::Offer { .. } => Vec::new(),
        }
    }

    fn on_remote_answer(
        &mut self,
        upgrade_id: String,
        sdp: String,
        sig: &str,
        now: Instant,
    ) -> Vec<GuestAction> {
        let awaiting_answer = self.state == GuestUpgradeState::WaitingAnswer
            || (self.state == GuestUpgradeState::Restarting && !self.answer_applied);
        if !awaiting_answer {
            return Vec::new();
        }
        let (Some(host_pk), Some(guest_id)) = (
            self.config.host_public_key.as_ref(),
            self.guest_peer_id.as_deref(),
        ) else {
            return Vec::new();
        };

        if host_pk
            .verify_answer(&self.config.room_id, &upgrade_id, guest_id, &sdp, sig)
            .is_err()
        {
            let target = self.host_peer_id.clone();
            self.enter_fallback(false, now);
            let mut actions = Vec::new();
            if let Some(host_peer_id) = target {
                actions.push(GuestAction::SendSignal {
                    target_peer_id: host_peer_id,
                    message: SignalMessage::Abort {
                        upgrade_id,
                        reason: AbortReason::BadSignature,
                    },
                });
            }
            actions.push(GuestAction::CloseRtc);
            return actions;
        }

        self.answer_applied = true;
        if self.state == GuestUpgradeState::WaitingAnswer {
            self.state = GuestUpgradeState::Connecting;
        }
        vec![GuestAction::ApplyRemoteAnswer { upgrade_id, sdp }]
    }

    fn on_remote_ice(
        &self,
        upgrade_id: String,
        candidate: String,
        sdp_mid: Option<String>,
        sdp_mline_index: Option<u16>,
    ) -> Vec<GuestAction> {
        if !matches!(
            self.state,
            GuestUpgradeState::WaitingAnswer
                | GuestUpgradeState::Connecting
                | GuestUpgradeState::Connected
                | GuestUpgradeState::Restarting
        ) {
            return Vec::new();
        }
        vec![GuestAction::ApplyRemoteIce {
            upgrade_id,
            candidate,
            sdp_mid,
            sdp_mline_index,
        }]
    }

    fn on_remote_ice_end(&self, upgrade_id: String) -> Vec<GuestAction> {
        if !matches!(
            self.state,
            GuestUpgradeState::WaitingAnswer
                | GuestUpgradeState::Connecting
                | GuestUpgradeState::Connected
                | GuestUpgradeState::Restarting
        ) {
            return Vec::new();
        }
        vec![GuestAction::ApplyRemoteIceEnd { upgrade_id }]
    }

    fn on_remote_abort(&mut self, reason: AbortReason, now: Instant) -> Vec<GuestAction> {
        if !matches!(
            self.state,
            GuestUpgradeState::Offering
                | GuestUpgradeState::WaitingAnswer
                | GuestUpgradeState::Connecting
                | GuestUpgradeState::Restarting
        ) {
            return Vec::new();
        }
        match reason {
            AbortReason::Disabled => {
                self.clear_active_attempt();
                self.state = GuestUpgradeState::Disabled;
            }
            AbortReason::BadSignature => {
                self.enter_fallback(false, now);
            }
            AbortReason::Busy | AbortReason::Limit | AbortReason::Error => {
                self.enter_fallback(true, now);
            }
        }
        vec![GuestAction::CloseRtc]
    }

    fn on_channels_open(&mut self, upgrade_id: &str) -> Vec<GuestAction> {
        if !matches!(
            self.state,
            GuestUpgradeState::Connecting | GuestUpgradeState::Restarting
        ) || self.current_upgrade_id.as_deref() != Some(upgrade_id)
        {
            return Vec::new();
        }
        self.state = GuestUpgradeState::Connected;
        self.upgrade_deadline = None;
        self.disconnected_since = None;
        vec![
            GuestAction::SendControl(ControlMessage::TransportSwitched {
                via: TransportVia::Rtc,
            }),
            GuestAction::SendRtcSyncStep1,
        ]
    }

    fn on_ice_connected(&mut self, upgrade_id: &str) -> Vec<GuestAction> {
        if self.current_upgrade_id.as_deref() != Some(upgrade_id) {
            return Vec::new();
        }
        if self.state == GuestUpgradeState::Connected {
            self.disconnected_since = None;
            return Vec::new();
        }
        if self.state == GuestUpgradeState::Restarting && self.answer_applied {
            return self.on_channels_open(upgrade_id);
        }
        Vec::new()
    }

    fn on_link_lost(&mut self, now: Instant) -> Vec<GuestAction> {
        let was_connected = self.state == GuestUpgradeState::Connected;
        let in_progress = matches!(
            self.state,
            GuestUpgradeState::Offering
                | GuestUpgradeState::WaitingAnswer
                | GuestUpgradeState::Connecting
                | GuestUpgradeState::Restarting
        );
        if !was_connected && !in_progress {
            return Vec::new();
        }
        let mut actions = Vec::new();
        if was_connected {
            actions.push(GuestAction::SendControl(
                ControlMessage::TransportSwitched {
                    via: TransportVia::Ws,
                },
            ));
            actions.push(GuestAction::SendWsSyncStep1);
        }
        actions.push(GuestAction::CloseRtc);
        self.enter_fallback(true, now);
        actions
    }

    fn disable_p2p(&mut self) -> Vec<GuestAction> {
        self.config.allow_p2p = false;
        let mut actions = Vec::new();
        if self.state == GuestUpgradeState::Connected {
            actions.push(GuestAction::SendControl(
                ControlMessage::TransportSwitched {
                    via: TransportVia::Ws,
                },
            ));
            actions.push(GuestAction::SendWsSyncStep1);
            actions.push(GuestAction::CloseRtc);
        } else if matches!(
            self.state,
            GuestUpgradeState::Offering
                | GuestUpgradeState::WaitingAnswer
                | GuestUpgradeState::Connecting
                | GuestUpgradeState::Restarting
        ) {
            if self.offer_sent
                && let (Some(host_peer_id), Some(upgrade_id)) =
                    (self.host_peer_id.clone(), self.current_upgrade_id.clone())
            {
                actions.push(GuestAction::SendSignal {
                    target_peer_id: host_peer_id,
                    message: SignalMessage::Abort {
                        upgrade_id,
                        reason: AbortReason::Disabled,
                    },
                });
            }
            actions.push(GuestAction::CloseRtc);
        }
        self.clear_active_attempt();
        self.state = GuestUpgradeState::Disabled;
        actions
    }

    fn on_toggle_p2p(&mut self, enabled: bool, now: Instant) -> Vec<GuestAction> {
        if !enabled {
            return self.disable_p2p();
        }
        self.config.allow_p2p = true;
        if !self.prerequisites_met() {
            self.state = GuestUpgradeState::Disabled;
            return Vec::new();
        }
        if matches!(
            self.state,
            GuestUpgradeState::Disabled | GuestUpgradeState::Fallback | GuestUpgradeState::Idle
        ) {
            self.attempts = 0;
            if self.host_peer_id.is_some() && self.host_supports_p2p {
                return self.start_attempt(false, now);
            }
            self.state = GuestUpgradeState::Idle;
        }
        Vec::new()
    }

    fn on_tick(&mut self, now: Instant) -> Vec<GuestAction> {
        if let Some(since) = self.disconnected_since
            && self.state == GuestUpgradeState::Connected
            && now.duration_since(since) >= Duration::from_millis(RTC_ICE_DISCONNECTED_GRACE_MS)
        {
            self.disconnected_since = None;
            let mut actions = vec![
                GuestAction::SendControl(ControlMessage::TransportSwitched {
                    via: TransportVia::Ws,
                }),
                GuestAction::SendWsSyncStep1,
            ];
            if self.attempts < RTC_MAX_UPGRADE_ATTEMPTS {
                actions.extend(self.start_attempt(true, now));
            } else {
                self.enter_fallback(false, now);
                actions.push(GuestAction::CloseRtc);
            }
            return actions;
        }

        if let Some(deadline) = self.upgrade_deadline
            && matches!(
                self.state,
                GuestUpgradeState::Offering
                    | GuestUpgradeState::WaitingAnswer
                    | GuestUpgradeState::Connecting
                    | GuestUpgradeState::Restarting
            )
            && now >= deadline
        {
            let mut actions = Vec::new();
            if self.offer_sent
                && let (Some(host_peer_id), Some(upgrade_id)) =
                    (self.host_peer_id.clone(), self.current_upgrade_id.clone())
            {
                actions.push(GuestAction::SendSignal {
                    target_peer_id: host_peer_id,
                    message: SignalMessage::Abort {
                        upgrade_id,
                        reason: AbortReason::Error,
                    },
                });
            }
            actions.push(GuestAction::CloseRtc);
            self.enter_fallback(true, now);
            return actions;
        }

        if let Some(retry_at) = self.retry_at
            && self.state == GuestUpgradeState::Fallback
            && now >= retry_at
        {
            self.retry_at = None;
            return self.start_attempt(false, now);
        }

        Vec::new()
    }

    fn enter_fallback(&mut self, allow_retry: bool, now: Instant) {
        self.clear_active_attempt();
        self.state = GuestUpgradeState::Fallback;
        self.retry_at = if allow_retry && self.attempts < RTC_MAX_UPGRADE_ATTEMPTS {
            Some(now + Duration::from_millis(RTC_RETRY_BACKOFF_MS))
        } else {
            None
        };
    }

    fn clear_active_attempt(&mut self) {
        self.current_upgrade_id = None;
        self.offer_sent = false;
        self.answer_applied = false;
        self.upgrade_deadline = None;
        self.retry_at = None;
        self.disconnected_since = None;
    }

    fn is_signaling_active(&self, upgrade_id: &str) -> bool {
        matches!(
            self.state,
            GuestUpgradeState::Offering
                | GuestUpgradeState::WaitingAnswer
                | GuestUpgradeState::Connecting
                | GuestUpgradeState::Connected
                | GuestUpgradeState::Restarting
        ) && self.current_upgrade_id.as_deref() == Some(upgrade_id)
    }
}

/// Configuration for [`HostUpgrade`].
#[derive(Debug, Clone)]
pub struct HostUpgradeConfig {
    /// Room identifier bound into ECDSA P-256 answer signatures.
    pub room_id: String,
    /// Whether this Host room accepts P2P WebRTC upgrades (D15: explicit opt-in mode).
    pub p2p_enabled: bool,
    /// Maximum concurrent RTC-connected guest peers (`<= MAX_RTC_PEERS`).
    pub max_rtc_peers: usize,
    /// Maximum concurrent pending P2P upgrades.
    pub max_pending_upgrades: usize,
    /// Ephemeral Host P-256 signing identity (required when `p2p_enabled` is `true`).
    pub identity: Option<HostIdentity>,
}

impl HostUpgradeConfig {
    /// Creates a [`HostUpgradeConfig`] with default [`MAX_RTC_PEERS`] and [`MAX_PENDING_UPGRADES`].
    #[must_use]
    pub fn new(room_id: impl Into<String>, identity: Option<HostIdentity>) -> Self {
        Self {
            room_id: room_id.into(),
            p2p_enabled: identity.is_some(),
            max_rtc_peers: MAX_RTC_PEERS,
            max_pending_upgrades: MAX_PENDING_UPGRADES,
            identity,
        }
    }
}

/// Inbound events consumed by [`HostUpgrade::on`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostEvent {
    /// Unicast `FRAME_SIGNAL` received from `from_peer_id` via relay.
    RemoteSignal {
        /// Authenticated origin `peer_id` from `FRAME_ROUTED`.
        from_peer_id: String,
        /// Decrypted [`SignalMessage`].
        message: SignalMessage,
    },
    /// Host WebRTC adapter produced an SDP answer for a pending offer.
    LocalAnswerReady {
        /// Bound guest `peer_id`.
        peer_id: String,
        /// Matching `upgrade_id`.
        upgrade_id: String,
        /// Unsigned SDP answer string (signed by `HostUpgrade` before sending).
        answer_sdp: String,
    },
    /// Host WebRTC adapter failed to create an SDP answer.
    LocalAnswerFailed {
        /// Bound guest `peer_id`.
        peer_id: String,
        /// Matching `upgrade_id`.
        upgrade_id: String,
    },
    /// Host WebRTC adapter gathered a local ICE candidate.
    LocalIceCandidate {
        /// Bound guest `peer_id`.
        peer_id: String,
        /// Matching `upgrade_id`.
        upgrade_id: String,
        /// ICE candidate string.
        candidate: String,
        /// Optional media stream identification tag.
        sdp_mid: Option<String>,
        /// Optional zero-based m-line index.
        sdp_mline_index: Option<u16>,
    },
    /// Host WebRTC adapter finished local ICE gathering.
    LocalIceComplete {
        /// Bound guest `peer_id`.
        peer_id: String,
        /// Matching `upgrade_id`.
        upgrade_id: String,
    },
    /// Host-side `DataChannel`s opened for `peer_id` / `upgrade_id`.
    DataChannelsOpen {
        /// Bound guest `peer_id`.
        peer_id: String,
        /// Matching `upgrade_id`.
        upgrade_id: String,
    },
    /// Host-side RTC link closed or fell back to WS.
    PeerRtcClosed {
        /// Departed or fallen-back guest `peer_id`.
        peer_id: String,
    },
    /// Peer left the room completely (`PeerLeft`).
    PeerLeft {
        /// Departing guest `peer_id`.
        peer_id: String,
    },
    /// Dynamically toggles P2P availability on the Host.
    SetP2pEnabled(bool),
    /// Monotonic clock tick to expire stale pending upgrades.
    Tick,
}

/// Side-effect commands emitted by [`HostUpgrade::on`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostAction {
    /// Instruct Host WebRTC adapter to accept `offer_sdp` and generate an answer.
    CreateAnswer {
        /// Bound guest `peer_id`.
        peer_id: String,
        /// Bound `upgrade_id`.
        upgrade_id: String,
        /// Remote SDP offer string.
        offer_sdp: String,
        /// `true` when `peer_id` already had an active RTC connection (ICE restart).
        is_restart: bool,
    },
    /// Apply remote ICE candidate to `peer_id`'s `PeerConnection`.
    ApplyRemoteIce {
        /// Bound guest `peer_id`.
        peer_id: String,
        /// Matching `upgrade_id`.
        upgrade_id: String,
        /// ICE candidate string.
        candidate: String,
        /// Optional media stream identification tag.
        sdp_mid: Option<String>,
        /// Optional zero-based m-line index.
        sdp_mline_index: Option<u16>,
    },
    /// Notify `peer_id`'s `PeerConnection` of remote end-of-candidates.
    ApplyRemoteIceEnd {
        /// Bound guest `peer_id`.
        peer_id: String,
        /// Matching `upgrade_id`.
        upgrade_id: String,
    },
    /// Encrypt and send a [`SignalMessage`] unicast to `target_peer_id`.
    SendSignal {
        /// Destination guest `peer_id`.
        target_peer_id: String,
        /// Signaling payload (answers carry Host ECDSA P-256 signature).
        message: SignalMessage,
    },
    /// Notify Host hub that `peer_id`'s RTC link is open and ready for data.
    PeerRtcConnected {
        /// Connected guest `peer_id`.
        peer_id: String,
        /// Active `upgrade_id`.
        upgrade_id: String,
    },
    /// Tear down `peer_id`'s pending or active RTC `PeerConnection`.
    ClosePeerRtc {
        /// Target guest `peer_id`.
        peer_id: String,
        /// Associated `upgrade_id`.
        upgrade_id: String,
    },
}

#[derive(Debug, Clone)]
struct PendingUpgrade {
    peer_id: String,
    expires_at: Instant,
}

/// Pure sans-IO Host upgrade coordinator enforcing anti-replay, `MAX_PENDING_UPGRADES`,
/// `MAX_RTC_PEERS`, per-peer `upgrade_id` binding, disabled rejection, and P-256 answer signing.
#[derive(Debug)]
pub struct HostUpgrade {
    config: HostUpgradeConfig,
    pending: HashMap<String, PendingUpgrade>,
    connected_peers: HashMap<String, String>,
    seen_upgrade_ids: HashSet<String>,
    seen_order: VecDeque<String>,
}

impl HostUpgrade {
    /// Creates a new [`HostUpgrade`] coordinator.
    #[must_use]
    pub fn new(config: HostUpgradeConfig) -> Self {
        Self {
            config,
            pending: HashMap::new(),
            connected_peers: HashMap::new(),
            seen_upgrade_ids: HashSet::new(),
            seen_order: VecDeque::new(),
        }
    }

    /// Returns the number of currently pending in-flight upgrades.
    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    /// Returns the number of currently RTC-connected guest peers.
    #[must_use]
    pub fn connected_count(&self) -> usize {
        self.connected_peers.len()
    }

    /// Returns the earliest expiration timestamp among pending upgrades.
    #[must_use]
    pub fn next_deadline(&self) -> Option<Instant> {
        self.pending.values().map(|p| p.expires_at).min()
    }

    /// Processes a single [`HostEvent`] at monotonic timestamp `now`.
    pub fn on(&mut self, ev: HostEvent, now: Instant) -> Vec<HostAction> {
        match ev {
            HostEvent::RemoteSignal {
                from_peer_id,
                message,
            } => self.on_remote_signal(from_peer_id, message, now),
            HostEvent::LocalAnswerReady {
                peer_id,
                upgrade_id,
                answer_sdp,
            } => self.on_local_answer_ready(peer_id, upgrade_id, answer_sdp),
            HostEvent::LocalAnswerFailed {
                peer_id,
                upgrade_id,
            } => self.on_local_answer_failed(&peer_id, &upgrade_id),
            HostEvent::LocalIceCandidate {
                peer_id,
                upgrade_id,
                candidate,
                sdp_mid,
                sdp_mline_index,
            } => self.on_local_ice(&peer_id, upgrade_id, candidate, sdp_mid, sdp_mline_index),
            HostEvent::LocalIceComplete {
                peer_id,
                upgrade_id,
            } => self.on_local_ice_complete(&peer_id, upgrade_id),
            HostEvent::DataChannelsOpen {
                peer_id,
                upgrade_id,
            } => self.on_channels_open(peer_id, upgrade_id),
            HostEvent::PeerRtcClosed { peer_id } | HostEvent::PeerLeft { peer_id } => {
                self.remove_peer(&peer_id)
            }
            HostEvent::SetP2pEnabled(enabled) => self.set_p2p_enabled(enabled),
            HostEvent::Tick => self.on_tick(now),
        }
    }

    fn is_enabled(&self) -> bool {
        self.config.p2p_enabled && self.config.identity.is_some()
    }

    fn bound_peer_for(&self, upgrade_id: &str) -> Option<&str> {
        if let Some(p) = self.pending.get(upgrade_id) {
            return Some(&p.peer_id);
        }
        self.connected_peers
            .iter()
            .find_map(|(peer_id, uid)| (uid == upgrade_id).then_some(peer_id.as_str()))
    }

    fn record_seen_upgrade_id(&mut self, upgrade_id: String) {
        if self.seen_upgrade_ids.insert(upgrade_id.clone()) {
            self.seen_order.push_back(upgrade_id);
        }
        let max_len = MAX_SEEN_UPGRADE_IDS.max(1);
        while self.seen_order.len() > max_len {
            let Some(oldest) = self.seen_order.pop_front() else {
                break;
            };
            if self.bound_peer_for(&oldest).is_some() {
                self.seen_order.push_back(oldest);
                break;
            }
            self.seen_upgrade_ids.remove(&oldest);
        }
    }

    fn on_remote_signal(
        &mut self,
        from_peer_id: String,
        message: SignalMessage,
        now: Instant,
    ) -> Vec<HostAction> {
        match message {
            SignalMessage::Offer { upgrade_id, sdp } => {
                self.on_offer(from_peer_id, upgrade_id, sdp, now)
            }
            SignalMessage::Ice {
                upgrade_id,
                candidate,
                sdp_mid,
                sdp_mline_index,
            } => {
                if self.bound_peer_for(&upgrade_id) != Some(from_peer_id.as_str()) {
                    return Vec::new();
                }
                vec![HostAction::ApplyRemoteIce {
                    peer_id: from_peer_id,
                    upgrade_id,
                    candidate,
                    sdp_mid,
                    sdp_mline_index,
                }]
            }
            SignalMessage::IceEnd { upgrade_id } => {
                if self.bound_peer_for(&upgrade_id) != Some(from_peer_id.as_str()) {
                    return Vec::new();
                }
                vec![HostAction::ApplyRemoteIceEnd {
                    peer_id: from_peer_id,
                    upgrade_id,
                }]
            }
            SignalMessage::Abort { upgrade_id, .. } => {
                if self.bound_peer_for(&upgrade_id) != Some(from_peer_id.as_str()) {
                    return Vec::new();
                }
                self.pending.remove(&upgrade_id);
                if self.connected_peers.get(&from_peer_id).map(String::as_str) == Some(&upgrade_id)
                {
                    self.connected_peers.remove(&from_peer_id);
                }
                vec![HostAction::ClosePeerRtc {
                    peer_id: from_peer_id,
                    upgrade_id,
                }]
            }
            SignalMessage::Answer { .. } => Vec::new(),
        }
    }

    fn on_offer(
        &mut self,
        from_peer_id: String,
        upgrade_id: String,
        sdp: String,
        now: Instant,
    ) -> Vec<HostAction> {
        if upgrade_id.trim().is_empty() {
            return Vec::new();
        }
        if !self.is_enabled() {
            return vec![HostAction::SendSignal {
                target_peer_id: from_peer_id,
                message: SignalMessage::Abort {
                    upgrade_id,
                    reason: AbortReason::Disabled,
                },
            }];
        }
        // Anti-replay: repeated `upgrade_id` is discarded without creating a PeerConnection.
        if self.seen_upgrade_ids.contains(&upgrade_id) {
            return Vec::new();
        }
        self.record_seen_upgrade_id(upgrade_id.clone());

        if self
            .pending
            .values()
            .any(|pending| pending.peer_id == from_peer_id)
        {
            return vec![HostAction::SendSignal {
                target_peer_id: from_peer_id,
                message: SignalMessage::Abort {
                    upgrade_id,
                    reason: AbortReason::Busy,
                },
            }];
        }

        let is_restart = self.connected_peers.contains_key(&from_peer_id);
        let max_peers = self.config.max_rtc_peers.min(MAX_RTC_PEERS);
        if (!is_restart && self.connected_peers.len() >= max_peers)
            || self.pending.len() >= self.config.max_pending_upgrades
        {
            return vec![HostAction::SendSignal {
                target_peer_id: from_peer_id,
                message: SignalMessage::Abort {
                    upgrade_id,
                    reason: AbortReason::Limit,
                },
            }];
        }

        self.pending.insert(
            upgrade_id.clone(),
            PendingUpgrade {
                peer_id: from_peer_id.clone(),
                expires_at: now + Duration::from_millis(RTC_UPGRADE_TIMEOUT_MS),
            },
        );
        vec![HostAction::CreateAnswer {
            peer_id: from_peer_id,
            upgrade_id,
            offer_sdp: sdp,
            is_restart,
        }]
    }

    fn on_local_answer_ready(
        &self,
        peer_id: String,
        upgrade_id: String,
        answer_sdp: String,
    ) -> Vec<HostAction> {
        let Some(pending) = self.pending.get(&upgrade_id) else {
            return Vec::new();
        };
        if pending.peer_id != peer_id {
            return Vec::new();
        }
        let Some(identity) = self.config.identity.as_ref() else {
            return Vec::new();
        };
        let sig = identity.sign_answer(&self.config.room_id, &upgrade_id, &peer_id, &answer_sdp);
        vec![HostAction::SendSignal {
            target_peer_id: peer_id,
            message: SignalMessage::Answer {
                upgrade_id,
                sdp: answer_sdp,
                sig,
            },
        }]
    }

    fn on_local_answer_failed(&mut self, peer_id: &str, upgrade_id: &str) -> Vec<HostAction> {
        let Some(pending) = self.pending.get(upgrade_id) else {
            return Vec::new();
        };
        if pending.peer_id != peer_id {
            return Vec::new();
        }
        self.pending.remove(upgrade_id);
        vec![
            HostAction::SendSignal {
                target_peer_id: peer_id.to_string(),
                message: SignalMessage::Abort {
                    upgrade_id: upgrade_id.to_string(),
                    reason: AbortReason::Error,
                },
            },
            HostAction::ClosePeerRtc {
                peer_id: peer_id.to_string(),
                upgrade_id: upgrade_id.to_string(),
            },
        ]
    }

    fn on_local_ice(
        &self,
        peer_id: &str,
        upgrade_id: String,
        candidate: String,
        sdp_mid: Option<String>,
        sdp_mline_index: Option<u16>,
    ) -> Vec<HostAction> {
        if self.bound_peer_for(&upgrade_id) != Some(peer_id) {
            return Vec::new();
        }
        vec![HostAction::SendSignal {
            target_peer_id: peer_id.to_string(),
            message: SignalMessage::Ice {
                upgrade_id,
                candidate,
                sdp_mid,
                sdp_mline_index,
            },
        }]
    }

    fn on_local_ice_complete(&self, peer_id: &str, upgrade_id: String) -> Vec<HostAction> {
        if self.bound_peer_for(&upgrade_id) != Some(peer_id) {
            return Vec::new();
        }
        vec![HostAction::SendSignal {
            target_peer_id: peer_id.to_string(),
            message: SignalMessage::IceEnd { upgrade_id },
        }]
    }

    fn on_channels_open(&mut self, peer_id: String, upgrade_id: String) -> Vec<HostAction> {
        let Some(pending) = self.pending.get(&upgrade_id) else {
            return Vec::new();
        };
        if pending.peer_id != peer_id {
            return Vec::new();
        }
        self.pending.remove(&upgrade_id);
        self.connected_peers
            .insert(peer_id.clone(), upgrade_id.clone());
        vec![HostAction::PeerRtcConnected {
            peer_id,
            upgrade_id,
        }]
    }

    fn remove_peer(&mut self, peer_id: &str) -> Vec<HostAction> {
        let mut actions = Vec::new();
        let pending_ids: Vec<String> = self
            .pending
            .iter()
            .filter_map(|(uid, p)| (p.peer_id == peer_id).then_some(uid.clone()))
            .collect();
        for uid in pending_ids {
            self.pending.remove(&uid);
            actions.push(HostAction::ClosePeerRtc {
                peer_id: peer_id.to_string(),
                upgrade_id: uid,
            });
        }
        if let Some(uid) = self.connected_peers.remove(peer_id) {
            actions.push(HostAction::ClosePeerRtc {
                peer_id: peer_id.to_string(),
                upgrade_id: uid,
            });
        }
        actions
    }

    fn set_p2p_enabled(&mut self, enabled: bool) -> Vec<HostAction> {
        self.config.p2p_enabled = enabled;
        if enabled {
            return Vec::new();
        }
        let mut actions = Vec::new();
        for (upgrade_id, pending) in self.pending.drain() {
            actions.push(HostAction::SendSignal {
                target_peer_id: pending.peer_id.clone(),
                message: SignalMessage::Abort {
                    upgrade_id: upgrade_id.clone(),
                    reason: AbortReason::Disabled,
                },
            });
            actions.push(HostAction::ClosePeerRtc {
                peer_id: pending.peer_id,
                upgrade_id,
            });
        }
        for (peer_id, upgrade_id) in self.connected_peers.drain() {
            actions.push(HostAction::ClosePeerRtc {
                peer_id,
                upgrade_id,
            });
        }
        actions
    }

    fn on_tick(&mut self, now: Instant) -> Vec<HostAction> {
        let expired: Vec<(String, String)> = self
            .pending
            .iter()
            .filter(|(_, p)| now >= p.expires_at)
            .map(|(uid, p)| (uid.clone(), p.peer_id.clone()))
            .collect();
        let mut actions = Vec::with_capacity(expired.len() * 2);
        for (upgrade_id, peer_id) in expired {
            self.pending.remove(&upgrade_id);
            actions.push(HostAction::SendSignal {
                target_peer_id: peer_id.clone(),
                message: SignalMessage::Abort {
                    upgrade_id: upgrade_id.clone(),
                    reason: AbortReason::Error,
                },
            });
            actions.push(HostAction::ClosePeerRtc {
                peer_id,
                upgrade_id,
            });
        }
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::{
        MAX_PENDING_UPGRADES, MAX_RTC_PEERS, RTC_ICE_DISCONNECTED_GRACE_MS,
        RTC_MAX_UPGRADE_ATTEMPTS, RTC_RETRY_BACKOFF_MS, RTC_UPGRADE_TIMEOUT_MS,
    };
    use crate::protocol::{ControlMessage, TransportVia};
    use crate::signal::{AbortReason, HostIdentity, SignalMessage};
    use std::time::{Duration, Instant};

    fn test_host_identity() -> HostIdentity {
        HostIdentity::from_bytes(&[0x42; 32]).expect("identity")
    }

    fn guest_cfg(identity: &HostIdentity) -> GuestUpgradeConfig {
        GuestUpgradeConfig {
            room_id: "room-1".into(),
            has_room_key: true,
            host_public_key: Some(identity.public_key()),
            allow_p2p: true,
        }
    }

    fn drive_guest_to_connected(
        guest: &mut GuestUpgrade,
        host_id: &HostIdentity,
        t: Instant,
    ) -> String {
        let _ = guest.on(
            GuestEvent::Welcome {
                guest_peer_id: "peer-1".into(),
                host_peer_id: Some("host".into()),
                host_supports_p2p: true,
            },
            t,
        );
        let id = guest.current_upgrade_id().expect("id").to_string();
        let _ = guest.on(
            GuestEvent::LocalOfferReady {
                upgrade_id: id.clone(),
                sdp: "o".into(),
            },
            t,
        );
        let sig = host_id.sign_answer("room-1", &id, "peer-1", "a");
        let _ = guest.on(
            GuestEvent::RemoteSignal {
                from_peer_id: "host".into(),
                message: SignalMessage::Answer {
                    upgrade_id: id.clone(),
                    sdp: "a".into(),
                    sig,
                },
            },
            t,
        );
        let _ = guest.on(
            GuestEvent::DataChannelsOpen {
                upgrade_id: id.clone(),
            },
            t,
        );
        id
    }

    #[test]
    fn guest_stays_disabled_without_key_host_key_or_capability_or_setting() {
        let host_id = test_host_identity();
        let t0 = Instant::now();

        let mut no_k = GuestUpgrade::with_sequential_ids(GuestUpgradeConfig {
            has_room_key: false,
            ..guest_cfg(&host_id)
        });
        assert_eq!(no_k.state(), GuestUpgradeState::Disabled);
        assert_eq!(
            no_k.on(
                GuestEvent::Welcome {
                    guest_peer_id: "peer-1".into(),
                    host_peer_id: Some("host".into()),
                    host_supports_p2p: true,
                },
                t0,
            ),
            Vec::<GuestAction>::new()
        );
        assert_eq!(no_k.state(), GuestUpgradeState::Disabled);

        let no_h = GuestUpgrade::with_sequential_ids(GuestUpgradeConfig {
            host_public_key: None,
            ..guest_cfg(&host_id)
        });
        assert_eq!(no_h.state(), GuestUpgradeState::Disabled);

        let disallowed = GuestUpgrade::with_sequential_ids(GuestUpgradeConfig {
            allow_p2p: false,
            ..guest_cfg(&host_id)
        });
        assert_eq!(disallowed.state(), GuestUpgradeState::Disabled);

        let mut no_cap = GuestUpgrade::with_sequential_ids(guest_cfg(&host_id));
        assert_eq!(no_cap.state(), GuestUpgradeState::Idle);
        let actions = no_cap.on(
            GuestEvent::Welcome {
                guest_peer_id: "peer-1".into(),
                host_peer_id: Some("host".into()),
                host_supports_p2p: false,
            },
            t0,
        );
        assert_eq!(actions, Vec::<GuestAction>::new());
        assert_eq!(no_cap.state(), GuestUpgradeState::Disabled);
    }

    #[test]
    fn guest_and_host_full_upgrade_handshake_succeeds() {
        let host_id = test_host_identity();
        let t0 = Instant::now();
        let mut guest = GuestUpgrade::with_sequential_ids(guest_cfg(&host_id));
        let mut host = HostUpgrade::new(HostUpgradeConfig::new("room-1", Some(host_id)));

        let g_actions = guest.on(
            GuestEvent::Welcome {
                guest_peer_id: "peer-1".into(),
                host_peer_id: Some("host".into()),
                host_supports_p2p: true,
            },
            t0,
        );
        assert_eq!(guest.state(), GuestUpgradeState::Offering);
        let GuestAction::CreateOffer {
            upgrade_id: upg_id,
            ice_restart: false,
        } = &g_actions[0]
        else {
            panic!("expected CreateOffer");
        };
        let upg_id = upg_id.clone();

        let g_actions = guest.on(
            GuestEvent::LocalOfferReady {
                upgrade_id: upg_id.clone(),
                sdp: "offer-sdp".into(),
            },
            t0 + Duration::from_millis(10),
        );
        assert_eq!(guest.state(), GuestUpgradeState::WaitingAnswer);
        let GuestAction::SendSignal {
            target_peer_id,
            message: offer_msg,
        } = g_actions[0].clone()
        else {
            panic!("expected SendSignal(Offer)");
        };
        assert_eq!(target_peer_id, "host");

        let h_actions = host.on(
            HostEvent::RemoteSignal {
                from_peer_id: "peer-1".into(),
                message: offer_msg,
            },
            t0 + Duration::from_millis(20),
        );
        assert_eq!(host.pending_count(), 1);
        assert!(matches!(
            h_actions.as_slice(),
            [HostAction::CreateAnswer {
                peer_id,
                upgrade_id,
                is_restart: false,
                ..
            }] if peer_id == "peer-1" && upgrade_id == &upg_id
        ));

        let h_actions = host.on(
            HostEvent::LocalAnswerReady {
                peer_id: "peer-1".into(),
                upgrade_id: upg_id.clone(),
                answer_sdp: "answer-sdp".into(),
            },
            t0 + Duration::from_millis(30),
        );
        let HostAction::SendSignal {
            message: answer_msg,
            ..
        } = h_actions[0].clone()
        else {
            panic!("expected SendSignal(Answer)");
        };

        let g_actions = guest.on(
            GuestEvent::RemoteSignal {
                from_peer_id: "host".into(),
                message: answer_msg,
            },
            t0 + Duration::from_millis(40),
        );
        assert_eq!(guest.state(), GuestUpgradeState::Connecting);
        assert!(matches!(
            g_actions.as_slice(),
            [GuestAction::ApplyRemoteAnswer { upgrade_id, sdp }]
            if upgrade_id == &upg_id && sdp == "answer-sdp"
        ));

        let g_actions = guest.on(
            GuestEvent::DataChannelsOpen {
                upgrade_id: upg_id.clone(),
            },
            t0 + Duration::from_millis(50),
        );
        assert_eq!(guest.state(), GuestUpgradeState::Connected);
        assert!(g_actions.contains(&GuestAction::SendControl(
            ControlMessage::TransportSwitched {
                via: TransportVia::Rtc
            }
        )));
        assert!(g_actions.contains(&GuestAction::SendRtcSyncStep1));

        let h_actions = host.on(
            HostEvent::DataChannelsOpen {
                peer_id: "peer-1".into(),
                upgrade_id: upg_id,
            },
            t0 + Duration::from_millis(50),
        );
        assert_eq!(host.pending_count(), 0);
        assert_eq!(host.connected_count(), 1);
        assert!(matches!(
            h_actions.as_slice(),
            [HostAction::PeerRtcConnected { peer_id, .. }] if peer_id == "peer-1"
        ));
    }

    #[test]
    fn guest_rejects_bad_p256_signature_aborts_and_stays_on_ws() {
        let host_id = test_host_identity();
        let t0 = Instant::now();
        let mut guest = GuestUpgrade::with_sequential_ids(guest_cfg(&host_id));
        let _ = guest.on(
            GuestEvent::Welcome {
                guest_peer_id: "peer-1".into(),
                host_peer_id: Some("host".into()),
                host_supports_p2p: true,
            },
            t0,
        );
        let upg_id = guest.current_upgrade_id().expect("id").to_string();
        let _ = guest.on(
            GuestEvent::LocalOfferReady {
                upgrade_id: upg_id.clone(),
                sdp: "offer-sdp".into(),
            },
            t0,
        );

        let rogue_id = HostIdentity::from_bytes(&[0x99; 32]).expect("rogue");
        let rogue_answer = SignalMessage::Answer {
            upgrade_id: upg_id,
            sdp: "answer-sdp".into(),
            sig: rogue_id.sign_answer("room-1", "upg-1", "peer-1", "answer-sdp"),
        };
        let actions = guest.on(
            GuestEvent::RemoteSignal {
                from_peer_id: "host".into(),
                message: rogue_answer,
            },
            t0 + Duration::from_millis(40),
        );
        assert_eq!(guest.state(), GuestUpgradeState::Fallback);
        assert!(actions.iter().any(|a| matches!(
            a,
            GuestAction::SendSignal {
                message: SignalMessage::Abort {
                    reason: AbortReason::BadSignature,
                    ..
                },
                ..
            }
        )));
        assert!(actions.iter().any(|a| matches!(a, GuestAction::CloseRtc)));
        assert!(guest.next_deadline().is_none());
    }

    #[test]
    fn guest_timeouts_retry_backoff_and_max_attempts_exhaustion() {
        let host_id = test_host_identity();
        let mut t = Instant::now();
        let mut guest = GuestUpgrade::with_sequential_ids(guest_cfg(&host_id));

        let _ = guest.on(
            GuestEvent::Welcome {
                guest_peer_id: "peer-1".into(),
                host_peer_id: Some("host".into()),
                host_supports_p2p: true,
            },
            t,
        );
        assert_eq!(guest.state(), GuestUpgradeState::Offering);

        for attempt in 1..=RTC_MAX_UPGRADE_ATTEMPTS {
            assert_eq!(guest.attempts(), attempt);
            let upg_id = guest.current_upgrade_id().expect("id").to_string();
            let _ = guest.on(
                GuestEvent::LocalOfferReady {
                    upgrade_id: upg_id,
                    sdp: "sdp".into(),
                },
                t,
            );
            assert_eq!(guest.state(), GuestUpgradeState::WaitingAnswer);

            t += Duration::from_millis(RTC_UPGRADE_TIMEOUT_MS - 1);
            assert_eq!(guest.on(GuestEvent::Tick, t), Vec::<GuestAction>::new());
            assert_eq!(guest.state(), GuestUpgradeState::WaitingAnswer);

            t += Duration::from_millis(1);
            let actions = guest.on(GuestEvent::Tick, t);
            assert_eq!(guest.state(), GuestUpgradeState::Fallback);
            assert!(actions.iter().any(|a| matches!(a, GuestAction::CloseRtc)));

            if attempt < RTC_MAX_UPGRADE_ATTEMPTS {
                t += Duration::from_millis(RTC_RETRY_BACKOFF_MS - 1);
                assert_eq!(guest.on(GuestEvent::Tick, t), Vec::<GuestAction>::new());
                assert_eq!(guest.state(), GuestUpgradeState::Fallback);

                t += Duration::from_millis(1);
                let retry_actions = guest.on(GuestEvent::Tick, t);
                assert_eq!(guest.state(), GuestUpgradeState::Offering);
                assert!(matches!(
                    retry_actions.as_slice(),
                    [GuestAction::CreateOffer {
                        ice_restart: false,
                        ..
                    }]
                ));
            } else {
                assert!(guest.next_deadline().is_none());
                t += Duration::from_millis(RTC_RETRY_BACKOFF_MS * 10);
                assert_eq!(guest.on(GuestEvent::Tick, t), Vec::<GuestAction>::new());
                assert_eq!(guest.state(), GuestUpgradeState::Fallback);
            }
        }
    }

    #[test]
    fn guest_ice_disconnected_grace_recovery_vs_fallback_and_restart() {
        let host_id = test_host_identity();
        let mut t = Instant::now();
        let mut guest = GuestUpgrade::with_sequential_ids(guest_cfg(&host_id));
        let id1 = drive_guest_to_connected(&mut guest, &host_id, t);
        assert_eq!(guest.state(), GuestUpgradeState::Connected);

        assert_eq!(
            guest.on(GuestEvent::IceDisconnected, t),
            Vec::<GuestAction>::new()
        );
        t += Duration::from_millis(RTC_ICE_DISCONNECTED_GRACE_MS - 10);
        assert_eq!(guest.on(GuestEvent::Tick, t), Vec::<GuestAction>::new());
        assert_eq!(
            guest.on(GuestEvent::IceConnected { upgrade_id: id1 }, t),
            Vec::<GuestAction>::new()
        );
        assert_eq!(guest.state(), GuestUpgradeState::Connected);
        assert!(guest.next_deadline().is_none());

        let _ = guest.on(GuestEvent::IceDisconnected, t);
        t += Duration::from_millis(RTC_ICE_DISCONNECTED_GRACE_MS);
        let actions = guest.on(GuestEvent::Tick, t);
        assert_eq!(guest.state(), GuestUpgradeState::Restarting);
        assert_eq!(guest.attempts(), 2);
        assert!(actions.contains(&GuestAction::SendControl(
            ControlMessage::TransportSwitched {
                via: TransportVia::Ws
            }
        )));
        assert!(actions.contains(&GuestAction::SendWsSyncStep1));
        let restart_id = actions
            .iter()
            .find_map(|a| match a {
                GuestAction::CreateOffer {
                    upgrade_id,
                    ice_restart: true,
                } => Some(upgrade_id.clone()),
                _ => None,
            })
            .expect("restart CreateOffer");

        let _ = guest.on(
            GuestEvent::LocalOfferReady {
                upgrade_id: restart_id.clone(),
                sdp: "o2".into(),
            },
            t,
        );
        let sig2 = host_id.sign_answer("room-1", &restart_id, "peer-1", "a2");
        let _ = guest.on(
            GuestEvent::RemoteSignal {
                from_peer_id: "host".into(),
                message: SignalMessage::Answer {
                    upgrade_id: restart_id.clone(),
                    sdp: "a2".into(),
                    sig: sig2,
                },
            },
            t,
        );
        let open_actions = guest.on(
            GuestEvent::DataChannelsOpen {
                upgrade_id: restart_id,
            },
            t,
        );
        assert_eq!(guest.state(), GuestUpgradeState::Connected);
        assert!(open_actions.contains(&GuestAction::SendControl(
            ControlMessage::TransportSwitched {
                via: TransportVia::Rtc
            }
        )));
        assert!(open_actions.contains(&GuestAction::SendRtcSyncStep1));
    }

    #[test]
    fn guest_force_relay_and_toggle_p2p_transitions() {
        let host_id = test_host_identity();
        let t = Instant::now();
        let mut guest = GuestUpgrade::with_sequential_ids(guest_cfg(&host_id));
        let _ = drive_guest_to_connected(&mut guest, &host_id, t);

        let actions = guest.on(GuestEvent::ForceRelay, t);
        assert_eq!(guest.state(), GuestUpgradeState::Disabled);
        assert!(actions.contains(&GuestAction::CloseRtc));
        assert!(actions.contains(&GuestAction::SendControl(
            ControlMessage::TransportSwitched {
                via: TransportVia::Ws
            }
        )));
        assert!(actions.contains(&GuestAction::SendWsSyncStep1));

        let re_enabled = guest.on(GuestEvent::ToggleP2p(true), t);
        assert_eq!(guest.state(), GuestUpgradeState::Offering);
        assert!(matches!(
            re_enabled.as_slice(),
            [GuestAction::CreateOffer {
                ice_restart: false,
                ..
            }]
        ));
    }

    #[test]
    fn host_rejects_disabled_antireplay_and_enforces_peer_binding() {
        let t0 = Instant::now();
        let mut disabled_host = HostUpgrade::new(HostUpgradeConfig {
            p2p_enabled: false,
            ..HostUpgradeConfig::new("room-1", None)
        });
        let actions = disabled_host.on(
            HostEvent::RemoteSignal {
                from_peer_id: "peer-1".into(),
                message: SignalMessage::Offer {
                    upgrade_id: "upg-1".into(),
                    sdp: "o".into(),
                },
            },
            t0,
        );
        assert!(matches!(
            actions.as_slice(),
            [HostAction::SendSignal {
                target_peer_id,
                message: SignalMessage::Abort {
                    upgrade_id,
                    reason: AbortReason::Disabled
                }
            }] if target_peer_id == "peer-1" && upgrade_id == "upg-1"
        ));

        let mut host =
            HostUpgrade::new(HostUpgradeConfig::new("room-1", Some(test_host_identity())));
        let a1 = host.on(
            HostEvent::RemoteSignal {
                from_peer_id: "peer-1".into(),
                message: SignalMessage::Offer {
                    upgrade_id: "upg-1".into(),
                    sdp: "o".into(),
                },
            },
            t0,
        );
        assert_eq!(a1.len(), 1);

        // Anti-replay: repeating same upgrade_id from ANY peer is discarded (zero PC created)
        for sender in ["peer-1", "peer-2"] {
            assert_eq!(
                host.on(
                    HostEvent::RemoteSignal {
                        from_peer_id: sender.into(),
                        message: SignalMessage::Offer {
                            upgrade_id: "upg-1".into(),
                            sdp: "o".into(),
                        },
                    },
                    t0,
                ),
                Vec::<HostAction>::new()
            );
        }

        // Per-peer offer binding: peer-2 cannot inject ICE for peer-1's upg-1
        assert_eq!(
            host.on(
                HostEvent::RemoteSignal {
                    from_peer_id: "peer-2".into(),
                    message: SignalMessage::Ice {
                        upgrade_id: "upg-1".into(),
                        candidate: "c".into(),
                        sdp_mid: None,
                        sdp_mline_index: Some(0),
                    },
                },
                t0,
            ),
            Vec::<HostAction>::new()
        );
        assert_eq!(
            host.on(
                HostEvent::RemoteSignal {
                    from_peer_id: "peer-1".into(),
                    message: SignalMessage::Ice {
                        upgrade_id: "upg-1".into(),
                        candidate: "c".into(),
                        sdp_mid: None,
                        sdp_mline_index: Some(0),
                    },
                },
                t0,
            )
            .len(),
            1
        );

        let busy = host.on(
            HostEvent::RemoteSignal {
                from_peer_id: "peer-1".into(),
                message: SignalMessage::Offer {
                    upgrade_id: "upg-busy".into(),
                    sdp: "o".into(),
                },
            },
            t0,
        );
        assert!(matches!(
            busy.as_slice(),
            [HostAction::SendSignal {
                message: SignalMessage::Abort {
                    reason: AbortReason::Busy,
                    ..
                },
                ..
            }]
        ));
    }

    #[test]
    fn host_enforces_max_pending_upgrades_and_max_rtc_peers_and_allows_restart() {
        let t0 = Instant::now();
        let mut host =
            HostUpgrade::new(HostUpgradeConfig::new("room-1", Some(test_host_identity())));

        for i in 1..=MAX_PENDING_UPGRADES {
            let res = host.on(
                HostEvent::RemoteSignal {
                    from_peer_id: format!("peer-{i}"),
                    message: SignalMessage::Offer {
                        upgrade_id: format!("upg-{i}"),
                        sdp: "o".into(),
                    },
                },
                t0,
            );
            assert!(matches!(res.as_slice(), [HostAction::CreateAnswer { .. }]));
        }
        assert_eq!(host.pending_count(), MAX_PENDING_UPGRADES);

        let over_pending = host.on(
            HostEvent::RemoteSignal {
                from_peer_id: "peer-overflow".into(),
                message: SignalMessage::Offer {
                    upgrade_id: "upg-overflow".into(),
                    sdp: "o".into(),
                },
            },
            t0,
        );
        assert!(matches!(
            over_pending.as_slice(),
            [HostAction::SendSignal {
                message: SignalMessage::Abort {
                    reason: AbortReason::Limit,
                    ..
                },
                ..
            }]
        ));

        let expired = host.on(
            HostEvent::Tick,
            t0 + Duration::from_millis(RTC_UPGRADE_TIMEOUT_MS),
        );
        assert_eq!(host.pending_count(), 0);
        assert_eq!(expired.len(), MAX_PENDING_UPGRADES * 2);

        for i in 0..MAX_RTC_PEERS {
            let pid = format!("rtc-{i}");
            let uid = format!("rtc-upg-{i}");
            let _ = host.on(
                HostEvent::RemoteSignal {
                    from_peer_id: pid.clone(),
                    message: SignalMessage::Offer {
                        upgrade_id: uid.clone(),
                        sdp: "o".into(),
                    },
                },
                t0,
            );
            let _ = host.on(
                HostEvent::DataChannelsOpen {
                    peer_id: pid,
                    upgrade_id: uid,
                },
                t0,
            );
        }
        assert_eq!(host.connected_count(), MAX_RTC_PEERS);

        let over_peers = host.on(
            HostEvent::RemoteSignal {
                from_peer_id: "rtc-extra".into(),
                message: SignalMessage::Offer {
                    upgrade_id: "rtc-upg-extra".into(),
                    sdp: "o".into(),
                },
            },
            t0,
        );
        assert!(matches!(
            over_peers.as_slice(),
            [HostAction::SendSignal {
                message: SignalMessage::Abort {
                    reason: AbortReason::Limit,
                    ..
                },
                ..
            }]
        ));

        let restart = host.on(
            HostEvent::RemoteSignal {
                from_peer_id: "rtc-0".into(),
                message: SignalMessage::Offer {
                    upgrade_id: "rtc-restart-0".into(),
                    sdp: "o-restart".into(),
                },
            },
            t0,
        );
        assert!(matches!(
            restart.as_slice(),
            [HostAction::CreateAnswer {
                is_restart: true,
                ..
            }]
        ));
    }

    #[test]
    fn guest_link_loss_host_disconnect_and_abort_disabled_transitions() {
        let host_id = test_host_identity();
        let mut t = Instant::now();

        // DataChannelClosed triggers convergent WS fallback and scheduled retry
        let mut g1 = GuestUpgrade::with_sequential_ids(guest_cfg(&host_id));
        let _ = drive_guest_to_connected(&mut g1, &host_id, t);
        let lost = g1.on(GuestEvent::DataChannelClosed, t);
        assert_eq!(g1.state(), GuestUpgradeState::Fallback);
        assert!(lost.contains(&GuestAction::CloseRtc));
        assert!(lost.contains(&GuestAction::SendControl(
            ControlMessage::TransportSwitched {
                via: TransportVia::Ws
            }
        )));
        assert!(lost.contains(&GuestAction::SendWsSyncStep1));
        t += Duration::from_millis(RTC_RETRY_BACKOFF_MS);
        assert_eq!(g1.on(GuestEvent::Tick, t).len(), 1);
        assert_eq!(g1.state(), GuestUpgradeState::Offering);

        // HostDisconnected while connected -> Idle; HostAvailable restarts upgrade
        let mut g2 = GuestUpgrade::with_sequential_ids(guest_cfg(&host_id));
        let _ = drive_guest_to_connected(&mut g2, &host_id, t);
        let disc = g2.on(GuestEvent::HostDisconnected, t);
        assert_eq!(g2.state(), GuestUpgradeState::Idle);
        assert!(disc.contains(&GuestAction::CloseRtc));
        let reavail = g2.on(
            GuestEvent::HostAvailable {
                host_peer_id: "host".into(),
                host_supports_p2p: true,
            },
            t,
        );
        assert_eq!(g2.state(), GuestUpgradeState::Offering);
        assert_eq!(reavail.len(), 1);

        // Remote Abort(Disabled) moves Guest permanently to Disabled
        let upg_id = g2.current_upgrade_id().expect("id").to_string();
        let _ = g2.on(
            GuestEvent::LocalOfferReady {
                upgrade_id: upg_id.clone(),
                sdp: "o".into(),
            },
            t,
        );
        let aborted = g2.on(
            GuestEvent::RemoteSignal {
                from_peer_id: "host".into(),
                message: SignalMessage::Abort {
                    upgrade_id: upg_id,
                    reason: AbortReason::Disabled,
                },
            },
            t,
        );
        assert_eq!(g2.state(), GuestUpgradeState::Disabled);
        assert_eq!(aborted, vec![GuestAction::CloseRtc]);
    }
}
