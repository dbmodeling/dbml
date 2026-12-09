//! Transport-agnostic, sans-IO room hub for Live Collaborative Rooms.
//!
//! Centralizes peer table management, `ClientHello` authentication, split-tag role enforcement,
//! fixed-window rate limiting, routed/unrouted frame validation, awareness anti-spoof/anti-replay,
//! and slow-consumer backpressure across both Host (CLI & Desktop) and Relay modes.
//!
//! All time-dependent operations accept an explicit `now: Instant` parameter so the entire
//! state machine executes deterministically in memory without `tokio`, `gpui`, or OS network IO.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use yrs::sync::SyncMessage;

use crate::constants::{
    AUTH_HANDSHAKE_TIMEOUT_MS, FRAME_AWARENESS, FRAME_CONTROL, FRAME_ENCRYPTED_FLAG,
    FRAME_FORWARDED, FRAME_ROUTED, FRAME_SIGNAL, FRAME_SIGNAL_ENCRYPTED, FRAME_SYNC_STEP1,
    FRAME_SYNC_UPDATE, HOST_PEER_ID, MAX_AWARENESS_PER_SEC, MAX_ROOM_PEERS, MAX_SYNC_PER_SEC,
    PEER_ID_PREFIX, PROTOCOL_VERSION, RATE_LIMIT_WINDOW_SECS, REASON_ROOM_CLOSED,
    REASON_RTC_CLOSED, REASON_RTC_QUEUE_FULL, REASON_SLOW_CONSUMER, SIGNAL_RATE_PER_SEC,
    WS_CLOSE_ROOM_CLOSED, WS_CLOSE_ROOM_FULL, WS_CLOSE_SLOW_CONSUMER,
};
use crate::crypto::{NonceGenerator, RoomKey, constant_time_eq, sha256_hex};
use crate::doc::CollabDoc;
use crate::protocol::{
    ControlMessage, DecodedFrame, PeerAwareness, PeerCursor, PeerInfo, PeerRole, PeerViewport,
    TransportVia, clamp_display_name, decode_forwarded_frame, decode_frame, decode_routed_frame,
    encode_awareness_frame, encode_control_frame, encode_data_frame, encode_forwarded_frame,
    encode_routed_frame, max_bytes_for_tag, peer_color_for_index,
};

/// SHA-256 token hashes stored for authenticating `ClientHello` in constant time.
///
/// Plaintext tokens are never retained or logged by the room hub or stateless relay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomTokenHashes {
    /// Hex-encoded SHA-256 digest of the Host token.
    pub host_hash: String,
    /// Hex-encoded SHA-256 digest of the Editor token.
    pub editor_hash: String,
    /// Hex-encoded SHA-256 digest of the Viewer token.
    pub viewer_hash: String,
}

impl RoomTokenHashes {
    /// Creates hashed credentials from plaintext host, editor, and viewer tokens.
    #[must_use]
    pub fn from_plaintext(host: &str, editor: &str, viewer: &str) -> Self {
        Self {
            host_hash: sha256_hex(host),
            editor_hash: sha256_hex(editor),
            viewer_hash: sha256_hex(viewer),
        }
    }

    /// Resolves a presented plaintext bearer token to its [`PeerRole`] in constant time.
    #[must_use]
    pub fn authenticate(&self, token: &str) -> Option<PeerRole> {
        let presented = sha256_hex(token);
        if constant_time_eq(presented.as_bytes(), self.host_hash.as_bytes()) {
            Some(PeerRole::Host)
        } else if constant_time_eq(presented.as_bytes(), self.editor_hash.as_bytes()) {
            Some(PeerRole::Editor)
        } else if constant_time_eq(presented.as_bytes(), self.viewer_hash.as_bytes()) {
            Some(PeerRole::Viewer)
        } else {
            None
        }
    }
}

/// Verified credentials extracted from an initial `ControlMessage::ClientHello` frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthenticatedHello {
    /// Permission role resolved from the presented bearer token.
    pub role: PeerRole,
    /// Raw display name presented by the client (clamped on join).
    pub display_name: String,
    /// Sanitized peer capability tokens from `ClientHello.capabilities`.
    pub capabilities: Vec<String>,
}

/// Validates an unencrypted `ClientHello` wire frame against `room_id`, [`PROTOCOL_VERSION`],
/// and constant-time [`RoomTokenHashes`].
#[must_use]
pub fn authenticate_client_hello(
    bytes: &[u8],
    room_id: &str,
    tokens: &RoomTokenHashes,
) -> Option<AuthenticatedHello> {
    let DecodedFrame::Control(ControlMessage::ClientHello {
        protocol_version,
        token,
        display_name,
        capabilities,
    }) = decode_frame(bytes, room_id, None).ok()?
    else {
        return None;
    };
    if protocol_version != PROTOCOL_VERSION {
        return None;
    }
    let role = tokens.authenticate(&token)?;
    Some(AuthenticatedHello {
        role,
        display_name,
        capabilities: crate::protocol::sanitize_capabilities(&capabilities),
    })
}

/// Fixed-window per-second rate limiter driven by an injected monotonic [`Instant`].
#[derive(Debug, Clone)]
pub struct RateWindow {
    window_start: Instant,
    count: u32,
    limit: u32,
}

impl RateWindow {
    /// Creates a new fixed-window rate limiter anchored at `now`.
    #[must_use]
    pub const fn new(limit: u32, now: Instant) -> Self {
        Self {
            window_start: now,
            count: 0,
            limit,
        }
    }

    /// Attempts to consume one slot at `now`, resetting the window once
    /// [`RATE_LIMIT_WINDOW_SECS`] has elapsed.
    pub fn allow(&mut self, now: Instant) -> bool {
        let window = Duration::from_secs(RATE_LIMIT_WINDOW_SECS);
        if now.duration_since(self.window_start) >= window {
            self.window_start = now;
            self.count = 0;
        }
        if self.count >= self.limit {
            return false;
        }
        self.count += 1;
        true
    }

    /// Returns the configured maximum events per second.
    #[must_use]
    pub const fn limit(&self) -> u32 {
        self.limit
    }

    /// Updates the maximum events per second (used when scaling Host budgets in Phase 3).
    pub const fn set_limit(&mut self, limit: u32) {
        self.limit = limit;
    }
}

/// Delivery reliability class for an outbound frame, derived from the inner wire tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameReliability {
    /// Ordered, reliable transport (`SyncStep1`, `SyncUpdate`, `Control`, `Signal`).
    Reliable,
    /// Ephemeral best-effort transport (`Awareness`). Overflow drops silently instead of closing.
    Unreliable,
}

/// Logical delivery plane preference for an outbound frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryChannel {
    /// Room data plane (prefers WebRTC `DataChannel` when upgraded, falls back to WebSocket).
    Data,
    /// Control and signaling plane (remains on WebSocket when a WebSocket link exists).
    Signaling,
}

/// Active data-plane transport path tracked per peer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransportPath {
    /// Default WebSocket transport (also used as fallback when WebRTC disconnects).
    #[default]
    Ws,
    /// Direct WebRTC `DataChannel` transport (Phase 3+).
    Rtc,
}

/// Derives `(FrameReliability, DeliveryChannel)` from the inner tag of a wire frame.
///
/// Enveloped `FRAME_ROUTED` and `FRAME_FORWARDED` frames are unwrapped so inner `FRAME_AWARENESS`
/// packets are accurately classified as [`FrameReliability::Unreliable`] and inner `FRAME_SIGNAL`
/// packets are classified as [`DeliveryChannel::Signaling`].
#[must_use]
pub fn classify_frame(wire: &[u8]) -> (FrameReliability, DeliveryChannel) {
    let header = match wire.first().copied() {
        Some(FRAME_ROUTED) => match decode_routed_frame(wire) {
            Ok((_, inner)) => inner.first().copied(),
            Err(_) => Some(FRAME_ROUTED),
        },
        Some(FRAME_FORWARDED) => match decode_forwarded_frame(wire) {
            Ok((_, inner)) => inner.first().copied(),
            Err(_) => Some(FRAME_FORWARDED),
        },
        other => other,
    };
    let Some(header) = header else {
        return (FrameReliability::Reliable, DeliveryChannel::Data);
    };
    let raw_tag = header & !FRAME_ENCRYPTED_FLAG;
    match raw_tag {
        FRAME_AWARENESS => (FrameReliability::Unreliable, DeliveryChannel::Data),
        FRAME_CONTROL | FRAME_SIGNAL => (FrameReliability::Reliable, DeliveryChannel::Signaling),
        _ => (FrameReliability::Reliable, DeliveryChannel::Data),
    }
}

/// Outbound command passed to a peer's non-blocking [`PeerSink`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutboundFrame {
    /// Wire binary frame carrying its derived reliability and preferred channel.
    Binary {
        /// Serialized wire bytes (already encrypted / routed if applicable).
        bytes: Vec<u8>,
        /// Reliability derived from the inner wire tag.
        reliability: FrameReliability,
        /// Logical channel preference.
        channel: DeliveryChannel,
    },
    /// Instructs the transport writer task to emit a WebSocket Close frame and terminate.
    Close {
        /// WebSocket close status code.
        code: u16,
        /// Static protocol close reason.
        reason: &'static str,
    },
}

/// Non-blocking send failure reported by [`PeerSink::try_send`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SinkError {
    /// Bounded outbound queue is full (slow consumer).
    Full,
    /// Underlying transport task has closed.
    Closed,
}

/// Sans-IO bounded writer interface implemented by CLI, Desktop, and in-memory test sinks.
pub trait PeerSink {
    /// Attempts to enqueue `frame` without blocking.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError::Full`] when the bounded queue is full or [`SinkError::Closed`] when
    /// the receiver was dropped.
    fn try_send(&mut self, frame: OutboundFrame) -> Result<(), SinkError>;
}

/// Uninhabited placeholder [`PeerSink`] used when a peer has no WebRTC `DataChannel` writer.
#[derive(Debug)]
pub enum NoRtcSink {}

impl PeerSink for NoRtcSink {
    fn try_send(&mut self, _frame: OutboundFrame) -> Result<(), SinkError> {
        match *self {}
    }
}

/// Per-peer slot inside [`CollabHub`] holding role, limiters, presence, and dual writers.
#[derive(Debug)]
pub struct PeerSlot<W, R = NoRtcSink> {
    /// Public participant metadata announced in `Welcome` and `PeerJoined`.
    pub info: PeerInfo,
    /// Latest validated awareness packet (used for anti-replay and late-join catchup).
    pub awareness: Option<PeerAwareness>,
    /// Primary WebSocket sink.
    pub ws_writer: W,
    /// Optional WebRTC `DataChannel` sink (populated once P2P upgrade completes in Phase 3+).
    pub rtc_writer: Option<R>,
    /// Active data-plane transport path (`Ws` by default, `Rtc` after `TransportSwitched`).
    pub transport_via: TransportPath,
    /// `true` para convidados da sala direta (D14): não há WebSocket, todo quadro (inclusive
    /// controle) vai pelo `DataChannel` e a queda do link remove o peer (sem fallback).
    pub rtc_only: bool,
    limiters: PeerLimiters,
}

impl<W, R> PeerSlot<W, R> {
    /// Returns the per-second sync rate limit for this peer slot.
    #[must_use]
    pub const fn sync_limit(&self) -> u32 {
        self.limiters.sync.limit()
    }

    /// Updates the per-second sync rate limit for this peer slot.
    pub const fn set_sync_limit(&mut self, limit: u32) {
        self.limiters.sync.set_limit(limit);
    }

    /// Returns the per-second awareness rate limit for this peer slot.
    #[must_use]
    pub const fn awareness_limit(&self) -> u32 {
        self.limiters.awareness.limit()
    }

    /// Updates the per-second awareness rate limit for this peer slot.
    pub const fn set_awareness_limit(&mut self, limit: u32) {
        self.limiters.awareness.set_limit(limit);
    }

    /// Returns the per-second WebRTC signaling rate limit for this peer slot.
    #[must_use]
    pub const fn signal_limit(&self) -> u32 {
        self.limiters.signal.limit()
    }

    /// Updates the per-second WebRTC signaling rate limit for this peer slot.
    pub const fn set_signal_limit(&mut self, limit: u32) {
        self.limiters.signal.set_limit(limit);
    }
}

/// Parameters for registering a newly authenticated peer in [`CollabHub`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinRequest {
    /// Role granted by `ClientHello` authentication.
    pub role: PeerRole,
    /// Raw display name from `ClientHello` (clamped by the hub).
    pub display_name: String,
    /// Sanitized peer capability tokens to publish in `PeerInfo`.
    pub capabilities: Vec<String>,
}

impl JoinRequest {
    /// Creates a new [`JoinRequest`] for `role` and `display_name`.
    #[must_use]
    pub fn new(role: PeerRole, display_name: impl Into<String>) -> Self {
        Self {
            role,
            display_name: display_name.into(),
            capabilities: Vec::new(),
        }
    }

    /// Attaches capability tokens (sanitized when registering the peer).
    #[must_use]
    pub fn with_capabilities(mut self, capabilities: Vec<String>) -> Self {
        self.capabilities = capabilities;
        self
    }
}

/// Room state snapshot returned to a newly joined peer so the transport can send `Welcome`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinReply {
    /// Assigned metadata (`peer_id`, clamped `display_name`, `color`, `role`) for the new peer.
    pub peer_info: PeerInfo,
    /// Participants already present in the room before this peer joined.
    pub existing_peers: Vec<PeerInfo>,
    /// Whether the room Host is active (always `true` for embedded Hosts).
    pub host_connected: bool,
}

impl JoinReply {
    /// Builds the corresponding [`ControlMessage::Welcome`] for `room_id`.
    #[must_use]
    pub fn to_welcome(&self, room_id: &str) -> ControlMessage {
        ControlMessage::Welcome {
            peer_id: self.peer_info.peer_id.clone(),
            role: self.peer_info.role,
            color: self.peer_info.color.clone(),
            room_id: room_id.to_string(),
            peers: self.existing_peers.clone(),
            host_connected: self.host_connected,
        }
    }
}

/// Successful result of [`CollabHub::join_peer`].
#[derive(Debug)]
pub struct JoinOutcome<W, R = NoRtcSink> {
    /// Metadata needed to send `ControlMessage::Welcome`.
    pub reply: JoinReply,
    /// Side-effect events emitted during join (e.g., slow existing peers, `PeersChanged`).
    pub events: Vec<HubEvent<W, R>>,
}

/// Lightweight activity snapshot returned by [`CollabHub::snapshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomActivitySnapshot {
    /// Number of currently connected guest/relay peers.
    pub peer_count: usize,
    /// Whether the room Host is connected or embedded.
    pub host_connected: bool,
    /// Monotonic timestamp of the most recent join, leave, or accepted inbound frame.
    pub last_activity: Instant,
    /// Monotonic timestamp when the peer count most recently reached zero, if currently empty.
    pub empty_since: Option<Instant>,
    /// Current connected peer descriptors (excluding synthetic embedded Host metadata).
    pub peers: Vec<PeerInfo>,
}

/// Side-effect events produced by [`CollabHub`] for the surrounding Tokio/UI adapter.
#[derive(Debug)]
pub enum HubEvent<W, R = NoRtcSink> {
    /// An inbound peer `SyncUpdate` mutated the embedded Host's [`CollabDoc`].
    DocMutated,
    /// Connected peer list or cached peer awareness changed.
    PeersChanged,
    /// A slow peer overflowed its bounded WebSocket queue and was removed from the room.
    ///
    /// The adapter should attempt to deliver `Close(code, reason)` using `ws_writer` (falling
    /// back to an async timeout send when the queue is full).
    CloseSlowPeer {
        /// Identifier of the evicted slow peer.
        peer_id: String,
        /// Removed WebSocket sink so the adapter can deliver the close frame.
        ws_writer: W,
        /// Removed RTC sink, if any.
        rtc_writer: Option<R>,
        /// WebSocket close code (`WS_CLOSE_SLOW_CONSUMER`).
        code: u16,
        /// Static close reason (`REASON_SLOW_CONSUMER`).
        reason: &'static str,
    },
    /// A peer drained by [`CollabHub::close_room`] awaiting `RoomClosed` + `Close(4410)`.
    CloseRoomPeer {
        /// Identifier of the peer being closed.
        peer_id: String,
        /// Drained WebSocket sink.
        ws_writer: W,
        /// Drained RTC sink, if any.
        rtc_writer: Option<R>,
        /// Encoded `ControlMessage::RoomClosed` wire frame, if serialization succeeded.
        room_closed_frame: Option<Vec<u8>>,
        /// WebSocket close code (`WS_CLOSE_ROOM_CLOSED`).
        code: u16,
        /// Static close reason (`REASON_ROOM_CLOSED`).
        reason: &'static str,
    },
    /// A peer's WebRTC `DataChannel` link was torn down (queue full, closed, ICE failed, or chunk
    /// protocol error) while keeping the peer connected over WebSocket (never triggers `4008`).
    CloseRtcLink {
        /// Identifier of the peer whose RTC link was dropped.
        peer_id: String,
        /// Removed RTC sink so the adapter can shut down the `DataChannel` task.
        rtc_writer: R,
        /// Static machine-readable teardown reason (e.g. `REASON_RTC_QUEUE_FULL`).
        reason: &'static str,
    },
    /// Signals that the adapter should ensure a convergent `SyncStep1` exchange over WebSocket
    /// after `peer_id` fell back from WebRTC to WebSocket.
    SendFallbackSyncStep1 {
        /// Identifier of the peer that fell back to WebSocket.
        peer_id: String,
    },
    /// Encoded `FRAME_FORWARDED` (`0x07`) envelope emitted when an RTC peer sends a sync or
    /// awareness frame to the Host, allowing a relay-bridged Host to forward it to WS-only peers.
    ForwardToRelay {
        /// Original RTC sender's `peer_id`.
        origin_peer_id: String,
        /// Ready-to-send `FRAME_FORWARDED` wire bytes (`[0x07][len][origin][inner]`).
        frame: Vec<u8>,
    },
}

/// Configuration for an embedded Host [`CollabHub`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostHubConfig {
    /// Room identifier used for `AES-256-GCM` AAD verification and `Welcome`.
    pub room_id: String,
    /// Optional Host participant entry advertised in `Welcome` (used by Desktop Host).
    pub host_participant: Option<PeerInfo>,
}

impl HostHubConfig {
    /// Configuration for the CLI Host (`dbml run --share`): no synthetic Host participant in
    /// `Welcome.peers`, guest IDs start at `peer-0`.
    #[must_use]
    pub fn cli(room_id: impl Into<String>) -> Self {
        Self {
            room_id: room_id.into(),
            host_participant: None,
        }
    }

    /// Configuration for the Desktop embedded Host: reserves color index 0 for `"host"`,
    /// advertises the Host in `Welcome.peers`, and starts guest IDs at `peer-1`.
    #[must_use]
    pub fn desktop(room_id: impl Into<String>, display_name: &str) -> Self {
        Self {
            room_id: room_id.into(),
            host_participant: Some(PeerInfo {
                peer_id: HOST_PEER_ID.to_string(),
                display_name: clamp_display_name(display_name),
                color: peer_color_for_index(0).to_string(),
                role: PeerRole::Host,
                capabilities: Vec::new(),
            }),
        }
    }
}

/// Host presence payload published via [`CollabHub::publish_host_awareness`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HostAwarenessUpdate {
    /// Current world-space cursor coordinate, if inside the canvas.
    pub cursor: Option<PeerCursor>,
    /// Selected table key, if any.
    pub selected_table: Option<String>,
    /// Dragged table key, if any.
    pub dragging_table: Option<String>,
    /// Current camera viewport for Follow Mode.
    pub viewport: Option<PeerViewport>,
}

struct HostBackend {
    doc: CollabDoc,
    room_key: RoomKey,
    nonces: NonceGenerator,
    host_participant: Option<PeerInfo>,
    host_awareness: Option<PeerAwareness>,
    host_awareness_seq: u64,
}

enum HubBackend {
    Host(Box<HostBackend>),
    Relay,
}

/// Unwraps a `FRAME_ROUTED` envelope into `(Some(target_peer_id), inner)` or returns
/// `(None, bytes)` for unrouted frames. Returns `None` if the routed envelope is malformed.
#[must_use]
pub fn split_routed(bytes: &[u8]) -> Option<(Option<String>, &[u8])> {
    if bytes.first() == Some(&FRAME_ROUTED) {
        let (peer_id, inner) = decode_routed_frame(bytes).ok()?;
        Some((Some(peer_id), inner))
    } else {
        Some((None, bytes))
    }
}

/// Limitadores de taxa de um peer (sincronização, presença e sinalização) mais a política de
/// validação de quadros do hub. É sans-IO e público para que o Host-ponte do `rtc-edge` e o
/// Desktop apliquem **exatamente** a mesma regra do hub sem copiá-la.
#[derive(Debug, Clone)]
pub struct PeerLimiters {
    sync: RateWindow,
    awareness: RateWindow,
    signal: RateWindow,
}

impl PeerLimiters {
    /// Cria os limitadores ancorados em `now`; `scale` multiplica os orçamentos (Host: lote de
    /// convidados; demais papéis: `1`).
    #[must_use]
    pub fn new(scale: u32, now: Instant) -> Self {
        Self {
            sync: RateWindow::new(MAX_SYNC_PER_SEC.saturating_mul(scale), now),
            awareness: RateWindow::new(MAX_AWARENESS_PER_SEC.saturating_mul(scale), now),
            signal: RateWindow::new(SIGNAL_RATE_PER_SEC.saturating_mul(scale), now),
        }
    }

    /// Consome um slot do orçamento de sinalização (quadros `0x85` vindos do WebSocket).
    pub fn allow_signal(&mut self, now: Instant) -> bool {
        self.signal.allow(now)
    }

    /// Validates frame size bounds, split-tag Viewer role enforcement, Host-only forwarding,
    /// encrypted-only signaling (`0x85`), and rate limits for a frame sent by a peer with `role`.
    ///
    /// Viewer `FRAME_SYNC_UPDATE` (`0x03`/`0x83`) frames and non-Host `FRAME_FORWARDED` (`0x07`)
    /// frames are dropped **before** consuming any rate-limiter budget so rejected frames cannot
    /// starve legitimate traffic. Returns the raw tag when accepted.
    #[must_use]
    pub fn check_frame(&mut self, role: PeerRole, bytes: &[u8], now: Instant) -> Option<u8> {
        let header = *bytes.first()?;
        let raw_tag = header & !FRAME_ENCRYPTED_FLAG;
        let max_bytes = max_bytes_for_tag(raw_tag).ok()?;
        if bytes.len() > max_bytes {
            return None;
        }

        // Split-tag Viewer enforcement: drop FRAME_SYNC_UPDATE (0x03 / 0x83) from Viewers.
        if raw_tag == FRAME_SYNC_UPDATE && !role.can_edit() {
            return None;
        }

        let allowed = match raw_tag {
            FRAME_AWARENESS => self.awareness.allow(now),
            FRAME_SYNC_STEP1 | FRAME_SYNC_UPDATE => self.sync.allow(now),
            FRAME_SIGNAL => {
                // Signaling MUST always be encrypted (0x85); plaintext 0x05 is rejected.
                if header != FRAME_SIGNAL_ENCRYPTED {
                    return None;
                }
                self.signal.allow(now)
            }
            FRAME_CONTROL => {
                if header != FRAME_CONTROL {
                    return None;
                }
                self.signal.allow(now)
            }
            FRAME_FORWARDED => {
                // Only the Host role may emit unencrypted FRAME_FORWARDED (0x07).
                if header != FRAME_FORWARDED || role != PeerRole::Host {
                    return None;
                }
                let (_, inner) = decode_forwarded_frame(bytes).ok()?;
                let inner_raw_tag = inner.first()? & !FRAME_ENCRYPTED_FLAG;
                match inner_raw_tag {
                    FRAME_AWARENESS => self.awareness.allow(now),
                    FRAME_SYNC_STEP1 | FRAME_SYNC_UPDATE => self.sync.allow(now),
                    _ => false,
                }
            }
            _ => false,
        };
        allowed.then_some(raw_tag)
    }
}

/// Aplica [`PeerLimiters::check_frame`] ao slot de `peer_id` em `peers`.
#[must_use]
pub fn check_peer_frame_policy<W, R, S: std::hash::BuildHasher>(
    peers: &mut HashMap<String, PeerSlot<W, R>, S>,
    peer_id: &str,
    bytes: &[u8],
    now: Instant,
) -> Option<(u8, PeerRole)> {
    let peer = peers.get_mut(peer_id)?;
    let role = peer.info.role;
    peer.limiters
        .check_frame(role, bytes, now)
        .map(|raw_tag| (raw_tag, role))
}

/// Motivo da recusa de um link RTC na entrada direta ([`CollabHub::admit_direct_link`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectAdmitError {
    /// O `ClientHello` não chegou em até [`AUTH_HANDSHAKE_TIMEOUT_MS`] da abertura do canal.
    HandshakeTimeout,
    /// O primeiro frame não é um `ClientHello` válido ou o token não confere.
    Unauthorized,
    /// O token apresentado é de Host: convidados diretos são só Editor ou Viewer.
    HostRoleNotAllowed,
    /// A sala já tem [`MAX_ROOM_PEERS`] participantes.
    RoomFull,
}

impl std::fmt::Display for DirectAdmitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::HandshakeTimeout => "handshake timeout",
            Self::Unauthorized => "unauthorized",
            Self::HostRoleNotAllowed => "host token not allowed on direct link",
            Self::RoomFull => "room full",
        })
    }
}

impl std::error::Error for DirectAdmitError {}

/// Transport-agnostic, sans-IO room hub shared by CLI Host, CLI Relay, and Desktop Host.
pub struct CollabHub<W, R = NoRtcSink> {
    room_id: String,
    backend: HubBackend,
    peers: HashMap<String, PeerSlot<W, R>>,
    next_peer_seq: usize,
    last_activity: Instant,
    empty_since: Option<Instant>,
}

impl<W, R> CollabHub<W, R>
where
    W: PeerSink,
    R: PeerSink,
{
    /// Creates an embedded Host hub owning `doc`, `room_key`, and `nonces`.
    #[must_use]
    pub fn new_host(
        config: HostHubConfig,
        doc: CollabDoc,
        room_key: RoomKey,
        nonces: NonceGenerator,
        now: Instant,
    ) -> Self {
        // Reserve color index 0 for the Host when a Desktop Host participant is advertised.
        let initial_seq = usize::from(config.host_participant.is_some());
        Self {
            room_id: config.room_id,
            backend: HubBackend::Host(Box::new(HostBackend {
                doc,
                room_key,
                nonces,
                host_participant: config.host_participant,
                host_awareness: None,
                host_awareness_seq: 0,
            })),
            peers: HashMap::new(),
            next_peer_seq: initial_seq,
            last_activity: now,
            empty_since: Some(now),
        }
    }

    /// Creates a zero-knowledge stateless Relay hub (no document, key, or persistence).
    #[must_use]
    pub fn new_relay(room_id: impl Into<String>, now: Instant) -> Self {
        Self {
            room_id: room_id.into(),
            backend: HubBackend::Relay,
            peers: HashMap::new(),
            next_peer_seq: 0,
            last_activity: now,
            empty_since: Some(now),
        }
    }

    /// Returns the room identifier.
    #[must_use]
    pub fn room_id(&self) -> &str {
        &self.room_id
    }

    /// Returns `true` if this hub runs as an embedded Host (owning `CollabDoc`).
    #[must_use]
    pub const fn is_host_embedded(&self) -> bool {
        matches!(self.backend, HubBackend::Host(_))
    }

    /// Returns `true` if the room Host is embedded or currently connected via Relay.
    #[must_use]
    pub fn host_connected(&self) -> bool {
        self.is_host_embedded() || self.peers.values().any(|p| p.info.role == PeerRole::Host)
    }

    /// Returns the embedded Host's `CollabDoc`, or `None` in Relay mode.
    #[must_use]
    pub const fn doc(&self) -> Option<&CollabDoc> {
        match &self.backend {
            HubBackend::Host(host) => Some(&host.doc),
            HubBackend::Relay => None,
        }
    }

    /// Returns the embedded Host's `RoomKey`, or `None` in Relay mode.
    #[must_use]
    pub const fn room_key(&self) -> Option<&RoomKey> {
        match &self.backend {
            HubBackend::Host(host) => Some(&host.room_key),
            HubBackend::Relay => None,
        }
    }

    /// Returns the embedded Host's `NonceGenerator`, or `None` in Relay mode.
    #[must_use]
    pub const fn nonces(&self) -> Option<&NonceGenerator> {
        match &self.backend {
            HubBackend::Host(host) => Some(&host.nonces),
            HubBackend::Relay => None,
        }
    }

    /// Returns a read-only view of all connected peer slots.
    #[must_use]
    pub const fn peers(&self) -> &HashMap<String, PeerSlot<W, R>> {
        &self.peers
    }

    /// Collects [`PeerInfo`] snapshots for all connected guest/relay peers.
    #[must_use]
    pub fn peer_list(&self) -> Vec<PeerInfo> {
        self.peers.values().map(|p| p.info.clone()).collect()
    }

    /// Returns the room's current activity and peer snapshot (used by Relay GC and status APIs).
    #[must_use]
    pub fn snapshot(&self) -> RoomActivitySnapshot {
        RoomActivitySnapshot {
            peer_count: self.peers.len(),
            host_connected: self.host_connected(),
            last_activity: self.last_activity,
            empty_since: self.empty_since,
            peers: self.peer_list(),
        }
    }

    fn existing_peers_for_welcome(&self) -> Vec<PeerInfo> {
        let host_entry = match &self.backend {
            HubBackend::Host(host) => host.host_participant.clone(),
            HubBackend::Relay => None,
        };
        host_entry
            .into_iter()
            .chain(self.peers.values().map(|p| p.info.clone()))
            .collect()
    }

    /// Registers a newly authenticated peer into the room.
    ///
    /// Broadcasts `ControlMessage::PeerJoined` (and `HostReconnected` in Relay mode when the
    /// Host joins) and delivers any cached Host/peer awareness catchup frames to the new peer.
    ///
    /// # Errors
    ///
    /// Returns [`WS_CLOSE_ROOM_FULL`] if the room already has [`MAX_ROOM_PEERS`] peers.
    pub fn join_peer(
        &mut self,
        req: &JoinRequest,
        ws_writer: W,
        now: Instant,
    ) -> Result<JoinOutcome<W, R>, u16> {
        self.join_peer_inner(req, ws_writer, None, now)
    }

    /// Admite um convidado da **sala direta sem servidor** (D14) a partir de um link RTC.
    ///
    /// O primeiro frame recebido no canal `sync` tem que ser um `ClientHello` válido entregue em
    /// até [`AUTH_HANDSHAKE_TIMEOUT_MS`] após `opened_at` (momento em que o canal abriu). A
    /// autenticação por token é idêntica à do WebSocket e o papel vem do token. O `Welcome` já é
    /// enfileirado em `rtc_writer` (primeiro quadro enviado), então o adaptador **não** deve
    /// reenviá-lo; o convidado segue com `SyncStep1` pelo `DataChannel`.
    ///
    /// `inert_ws` é um sink que nunca recebe quadros (peers `rtc_only` não usam WebSocket).
    ///
    /// # Errors
    ///
    /// Retorna [`DirectAdmitError`] se o handshake estourou o prazo, o frame não for um
    /// `ClientHello` autêntico, o token for de Host ou a sala estiver cheia.
    pub fn admit_direct_link(
        &mut self,
        first_frame: &[u8],
        tokens: &RoomTokenHashes,
        opened_at: Instant,
        now: Instant,
        inert_ws: W,
        rtc_writer: R,
    ) -> Result<JoinOutcome<W, R>, DirectAdmitError> {
        if now.saturating_duration_since(opened_at)
            > Duration::from_millis(AUTH_HANDSHAKE_TIMEOUT_MS)
        {
            return Err(DirectAdmitError::HandshakeTimeout);
        }
        let hello = authenticate_client_hello(first_frame, &self.room_id, tokens)
            .ok_or(DirectAdmitError::Unauthorized)?;
        if hello.role == PeerRole::Host {
            return Err(DirectAdmitError::HostRoleNotAllowed);
        }
        let req =
            JoinRequest::new(hello.role, hello.display_name).with_capabilities(hello.capabilities);
        self.join_peer_inner(&req, inert_ws, Some(rtc_writer), now)
            .map_err(|_| DirectAdmitError::RoomFull)
    }

    fn join_peer_inner(
        &mut self,
        req: &JoinRequest,
        ws_writer: W,
        rtc_writer: Option<R>,
        now: Instant,
    ) -> Result<JoinOutcome<W, R>, u16> {
        if self.peers.len() >= MAX_ROOM_PEERS {
            return Err(WS_CLOSE_ROOM_FULL);
        }
        let seq = self.next_peer_seq;
        self.next_peer_seq += 1;
        let peer_id = format!("{PEER_ID_PREFIX}{seq}");
        let info = PeerInfo {
            peer_id: peer_id.clone(),
            display_name: clamp_display_name(&req.display_name),
            color: peer_color_for_index(seq).to_string(),
            role: req.role,
            capabilities: crate::protocol::sanitize_capabilities(&req.capabilities),
        };

        let existing_peers = self.existing_peers_for_welcome();
        let was_host_connected = self.host_connected();

        let scale = if req.role == PeerRole::Host {
            u32::try_from(MAX_ROOM_PEERS).unwrap_or(u32::MAX)
        } else {
            1
        };

        let rtc_only = rtc_writer.is_some();
        self.peers.insert(
            peer_id.clone(),
            PeerSlot {
                info: info.clone(),
                awareness: None,
                ws_writer,
                transport_via: if rtc_only {
                    TransportPath::Rtc
                } else {
                    TransportPath::Ws
                },
                rtc_writer,
                rtc_only,
                limiters: PeerLimiters::new(scale, now),
            },
        );
        self.last_activity = now;
        self.empty_since = None;

        let reply = JoinReply {
            peer_info: info.clone(),
            existing_peers,
            host_connected: self.host_connected(),
        };

        let mut events = Vec::new();
        if rtc_only && let Ok(welcome) = encode_control_frame(&reply.to_welcome(&self.room_id)) {
            // Sem WebSocket para o adaptador responder: o `Welcome` abre o canal `sync`.
            self.send_unicast_reliable(&peer_id, welcome, &mut events, now);
        }
        if let Ok(joined) = encode_control_frame(&ControlMessage::PeerJoined { peer: info }) {
            self.broadcast_reliable(Some(&peer_id), joined, &mut events);
        }
        if !self.is_host_embedded()
            && req.role == PeerRole::Host
            && !was_host_connected
            && let Ok(reconnected) = encode_control_frame(&ControlMessage::HostReconnected)
        {
            self.broadcast_reliable(Some(&peer_id), reconnected, &mut events);
        }

        if self.peers.contains_key(&peer_id) {
            self.send_presence_catchup(&peer_id, &mut events, now);
        }
        events.push(HubEvent::PeersChanged);

        Ok(JoinOutcome { reply, events })
    }

    /// Removes a disconnected peer and notifies remaining participants with `PeerLeft` (and
    /// `HostDisconnected` in Relay mode if the departing peer was the last Host).
    pub fn leave_peer(&mut self, peer_id: &str, now: Instant) -> Vec<HubEvent<W, R>> {
        let Some(removed) = self.peers.remove(peer_id) else {
            return Vec::new();
        };
        self.last_activity = now;
        if self.peers.is_empty() {
            self.empty_since = Some(now);
        }

        let mut events = Vec::new();
        let mut queue = VecDeque::new();
        self.enqueue_departure_notifications(peer_id, removed.info.role, &mut queue);
        self.drain_reliable_queue(queue, &mut events, now);
        events.push(HubEvent::PeersChanged);
        events
    }

    /// Attaches a WebRTC `DataChannel` sink to an already-connected peer, switching its
    /// data-plane outbound path to [`TransportPath::Rtc`].
    ///
    /// Returns `false` if `peer_id` is not currently connected.
    pub fn attach_rtc_writer(&mut self, peer_id: &str, rtc_writer: R, now: Instant) -> bool {
        let Some(slot) = self.peers.get_mut(peer_id) else {
            return false;
        };
        slot.rtc_writer = Some(rtc_writer);
        slot.transport_via = TransportPath::Rtc;
        self.last_activity = now;
        true
    }

    /// Detaches a peer's WebRTC `DataChannel` sink (e.g., on ICE failure, `DataChannel` close,
    /// or `FRAME_CHUNK` protocol violation), switches the peer back to [`TransportPath::Ws`],
    /// emits [`HubEvent::CloseRtcLink`] and [`HubEvent::SendFallbackSyncStep1`], and (in Host
    /// mode) sends a convergent `SyncStep1` over the peer's WebSocket sink.
    pub fn detach_rtc_writer(
        &mut self,
        peer_id: &str,
        reason: &'static str,
        now: Instant,
    ) -> Vec<HubEvent<W, R>> {
        let Some(slot) = self.peers.get_mut(peer_id) else {
            return Vec::new();
        };
        let Some(rtc_writer) = slot.rtc_writer.take() else {
            return Vec::new();
        };
        if slot.rtc_only {
            // Sala direta: sem WebSocket para fallback, a queda do link remove o peer.
            let mut events = self.leave_peer(peer_id, now);
            events.insert(
                0,
                HubEvent::CloseRtcLink {
                    peer_id: peer_id.to_string(),
                    rtc_writer,
                    reason,
                },
            );
            return events;
        }
        slot.transport_via = TransportPath::Ws;
        self.last_activity = now;

        let mut events = vec![
            HubEvent::CloseRtcLink {
                peer_id: peer_id.to_string(),
                rtc_writer,
                reason,
            },
            HubEvent::SendFallbackSyncStep1 {
                peer_id: peer_id.to_string(),
            },
        ];
        self.send_fallback_sync_step1(peer_id, &mut events, now);
        events
    }

    /// Processes a single inbound binary wire frame received over WebSocket from `peer_id`.
    pub fn inbound_frame(
        &mut self,
        peer_id: &str,
        bytes: &[u8],
        now: Instant,
    ) -> Vec<HubEvent<W, R>> {
        self.process_inbound(peer_id, bytes, false, now)
    }

    /// Processes a single inbound binary wire frame received over a WebRTC `DataChannel` from
    /// `peer_id`, applying the exact same [`check_peer_frame_policy`] (role, tag, size, and rate
    /// limits) as the WebSocket path.
    pub fn inbound_rtc_frame(
        &mut self,
        peer_id: &str,
        bytes: &[u8],
        now: Instant,
    ) -> Vec<HubEvent<W, R>> {
        self.process_inbound(peer_id, bytes, true, now)
    }

    fn process_inbound(
        &mut self,
        peer_id: &str,
        bytes: &[u8],
        from_rtc: bool,
        now: Instant,
    ) -> Vec<HubEvent<W, R>> {
        let Some((target, inner)) = split_routed(bytes) else {
            return Vec::new();
        };
        let Some((raw_tag, role)) = check_peer_frame_policy(&mut self.peers, peer_id, inner, now)
        else {
            return Vec::new();
        };
        self.last_activity = now;

        if self.is_host_embedded() {
            self.handle_host_inbound(peer_id, inner, role, from_rtc, now)
        } else {
            self.handle_relay_inbound(peer_id, target, raw_tag, role, inner, now)
        }
    }

    /// Encodes and reliably broadcasts a Host-originated raw Yjs `SyncUpdate` payload to all
    /// connected peers.
    pub fn broadcast_host_sync_update(
        &mut self,
        update_payload: &[u8],
        now: Instant,
    ) -> Vec<HubEvent<W, R>> {
        let Some(frame) = self.encode_host_data_frame(FRAME_SYNC_UPDATE, update_payload) else {
            return Vec::new();
        };
        let mut events = Vec::new();
        let queue = VecDeque::from([BroadcastItem::simple(None, frame)]);
        self.drain_reliable_queue(queue, &mut events, now);
        events
    }

    /// Merges an external disk source edit into the embedded Host's [`CollabDoc`] and
    /// broadcasts the resulting minimal line-diff update to all connected peers.
    pub fn apply_external_source(&mut self, source: &str, now: Instant) -> Vec<HubEvent<W, R>> {
        let update_payload = {
            let HubBackend::Host(host) = &self.backend else {
                return Vec::new();
            };
            host.doc.sync_external_source(source)
        };
        let Some(payload) = update_payload else {
            return Vec::new();
        };
        self.broadcast_host_sync_update(&payload, now)
    }

    /// Publishes an awareness update from the embedded Desktop Host participant (`"host"`),
    /// assigning a monotonic sequence number and wrapping it in `FRAME_ROUTED("host", ...)`.
    pub fn publish_host_awareness(
        &mut self,
        update: &HostAwarenessUpdate,
        now: Instant,
    ) -> Vec<HubEvent<W, R>> {
        let routed = {
            let HubBackend::Host(host) = &mut self.backend else {
                return Vec::new();
            };
            let Some(host_info) = host.host_participant.clone() else {
                return Vec::new();
            };
            host.host_awareness_seq += 1;
            let packet = PeerAwareness {
                peer_id: host_info.peer_id.clone(),
                display_name: host_info.display_name,
                color: host_info.color,
                role: host_info.role,
                seq: host.host_awareness_seq,
                cursor: update.cursor,
                selected_table: update.selected_table.clone(),
                dragging_table: update.dragging_table.clone(),
                viewport: update.viewport,
            };
            let Ok(frame) =
                encode_awareness_frame(&packet, &self.room_id, Some(&host.room_key), &host.nonces)
            else {
                return Vec::new();
            };
            host.host_awareness = Some(packet);
            let Ok(routed) = encode_routed_frame(&host_info.peer_id, &frame) else {
                return Vec::new();
            };
            routed
        };
        let mut events = Vec::new();
        self.broadcast_unreliable(None, None, false, &routed, &mut events, now);
        events
    }

    /// Drains all connected peers and returns [`HubEvent::CloseRoomPeer`] items carrying the
    /// `ControlMessage::RoomClosed` notification and `WS_CLOSE_ROOM_CLOSED` (`4410`) code.
    pub fn close_room(&mut self, reason: &str, now: Instant) -> Vec<HubEvent<W, R>> {
        let room_closed_frame = encode_control_frame(&ControlMessage::RoomClosed {
            reason: reason.to_string(),
        })
        .ok();
        self.last_activity = now;
        if !self.peers.is_empty() {
            self.empty_since = Some(now);
        }
        self.peers
            .drain()
            .map(|(peer_id, slot)| HubEvent::CloseRoomPeer {
                peer_id,
                ws_writer: slot.ws_writer,
                rtc_writer: slot.rtc_writer,
                room_closed_frame: room_closed_frame.clone(),
                code: WS_CLOSE_ROOM_CLOSED,
                reason: REASON_ROOM_CLOSED,
            })
            .collect()
    }

    fn handle_host_inbound(
        &mut self,
        peer_id: &str,
        inner: &[u8],
        role: PeerRole,
        from_rtc: bool,
        now: Instant,
    ) -> Vec<HubEvent<W, R>> {
        let decoded = {
            let HubBackend::Host(host) = &self.backend else {
                return Vec::new();
            };
            let Ok(decoded) = decode_frame(inner, &self.room_id, Some(&host.room_key)) else {
                return Vec::new();
            };
            decoded
        };

        let mut events = Vec::new();
        match decoded {
            DecodedFrame::SyncStep1(payload) => {
                let step2_frame = {
                    let HubBackend::Host(host) = &self.backend else {
                        return Vec::new();
                    };
                    let Ok(step2) = host.doc.handle_sync_step1(&payload) else {
                        return Vec::new();
                    };
                    encode_data_frame(
                        FRAME_SYNC_UPDATE,
                        &self.room_id,
                        &step2,
                        Some(&host.room_key),
                        &host.nonces,
                    )
                    .ok()
                };
                if let Some(frame) = step2_frame {
                    self.send_unicast_reliable(peer_id, frame, &mut events, now);
                }
            }
            DecodedFrame::SyncUpdate(payload) => {
                if !role.can_edit() {
                    return Vec::new();
                }
                let applied = {
                    let HubBackend::Host(host) = &self.backend else {
                        return Vec::new();
                    };
                    host.doc.apply_sync_update(&payload).is_ok()
                };
                if applied {
                    self.broadcast_reliable(Some(peer_id), inner.to_vec(), &mut events);
                    if from_rtc && let Ok(frame) = encode_forwarded_frame(peer_id, inner) {
                        events.push(HubEvent::ForwardToRelay {
                            origin_peer_id: peer_id.to_string(),
                            frame,
                        });
                    }
                    events.push(HubEvent::DocMutated);
                }
            }
            DecodedFrame::Awareness(aw) => {
                if aw.peer_id != peer_id {
                    return Vec::new();
                }
                let Some(slot) = self.peers.get_mut(peer_id) else {
                    return Vec::new();
                };
                if slot
                    .awareness
                    .as_ref()
                    .is_some_and(|prev| aw.seq <= prev.seq)
                {
                    return Vec::new();
                }
                slot.awareness = Some(aw);
                if let Ok(routed) = encode_routed_frame(peer_id, inner) {
                    self.broadcast_unreliable(
                        Some(peer_id),
                        None,
                        false,
                        &routed,
                        &mut events,
                        now,
                    );
                }
                if from_rtc && let Ok(frame) = encode_forwarded_frame(peer_id, inner) {
                    events.push(HubEvent::ForwardToRelay {
                        origin_peer_id: peer_id.to_string(),
                        frame,
                    });
                }
                events.push(HubEvent::PeersChanged);
            }
            DecodedFrame::Control(_) | DecodedFrame::Signal(_) => {}
        }
        events
    }

    fn handle_relay_inbound(
        &mut self,
        peer_id: &str,
        target: Option<String>,
        raw_tag: u8,
        role: PeerRole,
        inner: &[u8],
        now: Instant,
    ) -> Vec<HubEvent<W, R>> {
        let mut events = Vec::new();
        if let Some(target) = target {
            if raw_tag == FRAME_FORWARDED || target == peer_id || !self.peers.contains_key(&target)
            {
                return events;
            }
            if let Ok(frame) = encode_routed_frame(peer_id, inner) {
                self.send_unicast_reliable(&target, frame, &mut events, now);
            }
            return events;
        }

        match raw_tag {
            FRAME_CONTROL => {
                if let Ok(DecodedFrame::Control(ControlMessage::TransportSwitched { via })) =
                    decode_frame(inner, &self.room_id, None)
                    && let Some(slot) = self.peers.get_mut(peer_id)
                {
                    slot.transport_via = match via {
                        TransportVia::Rtc => TransportPath::Rtc,
                        TransportVia::Ws => TransportPath::Ws,
                    };
                }
            }
            FRAME_AWARENESS => {
                if let Ok(routed) = encode_routed_frame(peer_id, inner) {
                    self.broadcast_unreliable(
                        Some(peer_id),
                        None,
                        false,
                        &routed,
                        &mut events,
                        now,
                    );
                }
            }
            FRAME_SYNC_STEP1 => {
                let Ok(envelope) = encode_routed_frame(peer_id, inner) else {
                    return events;
                };
                if let Some(host_id) = self
                    .peers
                    .iter()
                    .find(|(id, p)| p.info.role == PeerRole::Host && id.as_str() != peer_id)
                    .map(|(id, _)| id.clone())
                {
                    self.send_unicast_reliable(&host_id, envelope, &mut events, now);
                } else {
                    self.broadcast_reliable(Some(peer_id), envelope, &mut events);
                }
            }
            FRAME_SYNC_UPDATE if role.can_edit() => {
                let host_override_bytes = if role == PeerRole::Host {
                    None
                } else {
                    encode_routed_frame(peer_id, inner).ok()
                };
                let queue = VecDeque::from([BroadcastItem {
                    exclude_peer_id: Some(peer_id.to_string()),
                    exclude_second_peer_id: None,
                    skip_hosts: false,
                    bytes: inner.to_vec(),
                    host_override_bytes,
                }]);
                self.drain_reliable_queue(queue, &mut events, now);
            }
            FRAME_FORWARDED if role == PeerRole::Host => {
                let Ok((origin_peer_id, inner_frame)) = decode_forwarded_frame(inner) else {
                    return events;
                };
                if !self.peers.contains_key(&origin_peer_id) {
                    return events;
                }
                let inner_raw_tag = inner_frame[0] & !FRAME_ENCRYPTED_FLAG;
                match inner_raw_tag {
                    FRAME_AWARENESS => {
                        if let Ok(routed) = encode_routed_frame(&origin_peer_id, inner_frame) {
                            self.broadcast_unreliable(
                                Some(peer_id),
                                Some(&origin_peer_id),
                                true,
                                &routed,
                                &mut events,
                                now,
                            );
                        }
                    }
                    FRAME_SYNC_STEP1 | FRAME_SYNC_UPDATE => {
                        let queue = VecDeque::from([BroadcastItem {
                            exclude_peer_id: Some(peer_id.to_string()),
                            exclude_second_peer_id: Some(origin_peer_id),
                            skip_hosts: true,
                            bytes: inner_frame.to_vec(),
                            host_override_bytes: None,
                        }]);
                        self.drain_reliable_queue(queue, &mut events, now);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        events
    }

    fn encode_host_data_frame(&self, raw_tag: u8, payload: &[u8]) -> Option<Vec<u8>> {
        let HubBackend::Host(host) = &self.backend else {
            return None;
        };
        encode_data_frame(
            raw_tag,
            &self.room_id,
            payload,
            Some(&host.room_key),
            &host.nonces,
        )
        .ok()
    }

    fn send_fallback_sync_step1(
        &mut self,
        peer_id: &str,
        events: &mut Vec<HubEvent<W, R>>,
        now: Instant,
    ) {
        let step1_frame = {
            let HubBackend::Host(host) = &self.backend else {
                return;
            };
            let payload = host.doc.encode_sync_step1();
            encode_data_frame(
                FRAME_SYNC_STEP1,
                &self.room_id,
                &payload,
                Some(&host.room_key),
                &host.nonces,
            )
            .ok()
        };
        if let Some(frame) = step1_frame {
            self.send_unicast_reliable(peer_id, frame, events, now);
        }
    }

    fn send_presence_catchup(
        &mut self,
        new_peer_id: &str,
        events: &mut Vec<HubEvent<W, R>>,
        now: Instant,
    ) {
        let catchup: Vec<Vec<u8>> = {
            let HubBackend::Host(host) = &self.backend else {
                return;
            };
            let encode_routed = |aw: &PeerAwareness| -> Option<Vec<u8>> {
                let frame =
                    encode_awareness_frame(aw, &self.room_id, Some(&host.room_key), &host.nonces)
                        .ok()?;
                encode_routed_frame(&aw.peer_id, &frame).ok()
            };
            let host_frame = host.host_awareness.as_ref().and_then(encode_routed);
            let peer_frames = self
                .peers
                .iter()
                .filter(|(id, _)| id.as_str() != new_peer_id)
                .filter_map(|(_, slot)| slot.awareness.as_ref().and_then(encode_routed));
            host_frame.into_iter().chain(peer_frames).collect()
        };

        for frame in catchup {
            self.deliver_unreliable_to_peer(new_peer_id, frame, events, now);
        }
    }

    fn send_unicast_reliable(
        &mut self,
        peer_id: &str,
        bytes: Vec<u8>,
        events: &mut Vec<HubEvent<W, R>>,
        now: Instant,
    ) {
        let is_relay = self.backend_is_relay();
        let (reliability, channel) = classify_frame(&bytes);
        let delivery = if let Some(slot) = self.peers.get_mut(peer_id) {
            Self::deliver_to_slot(slot, is_relay, false, bytes, reliability, channel)
        } else {
            return;
        };
        let mut rtc_dropped = false;
        if let Some((rtc_writer, reason)) = delivery.dropped_rtc {
            rtc_dropped = true;
            events.push(HubEvent::CloseRtcLink {
                peer_id: peer_id.to_string(),
                rtc_writer,
                reason,
            });
            events.push(HubEvent::SendFallbackSyncStep1 {
                peer_id: peer_id.to_string(),
            });
        }
        if delivery.ws_err.is_some()
            && let Some(removed) = self.peers.remove(peer_id)
        {
            let mut queue = VecDeque::new();
            self.record_slow_peer(peer_id.to_string(), removed, &mut queue, events, now);
            self.drain_reliable_queue(queue, events, now);
            events.push(HubEvent::PeersChanged);
            return;
        }
        if rtc_dropped {
            self.send_fallback_sync_step1(peer_id, events, now);
        }
    }

    fn broadcast_reliable(
        &mut self,
        exclude_peer_id: Option<&str>,
        bytes: Vec<u8>,
        events: &mut Vec<HubEvent<W, R>>,
    ) {
        let now = self.last_activity;
        let queue = VecDeque::from([BroadcastItem::simple(
            exclude_peer_id.map(str::to_string),
            bytes,
        )]);
        self.drain_reliable_queue(queue, events, now);
    }

    fn drain_reliable_queue(
        &mut self,
        mut pending: VecDeque<BroadcastItem>,
        events: &mut Vec<HubEvent<W, R>>,
        now: Instant,
    ) {
        let is_relay = self.backend_is_relay();
        let mut any_removed = false;
        let mut rtc_fallback_ids = Vec::new();

        while let Some(item) = pending.pop_front() {
            let (reliability, channel) = classify_frame(&item.bytes);
            let mut slow_ids = Vec::new();
            for (id, slot) in &mut self.peers {
                if item.exclude_peer_id.as_deref() == Some(id.as_str())
                    || item.exclude_second_peer_id.as_deref() == Some(id.as_str())
                    || (item.skip_hosts && slot.info.role == PeerRole::Host)
                {
                    continue;
                }
                let payload = if slot.info.role == PeerRole::Host
                    && let Some(host_bytes) = &item.host_override_bytes
                {
                    host_bytes.clone()
                } else {
                    item.bytes.clone()
                };
                let delivery =
                    Self::deliver_to_slot(slot, is_relay, true, payload, reliability, channel);
                if let Some((rtc_writer, reason)) = delivery.dropped_rtc {
                    events.push(HubEvent::CloseRtcLink {
                        peer_id: id.clone(),
                        rtc_writer,
                        reason,
                    });
                    events.push(HubEvent::SendFallbackSyncStep1 {
                        peer_id: id.clone(),
                    });
                    rtc_fallback_ids.push(id.clone());
                }
                if delivery.ws_err.is_some() {
                    slow_ids.push(id.clone());
                }
            }
            for id in slow_ids {
                if let Some(removed) = self.peers.remove(&id) {
                    any_removed = true;
                    self.record_slow_peer(id, removed, &mut pending, events, now);
                }
            }
        }

        if any_removed {
            events.push(HubEvent::PeersChanged);
        }

        for id in rtc_fallback_ids {
            if self.peers.contains_key(&id) {
                self.send_fallback_sync_step1(&id, events, now);
            }
        }
    }

    fn broadcast_unreliable(
        &mut self,
        exclude_peer_id: Option<&str>,
        exclude_second_peer_id: Option<&str>,
        skip_hosts: bool,
        bytes: &[u8],
        events: &mut Vec<HubEvent<W, R>>,
        now: Instant,
    ) {
        let is_relay = self.backend_is_relay();
        let (reliability, channel) = classify_frame(bytes);
        let mut rtc_fallback_ids = Vec::new();
        for (id, slot) in &mut self.peers {
            if exclude_peer_id == Some(id.as_str())
                || exclude_second_peer_id == Some(id.as_str())
                || (skip_hosts && slot.info.role == PeerRole::Host)
            {
                continue;
            }
            let delivery =
                Self::deliver_to_slot(slot, is_relay, true, bytes.to_vec(), reliability, channel);
            if let Some((rtc_writer, reason)) = delivery.dropped_rtc {
                events.push(HubEvent::CloseRtcLink {
                    peer_id: id.clone(),
                    rtc_writer,
                    reason,
                });
                events.push(HubEvent::SendFallbackSyncStep1 {
                    peer_id: id.clone(),
                });
                rtc_fallback_ids.push(id.clone());
            }
        }
        for id in rtc_fallback_ids {
            if self.peers.contains_key(&id) {
                self.send_fallback_sync_step1(&id, events, now);
            }
        }
    }

    fn deliver_unreliable_to_peer(
        &mut self,
        peer_id: &str,
        bytes: Vec<u8>,
        events: &mut Vec<HubEvent<W, R>>,
        now: Instant,
    ) {
        let is_relay = self.backend_is_relay();
        let (reliability, channel) = classify_frame(&bytes);
        let dropped_rtc = if let Some(slot) = self.peers.get_mut(peer_id) {
            Self::deliver_to_slot(slot, is_relay, false, bytes, reliability, channel).dropped_rtc
        } else {
            None
        };
        if let Some((rtc_writer, reason)) = dropped_rtc {
            events.push(HubEvent::CloseRtcLink {
                peer_id: peer_id.to_string(),
                rtc_writer,
                reason,
            });
            events.push(HubEvent::SendFallbackSyncStep1 {
                peer_id: peer_id.to_string(),
            });
            self.send_fallback_sync_step1(peer_id, events, now);
        }
    }

    fn deliver_to_slot(
        slot: &mut PeerSlot<W, R>,
        is_relay: bool,
        is_broadcast: bool,
        bytes: Vec<u8>,
        reliability: FrameReliability,
        channel: DeliveryChannel,
    ) -> SlotDelivery<R> {
        let frame = OutboundFrame::Binary {
            bytes,
            reliability,
            channel,
        };
        if slot.rtc_only {
            // Sala direta: todo quadro (dados, controle e sinalização) usa o `DataChannel`; erro
            // remove o peer pelo mesmo caminho de consumidor lento (sem fallback).
            let result = match slot.rtc_writer.as_mut() {
                Some(rtc) => rtc.try_send(frame),
                None => Err(SinkError::Closed),
            };
            let ws_err = match result {
                Ok(()) => None,
                Err(_) if reliability == FrameReliability::Unreliable => None,
                Err(err) => Some(err),
            };
            return SlotDelivery {
                ws_err,
                dropped_rtc: None,
            };
        }
        let mut dropped_rtc = None;
        if channel == DeliveryChannel::Data
            && let Some(rtc) = slot.rtc_writer.as_mut()
        {
            match rtc.try_send(frame.clone()) {
                Ok(()) => {
                    return SlotDelivery {
                        ws_err: None,
                        dropped_rtc: None,
                    };
                }
                Err(err) => {
                    // RTC queue overflow/close drops only the RTC link and falls back to WS.
                    let reason = match err {
                        SinkError::Full => REASON_RTC_QUEUE_FULL,
                        SinkError::Closed => REASON_RTC_CLOSED,
                    };
                    let old_rtc = slot.rtc_writer.take();
                    slot.transport_via = TransportPath::Ws;
                    dropped_rtc = old_rtc.map(|r| (r, reason));
                }
            }
        }
        if is_relay
            && is_broadcast
            && channel == DeliveryChannel::Data
            && slot.transport_via == TransportPath::Rtc
        {
            return SlotDelivery {
                ws_err: None,
                dropped_rtc,
            };
        }
        let ws_err = match slot.ws_writer.try_send(frame) {
            Ok(()) => None,
            Err(_) if reliability == FrameReliability::Unreliable => None,
            Err(err) => Some(err),
        };
        SlotDelivery {
            ws_err,
            dropped_rtc,
        }
    }

    fn record_slow_peer(
        &mut self,
        peer_id: String,
        removed: PeerSlot<W, R>,
        pending: &mut VecDeque<BroadcastItem>,
        events: &mut Vec<HubEvent<W, R>>,
        now: Instant,
    ) {
        if self.peers.is_empty() {
            self.empty_since = Some(now);
        }
        self.enqueue_departure_notifications(&peer_id, removed.info.role, pending);
        events.push(HubEvent::CloseSlowPeer {
            peer_id,
            ws_writer: removed.ws_writer,
            rtc_writer: removed.rtc_writer,
            code: WS_CLOSE_SLOW_CONSUMER,
            reason: REASON_SLOW_CONSUMER,
        });
    }

    fn enqueue_departure_notifications(
        &self,
        peer_id: &str,
        departed_role: PeerRole,
        pending: &mut VecDeque<BroadcastItem>,
    ) {
        if let Ok(left) = encode_control_frame(&ControlMessage::PeerLeft {
            peer_id: peer_id.to_string(),
        }) {
            pending.push_back(BroadcastItem::simple(None, left));
        }
        if !self.is_host_embedded()
            && departed_role == PeerRole::Host
            && !self.host_connected()
            && let Ok(host_disc) = encode_control_frame(&ControlMessage::HostDisconnected)
        {
            pending.push_back(BroadcastItem::simple(None, host_disc));
        }
    }

    const fn backend_is_relay(&self) -> bool {
        matches!(self.backend, HubBackend::Relay)
    }
}

struct BroadcastItem {
    exclude_peer_id: Option<String>,
    exclude_second_peer_id: Option<String>,
    skip_hosts: bool,
    bytes: Vec<u8>,
    host_override_bytes: Option<Vec<u8>>,
}

impl BroadcastItem {
    const fn simple(exclude_peer_id: Option<String>, bytes: Vec<u8>) -> Self {
        Self {
            exclude_peer_id,
            exclude_second_peer_id: None,
            skip_hosts: false,
            bytes,
            host_override_bytes: None,
        }
    }
}

struct SlotDelivery<R> {
    ws_err: Option<SinkError>,
    dropped_rtc: Option<(R, &'static str)>,
}

/// Validates that `bytes` is a `FRAME_SYNC_STEP1` payload (for convenience in callers/tests).
#[must_use]
pub fn is_valid_sync_step1_payload(payload: &[u8]) -> bool {
    matches!(
        yrs::updates::decoder::Decode::decode_v1(payload),
        Ok(SyncMessage::SyncStep1(_))
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::ORIGIN_LOCAL;
    use crate::doc::SidecarLayoutSnapshot;

    #[derive(Debug, Default)]
    struct TestSink {
        cap: usize,
        frames: VecDeque<OutboundFrame>,
    }

    impl TestSink {
        fn new(cap: usize) -> Self {
            Self {
                cap,
                frames: VecDeque::new(),
            }
        }

        fn drain_binary(&mut self) -> Vec<(Vec<u8>, FrameReliability, DeliveryChannel)> {
            let mut out = Vec::new();
            while let Some(frame) = self.frames.pop_front() {
                if let OutboundFrame::Binary {
                    bytes,
                    reliability,
                    channel,
                } = frame
                {
                    out.push((bytes, reliability, channel));
                }
            }
            out
        }
    }

    impl PeerSink for TestSink {
        fn try_send(&mut self, frame: OutboundFrame) -> Result<(), SinkError> {
            if self.frames.len() >= self.cap {
                return Err(SinkError::Full);
            }
            self.frames.push_back(frame);
            Ok(())
        }
    }

    const ROOM: &str = "hub-test-room";

    fn host_hub(now: Instant) -> CollabHub<TestSink> {
        let doc = CollabDoc::from_initial(
            "Table users {\n  id int [pk]\n}\n",
            &SidecarLayoutSnapshot::default(),
        )
        .expect("doc");
        let key = RoomKey::from_bytes([7; 32]);
        let nonces = NonceGenerator::from_parts([1; 8], 0);
        CollabHub::new_host(HostHubConfig::cli(ROOM), doc, key, nonces, now)
    }

    fn make_awareness(
        room_key: &RoomKey,
        nonces: &NonceGenerator,
        peer_id: &str,
        seq: u64,
    ) -> Vec<u8> {
        let aw = PeerAwareness {
            peer_id: peer_id.to_string(),
            display_name: "Alice".into(),
            color: "#589aed".into(),
            role: PeerRole::Editor,
            seq,
            cursor: Some(PeerCursor { x: 1.0, y: 2.0 }),
            selected_table: None,
            dragging_table: None,
            viewport: None,
        };
        encode_awareness_frame(&aw, ROOM, Some(room_key), nonces).expect("awareness")
    }

    #[test]
    fn rate_window_uses_injected_clock_deterministically() {
        let t0 = Instant::now();
        let mut rw = RateWindow::new(2, t0);
        assert!(rw.allow(t0));
        assert!(rw.allow(t0 + Duration::from_millis(500)));
        assert!(!rw.allow(t0 + Duration::from_millis(999)));
        assert!(rw.allow(t0 + Duration::from_secs(1)));
    }

    #[test]
    fn classify_frame_derives_reliability_from_inner_routed_tag() {
        let key = RoomKey::from_bytes([3; 32]);
        let nonces = NonceGenerator::from_parts([2; 8], 0);
        let aw = make_awareness(&key, &nonces, "peer-0", 1);
        let routed_aw = encode_routed_frame("peer-0", &aw).expect("routed aw");
        assert_eq!(
            classify_frame(&routed_aw),
            (FrameReliability::Unreliable, DeliveryChannel::Data)
        );

        let doc = CollabDoc::with_client_id(1);
        let upd = encode_data_frame(
            FRAME_SYNC_UPDATE,
            ROOM,
            &doc.apply_text_patch(0, 0, "x", ORIGIN_LOCAL),
            Some(&key),
            &nonces,
        )
        .expect("upd");
        let routed_upd = encode_routed_frame("peer-0", &upd).expect("routed upd");
        assert_eq!(
            classify_frame(&routed_upd),
            (FrameReliability::Reliable, DeliveryChannel::Data)
        );

        let ctrl = encode_control_frame(&ControlMessage::HostDisconnected).expect("ctrl");
        assert_eq!(
            classify_frame(&ctrl),
            (FrameReliability::Reliable, DeliveryChannel::Signaling)
        );
    }

    #[test]
    fn authenticate_client_hello_validates_version_and_tokens() {
        let tokens = RoomTokenHashes::from_plaintext("host-secret", "edit-secret", "view-secret");
        let ok_hello = encode_control_frame(&ControlMessage::ClientHello {
            protocol_version: PROTOCOL_VERSION,
            token: "edit-secret".into(),
            display_name: "Alice".into(),
            capabilities: Vec::new(),
        })
        .expect("hello");
        let auth = authenticate_client_hello(&ok_hello, ROOM, &tokens).expect("auth");
        assert_eq!(auth.role, PeerRole::Editor);

        let bad_ver = encode_control_frame(&ControlMessage::ClientHello {
            protocol_version: PROTOCOL_VERSION + 1,
            token: "edit-secret".into(),
            display_name: "Alice".into(),
            capabilities: Vec::new(),
        })
        .expect("hello");
        assert!(authenticate_client_hello(&bad_ver, ROOM, &tokens).is_none());

        let bad_tok = encode_control_frame(&ControlMessage::ClientHello {
            protocol_version: PROTOCOL_VERSION,
            token: "nope".into(),
            display_name: "Mallory".into(),
            capabilities: Vec::new(),
        })
        .expect("hello");
        assert!(authenticate_client_hello(&bad_tok, ROOM, &tokens).is_none());
    }

    #[test]
    fn viewer_blocked_on_sync_update_before_consuming_sync_rate_limit() {
        let t0 = Instant::now();
        let mut hub = host_hub(t0);
        let key = RoomKey::from_bytes([7; 32]);
        let nonces = NonceGenerator::from_parts([9; 8], 0);

        let viewer_id = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Viewer, "Bob"),
                TestSink::new(16),
                t0,
            )
            .expect("join")
            .reply
            .peer_info
            .peer_id;

        let doc = CollabDoc::with_client_id(9);
        let hack = doc.apply_text_patch(0, 0, "// HACK\n", ORIGIN_LOCAL);
        for _ in 0..(MAX_SYNC_PER_SEC + 10) {
            let frame = encode_data_frame(FRAME_SYNC_UPDATE, ROOM, &hack, Some(&key), &nonces)
                .expect("frame");
            let events = hub.inbound_frame(&viewer_id, &frame, t0);
            assert!(events.is_empty());
        }

        // Viewer's SyncStep1 must still succeed because rejected 0x83 writes did not consume sync_limiter.
        let step1 = encode_data_frame(
            FRAME_SYNC_STEP1,
            ROOM,
            &doc.encode_sync_step1(),
            Some(&key),
            &nonces,
        )
        .expect("step1");
        hub.inbound_frame(&viewer_id, &step1, t0);
        let out = hub
            .peers
            .get_mut(&viewer_id)
            .expect("peer")
            .ws_writer
            .drain_binary();
        assert_eq!(out.len(), 1);
        assert!(matches!(
            decode_frame(&out[0].0, ROOM, Some(&key)),
            Ok(DecodedFrame::SyncUpdate(_))
        ));
    }

    #[test]
    fn slow_peer_cascade_removes_all_overflowing_peers_without_recursion() {
        let t0 = Instant::now();
        let mut hub = host_hub(t0);
        let key = RoomKey::from_bytes([7; 32]);
        let nonces = NonceGenerator::from_parts([5; 8], 0);

        let editor = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Editor, "Alice"),
                TestSink::new(32),
                t0,
            )
            .expect("join")
            .reply
            .peer_info
            .peer_id;
        // Bob has capacity 1 (already receives Charlie's PeerJoined -> queue becomes full!).
        let bob = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Editor, "Bob"),
                TestSink::new(1),
                t0,
            )
            .expect("join")
            .reply
            .peer_info
            .peer_id;
        // Charlie joins with capacity 1 (empty), then we fill Charlie's queue with one frame too.
        let charlie = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Editor, "Charlie"),
                TestSink::new(1),
                t0,
            )
            .expect("join")
            .reply
            .peer_info
            .peer_id;
        let _ = hub
            .peers
            .get_mut(&charlie)
            .expect("charlie")
            .ws_writer
            .try_send(OutboundFrame::Close {
                code: 1000,
                reason: "pad",
            });

        let doc = CollabDoc::with_client_id(12);
        let upd = doc.apply_text_patch(0, 0, "// edit\n", ORIGIN_LOCAL);
        let frame =
            encode_data_frame(FRAME_SYNC_UPDATE, ROOM, &upd, Some(&key), &nonces).expect("frame");
        let events = hub.inbound_frame(&editor, &frame, t0);

        let closed_ids: Vec<String> = events
            .iter()
            .filter_map(|e| match e {
                HubEvent::CloseSlowPeer { peer_id, code, .. } => {
                    assert_eq!(*code, WS_CLOSE_SLOW_CONSUMER);
                    Some(peer_id.clone())
                }
                _ => None,
            })
            .collect();
        assert!(closed_ids.contains(&bob));
        assert!(closed_ids.contains(&charlie));
        assert_eq!(hub.peers().len(), 1);
        assert!(hub.peers().contains_key(&editor));
    }

    #[test]
    fn awareness_anti_replay_and_anti_spoofing_enforced_in_host_mode() {
        let t0 = Instant::now();
        let mut hub = host_hub(t0);
        let key = RoomKey::from_bytes([7; 32]);
        let nonces = NonceGenerator::from_parts([4; 8], 0);

        let a = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Editor, "A"),
                TestSink::new(16),
                t0,
            )
            .expect("join")
            .reply
            .peer_info
            .peer_id;
        let b = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Viewer, "B"),
                TestSink::new(16),
                t0,
            )
            .expect("join")
            .reply
            .peer_info
            .peer_id;
        hub.peers.get_mut(&b).expect("b").ws_writer.drain_binary();

        // Spoofed peer_id dropped
        let spoofed = make_awareness(&key, &nonces, &b, 1);
        assert!(hub.inbound_frame(&a, &spoofed, t0).is_empty());

        // Genuine seq 2 accepted and routed with origin `a` and Unreliable reliability
        let genuine = make_awareness(&key, &nonces, &a, 2);
        let evs = hub.inbound_frame(&a, &genuine, t0);
        assert!(evs.iter().any(|e| matches!(e, HubEvent::PeersChanged)));

        // Replay seq 2 and older seq 1 dropped
        assert!(
            hub.inbound_frame(&a, &make_awareness(&key, &nonces, &a, 2), t0)
                .is_empty()
        );
        assert!(
            hub.inbound_frame(&a, &make_awareness(&key, &nonces, &a, 1), t0)
                .is_empty()
        );

        let received = hub.peers.get_mut(&b).expect("b").ws_writer.drain_binary();
        assert_eq!(received.len(), 1);
        assert_eq!(received[0].1, FrameReliability::Unreliable);
        let (origin, inner) = decode_routed_frame(&received[0].0).expect("routed");
        assert_eq!(origin, a);
        assert_eq!(inner, genuine.as_slice());
    }

    fn dual_host_hub(now: Instant) -> CollabHub<TestSink, TestSink> {
        let doc = CollabDoc::from_initial(
            "Table users {\n  id int [pk]\n}\n",
            &SidecarLayoutSnapshot::default(),
        )
        .expect("doc");
        let key = RoomKey::from_bytes([7; 32]);
        let nonces = NonceGenerator::from_parts([1; 8], 0);
        CollabHub::new_host(HostHubConfig::cli(ROOM), doc, key, nonces, now)
    }

    fn make_encrypted_signal(key: &RoomKey, nonces: &NonceGenerator) -> Vec<u8> {
        let msg = crate::signal::SignalMessage::IceEnd {
            upgrade_id: "dXBncmFkZS0x".into(),
        };
        crate::signal::encode_signal_frame(&msg, ROOM, key, nonces).expect("signal")
    }

    #[test]
    fn capabilities_sanitized_and_propagated_in_welcome_and_peer_joined() {
        use crate::constants::{CAP_P2P_V1, MAX_CAPABILITIES, MAX_CAPABILITY_BYTES};

        let t0 = Instant::now();
        let mut hub: CollabHub<TestSink> = CollabHub::new_relay(ROOM, t0);

        let oversized = "x".repeat(MAX_CAPABILITY_BYTES + 10);
        let mut raw_caps = vec![
            format!("  {CAP_P2P_V1}  "),
            CAP_P2P_V1.to_string(),
            String::new(),
            oversized,
        ];
        for i in 0..MAX_CAPABILITIES {
            raw_caps.push(format!("cap-{i}"));
        }

        let host = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Host, "Host").with_capabilities(raw_caps),
                TestSink::new(16),
                t0,
            )
            .expect("host join");
        assert_eq!(host.reply.peer_info.capabilities.len(), MAX_CAPABILITIES);
        assert_eq!(host.reply.peer_info.capabilities[0], CAP_P2P_V1);
        assert_eq!(
            host.reply.peer_info.capabilities[1].len(),
            MAX_CAPABILITY_BYTES
        );

        let guest = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Editor, "Alice")
                    .with_capabilities(vec![CAP_P2P_V1.to_string()]),
                TestSink::new(16),
                t0,
            )
            .expect("guest join");
        // Welcome for guest includes Host's sanitized capabilities.
        assert_eq!(guest.reply.existing_peers.len(), 1);
        assert_eq!(
            guest.reply.existing_peers[0].capabilities,
            host.reply.peer_info.capabilities
        );

        // Host received PeerJoined carrying guest's capabilities.
        let host_frames = hub
            .peers
            .get_mut(&host.reply.peer_info.peer_id)
            .expect("host")
            .ws_writer
            .drain_binary();
        assert_eq!(host_frames.len(), 1);
        let DecodedFrame::Control(ControlMessage::PeerJoined { peer }) =
            decode_frame(&host_frames[0].0, ROOM, None).expect("peer joined")
        else {
            panic!("expected PeerJoined");
        };
        assert_eq!(peer.capabilities, vec![CAP_P2P_V1.to_string()]);
    }

    #[test]
    fn relay_r2_delivers_sync_update_routed_to_host_and_raw_to_non_hosts() {
        let t0 = Instant::now();
        let mut hub: CollabHub<TestSink> = CollabHub::new_relay(ROOM, t0);
        let key = RoomKey::from_bytes([9; 32]);
        let nonces = NonceGenerator::from_parts([3; 8], 0);

        let host = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Host, "H"),
                TestSink::new(16),
                t0,
            )
            .expect("h")
            .reply
            .peer_info
            .peer_id;
        let a = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Editor, "A"),
                TestSink::new(16),
                t0,
            )
            .expect("a")
            .reply
            .peer_info
            .peer_id;
        let b = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Viewer, "B"),
                TestSink::new(16),
                t0,
            )
            .expect("b")
            .reply
            .peer_info
            .peer_id;
        for id in [&host, &a, &b] {
            hub.peers
                .get_mut(id)
                .expect("peer")
                .ws_writer
                .drain_binary();
        }

        let doc = CollabDoc::with_client_id(1);
        let upd = encode_data_frame(
            FRAME_SYNC_UPDATE,
            ROOM,
            &doc.apply_text_patch(0, 0, "Table t {}", ORIGIN_LOCAL),
            Some(&key),
            &nonces,
        )
        .expect("upd");
        hub.inbound_frame(&a, &upd, t0);

        // Host receives FRAME_ROUTED with origin = A.
        let host_got = hub
            .peers
            .get_mut(&host)
            .expect("h")
            .ws_writer
            .drain_binary();
        assert_eq!(host_got.len(), 1);
        let (origin, inner) = decode_routed_frame(&host_got[0].0).expect("routed for host");
        assert_eq!(origin, a);
        assert_eq!(inner, upd.as_slice());

        // Non-Host peer B receives raw frame.
        let b_got = hub.peers.get_mut(&b).expect("b").ws_writer.drain_binary();
        assert_eq!(b_got.len(), 1);
        assert_eq!(b_got[0].0, upd);

        // Sender A receives no echo.
        assert_eq!(
            hub.peers
                .get_mut(&a)
                .expect("a")
                .ws_writer
                .drain_binary()
                .len(),
            0
        );

        // When Host broadcasts a sync update, non-Host peers receive raw frame.
        hub.inbound_frame(&host, &upd, t0);
        assert_eq!(
            hub.peers.get_mut(&a).expect("a").ws_writer.drain_binary()[0].0,
            upd
        );
        assert_eq!(
            hub.peers.get_mut(&b).expect("b").ws_writer.drain_binary()[0].0,
            upd
        );
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn relay_r3_forwarded_host_only_validates_origin_and_preserves_awareness_origin() {
        let t0 = Instant::now();
        let mut hub: CollabHub<TestSink> = CollabHub::new_relay(ROOM, t0);
        let key = RoomKey::from_bytes([8; 32]);
        let nonces = NonceGenerator::from_parts([4; 8], 0);

        let host = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Host, "H"),
                TestSink::new(16),
                t0,
            )
            .expect("h")
            .reply
            .peer_info
            .peer_id;
        let a = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Editor, "A"),
                TestSink::new(16),
                t0,
            )
            .expect("a")
            .reply
            .peer_info
            .peer_id;
        let b = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Viewer, "B"),
                TestSink::new(16),
                t0,
            )
            .expect("b")
            .reply
            .peer_info
            .peer_id;
        let c = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Editor, "C"),
                TestSink::new(16),
                t0,
            )
            .expect("c")
            .reply
            .peer_info
            .peer_id;
        // Mark C as via: rtc so R5 suppresses forwarded broadcasts to C.
        let sw_rtc = encode_control_frame(&ControlMessage::TransportSwitched {
            via: TransportVia::Rtc,
        })
        .expect("sw");
        hub.inbound_frame(&c, &sw_rtc, t0);
        for id in [&host, &a, &b, &c] {
            hub.peers
                .get_mut(id)
                .expect("peer")
                .ws_writer
                .drain_binary();
        }

        let aw = make_awareness(&key, &nonces, &a, 1);
        let fwd_aw = encode_forwarded_frame(&a, &aw).expect("fwd aw");

        // Non-Host (Editor A and Viewer B) sending 0x07 is dropped.
        hub.inbound_frame(&a, &fwd_aw, t0);
        hub.inbound_frame(&b, &fwd_aw, t0);
        assert_eq!(
            hub.peers
                .get_mut(&b)
                .expect("b")
                .ws_writer
                .drain_binary()
                .len(),
            0
        );
        assert_eq!(
            hub.peers
                .get_mut(&host)
                .expect("h")
                .ws_writer
                .drain_binary()
                .len(),
            0
        );

        // Host sending 0x07 with non-existent origin is dropped.
        let fwd_unknown = encode_forwarded_frame("peer-999", &aw).expect("fwd unknown");
        hub.inbound_frame(&host, &fwd_unknown, t0);
        assert_eq!(
            hub.peers
                .get_mut(&b)
                .expect("b")
                .ws_writer
                .drain_binary()
                .len(),
            0
        );

        // Host sending 0x07 with active origin A delivers awareness wrapped in FRAME_ROUTED(A, aw)
        // to WS peer B only (excluded: A, Host, and RTC peer C).
        hub.inbound_frame(&host, &fwd_aw, t0);
        let b_got = hub.peers.get_mut(&b).expect("b").ws_writer.drain_binary();
        assert_eq!(b_got.len(), 1);
        assert_eq!(b_got[0].1, FrameReliability::Unreliable);
        let (origin, inner) = decode_routed_frame(&b_got[0].0).expect("routed aw");
        assert_eq!(origin, a);
        assert_eq!(inner, aw.as_slice());
        assert_eq!(
            hub.peers
                .get_mut(&a)
                .expect("a")
                .ws_writer
                .drain_binary()
                .len(),
            0
        );
        assert_eq!(
            hub.peers
                .get_mut(&c)
                .expect("c")
                .ws_writer
                .drain_binary()
                .len(),
            0
        );
        assert_eq!(
            hub.peers
                .get_mut(&host)
                .expect("h")
                .ws_writer
                .drain_binary()
                .len(),
            0
        );

        // Host sending 0x07 with sync update delivers raw update to WS peer B only.
        let doc = CollabDoc::with_client_id(5);
        let upd = encode_data_frame(
            FRAME_SYNC_UPDATE,
            ROOM,
            &doc.apply_text_patch(0, 0, "Table x {}", ORIGIN_LOCAL),
            Some(&key),
            &nonces,
        )
        .expect("upd");
        let fwd_upd = encode_forwarded_frame(&a, &upd).expect("fwd upd");
        hub.inbound_frame(&host, &fwd_upd, t0);
        let b_got = hub.peers.get_mut(&b).expect("b").ws_writer.drain_binary();
        assert_eq!(b_got.len(), 1);
        assert_eq!(b_got[0].0, upd);
        assert_eq!(
            hub.peers
                .get_mut(&a)
                .expect("a")
                .ws_writer
                .drain_binary()
                .len(),
            0
        );
        assert_eq!(
            hub.peers
                .get_mut(&c)
                .expect("c")
                .ws_writer
                .drain_binary()
                .len(),
            0
        );
    }

    #[test]
    fn host_rate_limit_budget_scaled_and_signal_limiter_allows_viewers() {
        let t0 = Instant::now();
        let mut hub: CollabHub<TestSink> = CollabHub::new_relay(ROOM, t0);
        let key = RoomKey::from_bytes([6; 32]);
        let nonces = NonceGenerator::from_parts([7; 8], 0);

        let host = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Host, "H"),
                TestSink::new(256),
                t0,
            )
            .expect("h")
            .reply
            .peer_info
            .peer_id;
        let viewer = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Viewer, "V"),
                TestSink::new(256),
                t0,
            )
            .expect("v")
            .reply
            .peer_info
            .peer_id;
        hub.peers
            .get_mut(&host)
            .expect("h")
            .ws_writer
            .drain_binary();
        hub.peers
            .get_mut(&viewer)
            .expect("v")
            .ws_writer
            .drain_binary();

        let max_peers = u32::try_from(MAX_ROOM_PEERS).expect("u32");
        assert_eq!(hub.peers[&host].sync_limit(), MAX_SYNC_PER_SEC * max_peers);
        assert_eq!(
            hub.peers[&host].awareness_limit(),
            MAX_AWARENESS_PER_SEC * max_peers
        );
        assert_eq!(
            hub.peers[&host].signal_limit(),
            SIGNAL_RATE_PER_SEC * max_peers
        );
        assert_eq!(hub.peers[&viewer].signal_limit(), SIGNAL_RATE_PER_SEC);

        // Host can send more than base MAX_SYNC_PER_SEC within 1 second.
        let doc = CollabDoc::with_client_id(1);
        let upd = encode_data_frame(
            FRAME_SYNC_UPDATE,
            ROOM,
            &doc.apply_text_patch(0, 0, "a", ORIGIN_LOCAL),
            Some(&key),
            &nonces,
        )
        .expect("upd");
        let burst = (MAX_SYNC_PER_SEC + 10) as usize;
        for _ in 0..burst {
            hub.inbound_frame(&host, &upd, t0);
        }
        assert_eq!(
            hub.peers
                .get_mut(&viewer)
                .expect("v")
                .ws_writer
                .drain_binary()
                .len(),
            burst
        );

        // Plaintext 0x05 is rejected and does NOT consume Viewer's signal_limiter.
        let plain_signal = vec![FRAME_SIGNAL, b'{', b'}'];
        assert!(check_peer_frame_policy(&mut hub.peers, &viewer, &plain_signal, t0).is_none());

        // Viewer can send up to SIGNAL_RATE_PER_SEC encrypted 0x85 frames to Host; next is dropped.
        let sig = make_encrypted_signal(&key, &nonces);
        let routed_sig = encode_routed_frame(&host, &sig).expect("routed sig");
        for _ in 0..SIGNAL_RATE_PER_SEC {
            hub.inbound_frame(&viewer, &routed_sig, t0);
        }
        let host_got = hub
            .peers
            .get_mut(&host)
            .expect("h")
            .ws_writer
            .drain_binary();
        assert_eq!(host_got.len(), SIGNAL_RATE_PER_SEC as usize);
        assert_eq!(host_got[0].2, DeliveryChannel::Signaling);

        // One more in the same window is rate-limited.
        hub.inbound_frame(&viewer, &routed_sig, t0);
        assert_eq!(
            hub.peers
                .get_mut(&host)
                .expect("h")
                .ws_writer
                .drain_binary()
                .len(),
            0
        );
    }

    #[test]
    fn relay_r5_transport_switched_suppresses_broadcasts_keeps_signal_and_resumes_on_ws() {
        let t0 = Instant::now();
        let mut hub: CollabHub<TestSink> = CollabHub::new_relay(ROOM, t0);
        let key = RoomKey::from_bytes([5; 32]);
        let nonces = NonceGenerator::from_parts([8; 8], 0);

        let host = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Host, "H"),
                TestSink::new(16),
                t0,
            )
            .expect("h")
            .reply
            .peer_info
            .peer_id;
        let a = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Editor, "A"),
                TestSink::new(16),
                t0,
            )
            .expect("a")
            .reply
            .peer_info
            .peer_id;
        let b = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Editor, "B"),
                TestSink::new(16),
                t0,
            )
            .expect("b")
            .reply
            .peer_info
            .peer_id;
        for id in [&host, &a, &b] {
            hub.peers
                .get_mut(id)
                .expect("peer")
                .ws_writer
                .drain_binary();
        }

        // B switches to RTC.
        let to_rtc = encode_control_frame(&ControlMessage::TransportSwitched {
            via: TransportVia::Rtc,
        })
        .expect("ctrl");
        hub.inbound_frame(&b, &to_rtc, t0);
        assert_eq!(hub.peers[&b].transport_via, TransportPath::Rtc);

        // Data broadcasts (sync + awareness) are suppressed for B.
        let doc = CollabDoc::with_client_id(3);
        let upd = encode_data_frame(
            FRAME_SYNC_UPDATE,
            ROOM,
            &doc.apply_text_patch(0, 0, "Table a {}", ORIGIN_LOCAL),
            Some(&key),
            &nonces,
        )
        .expect("upd");
        let aw = make_awareness(&key, &nonces, &a, 1);
        hub.inbound_frame(&a, &upd, t0);
        hub.inbound_frame(&a, &aw, t0);
        assert_eq!(
            hub.peers
                .get_mut(&b)
                .expect("b")
                .ws_writer
                .drain_binary()
                .len(),
            0
        );

        // Unicast signaling (0x85) and Control (PeerJoined) still reach B!
        let sig = make_encrypted_signal(&key, &nonces);
        let routed_sig = encode_routed_frame(&b, &sig).expect("routed sig");
        hub.inbound_frame(&host, &routed_sig, t0);
        let _c = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Viewer, "C"),
                TestSink::new(16),
                t0,
            )
            .expect("c");
        let b_got = hub.peers.get_mut(&b).expect("b").ws_writer.drain_binary();
        assert_eq!(b_got.len(), 2);
        assert_eq!(b_got[0].2, DeliveryChannel::Signaling);
        assert_eq!(b_got[1].2, DeliveryChannel::Signaling);

        // B switches back to WS -> data broadcasts resume.
        let to_ws = encode_control_frame(&ControlMessage::TransportSwitched {
            via: TransportVia::Ws,
        })
        .expect("ctrl");
        hub.inbound_frame(&b, &to_ws, t0);
        assert_eq!(hub.peers[&b].transport_via, TransportPath::Ws);
        hub.inbound_frame(&a, &upd, t0);
        assert_eq!(
            hub.peers
                .get_mut(&b)
                .expect("b")
                .ws_writer
                .drain_binary()
                .len(),
            1
        );
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn host_dual_writer_routes_data_to_rtc_signaling_to_ws_and_blocks_viewer_on_rtc() {
        let t0 = Instant::now();
        let mut hub = dual_host_hub(t0);
        let key = RoomKey::from_bytes([7; 32]);
        let nonces = NonceGenerator::from_parts([9; 8], 0);

        let a = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Editor, "A"),
                TestSink::new(16),
                t0,
            )
            .expect("a")
            .reply
            .peer_info
            .peer_id;
        let b = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Viewer, "B"),
                TestSink::new(16),
                t0,
            )
            .expect("b")
            .reply
            .peer_info
            .peer_id;
        let ws_only = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Viewer, "C"),
                TestSink::new(16),
                t0,
            )
            .expect("c")
            .reply
            .peer_info
            .peer_id;

        assert!(hub.attach_rtc_writer(&a, TestSink::new(16), t0));
        assert!(hub.attach_rtc_writer(&b, TestSink::new(16), t0));
        assert!(!hub.attach_rtc_writer("missing", TestSink::new(16), t0));

        for id in [&a, &b, &ws_only] {
            hub.peers.get_mut(id).expect("p").ws_writer.drain_binary();
        }

        // Viewer B trying to send 0x83 over RTC is blocked and doc is unchanged.
        let doc_before = hub.doc().expect("doc").dbml_text();
        let hack_doc = CollabDoc::with_client_id(99);
        let hack = encode_data_frame(
            FRAME_SYNC_UPDATE,
            ROOM,
            &hack_doc.apply_text_patch(0, 0, "// HACK\n", ORIGIN_LOCAL),
            Some(&key),
            &nonces,
        )
        .expect("hack");
        assert!(hub.inbound_rtc_frame(&b, &hack, t0).is_empty());
        assert_eq!(hub.doc().expect("doc").dbml_text(), doc_before);

        // Editor A sends SyncUpdate over RTC -> B gets it on rtc_writer, C gets it on ws_writer,
        // and Host emits ForwardToRelay(A, 0x07...).
        let edit_doc = CollabDoc::with_client_id(42);
        let edit = encode_data_frame(
            FRAME_SYNC_UPDATE,
            ROOM,
            &edit_doc.apply_text_patch(0, 0, "// rtc-edit\n", ORIGIN_LOCAL),
            Some(&key),
            &nonces,
        )
        .expect("edit");
        let evs = hub.inbound_rtc_frame(&a, &edit, t0);
        assert!(evs.iter().any(|e| matches!(e, HubEvent::DocMutated)));
        assert!(evs.iter().any(|e| match e {
            HubEvent::ForwardToRelay {
                origin_peer_id,
                frame,
            } => {
                let (origin, inner) = decode_forwarded_frame(frame).expect("fwd");
                origin_peer_id == &a && origin == a && inner == edit.as_slice()
            }
            _ => false,
        }));

        let b_rtc = hub
            .peers
            .get_mut(&b)
            .expect("b")
            .rtc_writer
            .as_mut()
            .expect("rtc")
            .drain_binary();
        assert_eq!(b_rtc.len(), 1);
        assert_eq!(b_rtc[0].0, edit);
        assert_eq!(b_rtc[0].1, FrameReliability::Reliable);
        assert_eq!(
            hub.peers
                .get_mut(&b)
                .expect("b")
                .ws_writer
                .drain_binary()
                .len(),
            0
        );

        let c_ws = hub
            .peers
            .get_mut(&ws_only)
            .expect("c")
            .ws_writer
            .drain_binary();
        assert_eq!(c_ws.len(), 1);
        assert_eq!(c_ws[0].0, edit);

        // Editor A sends awareness over RTC -> B gets Unreliable on rtc_writer, C on ws_writer.
        let aw = make_awareness(&key, &nonces, &a, 1);
        let aw_evs = hub.inbound_rtc_frame(&a, &aw, t0);
        assert!(
            aw_evs
                .iter()
                .any(|e| matches!(e, HubEvent::ForwardToRelay { .. }))
        );
        let b_rtc_aw = hub
            .peers
            .get_mut(&b)
            .expect("b")
            .rtc_writer
            .as_mut()
            .expect("rtc")
            .drain_binary();
        assert_eq!(b_rtc_aw.len(), 1);
        assert_eq!(b_rtc_aw[0].1, FrameReliability::Unreliable);

        // Control frame (PeerJoined) ALWAYS goes to ws_writer, never rtc_writer.
        let _d = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Viewer, "D"),
                TestSink::new(16),
                t0,
            )
            .expect("d");
        assert_eq!(
            hub.peers
                .get_mut(&b)
                .expect("b")
                .rtc_writer
                .as_mut()
                .expect("rtc")
                .drain_binary()
                .len(),
            0
        );
        let b_ws_ctrl = hub.peers.get_mut(&b).expect("b").ws_writer.drain_binary();
        assert_eq!(b_ws_ctrl.len(), 1);
        assert_eq!(b_ws_ctrl[0].2, DeliveryChannel::Signaling);
    }

    #[test]
    fn rtc_queue_full_drops_only_rtc_triggers_fallback_sync_step1_without_4008() {
        let t0 = Instant::now();
        let mut hub = dual_host_hub(t0);
        let key = RoomKey::from_bytes([7; 32]);
        let nonces = NonceGenerator::from_parts([11; 8], 0);

        let a = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Editor, "A"),
                TestSink::new(16),
                t0,
            )
            .expect("a")
            .reply
            .peer_info
            .peer_id;
        let b = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Editor, "B"),
                TestSink::new(16),
                t0,
            )
            .expect("b")
            .reply
            .peer_info
            .peer_id;
        // Attach a 0-capacity RTC sink to B to force SinkError::Full on the next data send.
        assert!(hub.attach_rtc_writer(&b, TestSink::new(0), t0));
        hub.peers.get_mut(&b).expect("b").ws_writer.drain_binary();

        let doc = CollabDoc::with_client_id(15);
        let upd = encode_data_frame(
            FRAME_SYNC_UPDATE,
            ROOM,
            &doc.apply_text_patch(0, 0, "// fallback\n", ORIGIN_LOCAL),
            Some(&key),
            &nonces,
        )
        .expect("upd");
        let evs = hub.inbound_frame(&a, &upd, t0);

        // Must emit CloseRtcLink + SendFallbackSyncStep1, and NEVER CloseSlowPeer(4008).
        assert!(evs.iter().any(|e| matches!(
            e,
            HubEvent::CloseRtcLink { peer_id, reason, .. }
                if peer_id == &b && *reason == REASON_RTC_QUEUE_FULL
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            HubEvent::SendFallbackSyncStep1 { peer_id } if peer_id == &b
        )));
        assert!(
            !evs.iter()
                .any(|e| matches!(e, HubEvent::CloseSlowPeer { .. }))
        );

        // Peer B remains connected on WS with rtc_writer cleared.
        assert!(hub.peers.contains_key(&b));
        assert!(hub.peers[&b].rtc_writer.is_none());
        assert_eq!(hub.peers[&b].transport_via, TransportPath::Ws);

        // Peer B's WS sink received the fallback update AND the Host's convergent SyncStep1.
        let b_ws = hub.peers.get_mut(&b).expect("b").ws_writer.drain_binary();
        assert_eq!(b_ws.len(), 2);
        assert_eq!(b_ws[0].0, upd);
        assert!(matches!(
            decode_frame(&b_ws[1].0, ROOM, Some(&key)),
            Ok(DecodedFrame::SyncStep1(_))
        ));
    }

    #[test]
    fn detach_rtc_writer_switches_peer_to_ws_and_sends_convergent_sync_step1() {
        use crate::constants::REASON_RTC_CHUNK_PROTOCOL;

        let t0 = Instant::now();
        let mut hub = dual_host_hub(t0);
        let key = RoomKey::from_bytes([7; 32]);

        let b = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Editor, "B"),
                TestSink::new(16),
                t0,
            )
            .expect("b")
            .reply
            .peer_info
            .peer_id;
        assert!(hub.attach_rtc_writer(&b, TestSink::new(16), t0));
        hub.peers.get_mut(&b).expect("b").ws_writer.drain_binary();

        let evs = hub.detach_rtc_writer(&b, REASON_RTC_CHUNK_PROTOCOL, t0);
        assert!(evs.iter().any(|e| matches!(
            e,
            HubEvent::CloseRtcLink { peer_id, reason, .. }
                if peer_id == &b && *reason == REASON_RTC_CHUNK_PROTOCOL
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            HubEvent::SendFallbackSyncStep1 { peer_id } if peer_id == &b
        )));
        assert!(hub.peers[&b].rtc_writer.is_none());
        assert_eq!(hub.peers[&b].transport_via, TransportPath::Ws);

        let b_ws = hub.peers.get_mut(&b).expect("b").ws_writer.drain_binary();
        assert_eq!(b_ws.len(), 1);
        assert!(matches!(
            decode_frame(&b_ws[0].0, ROOM, Some(&key)),
            Ok(DecodedFrame::SyncStep1(_))
        ));

        // Second detach is a no-op.
        assert!(
            hub.detach_rtc_writer(&b, REASON_RTC_CHUNK_PROTOCOL, t0)
                .is_empty()
        );
    }

    // ---- Fase 6A.3: entrada direta (sala sem servidor) ----

    fn hello_frame(token: &str) -> Vec<u8> {
        encode_control_frame(&ControlMessage::ClientHello {
            protocol_version: PROTOCOL_VERSION,
            token: token.into(),
            display_name: "Direto".into(),
            capabilities: Vec::new(),
        })
        .expect("hello")
    }

    fn direct_tokens() -> RoomTokenHashes {
        RoomTokenHashes::from_plaintext("host-secret", "edit-secret", "view-secret")
    }

    fn admit(
        hub: &mut CollabHub<TestSink, TestSink>,
        token: &str,
        opened_at: Instant,
        now: Instant,
    ) -> Result<JoinOutcome<TestSink, TestSink>, DirectAdmitError> {
        hub.admit_direct_link(
            &hello_frame(token),
            &direct_tokens(),
            opened_at,
            now,
            TestSink::new(0),
            TestSink::new(16),
        )
    }

    #[test]
    fn direct_link_admits_editor_sends_welcome_first_and_syncs_over_the_data_channel() {
        let t0 = Instant::now();
        let mut hub = dual_host_hub(t0);
        let key = RoomKey::from_bytes([7; 32]);
        let nonces = NonceGenerator::from_parts([5; 8], 0);

        let ws_peer = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Editor, "Ana"),
                TestSink::new(16),
                t0,
            )
            .expect("ws peer")
            .reply
            .peer_info
            .peer_id;
        hub.peers
            .get_mut(&ws_peer)
            .expect("ws")
            .ws_writer
            .drain_binary();

        let out =
            admit(&mut hub, "edit-secret", t0, t0 + Duration::from_millis(100)).expect("admit");
        let id = out.reply.peer_info.peer_id.clone();
        assert_eq!(out.reply.peer_info.role, PeerRole::Editor);
        assert!(hub.peers[&id].rtc_only);
        assert_eq!(hub.peers[&id].transport_via, TransportPath::Rtc);

        // Primeiro quadro no DataChannel é o Welcome; nada vai ao WebSocket inerte.
        let frames = hub
            .peers
            .get_mut(&id)
            .expect("p")
            .rtc_writer
            .as_mut()
            .expect("rtc")
            .drain_binary();
        let first = frames.first().expect("welcome frame");
        match decode_frame(&first.0, ROOM, None) {
            Ok(DecodedFrame::Control(ControlMessage::Welcome {
                peer_id,
                role,
                peers,
                ..
            })) => {
                assert_eq!(peer_id, id);
                assert_eq!(role, PeerRole::Editor);
                assert!(peers.iter().any(|p| p.peer_id == ws_peer));
            }
            other => panic!("esperava Welcome, veio {other:?}"),
        }
        assert_eq!(
            hub.peers
                .get_mut(&id)
                .expect("p")
                .ws_writer
                .drain_binary()
                .len(),
            0
        );

        // O peer WS ouve `PeerJoined`; o convidado direto recebe a entrada de outro peer pelo DC.
        assert_eq!(
            hub.peers
                .get_mut(&ws_peer)
                .expect("ws")
                .ws_writer
                .drain_binary()
                .len(),
            1
        );
        let late = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Viewer, "Tardio"),
                TestSink::new(16),
                t0,
            )
            .expect("late");
        assert_eq!(late.reply.peer_info.role, PeerRole::Viewer);
        let notified = hub
            .peers
            .get_mut(&id)
            .expect("p")
            .rtc_writer
            .as_mut()
            .expect("rtc")
            .drain_binary();
        assert_eq!(notified.len(), 1);
        assert_eq!(notified[0].2, DeliveryChannel::Signaling);
        assert_eq!(
            hub.peers
                .get_mut(&id)
                .expect("p")
                .ws_writer
                .drain_binary()
                .len(),
            0
        );

        // SyncStep1 pelo DC => SyncStep2 no DC.
        let doc = CollabDoc::with_client_id(9);
        let step1 = encode_data_frame(
            FRAME_SYNC_STEP1,
            ROOM,
            &doc.encode_sync_step1(),
            Some(&key),
            &nonces,
        )
        .expect("step1");
        hub.inbound_rtc_frame(&id, &step1, t0);
        let replies = hub
            .peers
            .get_mut(&id)
            .expect("p")
            .rtc_writer
            .as_mut()
            .expect("rtc")
            .drain_binary();
        assert_eq!(replies.len(), 1);
        assert!(matches!(
            decode_frame(&replies[0].0, ROOM, Some(&key)),
            Ok(DecodedFrame::SyncUpdate(_))
        ));
    }

    #[test]
    fn direct_link_rejects_late_hello_wrong_token_non_hello_and_host_token() {
        let t0 = Instant::now();
        let mut hub = dual_host_hub(t0);
        let timeout = Duration::from_millis(AUTH_HANDSHAKE_TIMEOUT_MS);

        // Exatamente no prazo ainda vale; 1 ms depois, não.
        assert!(admit(&mut hub, "view-secret", t0, t0 + timeout).is_ok());
        assert_eq!(
            admit(
                &mut hub,
                "edit-secret",
                t0,
                t0 + timeout + Duration::from_millis(1)
            )
            .err(),
            Some(DirectAdmitError::HandshakeTimeout)
        );
        assert_eq!(
            admit(&mut hub, "nope", t0, t0).err(),
            Some(DirectAdmitError::Unauthorized)
        );
        assert_eq!(
            admit(&mut hub, "host-secret", t0, t0).err(),
            Some(DirectAdmitError::HostRoleNotAllowed)
        );

        // Primeiro frame que não é ClientHello (ex.: SyncStep1) é recusado.
        let key = RoomKey::from_bytes([7; 32]);
        let nonces = NonceGenerator::from_parts([6; 8], 0);
        let step1 = encode_data_frame(
            FRAME_SYNC_STEP1,
            ROOM,
            &CollabDoc::with_client_id(2).encode_sync_step1(),
            Some(&key),
            &nonces,
        )
        .expect("step1");
        assert_eq!(
            hub.admit_direct_link(
                &step1,
                &direct_tokens(),
                t0,
                t0,
                TestSink::new(0),
                TestSink::new(16)
            )
            .err(),
            Some(DirectAdmitError::Unauthorized)
        );
        assert_eq!(hub.peers().len(), 1, "só o Viewer válido entrou");
    }

    #[test]
    fn direct_link_viewer_policy_matches_websocket() {
        let t0 = Instant::now();
        let mut hub = dual_host_hub(t0);
        let key = RoomKey::from_bytes([7; 32]);
        let nonces = NonceGenerator::from_parts([8; 8], 0);
        let viewer = admit(&mut hub, "view-secret", t0, t0)
            .expect("viewer")
            .reply
            .peer_info
            .peer_id;
        hub.peers
            .get_mut(&viewer)
            .expect("v")
            .rtc_writer
            .as_mut()
            .expect("rtc")
            .drain_binary();

        let doc = CollabDoc::with_client_id(3);
        let update = encode_data_frame(
            FRAME_SYNC_UPDATE,
            ROOM,
            &doc.apply_text_patch(0, 0, "x", ORIGIN_LOCAL),
            Some(&key),
            &nonces,
        )
        .expect("update");
        assert!(hub.inbound_rtc_frame(&viewer, &update, t0).is_empty());
        assert_eq!(
            hub.doc().expect("doc").dbml_text(),
            "Table users {\n  id int [pk]\n}\n"
        );
    }

    #[test]
    fn direct_link_queue_overflow_or_detach_removes_peer_without_ws_fallback() {
        let t0 = Instant::now();
        let mut hub = dual_host_hub(t0);
        let other = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Editor, "Ana"),
                TestSink::new(16),
                t0,
            )
            .expect("other")
            .reply
            .peer_info
            .peer_id;

        // Detach explícito (DC fechou): remove o peer e avisa os demais.
        let gone = admit(&mut hub, "edit-secret", t0, t0)
            .expect("gone")
            .reply
            .peer_info
            .peer_id;
        hub.peers
            .get_mut(&other)
            .expect("o")
            .ws_writer
            .drain_binary();
        let evs = hub.detach_rtc_writer(&gone, REASON_RTC_CLOSED, t0);
        assert!(
            evs.iter()
                .any(|e| matches!(e, HubEvent::CloseRtcLink { peer_id, .. } if peer_id == &gone))
        );
        assert!(
            !evs.iter()
                .any(|e| matches!(e, HubEvent::SendFallbackSyncStep1 { .. }))
        );
        assert!(!hub.peers().contains_key(&gone));
        assert_eq!(
            hub.peers
                .get_mut(&other)
                .expect("o")
                .ws_writer
                .drain_binary()
                .len(),
            1
        );

        // Fila do DC cheia: remove o peer como consumidor lento, sem `CloseRtcLink`.
        let full = hub
            .admit_direct_link(
                &hello_frame("edit-secret"),
                &direct_tokens(),
                t0,
                t0,
                TestSink::new(0),
                TestSink::new(1),
            )
            .expect("full")
            .reply
            .peer_info
            .peer_id;
        let join = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Viewer, "V1"),
                TestSink::new(16),
                t0,
            )
            .expect("v1");
        let join2 = hub
            .join_peer(
                &JoinRequest::new(PeerRole::Viewer, "V2"),
                TestSink::new(16),
                t0,
            )
            .expect("v2");
        let all: Vec<_> = join.events.iter().chain(join2.events.iter()).collect();
        assert!(all.iter().any(|e| matches!(e, HubEvent::CloseSlowPeer { peer_id, rtc_writer: Some(_), .. } if peer_id == &full)));
        assert!(
            !all.iter()
                .any(|e| matches!(e, HubEvent::CloseRtcLink { .. }))
        );
        assert!(!hub.peers().contains_key(&full));
    }
}
