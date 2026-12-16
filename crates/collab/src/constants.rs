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
/// Raw tag for WebRTC signaling messages (`SignalMessage`); MUST always carry [`FRAME_ENCRYPTED_FLAG`] (`0x85`).
pub const FRAME_SIGNAL: u8 = 0x05;
/// Raw tag for `sync` `DataChannel` chunking (`FIRST`, `MID`, `LAST`); never used on WebSocket.
pub const FRAME_CHUNK: u8 = 0x06;
/// Host-only forwarded broadcast envelope (`[0x07][u8 len][origin_peer_id UTF-8][inner_frame]`); never encrypted.
pub const FRAME_FORWARDED: u8 = 0x07;
/// High-bit flag OR'd onto a raw frame tag to indicate `AES-256-GCM` encryption.
pub const FRAME_ENCRYPTED_FLAG: u8 = 0x80;
/// Wire tag for encrypted WebRTC signaling frames (`FRAME_SIGNAL | FRAME_ENCRYPTED_FLAG`).
pub const FRAME_SIGNAL_ENCRYPTED: u8 = FRAME_SIGNAL | FRAME_ENCRYPTED_FLAG;

/// Returns `raw_tag | FRAME_ENCRYPTED_FLAG` for encrypted wire frames.
#[must_use]
pub const fn encrypted_tag(raw_tag: u8) -> u8 {
    raw_tag | FRAME_ENCRYPTED_FLAG
}

// ---- WebRTC DataChannel chunking (`FRAME_CHUNK = 0x06`) ----

/// `FRAME_CHUNK` flags byte for intermediate fragments (`0b00`).
pub const CHUNK_FLAG_MID: u8 = 0b00;
/// `FRAME_CHUNK` flags byte for the initial fragment carrying `u32 BE total_len` (`0b01`).
pub const CHUNK_FLAG_FIRST: u8 = 0b01;
/// `FRAME_CHUNK` flags byte for the final fragment (`0b10`).
pub const CHUNK_FLAG_LAST: u8 = 0b10;

// ---- Capabilities ----

/// Capability token announced in `ClientHello` and `PeerInfo` when P2P WebRTC is enabled.
pub const CAP_P2P_V1: &str = "p2p-v1";
/// Maximum number of capability strings accepted in `ClientHello.capabilities` / `PeerInfo.capabilities`.
pub const MAX_CAPABILITIES: usize = 8;
/// Maximum UTF-8 byte length of a single capability string.
pub const MAX_CAPABILITY_BYTES: usize = 32;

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
/// Random P2P upgrade identifier size in bytes (128 bits).
pub const UPGRADE_ID_BYTES_LEN: usize = 16;
/// Compressed SEC1 NIST P-256 public key length in bytes (`0x02`/`0x03 || x`).
pub const P256_COMPRESSED_KEY_LEN: usize = 33;
/// Uncompressed SEC1 NIST P-256 public key length in bytes (`0x04 || x || y`).
pub const P256_UNCOMPRESSED_KEY_LEN: usize = 65;
/// NIST P-256 secret scalar length in bytes.
pub const P256_SCALAR_LEN: usize = 32;
/// Raw IEEE P1363 ECDSA P-256 signature length in bytes (`r || s`).
pub const P256_SIGNATURE_LEN: usize = 64;
/// ECDSA P-256 domain separation prefix for relay-signaled answer verification.
pub const P2P_SIG_DOMAIN_V1: &str = "dbml-p2p-v1";
/// ECDSA P-256 domain separation prefix for server-less direct offer verification.
pub const P2P_SIG_DOMAIN_DIRECT_V1: &str = "dbml-p2p-direct-v1";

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
/// Maximum permitted wire byte length of an encrypted `FRAME_SIGNAL` (`0x85`) frame.
pub const MAX_SIGNAL_FRAME_BYTES: usize = 16 * 1024;
/// Maximum `FRAME_SIGNAL` frames accepted per peer per second.
pub const SIGNAL_RATE_PER_SEC: u32 = 30;
/// Fixed header length of `FRAME_FORWARDED`: 1B tag + 1B `origin_peer_id` length.
pub const FORWARDED_HEADER_LEN: usize = 2;
/// Maximum permitted wire byte length of a `FRAME_FORWARDED` envelope.
pub const MAX_FORWARDED_FRAME_BYTES: usize =
    MAX_SYNC_FRAME_BYTES + FORWARDED_HEADER_LEN + MAX_ROUTED_PEER_ID_BYTES;
/// Maximum WebRTC `sync` `DataChannel` message size in bytes (portable 16 KiB limit across browsers).
pub const RTC_CHUNK_MAX_FRAME_BYTES: usize = 16 * 1024;
/// Header length of a `FRAME_CHUNK` `FIRST` fragment (`[0x06][0x01][u32 BE total_len]`).
pub const RTC_CHUNK_FIRST_HEADER_BYTES: usize = 6;
/// Header length of `FRAME_CHUNK` `MID` and `LAST` fragments (`[0x06][flags]`).
pub const RTC_CHUNK_CONT_HEADER_BYTES: usize = 2;
/// Maximum payload bytes inside a `FRAME_CHUNK` `FIRST` fragment (`16_384 - 6`).
pub const RTC_CHUNK_PAYLOAD_BYTES: usize = RTC_CHUNK_MAX_FRAME_BYTES - RTC_CHUNK_FIRST_HEADER_BYTES;
/// Maximum payload bytes inside `FRAME_CHUNK` `MID` and `LAST` fragments (`16_384 - 2`).
pub const RTC_CHUNK_CONT_PAYLOAD_BYTES: usize =
    RTC_CHUNK_MAX_FRAME_BYTES - RTC_CHUNK_CONT_HEADER_BYTES;
/// SCTP `buffered_amount` high-water threshold in bytes before pausing outbound `RtcWriter` drain.
pub const RTC_BUFFERED_HIGH_WATER: usize = 256 * 1024;
/// SCTP `buffered_amount` low-water hysteresis threshold in bytes to resume outbound `RtcWriter` drain.
pub const RTC_BUFFERED_LOW_WATER: usize = 64 * 1024;
/// Maximum concurrent WebRTC `PeerConnection` links maintained by a Host (`<= MAX_ROOM_PEERS`).
pub const MAX_RTC_PEERS: usize = MAX_ROOM_PEERS;
/// Maximum concurrent in-flight P2P upgrades accepted by a Host.
pub const MAX_PENDING_UPGRADES: usize = 16;
/// Maximum concurrent pending single-use direct invites allowed per room.
pub const MAX_PENDING_DIRECT_INVITES: usize = 16;
/// Bounded ring capacity of seen `upgrade_id` values retained by `HostUpgrade` for anti-replay.
pub const MAX_SEEN_UPGRADE_IDS: usize = 1024;
/// Timeout waiting for a single WebRTC upgrade / ICE restart handshake in milliseconds.
pub const RTC_UPGRADE_TIMEOUT_MS: u64 = 10_000;
/// Backoff interval in milliseconds before retrying a failed P2P upgrade.
pub const RTC_RETRY_BACKOFF_MS: u64 = 5_000;
/// Maximum P2P upgrade and ICE restart attempts per guest session.
pub const RTC_MAX_UPGRADE_ATTEMPTS: u32 = 3;
/// Grace period in milliseconds when ICE enters `disconnected` before falling back to WS and restarting.
pub const RTC_ICE_DISCONNECTED_GRACE_MS: u64 = 3_000;
/// Shutdown grace period in milliseconds for closing all WebRTC links when a room stops.
pub const RTC_SHUTDOWN_GRACE_MS: u64 = 1_000;
/// Time-to-live for a pending single-use direct room invite in milliseconds (10 minutes).
pub const DIRECT_INVITE_TTL_MS: u64 = 600_000;
/// Periodic STUN Binding Request keepalive interval in milliseconds for direct invites.
pub const STUN_KEEPALIVE_MS: u64 = 15_000;
/// Maximum ICE candidates serialized into a compact direct-mode SDP payload.
pub const MAX_COMPACT_CANDIDATES: usize = 6;
/// Target maximum base64url character count for encrypted compact SDP offers (QR-friendly).
pub const MAX_COMPACT_SDP_B64_CHARS: usize = 320;
/// Default public STUN servers (at most 2: Cloudflare and Google; configurable, `[]` disables STUN).
pub const DEFAULT_STUN_SERVERS: [&str; 2] = [
    "stun:stun.cloudflare.com:3478",
    "stun:stun.l.google.com:19302",
];
/// Prefix identifying a manual direct-room answer code pasted back to the Host.
pub const DIRECT_ANSWER_PREFIX: &str = "dbml-answer:";
/// Versão do formato binário do SDP compacto (primeiro byte do `postcard`).
pub const COMPACT_SDP_VERSION: u8 = 1;
/// Tamanho máximo em bytes de `ice-ufrag` / `ice-pwd` aceitos no SDP compacto (RFC 8839: 256).
pub const MAX_COMPACT_ICE_FIELD_BYTES: usize = 256;
/// Tamanho máximo em bytes do `mid` aceito no SDP compacto.
pub const MAX_COMPACT_MID_BYTES: usize = 16;
/// Tamanho do fingerprint DTLS `SHA-256` em bytes.
pub const DTLS_FINGERPRINT_LEN: usize = 32;
/// Limite rígido (caracteres base64url) de um SDP compacto cifrado na decodificação; o alvo de
/// geração continua sendo [`MAX_COMPACT_SDP_B64_CHARS`].
pub const MAX_COMPACT_SDP_HARD_B64_CHARS: usize = 1024;
/// Porta SCTP fixa do template do SDP compacto.
pub const SDP_SCTP_PORT: u16 = 5000;
/// `a=max-message-size` anunciado no template (D7: o chunking de 16 KiB não depende dele).
pub const SDP_MAX_MESSAGE_SIZE: u32 = 262_144;
/// Fim de linha obrigatório do SDP reconstruído (Firefox e Safari rejeitam `\n` puro).
pub const SDP_CRLF: &str = "\r\n";
/// Nome do algoritmo de fingerprint DTLS aceito.
pub const SDP_FINGERPRINT_ALGO: &str = "sha-256";
/// Linha `m=` do template (somente `DataChannel` SCTP sobre DTLS).
pub const SDP_MEDIA_LINE: &str = "m=application 9 UDP/DTLS/SCTP webrtc-datachannel";
/// Valor de `a=setup` do offer (`actpass`).
pub const SDP_SETUP_ACTPASS: &str = "actpass";
/// Valor de `a=setup` da answer quando o respondedor inicia o DTLS (`active`).
pub const SDP_SETUP_ACTIVE: &str = "active";
/// Valor de `a=setup` da answer quando o respondedor aguarda o DTLS (`passive`).
pub const SDP_SETUP_PASSIVE: &str = "passive";
/// Marcador de fim de candidatos (modo sem trickle).
pub const SDP_END_OF_CANDIDATES: &str = "a=end-of-candidates";
/// Endereço relacionado anunciado em candidatos `srflx`/`prflx` IPv4 (oculto por privacidade).
pub const SDP_CONCEALED_RADDR_V4: &str = "0.0.0.0";
/// Endereço relacionado anunciado em candidatos `srflx`/`prflx` IPv6 (oculto por privacidade).
pub const SDP_CONCEALED_RADDR_V6: &str = "::";
/// Maximum UTF-8 byte length of a peer display name.
pub const MAX_DISPLAY_NAME_BYTES: usize = 48;
/// Default fallback display name when a peer sends an empty or whitespace-only name.
pub const DEFAULT_DISPLAY_NAME: &str = "Anonymous";
/// Prefix used when generating sequential guest peer identifiers (`peer-0`, `peer-1`, ...).
pub const PEER_ID_PREFIX: &str = "peer-";
/// Reserved `peer_id` for an embedded Desktop Host participant announcing presence in `Welcome`.
pub const HOST_PEER_ID: &str = "host";
/// Fixed rate-limiter window duration in seconds.
pub const RATE_LIMIT_WINDOW_SECS: u64 = 1;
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

// ---- WebSocket close codes & protocol reasons ----

/// Custom WebSocket close code for slow consumers whose bounded sync queue overflowed.
pub const WS_CLOSE_SLOW_CONSUMER: u16 = 4008;
/// Custom WebSocket close code for missing/invalid/timed-out `ClientHello` authentication.
pub const WS_CLOSE_UNAUTHORIZED: u16 = 4401;
/// Custom WebSocket close code when a room has reached `MAX_ROOM_PEERS`.
pub const WS_CLOSE_ROOM_FULL: u16 = 4409;
/// Custom WebSocket close code when the Host intentionally closes the room.
pub const WS_CLOSE_ROOM_CLOSED: u16 = 4410;
/// Protocol close reason when a slow consumer's bounded queue overflows (`4008`).
pub const REASON_SLOW_CONSUMER: &str = "Slow consumer";
/// Protocol close reason when a peer fails `ClientHello` authentication (`4401`).
pub const REASON_UNAUTHORIZED: &str = "Unauthorized";
/// Protocol close reason when the room has reached `MAX_ROOM_PEERS` (`4409`).
pub const REASON_ROOM_FULL: &str = "Room full";
/// Protocol close reason when the Host stops the room (`4410`).
pub const REASON_ROOM_CLOSED: &str = "Room closed";
/// HTTP response reason when a requested room ID does not exist.
pub const REASON_ROOM_NOT_FOUND: &str = "Room not found";
/// RTC link teardown reason when the peer's bounded WebRTC outbound queue overflows.
pub const REASON_RTC_QUEUE_FULL: &str = "rtc_queue_full";
/// RTC link teardown reason when the underlying WebRTC `DataChannel` sink has closed.
pub const REASON_RTC_CLOSED: &str = "rtc_closed";
/// RTC link teardown reason when the peer violates `FRAME_CHUNK` reassembly rules.
pub const REASON_RTC_CHUNK_PROTOCOL: &str = "chunk_protocol";
/// RTC link teardown reason when ICE fails or the WebRTC link is explicitly detached.
pub const REASON_RTC_DETACHED: &str = "rtc_detached";
/// RTC link teardown reason when a direct-room guest sends no first frame within `AUTH_HANDSHAKE_TIMEOUT_MS`.
pub const REASON_RTC_AUTH_TIMEOUT: &str = "auth_timeout";
/// Direct-room link teardown reason after the automatic reconnect attempts are exhausted
/// (the UI asks for a new invite).
pub const REASON_DIRECT_RECONNECT_EXHAUSTED: &str = "direct_reconnect_exhausted";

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
/// Flat key in `layout_tables` storing the diagram-wide default card detail level (`keys_only` / `collapsed`).
pub const KEY_DETAIL_DEFAULT: &str = "detail_default";
/// Flat key prefix in `layout_tables` for per-table card detail overrides (`detail:<table>`).
pub const KEY_PREFIX_DETAIL: &str = "detail:";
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
/// Optional fragment parameter name for the Host's compressed P-256 public key (base64url).
pub const HASH_PARAM_HOST_KEY: &str = "h";
/// Optional fragment parameter name for a direct-mode compact encrypted/signed offer.
pub const HASH_PARAM_OFFER: &str = "o";
/// Optional fragment parameter name for the Host ECDSA P-256 signature (base64url) of the direct offer.
pub const HASH_PARAM_OFFER_SIG: &str = "os";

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
