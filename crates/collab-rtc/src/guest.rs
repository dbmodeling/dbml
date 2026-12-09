//! Guest-side WebRTC connector (`RtcGuestConnector`) driving [`collab::upgrade::GuestUpgrade`],
//! Host ECDSA P-256 answer verification (`#h=`), trickle ICE, ICE restart, and WS fallback.

use std::collections::VecDeque;
use std::future::pending;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use collab::constants::{
    DEFAULT_STUN_SERVERS, PEER_SEND_QUEUE_CAPACITY, REASON_RTC_CHUNK_PROTOCOL, REASON_RTC_CLOSED,
    REASON_RTC_DETACHED, RTC_SHUTDOWN_GRACE_MS,
};
use collab::hub::OutboundFrame;
use collab::signal::SignalMessage;
use collab::upgrade::{
    GuestAction, GuestEvent, GuestUpgrade, GuestUpgradeConfig, GuestUpgradeState,
};
use collab::{ControlMessage, PeerRole};
use str0m::change::{SdpAnswer, SdpPendingOffer};
use str0m::net::{Protocol, Receive, Transmit};
use str0m::{Candidate, Event, IceConnectionState, Input, Rtc};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use crate::constants::{
    ICE_TRANSPORT_UDP, RTC_CMD_QUEUE_CAPACITY, RTC_EVENT_QUEUE_CAPACITY,
    RTC_SHUTDOWN_JOIN_SLACK_MS, SHUTDOWN_POLL_STEP_MS, UDP_RECV_BUF_LEN,
};
use crate::error::CollabRtcError;
use crate::rtc_util::{
    add_local_candidates, build_rtc_config, clamp_tokio_deadline,
    create_initial_offer_with_channels, drain_rtc_outputs, min_opt_instant, parse_remote_candidate,
    sleep_until_opt,
};
use crate::socket::DualStackUdpSocket;
use crate::stun::{StunDiscovery, StunPacketOutcome, spawn_stun_resolver_into};
use crate::writer::{DataChannelPipe, RtcWriter};

/// Configuration for [`RtcGuestConnector`].
#[derive(Debug, Clone)]
pub struct GuestRtcConfig {
    /// Sans-IO [`GuestUpgrade`] configuration (`room_id`, `#k=`, `#h=`, `allow_p2p`).
    pub upgrade: GuestUpgradeConfig,
    /// Configurable STUN servers (`stun:host:port`); empty list disables STUN (`[]` per D10).
    pub stun_servers: Vec<String>,
    /// Whether to include `127.0.0.1` / `[::1]` host candidates alongside LAN addresses.
    pub include_loopback_candidates: bool,
    /// Use sequential deterministic `upgrade_id`s (for deterministic unit/integration tests).
    pub sequential_ids: bool,
}

impl GuestRtcConfig {
    /// Creates a [`GuestRtcConfig`] with default public STUN servers and loopback candidates enabled.
    #[must_use]
    pub fn new(upgrade: GuestUpgradeConfig) -> Self {
        Self {
            upgrade,
            stun_servers: DEFAULT_STUN_SERVERS
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            include_loopback_candidates: true,
            sequential_ids: false,
        }
    }

    /// Overrides the configured STUN server URIs (pass an empty `Vec` to disable STUN).
    #[must_use]
    pub fn with_stun_servers(mut self, stun_servers: Vec<String>) -> Self {
        self.stun_servers = stun_servers;
        self
    }

    /// Controls whether loopback host candidates are advertised.
    #[must_use]
    pub const fn with_loopback_candidates(mut self, include: bool) -> Self {
        self.include_loopback_candidates = include;
        self
    }

    /// Enables deterministic sequential `upg-1`, `upg-2`, ... IDs for tests.
    #[must_use]
    pub const fn with_sequential_ids(mut self, sequential: bool) -> Self {
        self.sequential_ids = sequential;
        self
    }
}

/// Inbound commands sent to [`RtcGuestConnector`] by the Guest WebSocket/UI transport.
#[derive(Debug, Clone)]
pub enum GuestRtcCommand {
    /// Initial `ControlMessage::Welcome` received over WebSocket.
    Welcome {
        /// Assigned `peer_id` of this Guest (bound into P-256 answer verification).
        guest_peer_id: String,
        /// Host `peer_id`, if currently connected.
        host_peer_id: Option<String>,
        /// Whether the Host advertises `CAP_P2P_V1` (`"p2p-v1"`).
        host_supports_p2p: bool,
    },
    /// Host joined or reconnected after initial `Welcome`.
    HostAvailable {
        /// Host `peer_id`.
        host_peer_id: String,
        /// Whether the Host advertises `CAP_P2P_V1`.
        host_supports_p2p: bool,
    },
    /// Relay notified `ControlMessage::HostDisconnected`.
    HostDisconnected,
    /// Decrypted `FRAME_SIGNAL` (`0x85`) received from `from_peer_id`.
    InboundSignal {
        /// Origin `peer_id` unwrapped from `FRAME_ROUTED`.
        from_peer_id: String,
        /// Decrypted [`SignalMessage`].
        message: SignalMessage,
    },
    /// User executed "Forçar via relay" (`GuestUpgradeState::Disabled`).
    ForceRelay,
    /// User toggled `collab.p2p.allowAsGuest`.
    ToggleP2p(bool),
}

/// Events emitted by [`RtcGuestConnector`] to the Guest transport adapter.
#[derive(Debug)]
pub enum GuestRtcEvent {
    /// State transition notification (`Idle`, `Offering`, `Connecting`, `Connected`, `Restarting`, `Fallback`, `Disabled`).
    StateChanged(GuestUpgradeState),
    /// Encrypted signaling message to send unicast to `target_peer_id` over WebSocket.
    SendSignal {
        /// Destination Host `peer_id`.
        target_peer_id: String,
        /// Signaling payload.
        message: SignalMessage,
    },
    /// Control frame (`TransportSwitched { via }`) to emit over WebSocket.
    SendControl(ControlMessage),
    /// Both `"sync"` and `"presence"` `DataChannel`s are open and ready for outbound data.
    Connected {
        /// Active upgrade attempt identifier.
        upgrade_id: String,
        /// Bounded [`RtcWriter`] implementing [`collab::hub::PeerSink`].
        writer: RtcWriter,
    },
    /// Instructs the Guest transport to send `SyncStep1` over the `"sync"` `DataChannel` for reconciliation.
    SendRtcSyncStep1,
    /// Instructs the Guest transport to send `SyncStep1` over WebSocket for convergent fallback.
    SendWsSyncStep1,
    /// Reassembled `"sync"` frame or `"presence"` frame received from the Host over WebRTC.
    InboundFrame {
        /// Raw wire frame bytes.
        bytes: Vec<u8>,
    },
    /// Active WebRTC link closed, failed, entered fallback, or violated `FRAME_CHUNK`.
    Disconnected {
        /// Static teardown reason.
        reason: &'static str,
    },
}

/// Cloneable command handle to a running [`RtcGuestConnector`].
#[derive(Clone, Debug)]
pub struct GuestRtcHandle {
    cmd_tx: mpsc::Sender<GuestInternalCmd>,
    shutdown_tx: watch::Sender<bool>,
}

impl GuestRtcHandle {
    /// Forwards `Welcome` metadata to start or skip P2P upgrade negotiation.
    ///
    /// # Errors
    ///
    /// Returns [`CollabRtcError::Shutdown`] if the connector actor has stopped.
    pub async fn welcome(
        &self,
        guest_peer_id: String,
        host_peer_id: Option<String>,
        host_supports_p2p: bool,
    ) -> Result<(), CollabRtcError> {
        self.send_public(GuestRtcCommand::Welcome {
            guest_peer_id,
            host_peer_id,
            host_supports_p2p,
        })
        .await
    }

    /// Notifies the connector that the Host became available with `host_supports_p2p`.
    ///
    /// # Errors
    ///
    /// Returns [`CollabRtcError::Shutdown`] if the connector actor has stopped.
    pub async fn host_available(
        &self,
        host_peer_id: String,
        host_supports_p2p: bool,
    ) -> Result<(), CollabRtcError> {
        self.send_public(GuestRtcCommand::HostAvailable {
            host_peer_id,
            host_supports_p2p,
        })
        .await
    }

    /// Notifies the connector that the Host disconnected from the relay.
    ///
    /// # Errors
    ///
    /// Returns [`CollabRtcError::Shutdown`] if the connector actor has stopped.
    pub async fn host_disconnected(&self) -> Result<(), CollabRtcError> {
        self.send_public(GuestRtcCommand::HostDisconnected).await
    }

    /// Delivers an inbound decrypted [`SignalMessage`] from `from_peer_id`.
    ///
    /// # Errors
    ///
    /// Returns [`CollabRtcError::Shutdown`] if the connector actor has stopped.
    pub async fn send_signal(
        &self,
        from_peer_id: String,
        message: SignalMessage,
    ) -> Result<(), CollabRtcError> {
        self.send_public(GuestRtcCommand::InboundSignal {
            from_peer_id,
            message,
        })
        .await
    }

    /// Forces WebSocket relay mode and disables P2P until toggled back on.
    ///
    /// # Errors
    ///
    /// Returns [`CollabRtcError::Shutdown`] if the connector actor has stopped.
    pub async fn force_relay(&self) -> Result<(), CollabRtcError> {
        self.send_public(GuestRtcCommand::ForceRelay).await
    }

    /// Toggles `collab.p2p.allowAsGuest`.
    ///
    /// # Errors
    ///
    /// Returns [`CollabRtcError::Shutdown`] if the connector actor has stopped.
    pub async fn toggle_p2p(&self, enabled: bool) -> Result<(), CollabRtcError> {
        self.send_public(GuestRtcCommand::ToggleP2p(enabled)).await
    }

    /// Signals clean shutdown of the Guest RTC connector.
    pub fn trigger_shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
    }

    async fn send_public(&self, cmd: GuestRtcCommand) -> Result<(), CollabRtcError> {
        self.cmd_tx
            .send(GuestInternalCmd::Public(cmd))
            .await
            .map_err(|_| CollabRtcError::Shutdown)
    }
}

/// Running Guest WebRTC connector owning the handle, event stream, and actor task.
#[derive(Debug)]
pub struct RtcGuestConnector {
    handle: GuestRtcHandle,
    events_rx: mpsc::Receiver<GuestRtcEvent>,
    task: JoinHandle<()>,
}

impl RtcGuestConnector {
    /// Spawns a new [`RtcGuestConnector`] background actor driven by [`GuestUpgrade`].
    #[must_use]
    pub fn start(config: GuestRtcConfig) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel(RTC_CMD_QUEUE_CAPACITY);
        let (events_tx, events_rx) = mpsc::channel(RTC_EVENT_QUEUE_CAPACITY);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        let upgrade = if config.sequential_ids {
            GuestUpgrade::with_sequential_ids(config.upgrade)
        } else {
            GuestUpgrade::new(config.upgrade)
        };

        let actor = GuestActor {
            upgrade,
            stun_servers: config.stun_servers,
            include_loopback: config.include_loopback_candidates,
            generation_counter: 0,
            socket: None,
            outbound_rx: None,
            session: None,
            cmd_tx: cmd_tx.clone(),
            cmd_rx,
            events_tx,
            shutdown_rx,
            pending_disconnect_reason: None,
            pending_upgrade_events: VecDeque::new(),
            pending_txs: Vec::new(),
            pending_out_events: Vec::new(),
            needs_socket_bind_for: None,
            close_socket_after_flush: false,
        };
        let task = tokio::spawn(actor.run());

        let handle = GuestRtcHandle {
            cmd_tx,
            shutdown_tx,
        };
        Self {
            handle,
            events_rx,
            task,
        }
    }

    /// Returns a cloneable [`GuestRtcHandle`].
    #[must_use]
    pub fn handle(&self) -> GuestRtcHandle {
        self.handle.clone()
    }

    /// Receives the next [`GuestRtcEvent`] from the connector, or `None` once shut down.
    pub async fn recv_event(&mut self) -> Option<GuestRtcEvent> {
        self.events_rx.recv().await
    }

    /// Splits the connector into its handle, event receiver, and actor join handle.
    #[must_use]
    pub fn split(
        self,
    ) -> (
        GuestRtcHandle,
        mpsc::Receiver<GuestRtcEvent>,
        JoinHandle<()>,
    ) {
        (self.handle, self.events_rx, self.task)
    }

    /// Triggers clean shutdown and awaits actor termination within `RTC_SHUTDOWN_GRACE_MS`.
    pub async fn shutdown(self) {
        self.handle.trigger_shutdown();
        let _ = tokio::time::timeout(
            Duration::from_millis(RTC_SHUTDOWN_GRACE_MS + RTC_SHUTDOWN_JOIN_SLACK_MS),
            self.task,
        )
        .await;
    }
}

#[derive(Debug)]
enum GuestInternalCmd {
    Public(GuestRtcCommand),
    ResolvedStunTargets {
        generation: u64,
        targets: Vec<SocketAddr>,
    },
}

enum GuestLoopAction {
    /// `closed`: o `watch` fechou (todos os emissores caíram sem `trigger_shutdown`).
    Shutdown {
        closed: bool,
    },
    Udp(Result<(usize, SocketAddr), CollabRtcError>),
    Cmd(Option<GuestInternalCmd>),
    Outbound(Option<OutboundFrame>),
    Timer,
}

struct GuestRtcSession {
    generation: u64,
    upgrade_id: String,
    host_addrs: Vec<SocketAddr>,
    stun: StunDiscovery,
    rtc: Rtc,
    pending_offer: Option<SdpPendingOffer>,
    pipe: DataChannelPipe,
    next_timeout: Instant,
    local_ice_complete_sent: bool,
}

struct GuestActor {
    upgrade: GuestUpgrade,
    stun_servers: Vec<String>,
    include_loopback: bool,
    generation_counter: u64,
    socket: Option<DualStackUdpSocket>,
    outbound_rx: Option<mpsc::Receiver<OutboundFrame>>,
    session: Option<GuestRtcSession>,
    cmd_tx: mpsc::Sender<GuestInternalCmd>,
    cmd_rx: mpsc::Receiver<GuestInternalCmd>,
    events_tx: mpsc::Sender<GuestRtcEvent>,
    shutdown_rx: watch::Receiver<bool>,
    pending_disconnect_reason: Option<&'static str>,
    pending_upgrade_events: VecDeque<GuestEvent>,
    pending_txs: Vec<Transmit>,
    pending_out_events: Vec<GuestRtcEvent>,
    needs_socket_bind_for: Option<String>,
    close_socket_after_flush: bool,
}

impl GuestActor {
    async fn run(mut self) {
        let mut recv_buf = vec![0u8; UDP_RECV_BUF_LEN];

        loop {
            if *self.shutdown_rx.borrow() {
                break;
            }

            let now = Instant::now();
            self.flush_pending_chunks_sync(now);
            self.flush_io().await;
            let sleep_deadline = self.compute_next_tokio_deadline(now);

            let ready_for_outbound = self
                .session
                .as_ref()
                .is_some_and(|s| s.pipe.ready_for_next_frame());

            let action = {
                let shutdown_rx = &mut self.shutdown_rx;
                let socket = self.socket.as_ref();
                let cmd_rx = &mut self.cmd_rx;
                let outbound_rx = &mut self.outbound_rx;

                tokio::select! {
                    biased;

                    changed = shutdown_rx.changed() => {
                        GuestLoopAction::Shutdown { closed: changed.is_err() }
                    }

                    recv_res = recv_from_opt(socket, &mut recv_buf) => {
                        GuestLoopAction::Udp(recv_res)
                    }

                    cmd = cmd_rx.recv() => {
                        GuestLoopAction::Cmd(cmd)
                    }

                    outbound = recv_outbound_opt(outbound_rx, ready_for_outbound) => {
                        GuestLoopAction::Outbound(outbound)
                    }

                    () = sleep_until_opt(sleep_deadline), if sleep_deadline.is_some() => {
                        GuestLoopAction::Timer
                    }
                }
            };

            match action {
                GuestLoopAction::Shutdown { closed } => {
                    if closed || *self.shutdown_rx.borrow() {
                        break;
                    }
                }
                GuestLoopAction::Udp(Ok((len, src_addr))) => {
                    let now = Instant::now();
                    self.handle_udp_packet_sync(&recv_buf[..len], src_addr, now);
                }
                GuestLoopAction::Udp(Err(err)) => {
                    tracing::debug!(?err, "guest UDP recv_from error");
                }
                GuestLoopAction::Cmd(Some(cmd)) => {
                    let now = Instant::now();
                    self.handle_command(cmd, now).await;
                }
                GuestLoopAction::Cmd(None) => break,
                GuestLoopAction::Outbound(outbound) => {
                    let now = Instant::now();
                    self.handle_outbound_frame_sync(outbound, now);
                }
                GuestLoopAction::Timer => {
                    let now = Instant::now();
                    self.handle_timers(now).await;
                }
            }

            self.flush_io().await;
        }

        self.graceful_shutdown().await;
    }

    fn compute_next_tokio_deadline(&self, now: Instant) -> Option<tokio::time::Instant> {
        let mut earliest = self.upgrade.next_deadline();
        if let Some(session) = &self.session {
            earliest = min_opt_instant(earliest, session.stun.next_deadline());
            if session.rtc.is_alive() {
                earliest = min_opt_instant(earliest, Some(session.next_timeout));
            }
        }
        earliest.and_then(|t| clamp_tokio_deadline(now, t))
    }

    async fn flush_io(&mut self) {
        loop {
            while let Some(ev) = self.pending_upgrade_events.pop_front() {
                self.step_upgrade_sync(ev, Instant::now());
            }

            let txs = std::mem::take(&mut self.pending_txs);
            if let Some(socket) = &self.socket {
                send_guest_transmits(socket, txs).await;
            }
            if self.close_socket_after_flush {
                self.close_socket_after_flush = false;
                if self.session.is_none() {
                    self.socket = None;
                }
            }

            let out_events = std::mem::take(&mut self.pending_out_events);
            for ev in out_events {
                let _ = self.events_tx.send(ev).await;
            }

            if let Some(upgrade_id) = self.needs_socket_bind_for.take() {
                self.complete_initial_offer_bind(upgrade_id, Instant::now())
                    .await;
                continue;
            }

            if self.pending_upgrade_events.is_empty()
                && self.pending_txs.is_empty()
                && self.pending_out_events.is_empty()
            {
                break;
            }
        }
    }

    async fn handle_command(&mut self, cmd: GuestInternalCmd, now: Instant) {
        match cmd {
            GuestInternalCmd::Public(public) => {
                let ev = match public {
                    GuestRtcCommand::Welcome {
                        guest_peer_id,
                        host_peer_id,
                        host_supports_p2p,
                    } => GuestEvent::Welcome {
                        guest_peer_id,
                        host_peer_id,
                        host_supports_p2p,
                    },
                    GuestRtcCommand::HostAvailable {
                        host_peer_id,
                        host_supports_p2p,
                    } => GuestEvent::HostAvailable {
                        host_peer_id,
                        host_supports_p2p,
                    },
                    GuestRtcCommand::HostDisconnected => GuestEvent::HostDisconnected,
                    GuestRtcCommand::InboundSignal {
                        from_peer_id,
                        message,
                    } => GuestEvent::RemoteSignal {
                        from_peer_id,
                        message,
                    },
                    GuestRtcCommand::ForceRelay => GuestEvent::ForceRelay,
                    GuestRtcCommand::ToggleP2p(enabled) => GuestEvent::ToggleP2p(enabled),
                };
                self.pending_upgrade_events.push_back(ev);
            }
            GuestInternalCmd::ResolvedStunTargets {
                generation,
                targets,
            } => {
                let is_done = if let Some(session) = self.session.as_mut()
                    && session.generation == generation
                    && let Some(socket) = self.socket.as_ref()
                {
                    session.stun.set_targets(targets, now);
                    if session.stun.is_done() {
                        true
                    } else {
                        session.stun.drive_probes(socket, now).await
                    }
                } else {
                    false
                };
                if is_done {
                    self.queue_ice_complete();
                }
            }
        }
    }

    fn step_upgrade_sync(&mut self, ev: GuestEvent, now: Instant) {
        let prev_state = self.upgrade.state();
        let actions = self.upgrade.on(ev, now);
        let new_state = self.upgrade.state();

        if prev_state == GuestUpgradeState::Connected && new_state != GuestUpgradeState::Connected {
            let reason = self
                .pending_disconnect_reason
                .take()
                .unwrap_or(REASON_RTC_DETACHED);
            self.pending_out_events
                .push(GuestRtcEvent::Disconnected { reason });
        }
        if new_state != prev_state {
            self.pending_out_events
                .push(GuestRtcEvent::StateChanged(new_state));
        }
        if prev_state != GuestUpgradeState::Connected && new_state == GuestUpgradeState::Connected {
            let upgrade_id = self
                .upgrade
                .current_upgrade_id()
                .unwrap_or_default()
                .to_string();
            let (writer, new_rx) = RtcWriter::channel(PEER_SEND_QUEUE_CAPACITY);
            if let Some(session) = self.session.as_mut()
                && let Some(mut old_rx) = self.outbound_rx.take()
            {
                while let Ok(frame) = old_rx.try_recv() {
                    if let OutboundFrame::Binary {
                        bytes, reliability, ..
                    } = frame
                    {
                        let _ = session
                            .pipe
                            .send_frame(&mut session.rtc, &bytes, reliability);
                    }
                }
            }
            self.outbound_rx = Some(new_rx);
            self.pending_out_events
                .push(GuestRtcEvent::Connected { upgrade_id, writer });
        }

        for action in actions {
            match action {
                GuestAction::CreateOffer {
                    upgrade_id,
                    ice_restart,
                } => self.handle_create_offer_sync(upgrade_id, ice_restart, now),
                GuestAction::ApplyRemoteAnswer { upgrade_id, sdp } => {
                    self.handle_apply_answer_sync(&upgrade_id, &sdp, now);
                }
                GuestAction::ApplyRemoteIce {
                    upgrade_id,
                    candidate,
                    ..
                } => self.handle_remote_ice_sync(&upgrade_id, &candidate, now),
                GuestAction::ApplyRemoteIceEnd { .. } => {}
                GuestAction::SendSignal {
                    target_peer_id,
                    message,
                } => self.pending_out_events.push(GuestRtcEvent::SendSignal {
                    target_peer_id,
                    message,
                }),
                GuestAction::SendControl(ctrl) => {
                    self.pending_out_events
                        .push(GuestRtcEvent::SendControl(ctrl));
                }
                GuestAction::SendRtcSyncStep1 => {
                    self.pending_out_events
                        .push(GuestRtcEvent::SendRtcSyncStep1);
                }
                GuestAction::SendWsSyncStep1 => {
                    self.pending_out_events.push(GuestRtcEvent::SendWsSyncStep1);
                }
                GuestAction::CloseRtc => self.close_active_session_sync(),
            }
        }
    }

    fn handle_create_offer_sync(&mut self, upgrade_id: String, ice_restart: bool, _now: Instant) {
        if !ice_restart || self.session.is_none() || self.socket.is_none() {
            self.close_active_session_sync();
            self.close_socket_after_flush = false;
            self.needs_socket_bind_for = Some(upgrade_id);
            return;
        }

        let restart_res = if let Some(session) = self.session.as_mut() {
            let mut changes = session.rtc.sdp_api();
            changes.ice_restart(true);
            changes.apply()
        } else {
            None
        };

        let Some((offer, pending)) = restart_res else {
            self.pending_upgrade_events
                .push_back(GuestEvent::LocalOfferFailed { upgrade_id });
            return;
        };

        let offer_sdp = offer.to_sdp_string();
        drop(offer);

        let stun_done = if let Some(session) = self.session.as_mut() {
            session.upgrade_id.clone_from(&upgrade_id);
            session.pending_offer = Some(pending);
            session.local_ice_complete_sent = false;
            session.stun.is_done()
        } else {
            true
        };

        self.drain_session_sync();
        self.pending_upgrade_events
            .push_back(GuestEvent::LocalOfferReady {
                upgrade_id,
                sdp: offer_sdp,
            });
        if stun_done {
            self.queue_ice_complete();
        }
    }

    async fn complete_initial_offer_bind(&mut self, upgrade_id: String, now: Instant) {
        let Ok(socket) = DualStackUdpSocket::bind_ephemeral().await else {
            self.pending_upgrade_events
                .push_back(GuestEvent::LocalOfferFailed { upgrade_id });
            return;
        };
        let host_addrs = socket.local_host_addrs(self.include_loopback);
        let mut rtc = build_rtc_config().build(now);
        add_local_candidates(&mut rtc, &host_addrs, &[]);
        let Some((_, _, offer, pending)) = create_initial_offer_with_channels(&mut rtc) else {
            self.pending_upgrade_events
                .push_back(GuestEvent::LocalOfferFailed { upgrade_id });
            return;
        };
        let offer_sdp = offer.to_sdp_string();
        drop(offer);

        self.generation_counter += 1;
        let generation = self.generation_counter;
        let stun_enabled = !self.stun_servers.is_empty();
        if stun_enabled {
            spawn_guest_stun_resolver(self.stun_servers.clone(), generation, self.cmd_tx.clone());
        }

        self.socket = Some(socket);
        self.session = Some(GuestRtcSession {
            generation,
            upgrade_id: upgrade_id.clone(),
            host_addrs,
            stun: StunDiscovery::new(stun_enabled),
            rtc,
            pending_offer: Some(pending),
            pipe: DataChannelPipe::new(PeerRole::Host),
            next_timeout: now,
            local_ice_complete_sent: false,
        });

        self.drain_session_sync();
        self.pending_upgrade_events
            .push_back(GuestEvent::LocalOfferReady {
                upgrade_id,
                sdp: offer_sdp,
            });
        if !stun_enabled {
            self.queue_ice_complete();
        }
    }

    fn handle_apply_answer_sync(&mut self, upgrade_id: &str, sdp: &str, _now: Instant) {
        let Ok(answer) = SdpAnswer::from_sdp_string(sdp) else {
            self.pending_upgrade_events.push_back(GuestEvent::IceFailed);
            return;
        };
        let apply_res = if let Some(session) = self.session.as_mut()
            && session.upgrade_id == upgrade_id
            && let Some(pending) = session.pending_offer.take()
        {
            session.rtc.sdp_api().accept_answer(pending, answer)
        } else {
            return;
        };

        if let Err(err) = apply_res {
            tracing::debug!(?err, "Guest accept_answer failed");
            self.pending_upgrade_events.push_back(GuestEvent::IceFailed);
            return;
        }
        self.drain_session_sync();
    }

    fn handle_remote_ice_sync(&mut self, upgrade_id: &str, candidate: &str, _now: Instant) {
        let Ok(Some(cand)) = parse_remote_candidate(candidate) else {
            return;
        };
        let mut applied = false;
        if let Some(session) = self.session.as_mut()
            && session.upgrade_id == upgrade_id
        {
            session.rtc.add_remote_candidate(cand);
            applied = true;
        }
        if applied {
            self.drain_session_sync();
        }
    }

    fn handle_outbound_frame_sync(&mut self, outbound: Option<OutboundFrame>, _now: Instant) {
        let Some(frame) = outbound else {
            self.pending_upgrade_events
                .push_back(GuestEvent::DataChannelClosed);
            return;
        };

        match frame {
            OutboundFrame::Binary {
                bytes, reliability, ..
            } => {
                let send_res = if let Some(session) = self.session.as_mut() {
                    session
                        .pipe
                        .send_frame(&mut session.rtc, &bytes, reliability)
                } else {
                    return;
                };
                if let Err(err) = send_res {
                    tracing::debug!(?err, "guest failed sending outbound RTC frame");
                    self.pending_disconnect_reason = Some(REASON_RTC_CLOSED);
                    self.pending_upgrade_events
                        .push_back(GuestEvent::DataChannelClosed);
                    return;
                }
                self.drain_session_sync();
            }
            OutboundFrame::Close { reason, .. } => {
                self.pending_disconnect_reason = Some(reason);
                self.pending_upgrade_events
                    .push_back(GuestEvent::DataChannelClosed);
            }
        }
    }

    fn flush_pending_chunks_sync(&mut self, _now: Instant) {
        let needs_flush = self
            .session
            .as_ref()
            .is_some_and(|s| !s.pipe.is_sync_paused() && s.pipe.has_pending_chunks());
        if !needs_flush {
            return;
        }
        let res = if let Some(session) = self.session.as_mut() {
            session.pipe.flush_pending_chunks(&mut session.rtc)
        } else {
            return;
        };
        if res.is_err() {
            self.pending_disconnect_reason = Some(REASON_RTC_CLOSED);
            self.pending_upgrade_events
                .push_back(GuestEvent::DataChannelClosed);
        } else {
            self.drain_session_sync();
        }
    }

    fn handle_udp_packet_sync(&mut self, buf: &[u8], src_addr: SocketAddr, now: Instant) {
        let (outcome, handle_res) = {
            let (Some(session), Some(socket)) = (self.session.as_mut(), self.socket.as_ref())
            else {
                return;
            };
            let outcome = session
                .stun
                .try_handle_packet(buf, socket, &session.host_addrs);
            if matches!(outcome, StunPacketOutcome::NotOurs) {
                let Some(dst_addr) = socket.destination_for_source(src_addr, &session.host_addrs)
                else {
                    return;
                };
                let Ok(recv) = Receive::new(Protocol::Udp, src_addr, dst_addr, buf) else {
                    return;
                };
                (
                    outcome,
                    Some(session.rtc.handle_input(Input::Receive(now, recv))),
                )
            } else {
                (outcome, None)
            }
        };

        match outcome {
            StunPacketOutcome::Consumed {
                new_srflx,
                just_finished,
            } => {
                if let Some((mapped, base)) = new_srflx {
                    self.on_new_srflx_sync(mapped, base);
                }
                if just_finished {
                    self.queue_ice_complete();
                }
                return;
            }
            StunPacketOutcome::NotOurs => {}
        }

        if let Some(Err(err)) = handle_res {
            tracing::debug!(?err, "guest str0m handle_input error");
            self.pending_upgrade_events.push_back(GuestEvent::IceFailed);
            return;
        }

        self.drain_session_sync();
    }

    async fn handle_timers(&mut self, now: Instant) {
        self.pending_upgrade_events.push_back(GuestEvent::Tick);

        let stun_finished =
            if let (Some(session), Some(socket)) = (self.session.as_mut(), self.socket.as_ref()) {
                session.stun.drive_probes(socket, now).await
            } else {
                false
            };
        if stun_finished {
            self.queue_ice_complete();
        }

        let due_rtc = self
            .session
            .as_ref()
            .is_some_and(|s| s.rtc.is_alive() && now >= s.next_timeout);
        if due_rtc {
            let res = if let Some(session) = self.session.as_mut() {
                session.rtc.handle_input(Input::Timeout(now))
            } else {
                return;
            };
            if res.is_err() {
                self.pending_upgrade_events.push_back(GuestEvent::IceFailed);
            } else {
                self.drain_session_sync();
            }
        }
    }

    fn on_new_srflx_sync(&mut self, mapped: SocketAddr, base: SocketAddr) {
        let Ok(cand) = Candidate::server_reflexive(mapped, base, ICE_TRANSPORT_UDP) else {
            return;
        };
        let added = if let Some(session) = self.session.as_mut() {
            session
                .rtc
                .add_local_candidate(cand)
                .map(|c| (session.upgrade_id.clone(), c.to_sdp_string()))
        } else {
            None
        };
        self.drain_session_sync();
        if let Some((upgrade_id, candidate)) = added {
            self.pending_upgrade_events
                .push_back(GuestEvent::LocalIceCandidate {
                    upgrade_id,
                    candidate,
                    sdp_mid: None,
                    sdp_mline_index: None,
                });
        }
    }

    fn queue_ice_complete(&mut self) {
        if let Some(session) = self.session.as_mut()
            && !session.local_ice_complete_sent
        {
            session.local_ice_complete_sent = true;
            self.pending_upgrade_events
                .push_back(GuestEvent::LocalIceComplete {
                    upgrade_id: session.upgrade_id.clone(),
                });
        }
    }

    fn drain_session_sync(&mut self) {
        let drained = {
            let Some(session) = self.session.as_mut() else {
                return;
            };
            match drain_rtc_outputs(&mut session.rtc) {
                Ok(d) => {
                    session.next_timeout = d.next_timeout;
                    session.pipe.refresh_backpressure(&mut session.rtc);
                    d
                }
                Err(err) => {
                    tracing::debug!(?err, "guest str0m poll_output error");
                    self.pending_upgrade_events.push_back(GuestEvent::IceFailed);
                    return;
                }
            }
        };

        self.pending_txs.extend(drained.transmits);

        for ev in drained.events {
            if !self.handle_rtc_event_sync(ev) {
                return;
            }
        }
    }

    fn handle_rtc_event_sync(&mut self, ev: Event) -> bool {
        match ev {
            Event::ChannelOpen(id, label) => {
                let opened = if let Some(session) = self.session.as_mut() {
                    let both = session.pipe.on_channel_open(&mut session.rtc, id, &label);
                    both.then(|| session.upgrade_id.clone())
                } else {
                    None
                };
                if let Some(upgrade_id) = opened {
                    self.pending_upgrade_events
                        .push_back(GuestEvent::DataChannelsOpen { upgrade_id });
                }
                true
            }
            Event::ChannelData(data) => {
                let res = if let Some(session) = self.session.as_mut() {
                    session.pipe.handle_channel_data(data.id, &data.data)
                } else {
                    return false;
                };
                match res {
                    Ok(Some(bytes)) => {
                        self.pending_out_events
                            .push(GuestRtcEvent::InboundFrame { bytes });
                        true
                    }
                    Ok(None) => true,
                    Err(err) => {
                        tracing::debug!(?err, "guest chunk protocol violation");
                        self.pending_disconnect_reason = Some(REASON_RTC_CHUNK_PROTOCOL);
                        self.pending_upgrade_events
                            .push_back(GuestEvent::ChunkProtocolError);
                        false
                    }
                }
            }
            Event::ChannelBufferedAmountLow(id) => {
                if let Some(session) = self.session.as_mut() {
                    session.pipe.on_buffered_amount_low(id);
                }
                true
            }
            Event::ChannelClose(id) => {
                let tracked = self
                    .session
                    .as_mut()
                    .is_some_and(|s| s.pipe.on_channel_close(id));
                if tracked {
                    self.pending_disconnect_reason = Some(REASON_RTC_CLOSED);
                    self.pending_upgrade_events
                        .push_back(GuestEvent::DataChannelClosed);
                    return false;
                }
                true
            }
            Event::Closed => {
                self.pending_disconnect_reason = Some(REASON_RTC_CLOSED);
                self.pending_upgrade_events
                    .push_back(GuestEvent::DataChannelClosed);
                false
            }
            Event::IceConnectionStateChange(state) => {
                let upgrade_id = self
                    .session
                    .as_ref()
                    .map(|s| s.upgrade_id.clone())
                    .unwrap_or_default();
                match state {
                    IceConnectionState::Disconnected => {
                        self.pending_upgrade_events
                            .push_back(GuestEvent::IceDisconnected);
                    }
                    IceConnectionState::Connected | IceConnectionState::Completed => {
                        self.pending_upgrade_events
                            .push_back(GuestEvent::IceConnected { upgrade_id });
                    }
                    _ => {}
                }
                true
            }
            _ => true,
        }
    }

    fn close_active_session_sync(&mut self) {
        self.outbound_rx = None;
        self.needs_socket_bind_for = None;
        let Some(mut session) = self.session.take() else {
            self.socket = None;
            return;
        };
        if session.rtc.is_alive() {
            let _ = session.rtc.close();
            if let Ok(drained) = drain_rtc_outputs(&mut session.rtc) {
                self.pending_txs.extend(drained.transmits);
            }
        }
        // Drop socket immediately once close_notify transmits are flushed.
        if self.pending_txs.is_empty() {
            self.socket = None;
            self.close_socket_after_flush = false;
        } else {
            self.close_socket_after_flush = true;
        }
    }

    async fn graceful_shutdown(&mut self) {
        self.outbound_rx = None;
        self.needs_socket_bind_for = None;
        let (Some(mut session), Some(socket)) = (self.session.take(), self.socket.take()) else {
            return;
        };
        if session.rtc.is_alive() {
            let deadline =
                tokio::time::Instant::now() + Duration::from_millis(RTC_SHUTDOWN_GRACE_MS);
            let _ = session.rtc.close();
            loop {
                let now = Instant::now();
                let _ = session.rtc.handle_input(Input::Timeout(now));
                if let Ok(drained) = drain_rtc_outputs(&mut session.rtc) {
                    send_guest_transmits(&socket, drained.transmits).await;
                }
                if !session.rtc.is_alive() || tokio::time::Instant::now() >= deadline {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(SHUTDOWN_POLL_STEP_MS)).await;
            }
        }
    }
}

async fn recv_from_opt(
    socket: Option<&DualStackUdpSocket>,
    buf: &mut [u8],
) -> Result<(usize, SocketAddr), CollabRtcError> {
    match socket {
        Some(s) => s.recv_from(buf).await,
        None => pending().await,
    }
}

async fn recv_outbound_opt(
    outbound_rx: &mut Option<mpsc::Receiver<OutboundFrame>>,
    ready: bool,
) -> Option<OutboundFrame> {
    if !ready {
        return pending().await;
    }
    match outbound_rx {
        Some(rx) => rx.recv().await,
        None => pending().await,
    }
}

async fn send_guest_transmits(socket: &DualStackUdpSocket, transmits: Vec<Transmit>) {
    for tx in transmits {
        if let Err(err) = socket.send_to(&tx.contents, tx.destination).await {
            tracing::debug!(dest = %tx.destination, ?err, "guest UDP send_to error");
        }
    }
}

fn spawn_guest_stun_resolver(
    servers: Vec<String>,
    generation: u64,
    cmd_tx: mpsc::Sender<GuestInternalCmd>,
) {
    spawn_stun_resolver_into(servers, cmd_tx, move |targets| {
        GuestInternalCmd::ResolvedStunTargets {
            generation,
            targets,
        }
    });
}
