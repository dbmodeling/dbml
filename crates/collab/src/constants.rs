//! Protocol constants, frame tags, `DoS` bounds, and shared identifiers for Live Collaborative Rooms.

/// Current wire protocol version validated during `ClientHello`.
pub const PROTOCOL_VERSION: u16 = 1;

// ---- Wire frame tags ----

/// Raw tag for Yjs `SyncMessage::SyncStep1` (state-vector request; allowed for all roles).
pub const FRAME_SYNC_STEP1: u8 = 0x00;
/// Raw tag for UTF-8 JSON `PeerAwareness` presence packets.
pub const FRAME_AWARENESS: u8 = 0x01;
/// Raw tag for unencrypted UTF-8 JSON `ControlMessage` packets.
pub const FRAME_CONTROL: u8 = 0x02;
/// Raw tag for Yjs `SyncMessage::SyncStep2` or `SyncMessage::Update` (Host & Editor only).
pub const FRAME_SYNC_UPDATE: u8 = 0x03;
/// Envelope de roteamento unicast: `[0x04][u8 len][peer_id UTF-8][frame interno completo]`.
///
/// Nunca leva [`FRAME_ENCRYPTED_FLAG`] (o frame interno já vem cifrado). Cliente→servidor o
/// `peer_id` é o DESTINO; servidor→cliente é a ORIGEM (o relay troca pelo id do remetente).
pub const FRAME_ROUTED: u8 = 0x04;
/// High-bit flag OR'd onto a raw frame tag to indicate `AES-256-GCM` encryption.
pub const FRAME_ENCRYPTED_FLAG: u8 = 0x80;

// ---- Cryptography sizes ----

/// AES-256 key length in bytes.
pub const ROOM_KEY_LEN: usize = 32;
/// AES-256-GCM nonce length in bytes (`[8B sal aleatório || 4B contador u32 BE]`).
pub const NONCE_LEN: usize = 12;
/// Sal aleatório por remetente (prefixo do nonce de 96 bits). 64 bits tornam colisão de sal entre
/// remetentes da mesma sala desprezível (paradoxo do aniversário), ao contrário dos 32 bits antigos.
pub const NONCE_SALT_LEN: usize = 8;
/// Contador monotônico big-endian (sufixo do nonce). Ao esgotar, o gerador sorteia sal novo.
pub const NONCE_COUNTER_LEN: usize = 4;
/// AES-GCM authentication tag size in bytes.
pub const AES_GCM_TAG_LEN: usize = 16;
/// Minimum encrypted frame size: 1B header + 12B nonce + 16B GCM tag.
pub const MIN_ENCRYPTED_FRAME_LEN: usize = 1 + NONCE_LEN + AES_GCM_TAG_LEN;
/// Cryptographic random token size in bytes (128 bits).
pub const TOKEN_BYTES_LEN: usize = 16;
/// Room identifier size in bytes (96 bits -> 16 base64url chars).
pub const ROOM_ID_BYTES_LEN: usize = 12;

// ---- DoS limits, backpressure & timeouts ----

/// Maximum milliseconds allowed for the initial `ClientHello` frame after WS upgrade.
pub const AUTH_HANDSHAKE_TIMEOUT_MS: u64 = 5_000;
/// Maximum permitted byte length of a `FRAME_SYNC_*` frame.
pub const MAX_SYNC_FRAME_BYTES: usize = 2 * 1024 * 1024;
/// Tamanho máximo em bytes UTF-8 do `peer_id` dentro de um envelope `FRAME_ROUTED`.
pub const MAX_ROUTED_PEER_ID_BYTES: usize = 64;
/// Cabeçalho fixo do envelope `FRAME_ROUTED`: 1B tag + 1B comprimento do `peer_id`.
pub const ROUTED_HEADER_LEN: usize = 2;
/// Tamanho máximo de um envelope `FRAME_ROUTED` (frame de sync + overhead do envelope).
pub const MAX_ROUTED_FRAME_BYTES: usize =
    MAX_SYNC_FRAME_BYTES + ROUTED_HEADER_LEN + MAX_ROUTED_PEER_ID_BYTES;
/// Maximum permitted byte length of a `FRAME_AWARENESS` frame.
pub const MAX_AWARENESS_FRAME_BYTES: usize = 4 * 1024;
/// Maximum permitted byte length of a `FRAME_CONTROL` frame.
pub const MAX_CONTROL_FRAME_BYTES: usize = 4 * 1024;
/// Maximum UTF-8 byte length of a peer display name.
pub const MAX_DISPLAY_NAME_BYTES: usize = 48;
/// Maximum concurrent peers allowed in a single room.
pub const MAX_ROOM_PEERS: usize = 32;
/// Maximum concurrent WebSocket connections permitted per client IP.
pub const MAX_WS_PER_IP: usize = 32;
/// Bounded per-peer outbound writer queue capacity.
pub const PEER_SEND_QUEUE_CAPACITY: usize = 128;
/// Maximum awareness frames accepted per peer per second.
pub const MAX_AWARENESS_PER_SEC: u32 = 30;
/// Maximum sync frames accepted per peer per second.
pub const MAX_SYNC_PER_SEC: u32 = 60;
/// Interval between server WebSocket Ping frames in milliseconds.
pub const WS_PING_INTERVAL_MS: u64 = 20_000;
/// Timeout waiting for a WebSocket Pong response in milliseconds.
pub const WS_PONG_TIMEOUT_MS: u64 = 10_000;
/// Grace period before an empty relay room is garbage-collected.
pub const RELAY_EMPTY_ROOM_GRACE_MS: u64 = 60_000;
/// Maximum idle time before a relay room is evicted.
pub const RELAY_MAX_ROOM_IDLE_MS: u64 = 3_600_000;
/// Debounce interval for Host disk persistence writes in milliseconds.
pub const HOST_FLUSH_DEBOUNCE_MS: u64 = 400;
/// Ring buffer capacity of recent Host-flushed content hashes to suppress watcher self-writes.
pub const RECENT_FLUSH_HASH_CAP: usize = 8;
/// Client awareness broadcast throttle interval in milliseconds (20 Hz).
pub const AWARENESS_THROTTLE_MS: u64 = 50;
/// Stale peer cursor/presence pruning threshold in milliseconds.
pub const AWARENESS_STALE_PEER_MS: u64 = 15_000;

// ---- WebSocket close codes ----

/// Custom WebSocket close code for slow consumers whose bounded sync queue overflowed.
pub const WS_CLOSE_SLOW_CONSUMER: u16 = 4008;
/// Custom WebSocket close code for missing/invalid/timed-out `ClientHello` authentication.
pub const WS_CLOSE_UNAUTHORIZED: u16 = 4401;
/// Custom WebSocket close code when a room has reached `MAX_ROOM_PEERS`.
pub const WS_CLOSE_ROOM_FULL: u16 = 4409;
/// Custom WebSocket close code when the Host intentionally closes the room.
pub const WS_CLOSE_ROOM_CLOSED: u16 = 4410;

// ---- Flat CRDT schema root names & key prefixes ----

/// Root `Y.Text` key storing the canonical `.dbml` source text.
pub const DOC_TEXT_DBML: &str = "dbml";
/// Root `Y.Map` key storing flat table layout entries (`pos:<key>`, `color:<key>`).
pub const DOC_MAP_LAYOUT_TABLES: &str = "layout_tables";
/// Root `Y.Map` key storing flat group layout entries (`color:<key>`, `collapsed:<key>`).
pub const DOC_MAP_LAYOUT_GROUPS: &str = "layout_groups";
/// Flat key prefix for atomic `[x, y]` table coordinates.
pub const KEY_PREFIX_POS: &str = "pos:";
/// Flat key prefix for table or group color strings.
pub const KEY_PREFIX_COLOR: &str = "color:";
/// Flat key prefix for group collapsed booleans.
pub const KEY_PREFIX_COLLAPSED: &str = "collapsed:";

// ---- CRDT transaction origins ----

/// Transaction origin for edits initiated locally by the user.
pub const ORIGIN_LOCAL: &str = "local";
/// Transaction origin for updates received from remote peers (never echoed back).
pub const ORIGIN_REMOTE: &str = "remote";
/// Transaction origin for external disk or ACP edits merged by the Host watcher.
pub const ORIGIN_EXTERNAL_DISK: &str = "external_disk";

// ---- URL fragment invite link parameters ----

/// Fragment parameter name for the room identifier.
pub const HASH_PARAM_ROOM: &str = "room";
/// Fragment parameter name for the role-scoped bearer token.
pub const HASH_PARAM_TOKEN: &str = "t";
/// Fragment parameter name for the base64url 256-bit E2EE key.
pub const HASH_PARAM_KEY: &str = "k";
/// Optional fragment parameter name for an external relay WebSocket URL.
pub const HASH_PARAM_RELAY: &str = "relay";

// ---- Peer presence palette (matches layout::TABLE_COLORS) ----

/// Canonical 8-color palette assigned deterministically to room participants.
pub const PEER_COLORS: [&str; 8] = [
    "#589aed", // Blue
    "#00b1ba", // Cyan
    "#4eb068", // Green
    "#8ea432", // Lime
    "#c09000", // Amber
    "#df784e", // Orange
    "#d771a4", // Pink
    "#9f85e5", // Violet
];
