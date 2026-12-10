//! Constants, timeouts, buffer watermarks, and RFC 5389 STUN / SDP tokens for `crates/collab-rtc`.

use collab::constants::{DIRECT_INVITE_TTL_MS, RTC_BUFFERED_HIGH_WATER, RTC_MAX_UPGRADE_ATTEMPTS};

// ---- DataChannel labels ----

/// Label of the reliable, ordered WebRTC `DataChannel` carrying sync, control, and chunked frames.
pub const SYNC_CHANNEL_LABEL: &str = "sync";

/// Label of the unordered, zero-retransmit WebRTC `DataChannel` carrying ephemeral awareness packets.
pub const PRESENCE_CHANNEL_LABEL: &str = "presence";

// ---- SCTP buffering & actor bounds ----

/// Internal `str0m` SCTP buffer cap (`2 * RTC_BUFFERED_HIGH_WATER`) so `Channel::write` does not
/// reject messages prematurely below [`RTC_BUFFERED_HIGH_WATER`].
pub const RTC_SCTP_MAX_BUFFERED_AMOUNT: usize = RTC_BUFFERED_HIGH_WATER * 2;

/// Bounded capacity of actor command channels (`HostRtcHandle` / `GuestRtcHandle`).
pub const RTC_CMD_QUEUE_CAPACITY: usize = 128;

/// Bounded capacity of actor event channels emitted to the surrounding room/client adapter.
pub const RTC_EVENT_QUEUE_CAPACITY: usize = 256;

/// Extra milliseconds added to `RTC_SHUTDOWN_GRACE_MS` while awaiting the actor task on shutdown.
pub const RTC_SHUTDOWN_JOIN_SLACK_MS: u64 = 200;

// ---- DTLS ----

/// Folga somada ao TTL do convite direto no prazo de handshake DTLS (rede + relógios).
pub const RTC_DTLS_HANDSHAKE_SLACK_MS: u64 = 60_000;

/// Prazo de handshake DTLS do `dimpl` (padrão 40 s), contado do último instante que ele viu.
///
/// No convidado da sala direta (servidor DTLS passivo) esse instante é a criação da resposta, e o
/// `ClientHello` do Host só chega quando ele cola a resposta, o que pode levar até
/// [`DIRECT_INVITE_TTL_MS`]. Falhas reais continuam detectadas pelos prazos do próprio crate
/// (`RTC_UPGRADE_TIMEOUT_MS`, `connect_deadline`, ICE desconectado), não por este.
pub const RTC_DTLS_HANDSHAKE_TIMEOUT_MS: u64 = DIRECT_INVITE_TTL_MS + RTC_DTLS_HANDSHAKE_SLACK_MS;

/// Milliseconds past an invite's strict expiry at which the actor wakes to prune it.
pub const INVITE_EXPIRY_WAKE_SLACK_MS: u64 = 1;

/// Maximum ICE restart offers (`0x85` signals) a Host accepts per direct link (design: up to 3
/// attempts per session); further offers are ignored.
pub const MAX_DIRECT_ICE_RESTARTS_PER_LINK: u32 = RTC_MAX_UPGRADE_ATTEMPTS;

/// Retentativas automáticas de um link da sala direta (sem nova troca manual): o link é recriado
/// com o mesmo certificado DTLS e as mesmas credenciais ICE já trocadas no convite/resposta.
pub const DIRECT_MAX_RECONNECT_ATTEMPTS: u32 = 3;

/// Espera antes de cada retentativa (1ª, 2ª, 3ª), em milissegundos.
pub const DIRECT_RECONNECT_BACKOFF_MS: [u64; DIRECT_MAX_RECONNECT_ATTEMPTS as usize] =
    [2_000, 5_000, 10_000];

/// Janela de cada tentativa recriada para abrir os `DataChannel`s (também o prazo para abrir
/// depois que o ICE conecta antes da primeira abertura).
pub const DIRECT_RECONNECT_ATTEMPT_WINDOW_MS: u64 = 15_000;

/// UDP datagram receive buffer capacity in bytes (sufficient for DTLS/STUN MTUs).
pub const UDP_RECV_BUF_LEN: usize = 2048;

/// Maximum Tokio timer sleep horizon in seconds (prevents timer-wheel overflow on `str0m` far-future timeouts).
pub const MAX_RTC_SLEEP_SECS: u64 = 3600;

/// Poll step interval in milliseconds while draining DTLS `close_notify` during shutdown.
pub const SHUTDOWN_POLL_STEP_MS: u64 = 5;

/// Socket address string used to bind an ephemeral dual-stack IPv4+IPv6 UDP socket.
pub const BIND_DUAL_STACK_ADDR: &str = "[::]:0";

/// Socket address string used as graceful IPv4 fallback when IPv6 dual-stack is unavailable.
pub const BIND_IPV4_FALLBACK_ADDR: &str = "0.0.0.0:0";

/// Non-transmitting UDP probe destination used to discover the primary IPv4 LAN interface.
pub const LAN_PROBE_TARGET_V4: &str = "8.8.8.8:53";

/// Non-transmitting UDP probe destination used to discover the primary IPv6 LAN interface.
pub const LAN_PROBE_TARGET_V6: &str = "[2001:4860:4860::8888]:53";

// ---- ICE / SDP tokens ----

/// Transport protocol token passed to `str0m::Candidate` constructors.
pub const ICE_TRANSPORT_UDP: &str = "udp";

/// Optional SDP attribute line prefix (`a=`).
pub const SDP_ATTR_PREFIX: &str = "a=";

/// SDP line prefix identifying `ice-ufrag` credentials.
pub const SDP_ICE_UFRAG_PREFIX: &str = "a=ice-ufrag:";

/// Case-insensitive suffix identifying browser mDNS obfuscated ICE hostnames (`.local`).
pub const MDNS_LOCAL_SUFFIX: &str = ".local";

/// Zero-based whitespace-delimited token index of `<connection-address>` in RFC 5245 `candidate:` lines.
pub const CANDIDATE_HOST_TOKEN_INDEX: usize = 4;

// ---- Minimal RFC 5389 STUN client ----

/// Default UDP port for `stun:` URIs when omitted.
pub const STUN_DEFAULT_PORT: u16 = 3478;

/// URI scheme prefix accepted in configurable STUN server entries.
pub const STUN_SCHEME_PREFIX: &str = "stun:";

/// Fixed RFC 5389 STUN message header length in bytes.
pub const STUN_HEADER_LEN: usize = 20;

/// RFC 5389 STUN transaction ID byte length (96 bits).
pub const STUN_TXID_LEN: usize = 12;

/// Byte offset of the 96-bit transaction ID in a STUN header.
pub const STUN_TXID_OFFSET: usize = 8;

/// RFC 5389 STUN magic cookie bytes (`0x2112A442`).
pub const STUN_MAGIC_COOKIE: [u8; 4] = [0x21, 0x12, 0xA4, 0x42];

/// Upper 16 bits of [`STUN_MAGIC_COOKIE`] used to unmask `XOR-MAPPED-ADDRESS` ports.
pub const STUN_MAGIC_COOKIE_U16_HI: u16 = 0x2112;

/// RFC 7983 bitmask testing the top two bits (`00`) of a STUN packet's first byte.
pub const STUN_HEADER_TOP_BITS_MASK: u8 = 0b1100_0000;

/// STUN Binding Request message type (`0x0001`).
pub const STUN_TYPE_BINDING_REQUEST: u16 = 0x0001;

/// STUN Binding Success Response message type (`0x0101`).
pub const STUN_TYPE_BINDING_SUCCESS: u16 = 0x0101;

/// STUN Binding Error Response message type (`0x0111`).
pub const STUN_TYPE_BINDING_ERROR: u16 = 0x0111;

/// STUN TLV attribute header size (2B type + 2B length).
pub const STUN_ATTR_HEADER_LEN: usize = 4;

/// STUN `MAPPED-ADDRESS` attribute type (`0x0001`).
pub const STUN_ATTR_MAPPED_ADDRESS: u16 = 0x0001;

/// STUN `USERNAME` attribute type (`0x0006`).
pub const STUN_ATTR_USERNAME: u16 = 0x0006;

/// STUN `XOR-MAPPED-ADDRESS` attribute type (`0x0020`).
pub const STUN_ATTR_XOR_MAPPED_ADDRESS: u16 = 0x0020;

/// STUN address family byte for IPv4.
pub const STUN_FAMILY_IPV4: u8 = 0x01;

/// STUN address family byte for IPv6.
pub const STUN_FAMILY_IPV6: u8 = 0x02;

/// STUN IPv4 mapped-address attribute payload length in bytes.
pub const STUN_IPV4_ADDR_ATTR_LEN: usize = 8;

/// STUN IPv6 mapped-address attribute payload length in bytes.
pub const STUN_IPV6_ADDR_ATTR_LEN: usize = 20;

/// Maximum STUN Binding Request retransmissions per server during `srflx` discovery.
pub const STUN_DISCOVERY_ATTEMPTS: usize = 3;

/// Per-attempt timeout in milliseconds when probing configured STUN servers.
pub const STUN_ATTEMPT_TIMEOUT_MS: u64 = 250;

/// Maximum concurrent outstanding STUN discovery transactions tracked by a socket.
pub const STUN_MAX_PENDING_QUERIES: usize = 32;
