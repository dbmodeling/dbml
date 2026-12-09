//! Wire protocol types, first-message auth, awareness validation, invite links, and frame codecs.

use serde::{Deserialize, Serialize};
use yrs::sync::SyncMessage;
use yrs::updates::decoder::Decode as _;

use crate::constants::{
    DEFAULT_DISPLAY_NAME, FORWARDED_HEADER_LEN, FRAME_AWARENESS, FRAME_CHUNK, FRAME_CONTROL,
    FRAME_ENCRYPTED_FLAG, FRAME_FORWARDED, FRAME_ROUTED, FRAME_SIGNAL, FRAME_SYNC_STEP1,
    FRAME_SYNC_UPDATE, HASH_PARAM_HOST_KEY, HASH_PARAM_KEY, HASH_PARAM_OFFER, HASH_PARAM_OFFER_SIG,
    HASH_PARAM_RELAY, HASH_PARAM_ROOM, HASH_PARAM_TOKEN, MAX_AWARENESS_FRAME_BYTES,
    MAX_CAPABILITIES, MAX_CAPABILITY_BYTES, MAX_CONTROL_FRAME_BYTES, MAX_DISPLAY_NAME_BYTES,
    MAX_FORWARDED_FRAME_BYTES, MAX_ROUTED_FRAME_BYTES, MAX_ROUTED_PEER_ID_BYTES,
    MAX_SIGNAL_FRAME_BYTES, MAX_SYNC_FRAME_BYTES, PEER_COLORS, ROUTED_HEADER_LEN,
};
use crate::crypto::{NonceGenerator, RoomKey};
use crate::error::CollabError;
use crate::signal::{HostPublicKey, SignalMessage, decode_signal_frame};

/// Permission level assigned to a room participant based on the presented bearer token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerRole {
    /// Room owner; seeds the initial CRDT state and persists debounced atomic writes to disk.
    Host,
    /// Full collaborative participant allowed to edit DBML and layout.
    Editor,
    /// Read-only participant allowed to sync, navigate, follow, and broadcast presence only.
    Viewer,
}

impl PeerRole {
    /// Returns `true` when the role is allowed to mutate the shared CRDT document.
    #[must_use]
    pub const fn can_edit(self) -> bool {
        matches!(self, Self::Host | Self::Editor)
    }
}

/// World-space cursor coordinate reported by a peer.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PeerCursor {
    /// Horizontal world-space coordinate.
    pub x: f64,
    /// Vertical world-space coordinate.
    pub y: f64,
}

impl PeerCursor {
    /// Ensures both coordinates are finite numbers.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::NonFiniteCoordinate`] if either coordinate is `NaN` or infinite.
    pub fn validate(self) -> Result<(), CollabError> {
        if !self.x.is_finite() || !self.y.is_finite() {
            return Err(CollabError::NonFiniteCoordinate("cursor"));
        }
        Ok(())
    }
}

/// Canvas camera viewport reported by a peer for Follow Camera mode.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PeerViewport {
    /// Horizontal pan offset in screen pixels.
    pub pan_x: f64,
    /// Vertical pan offset in screen pixels.
    pub pan_y: f64,
    /// Zoom factor (must be finite and strictly positive).
    pub zoom: f64,
}

impl PeerViewport {
    /// Ensures all viewport numbers are finite and `zoom > 0.0`.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::NonFiniteCoordinate`] if any component is invalid.
    pub fn validate(self) -> Result<(), CollabError> {
        if !self.pan_x.is_finite()
            || !self.pan_y.is_finite()
            || !self.zoom.is_finite()
            || self.zoom <= 0.0
        {
            return Err(CollabError::NonFiniteCoordinate("viewport"));
        }
        Ok(())
    }
}

/// Ephemeral presence packet broadcast over `FRAME_AWARENESS` (never persisted to disk).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeerAwareness {
    /// Unique identifier assigned to the peer by the room server.
    pub peer_id: String,
    /// Clamped display name shown on cursors and table halos.
    pub display_name: String,
    /// Assigned hex color from [`PEER_COLORS`].
    pub color: String,
    /// Role of the peer.
    pub role: PeerRole,
    /// Strictly increasing per-peer sequence number for anti-replay protection.
    pub seq: u64,
    /// Current world-space cursor position, if inside the canvas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<PeerCursor>,
    /// Table currently selected by this peer, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_table: Option<String>,
    /// Table currently being dragged by this peer, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dragging_table: Option<String>,
    /// Current camera viewport for Follow Mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewport: Option<PeerViewport>,
}

impl PeerAwareness {
    /// Validates cursor and viewport coordinates and rejects non-finite values.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::NonFiniteCoordinate`] if any numeric field is invalid.
    pub fn validate(&self) -> Result<(), CollabError> {
        if let Some(cursor) = self.cursor {
            cursor.validate()?;
        }
        if let Some(viewport) = self.viewport {
            viewport.validate()?;
        }
        Ok(())
    }
}

/// Summary metadata about a connected participant exchanged in `ControlMessage`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerInfo {
    /// Unique server-assigned peer identifier.
    pub peer_id: String,
    /// Display name (clamped to `MAX_DISPLAY_NAME_BYTES`).
    pub display_name: String,
    /// Assigned hex color from [`PEER_COLORS`].
    pub color: String,
    /// Peer role (`Host`, `Editor`, or `Viewer`).
    pub role: PeerRole,
    /// Optional advertised capability tokens (e.g., `["p2p-v1"]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<String>,
}

impl PeerInfo {
    /// Returns `true` when this peer advertises `capability`.
    #[must_use]
    pub fn has_capability(&self, capability: &str) -> bool {
        self.capabilities.iter().any(|c| c == capability)
    }
}

/// Active data-plane transport path signaled by [`ControlMessage::TransportSwitched`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportVia {
    /// Direct WebRTC `DataChannel` transport.
    Rtc,
    /// WebSocket transport (initial default or fallback).
    Ws,
}

/// Unencrypted control plane messages sent on `FRAME_CONTROL` (`0x02`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlMessage {
    /// Mandatory first message sent by every client immediately after WS upgrade.
    ClientHello {
        /// Wire protocol version (`PROTOCOL_VERSION`).
        protocol_version: u16,
        /// Role-scoped bearer token (never sent in URL query strings).
        token: String,
        /// Human-readable display name.
        display_name: String,
        /// Optional supported capability tokens (omitted when empty for backwards compatibility).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        capabilities: Vec<String>,
    },
    /// Server acknowledgement after successful `ClientHello` authentication.
    Welcome {
        /// Server-assigned unique identifier for this connection.
        peer_id: String,
        /// Granted permission role.
        role: PeerRole,
        /// Assigned palette color.
        color: String,
        /// Room identifier.
        room_id: String,
        /// Snapshot of currently connected peers.
        peers: Vec<PeerInfo>,
        /// Whether the room Host is currently connected.
        host_connected: bool,
    },
    /// Notification that a new peer joined the room.
    PeerJoined {
        /// Metadata of the newly joined peer.
        peer: PeerInfo,
    },
    /// Notification that a peer disconnected from the room.
    PeerLeft {
        /// Identifier of the departing peer.
        peer_id: String,
    },
    /// Relay notification that the Host disconnected (disk persistence paused).
    HostDisconnected,
    /// Relay notification that the Host reconnected.
    HostReconnected,
    /// Notification that a peer switched its active data-plane transport (`"rtc"` or `"ws"`).
    TransportSwitched {
        /// Active data-plane transport.
        via: TransportVia,
    },
    /// Notification that the Host intentionally closed the room (halts auto-reconnect).
    RoomClosed {
        /// Human-readable closure reason.
        reason: String,
    },
    /// Protocol or authorization error sent prior to closing the connection.
    Error {
        /// Machine-readable error code.
        code: String,
        /// Human-readable message.
        message: String,
    },
}

/// Decoded wire frame produced by [`decode_frame`].
#[derive(Debug, Clone, PartialEq)]
pub enum DecodedFrame {
    /// Raw `lib0` Yjs `SyncMessage::SyncStep1` payload (validated).
    SyncStep1(Vec<u8>),
    /// Raw `lib0` Yjs `SyncMessage::SyncStep2` or `SyncMessage::Update` payload (validated).
    SyncUpdate(Vec<u8>),
    /// Validated `PeerAwareness` presence packet.
    Awareness(PeerAwareness),
    /// Unencrypted `ControlMessage` packet.
    Control(ControlMessage),
    /// Decrypted and validated WebRTC [`SignalMessage`] packet (`0x85`).
    Signal(SignalMessage),
}

/// Parsed `#room=<id>&t=<token>&k=<key>[&relay=<url>][&h=<host_pubkey>][&o=<offer>&os=<sig>]` invite link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteLink {
    /// Base HTTP(S) or WS(S) origin (empty if parsed from a bare `#room=...` fragment).
    pub base_url: String,
    /// Room identifier.
    pub room_id: String,
    /// Role-scoped bearer token.
    pub token: String,
    /// Optional URL-safe Base64 256-bit E2EE key.
    pub key: Option<String>,
    /// Optional external relay WebSocket URL.
    pub relay: Option<String>,
    /// Optional unpadded base64url compressed P-256 Host public key (`#h=`) for P2P answer authentication.
    pub host_key: Option<String>,
    /// Offer compacto cifrado da sala direta sem servidor (`#o=`, base64url).
    pub offer: Option<String>,
    /// Assinatura ECDSA P-256 do Host sobre o offer direto (`#os=`, base64url).
    pub offer_sig: Option<String>,
}

impl InviteLink {
    /// Formats the invite link with all secrets strictly in the `#hash` fragment.
    #[must_use]
    pub fn to_url(&self) -> String {
        let mut frag = format!(
            "{HASH_PARAM_ROOM}={}&{HASH_PARAM_TOKEN}={}",
            self.room_id, self.token
        );
        if let Some(key) = &self.key
            && !key.is_empty()
        {
            frag.push('&');
            frag.push_str(HASH_PARAM_KEY);
            frag.push('=');
            frag.push_str(key);
        }
        if let Some(relay) = &self.relay
            && !relay.is_empty()
        {
            frag.push('&');
            frag.push_str(HASH_PARAM_RELAY);
            frag.push('=');
            frag.push_str(&percent_encode_param(relay));
        }
        if let Some(host_key) = &self.host_key
            && !host_key.is_empty()
        {
            frag.push('&');
            frag.push_str(HASH_PARAM_HOST_KEY);
            frag.push('=');
            frag.push_str(host_key);
        }
        if let Some(offer) = &self.offer
            && !offer.is_empty()
        {
            frag.push('&');
            frag.push_str(HASH_PARAM_OFFER);
            frag.push('=');
            frag.push_str(offer);
        }
        if let Some(sig) = &self.offer_sig
            && !sig.is_empty()
        {
            frag.push('&');
            frag.push_str(HASH_PARAM_OFFER_SIG);
            frag.push('=');
            frag.push_str(sig);
        }
        if self.base_url.is_empty() {
            format!("#{frag}")
        } else {
            format!("{}#{frag}", self.base_url.trim_end_matches('/'))
        }
    }

    /// Parses a full URL (`http://host:3000/#room=...`) or bare `#room=...` fragment.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::InvalidInviteLink`] if `room`, `t` or `k` is missing,
    /// [`CollabError::InvalidKey`] if `k` is not a valid 256-bit base64url key, and
    /// [`CollabError::InvalidHostKey`] if an optional `h` parameter is malformed.
    pub fn parse(input: &str) -> Result<Self, CollabError> {
        let trimmed = input.trim();
        let (base_url, fragment) = match trimmed.split_once('#') {
            Some((base, frag)) => (base.to_string(), frag),
            None => (String::new(), trimmed),
        };

        let mut room_id = None;
        let mut token = None;
        let mut key = None;
        let mut relay = None;
        let mut host_key = None;
        let mut offer = None;
        let mut offer_sig = None;

        for pair in fragment.split('&').filter(|p| !p.is_empty()) {
            let Some((k, v)) = pair.split_once('=') else {
                continue;
            };
            match k {
                HASH_PARAM_ROOM => room_id = Some(v.to_string()),
                HASH_PARAM_TOKEN => token = Some(v.to_string()),
                HASH_PARAM_KEY => key = Some(v.to_string()),
                HASH_PARAM_RELAY => relay = Some(percent_decode_param(v)),
                HASH_PARAM_HOST_KEY => host_key = Some(v.to_string()),
                HASH_PARAM_OFFER => offer = Some(v.to_string()),
                HASH_PARAM_OFFER_SIG => offer_sig = Some(v.to_string()),
                _ => {}
            }
        }

        let room_id = room_id
            .filter(|s| !s.is_empty())
            .ok_or_else(|| CollabError::InvalidInviteLink("missing 'room' parameter".into()))?;
        let token = token
            .filter(|s| !s.is_empty())
            .ok_or_else(|| CollabError::InvalidInviteLink("missing 't' token parameter".into()))?;

        // Sem `k` não há E2EE: o cliente recusa entrar em vez de falar em texto claro.
        let key = key.filter(|s| !s.is_empty()).ok_or_else(|| {
            CollabError::InvalidInviteLink("missing 'k' encryption key parameter".into())
        })?;
        RoomKey::from_base64url(&key)?;
        let key = Some(key);

        let host_key = match host_key
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            Some(h) => {
                HostPublicKey::from_base64url(&h)?;
                Some(h)
            }
            None => None,
        };

        Ok(Self {
            base_url,
            room_id,
            token,
            key,
            relay,
            host_key,
            offer: offer
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            offer_sig: offer_sig
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
        })
    }

    /// Parses and returns the pinned Host ECDSA P-256 public key (`#h=`), if present.
    ///
    /// # Errors
    ///
    /// Returns [`CollabError::InvalidHostKey`] if `host_key` is present but malformed.
    pub fn host_public_key(&self) -> Result<Option<HostPublicKey>, CollabError> {
        self.host_key
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(HostPublicKey::from_base64url)
            .transpose()
    }
}

fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Clamps `name` to at most [`MAX_DISPLAY_NAME_BYTES`] UTF-8 bytes without splitting characters.
#[must_use]
pub fn clamp_display_name(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return DEFAULT_DISPLAY_NAME.to_string();
    }
    truncate_utf8(trimmed, MAX_DISPLAY_NAME_BYTES).to_string()
}

/// Sanitizes, truncates, and deduplicates peer capability strings against
/// [`MAX_CAPABILITIES`] and [`MAX_CAPABILITY_BYTES`].
#[must_use]
pub fn sanitize_capabilities(caps: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(caps.len().min(MAX_CAPABILITIES));
    for raw in caps {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let capped = truncate_utf8(trimmed, MAX_CAPABILITY_BYTES);
        if capped.is_empty() || out.iter().any(|existing: &String| existing == capped) {
            continue;
        }
        out.push(capped.to_string());
        if out.len() >= MAX_CAPABILITIES {
            break;
        }
    }
    out
}

/// Picks a deterministic peer color from [`PEER_COLORS`] given an index.
#[must_use]
pub const fn peer_color_for_index(index: usize) -> &'static str {
    PEER_COLORS[index % PEER_COLORS.len()]
}

/// Returns the maximum permitted wire size for a given raw frame tag.
///
/// # Errors
///
/// Returns [`CollabError::InvalidFrameTag`] for unknown tags.
pub const fn max_bytes_for_tag(raw_tag: u8) -> Result<usize, CollabError> {
    match raw_tag {
        FRAME_SYNC_STEP1 | FRAME_SYNC_UPDATE => Ok(MAX_SYNC_FRAME_BYTES),
        FRAME_AWARENESS => Ok(MAX_AWARENESS_FRAME_BYTES),
        FRAME_CONTROL => Ok(MAX_CONTROL_FRAME_BYTES),
        FRAME_ROUTED => Ok(MAX_ROUTED_FRAME_BYTES),
        FRAME_SIGNAL => Ok(MAX_SIGNAL_FRAME_BYTES),
        FRAME_FORWARDED => Ok(MAX_FORWARDED_FRAME_BYTES),
        _ => Err(CollabError::InvalidFrameTag(raw_tag)),
    }
}

/// Encodes a `ControlMessage` into an unencrypted `FRAME_CONTROL` wire frame.
///
/// # Errors
///
/// Returns [`CollabError::Serialization`] or [`CollabError::FrameTooLarge`].
pub fn encode_control_frame(msg: &ControlMessage) -> Result<Vec<u8>, CollabError> {
    let payload = serde_json::to_vec(msg)?;
    let total = 1 + payload.len();
    if total > MAX_CONTROL_FRAME_BYTES {
        return Err(CollabError::FrameTooLarge {
            actual: total,
            max: MAX_CONTROL_FRAME_BYTES,
        });
    }
    let mut frame = Vec::with_capacity(total);
    frame.push(FRAME_CONTROL);
    frame.extend_from_slice(&payload);
    Ok(frame)
}

/// Encodes a `FRAME_SYNC_STEP1`, `FRAME_SYNC_UPDATE`, `FRAME_AWARENESS`, or `FRAME_SIGNAL` frame.
///
/// Encrypts with `AES-256-GCM` when `key` is `Some`. `FRAME_SIGNAL` requires `key` to be `Some`.
///
/// # Errors
///
/// Returns an error if the tag is invalid, `FRAME_SIGNAL` lacks a key, the payload exceeds size
/// limits, or encryption fails.
pub fn encode_data_frame(
    raw_tag: u8,
    room_id: &str,
    payload: &[u8],
    key: Option<&RoomKey>,
    nonces: &NonceGenerator,
) -> Result<Vec<u8>, CollabError> {
    let max_bytes = max_bytes_for_tag(raw_tag)?;
    if let Some(room_key) = key {
        let frame = room_key.encrypt_frame(raw_tag, room_id, payload, nonces.next_nonce()?)?;
        if frame.len() > max_bytes {
            return Err(CollabError::FrameTooLarge {
                actual: frame.len(),
                max: max_bytes,
            });
        }
        Ok(frame)
    } else {
        if raw_tag == FRAME_SIGNAL {
            return Err(CollabError::UnencryptedFrameRejected(raw_tag));
        }
        let total = 1 + payload.len();
        if total > max_bytes {
            return Err(CollabError::FrameTooLarge {
                actual: total,
                max: max_bytes,
            });
        }
        let mut frame = Vec::with_capacity(total);
        frame.push(raw_tag);
        frame.extend_from_slice(payload);
        Ok(frame)
    }
}

/// Encodes a validated [`PeerAwareness`] packet into a `FRAME_AWARENESS` wire frame.
///
/// # Errors
///
/// Returns an error if coordinates are non-finite, JSON serialization fails, or encryption fails.
pub fn encode_awareness_frame(
    awareness: &PeerAwareness,
    room_id: &str,
    key: Option<&RoomKey>,
    nonces: &NonceGenerator,
) -> Result<Vec<u8>, CollabError> {
    awareness.validate()?;
    let payload = serde_json::to_vec(awareness)?;
    encode_data_frame(FRAME_AWARENESS, room_id, &payload, key, nonces)
}

/// Decodes and validates a wire frame, enforcing size caps, E2EE downgrade protection,
/// and strict `SyncStep1` vs `SyncStep2`/`Update` tag separation.
///
/// # Errors
///
/// Returns [`CollabError`] on malformed, oversized, tampered, downgraded, or mis-tagged frames.
pub fn decode_frame(
    frame: &[u8],
    room_id: &str,
    key: Option<&RoomKey>,
) -> Result<DecodedFrame, CollabError> {
    if frame.is_empty() {
        return Err(CollabError::InvalidFrameLength(0));
    }
    let header = frame[0];
    let is_encrypted = (header & FRAME_ENCRYPTED_FLAG) != 0;
    let raw_tag = header & !FRAME_ENCRYPTED_FLAG;
    // Envelopes roteados/encaminhados e fragmentos RTC são tratados por decodificadores dedicados.
    if matches!(raw_tag, FRAME_ROUTED | FRAME_FORWARDED | FRAME_CHUNK) {
        return Err(CollabError::InvalidFrameTag(header));
    }

    let max_bytes = max_bytes_for_tag(raw_tag)?;
    if frame.len() > max_bytes {
        return Err(CollabError::FrameTooLarge {
            actual: frame.len(),
            max: max_bytes,
        });
    }

    if raw_tag == FRAME_CONTROL {
        if is_encrypted {
            return Err(CollabError::InvalidFrameTag(header));
        }
        let msg: ControlMessage = serde_json::from_slice(&frame[1..])?;
        return Ok(DecodedFrame::Control(msg));
    }

    if raw_tag == FRAME_SIGNAL {
        if !is_encrypted {
            return Err(CollabError::UnencryptedFrameRejected(header));
        }
        let Some(room_key) = key else {
            return Err(CollabError::UnexpectedEncryptedFrame(header));
        };
        return Ok(DecodedFrame::Signal(decode_signal_frame(
            frame, room_id, room_key,
        )?));
    }

    let payload = unwrap_data_payload(frame, room_id, header, is_encrypted, key)?;
    parse_data_payload(raw_tag, payload)
}

/// Envelopa `inner` (frame completo, já cifrado se houver E2EE) num `FRAME_ROUTED`.
///
/// Layout: `[FRAME_ROUTED][u8 len][peer_id UTF-8][inner]`.
///
/// # Errors
///
/// Retorna [`CollabError::InvalidRoutedFrame`] se o `peer_id` for vazio ou maior que
/// [`MAX_ROUTED_PEER_ID_BYTES`], ou se `inner` for vazio, controle ou outro envelope; e
/// [`CollabError::FrameTooLarge`] se `inner` exceder o limite da sua tag.
pub fn encode_routed_frame(peer_id: &str, inner: &[u8]) -> Result<Vec<u8>, CollabError> {
    validate_routed_inner(inner)?;
    encode_peer_envelope(
        FRAME_ROUTED,
        ROUTED_HEADER_LEN,
        peer_id,
        inner,
        CollabError::InvalidRoutedFrame,
    )
}

/// Desembrulha um envelope `FRAME_ROUTED`, devolvendo `(peer_id, frame interno)`.
///
/// # Errors
///
/// Retorna [`CollabError`] se o envelope estiver malformado, exceder
/// [`MAX_ROUTED_FRAME_BYTES`] ou carregar um frame interno proibido.
pub fn decode_routed_frame(frame: &[u8]) -> Result<(String, &[u8]), CollabError> {
    let (peer_id, inner) = decode_peer_envelope(
        FRAME_ROUTED,
        MAX_ROUTED_FRAME_BYTES,
        frame,
        CollabError::InvalidRoutedFrame,
    )?;
    validate_routed_inner(inner)?;
    Ok((peer_id, inner))
}

/// Wraps `inner` (a sync or awareness frame forwarded by the Host) into `FRAME_FORWARDED` (`0x07`).
///
/// Layout: `[FRAME_FORWARDED][u8 len][origin_peer_id UTF-8][inner]`.
///
/// # Errors
///
/// Returns [`CollabError::InvalidForwardedFrame`] if `origin_peer_id` is invalid or `inner`
/// carries a disallowed frame tag, and [`CollabError::FrameTooLarge`] if `inner` exceeds its cap.
pub fn encode_forwarded_frame(origin_peer_id: &str, inner: &[u8]) -> Result<Vec<u8>, CollabError> {
    validate_forwarded_inner(inner)?;
    encode_peer_envelope(
        FRAME_FORWARDED,
        FORWARDED_HEADER_LEN,
        origin_peer_id,
        inner,
        CollabError::InvalidForwardedFrame,
    )
}

/// Unwraps a `FRAME_FORWARDED` (`0x07`) envelope into `(origin_peer_id, inner_frame)`.
///
/// # Errors
///
/// Returns [`CollabError`] if the envelope is truncated, encrypted (`0x87`), oversized, or
/// contains invalid UTF-8 or a forbidden inner frame tag.
pub fn decode_forwarded_frame(frame: &[u8]) -> Result<(String, &[u8]), CollabError> {
    let (origin_peer_id, inner) = decode_peer_envelope(
        FRAME_FORWARDED,
        MAX_FORWARDED_FRAME_BYTES,
        frame,
        CollabError::InvalidForwardedFrame,
    )?;
    validate_forwarded_inner(inner)?;
    Ok((origin_peer_id, inner))
}

fn encode_peer_envelope(
    envelope_tag: u8,
    header_len: usize,
    peer_id: &str,
    inner: &[u8],
    make_err: fn(&'static str) -> CollabError,
) -> Result<Vec<u8>, CollabError> {
    let id_len = validate_envelope_peer_id(peer_id.as_bytes(), make_err)?;
    let mut frame = Vec::with_capacity(header_len + peer_id.len() + inner.len());
    frame.push(envelope_tag);
    frame.push(id_len);
    frame.extend_from_slice(peer_id.as_bytes());
    frame.extend_from_slice(inner);
    Ok(frame)
}

fn decode_peer_envelope(
    expected_tag: u8,
    max_frame_bytes: usize,
    frame: &[u8],
    make_err: fn(&'static str) -> CollabError,
) -> Result<(String, &[u8]), CollabError> {
    if frame.len() > max_frame_bytes {
        return Err(CollabError::FrameTooLarge {
            actual: frame.len(),
            max: max_frame_bytes,
        });
    }
    let (&tag, rest) = frame
        .split_first()
        .ok_or(CollabError::InvalidFrameLength(0))?;
    if tag != expected_tag {
        return Err(CollabError::InvalidFrameTag(tag));
    }
    let (&id_len, rest) = rest
        .split_first()
        .ok_or(CollabError::InvalidFrameLength(frame.len()))?;
    let id_len = usize::from(id_len);
    if rest.len() < id_len {
        return Err(CollabError::InvalidFrameLength(frame.len()));
    }
    let (id_bytes, inner) = rest.split_at(id_len);
    validate_envelope_peer_id(id_bytes, make_err)?;
    let peer_id =
        std::str::from_utf8(id_bytes).map_err(|_| make_err("peer_id is not valid UTF-8"))?;
    Ok((peer_id.to_string(), inner))
}

fn validate_envelope_peer_id(
    id: &[u8],
    make_err: fn(&'static str) -> CollabError,
) -> Result<u8, CollabError> {
    if id.is_empty() || id.len() > MAX_ROUTED_PEER_ID_BYTES {
        return Err(make_err("peer_id length out of range"));
    }
    u8::try_from(id.len()).map_err(|_| make_err("peer_id too long"))
}

fn validate_routed_inner(inner: &[u8]) -> Result<(), CollabError> {
    let &header = inner
        .first()
        .ok_or(CollabError::InvalidRoutedFrame("missing inner frame"))?;
    let is_encrypted = (header & FRAME_ENCRYPTED_FLAG) != 0;
    let raw_tag = header & !FRAME_ENCRYPTED_FLAG;
    if matches!(raw_tag, FRAME_ROUTED | FRAME_CONTROL | FRAME_CHUNK) {
        return Err(CollabError::InvalidRoutedFrame("forbidden inner frame tag"));
    }
    if raw_tag == FRAME_SIGNAL && !is_encrypted {
        return Err(CollabError::UnencryptedFrameRejected(header));
    }
    if raw_tag == FRAME_FORWARDED {
        if is_encrypted {
            return Err(CollabError::InvalidFrameTag(header));
        }
        decode_forwarded_frame(inner)?;
        return Ok(());
    }
    let max_bytes = max_bytes_for_tag(raw_tag)?;
    if inner.len() > max_bytes {
        return Err(CollabError::FrameTooLarge {
            actual: inner.len(),
            max: max_bytes,
        });
    }
    Ok(())
}

fn validate_forwarded_inner(inner: &[u8]) -> Result<(), CollabError> {
    let &header = inner
        .first()
        .ok_or(CollabError::InvalidForwardedFrame("missing inner frame"))?;
    let raw_tag = header & !FRAME_ENCRYPTED_FLAG;
    if !matches!(
        raw_tag,
        FRAME_SYNC_STEP1 | FRAME_SYNC_UPDATE | FRAME_AWARENESS
    ) {
        return Err(CollabError::InvalidForwardedFrame(
            "forbidden inner frame tag",
        ));
    }
    let max_bytes = max_bytes_for_tag(raw_tag)?;
    if inner.len() > max_bytes {
        return Err(CollabError::FrameTooLarge {
            actual: inner.len(),
            max: max_bytes,
        });
    }
    Ok(())
}

fn unwrap_data_payload(
    frame: &[u8],
    room_id: &str,
    header: u8,
    is_encrypted: bool,
    key: Option<&RoomKey>,
) -> Result<Vec<u8>, CollabError> {
    match (key, is_encrypted) {
        (Some(room_key), true) => {
            let (_, plaintext) = room_key.decrypt_frame(frame, room_id)?;
            Ok(plaintext)
        }
        (Some(_), false) => Err(CollabError::UnencryptedFrameRejected(header)),
        (None, true) => Err(CollabError::UnexpectedEncryptedFrame(header)),
        (None, false) => Ok(frame[1..].to_vec()),
    }
}

fn parse_data_payload(raw_tag: u8, payload: Vec<u8>) -> Result<DecodedFrame, CollabError> {
    match raw_tag {
        FRAME_SYNC_STEP1 => {
            let msg = SyncMessage::decode_v1(&payload)
                .map_err(|e| CollabError::YrsDecode(e.to_string()))?;
            if !matches!(msg, SyncMessage::SyncStep1(_)) {
                return Err(CollabError::UnexpectedSyncMessage(FRAME_SYNC_STEP1));
            }
            Ok(DecodedFrame::SyncStep1(payload))
        }
        FRAME_SYNC_UPDATE => {
            let msg = SyncMessage::decode_v1(&payload)
                .map_err(|e| CollabError::YrsDecode(e.to_string()))?;
            if !matches!(msg, SyncMessage::SyncStep2(_) | SyncMessage::Update(_)) {
                return Err(CollabError::UnexpectedSyncMessage(FRAME_SYNC_UPDATE));
            }
            Ok(DecodedFrame::SyncUpdate(payload))
        }
        FRAME_AWARENESS => {
            let awareness: PeerAwareness = serde_json::from_slice(&payload)?;
            awareness.validate()?;
            Ok(DecodedFrame::Awareness(awareness))
        }
        _ => Err(CollabError::InvalidFrameTag(raw_tag)),
    }
}

fn percent_encode_param(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        let safe = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if safe {
            out.push(char::from(byte));
        } else {
            use std::fmt::Write as _;
            let _ = write!(&mut out, "%{byte:02X}");
        }
    }
    out
}

fn percent_decode_param(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

const fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
