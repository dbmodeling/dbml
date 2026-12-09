//! Wire protocol types, first-message auth, awareness validation, invite links, and frame codecs.

use serde::{Deserialize, Serialize};
use yrs::sync::SyncMessage;
use yrs::updates::decoder::Decode as _;

use crate::constants::{
    FRAME_AWARENESS, FRAME_CONTROL, FRAME_ENCRYPTED_FLAG, FRAME_ROUTED, FRAME_SYNC_STEP1,
    FRAME_SYNC_UPDATE, HASH_PARAM_KEY, HASH_PARAM_RELAY, HASH_PARAM_ROOM, HASH_PARAM_TOKEN,
    MAX_AWARENESS_FRAME_BYTES, MAX_CONTROL_FRAME_BYTES, MAX_DISPLAY_NAME_BYTES,
    MAX_ROUTED_FRAME_BYTES, MAX_ROUTED_PEER_ID_BYTES, MAX_SYNC_FRAME_BYTES, PEER_COLORS,
    ROUTED_HEADER_LEN,
};
use crate::crypto::{NonceGenerator, RoomKey};
use crate::error::CollabError;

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
}

/// Parsed `#room=<id>&t=<token>&k=<key>[&relay=<url>]` invite link.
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
    /// Returns [`CollabError::InvalidInviteLink`] if `room`, `t` or `k` is missing, and
    /// [`CollabError::InvalidKey`] if `k` is not a valid 256-bit base64url key.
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

        for pair in fragment.split('&').filter(|p| !p.is_empty()) {
            let Some((k, v)) = pair.split_once('=') else {
                continue;
            };
            match k {
                HASH_PARAM_ROOM => room_id = Some(v.to_string()),
                HASH_PARAM_TOKEN => token = Some(v.to_string()),
                HASH_PARAM_KEY => key = Some(v.to_string()),
                HASH_PARAM_RELAY => relay = Some(percent_decode_param(v)),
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

        Ok(Self {
            base_url,
            room_id,
            token,
            key,
            relay,
        })
    }
}

/// Clamps `name` to at most [`MAX_DISPLAY_NAME_BYTES`] UTF-8 bytes without splitting characters.
#[must_use]
pub fn clamp_display_name(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return "Anonymous".to_string();
    }
    if trimmed.len() <= MAX_DISPLAY_NAME_BYTES {
        return trimmed.to_string();
    }
    let mut end = MAX_DISPLAY_NAME_BYTES;
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    trimmed[..end].to_string()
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

/// Encodes a `FRAME_SYNC_STEP1`, `FRAME_SYNC_UPDATE`, or `FRAME_AWARENESS` frame.
///
/// Encrypts with `AES-256-GCM` when `key` is `Some`.
///
/// # Errors
///
/// Returns an error if the tag is invalid, the payload exceeds size limits, or encryption fails.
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
    // Envelopes roteados são desembrulhados por `decode_routed_frame` antes de chegar aqui.
    if raw_tag == FRAME_ROUTED {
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
    let id_len = validate_routed_peer_id(peer_id.as_bytes())?;
    validate_routed_inner(inner)?;
    let mut frame = Vec::with_capacity(ROUTED_HEADER_LEN + peer_id.len() + inner.len());
    frame.push(FRAME_ROUTED);
    frame.push(id_len);
    frame.extend_from_slice(peer_id.as_bytes());
    frame.extend_from_slice(inner);
    Ok(frame)
}

/// Desembrulha um envelope `FRAME_ROUTED`, devolvendo `(peer_id, frame interno)`.
///
/// # Errors
///
/// Retorna [`CollabError`] se o envelope estiver malformado, exceder
/// [`MAX_ROUTED_FRAME_BYTES`] ou carregar um frame interno proibido.
pub fn decode_routed_frame(frame: &[u8]) -> Result<(String, &[u8]), CollabError> {
    if frame.len() > MAX_ROUTED_FRAME_BYTES {
        return Err(CollabError::FrameTooLarge {
            actual: frame.len(),
            max: MAX_ROUTED_FRAME_BYTES,
        });
    }
    let (&tag, rest) = frame
        .split_first()
        .ok_or(CollabError::InvalidFrameLength(0))?;
    if tag != FRAME_ROUTED {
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
    validate_routed_peer_id(id_bytes)?;
    let peer_id = std::str::from_utf8(id_bytes)
        .map_err(|_| CollabError::InvalidRoutedFrame("peer_id is not valid UTF-8"))?;
    validate_routed_inner(inner)?;
    Ok((peer_id.to_string(), inner))
}

fn validate_routed_peer_id(id: &[u8]) -> Result<u8, CollabError> {
    if id.is_empty() || id.len() > MAX_ROUTED_PEER_ID_BYTES {
        return Err(CollabError::InvalidRoutedFrame(
            "peer_id length out of range",
        ));
    }
    u8::try_from(id.len()).map_err(|_| CollabError::InvalidRoutedFrame("peer_id too long"))
}

fn validate_routed_inner(inner: &[u8]) -> Result<(), CollabError> {
    let &header = inner
        .first()
        .ok_or(CollabError::InvalidRoutedFrame("missing inner frame"))?;
    let raw_tag = header & !FRAME_ENCRYPTED_FLAG;
    if raw_tag == FRAME_ROUTED || raw_tag == FRAME_CONTROL {
        return Err(CollabError::InvalidRoutedFrame("forbidden inner frame tag"));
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
