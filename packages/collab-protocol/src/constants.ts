/**
 * Constantes do protocolo da Sala Colaborativa ao Vivo (espelham `crates/collab/src/constants.rs`).
 *
 * Neutras: sem DOM, sem `window`. Usadas pelo `packages/canvas-web` e pela extensão VS Code.
 */

export const COLLAB_PROTOCOL_VERSION = 1;

export const COLLAB_FRAME = {
  SYNC_STEP1: 0x00,
  AWARENESS: 0x01,
  CONTROL: 0x02,
  SYNC_UPDATE: 0x03,
  /** Envelope unicast `[0x04][u8 len][peer_id UTF-8][frame interno]`; nunca cifrado. */
  ROUTED: 0x04,
  /** Tag crua de sinalização WebRTC (`SignalMessage`); DEVE sempre levar `ENCRYPTED_FLAG` (`0x85`). */
  SIGNAL: 0x05,
  /** Tag de fragmentação no DataChannel `sync` (`FIRST`, `MID`, `LAST`); nunca no WS. */
  CHUNK: 0x06,
  /** Envelope de encaminhamento do Host `[0x07][u8 len][origin_peer_id UTF-8][frame interno]`; nunca cifrado. */
  FORWARDED: 0x07,
  ENCRYPTED_FLAG: 0x80,
  /** Tag de fio para sinalização WebRTC cifrada (`SIGNAL | ENCRYPTED_FLAG`). */
  SIGNAL_ENCRYPTED: 0x85,
} as const;

/** Flags de fragmentação de `FRAME_CHUNK` (`0x06`) no DataChannel `sync` (§6.3). */
export const COLLAB_CHUNK_FLAG = {
  MID: 0b00,
  FIRST: 0b01,
  LAST: 0b10,
  /** Combinação proibida (`FIRST | LAST`). */
  FIRST_LAST: 0b11,
} as const;

/** Capacidades anunciadas em `ClientHello` e `PeerInfo` (espelha `crates/collab/src/constants.rs`). */
export const COLLAB_CAPABILITY = {
  P2P_V1: 'p2p-v1',
  MAX_CAPABILITIES: 8,
  MAX_CAPABILITY_BYTES: 32,
} as const;

const COLLAB_MAX_SYNC_FRAME_BYTES = 2 * 1024 * 1024;
const COLLAB_MAX_ROUTED_PEER_ID_BYTES = 64;
/** 1B tag + 1B comprimento do `peer_id`. */
const COLLAB_ROUTED_HEADER_LEN = 2;
/** 1B tag + 1B comprimento do `origin_peer_id`. */
const COLLAB_FORWARDED_HEADER_LEN = 2;
const COLLAB_RTC_CHUNK_MAX_FRAME_BYTES = 16 * 1024;
const COLLAB_RTC_CHUNK_FIRST_HEADER_BYTES = 6;
const COLLAB_RTC_CHUNK_CONT_HEADER_BYTES = 2;
const COLLAB_MAX_ROOM_PEERS = 32;

export const COLLAB_CRYPTO = {
  KEY_LEN: 32,
  /** Nonce de 96 bits: `[8B sal aleatório || 4B contador u32 BE]` (espelha `collab::NonceGenerator`). */
  NONCE_LEN: 12,
  NONCE_SALT_LEN: 8,
  NONCE_COUNTER_LEN: 4,
  /** Último contador válido; o próximo sorteia sal novo e recomeça do zero. */
  NONCE_COUNTER_MAX: 0xffff_ffff,
  GCM_TAG_LEN: 16,
  MIN_ENCRYPTED_FRAME_LEN: 1 + 12 + 16,
  /** Bits por byte (o `tagLength` do Web Crypto é em bits). */
  BITS_PER_BYTE: 8,
  /** Token de sala: 128 bits em hex minúsculo (espelha `collab::generate_random_token`). */
  TOKEN_BYTES_LEN: 16,
  /** Id de sala: 96 bits em Base64 URL-safe (espelha `collab::generate_room_id`). */
  ROOM_ID_BYTES_LEN: 12,
  /** Id de upgrade P2P: 128 bits em Base64 URL-safe (espelha `collab::generate_upgrade_id`). */
  UPGRADE_ID_BYTES_LEN: 16,
  /** Chave pública SEC1 comprimida NIST P-256 (`0x02`/`0x03 || x`). */
  P256_COMPRESSED_KEY_LEN: 33,
  /** Chave pública SEC1 descomprimida NIST P-256 (`0x04 || x || y`). */
  P256_UNCOMPRESSED_KEY_LEN: 65,
  /** Escalar secreto NIST P-256 em bytes. */
  P256_SCALAR_LEN: 32,
  /** Assinatura ECDSA P-256 raw IEEE P1363 (`r || s`). */
  P256_SIGNATURE_LEN: 64,
  /** Prefixo SEC1 comprimido para coordenada `y` par. */
  P256_SEC1_EVEN: 0x02,
  /** Prefixo SEC1 comprimido para coordenada `y` ímpar. */
  P256_SEC1_ODD: 0x03,
  /** Prefixo SEC1 descomprimido (`0x04 || x || y`). */
  P256_SEC1_UNCOMPRESSED: 0x04,
  /** Algoritmo ECDSA no WebCrypto (`SubtleCrypto`). */
  ECDSA_ALGORITHM: 'ECDSA',
  /** Curva NIST P-256 no WebCrypto (`SubtleCrypto`). */
  P256_CURVE: 'P-256',
  /** Prefixo de separação de domínio para assinatura de answer P2P com relay. */
  P2P_SIG_DOMAIN_V1: 'dbml-p2p-v1',
  /** Prefixo de separação de domínio para assinatura de offer P2P direto (sem servidor). */
  P2P_SIG_DOMAIN_DIRECT_V1: 'dbml-p2p-direct-v1',
  /** Algoritmo do hash dos tokens registrados no relay e do SDP na assinatura P2P. */
  TOKEN_HASH_ALGORITHM: 'SHA-256',
  AES_GCM_ALGORITHM: 'AES-GCM',
  RAW_KEY_FORMAT: 'raw',
  HEX_RADIX: 16,
  HEX_BYTE_LEN: 2,
  HEX_PAD_CHAR: '0',
  BYTE_MASK: 0xff,
} as const;

export const COLLAB_LIMITS = {
  MAX_SYNC_FRAME_BYTES: COLLAB_MAX_SYNC_FRAME_BYTES,
  MAX_ROUTED_PEER_ID_BYTES: COLLAB_MAX_ROUTED_PEER_ID_BYTES,
  ROUTED_HEADER_LEN: COLLAB_ROUTED_HEADER_LEN,
  MAX_ROUTED_FRAME_BYTES:
    COLLAB_MAX_SYNC_FRAME_BYTES + COLLAB_ROUTED_HEADER_LEN + COLLAB_MAX_ROUTED_PEER_ID_BYTES,
  MAX_AWARENESS_FRAME_BYTES: 4 * 1024,
  MAX_CONTROL_FRAME_BYTES: 4 * 1024,
  MAX_SIGNAL_FRAME_BYTES: 16 * 1024,
  SIGNAL_RATE_PER_SEC: 30,
  FORWARDED_HEADER_LEN: COLLAB_FORWARDED_HEADER_LEN,
  MAX_FORWARDED_FRAME_BYTES:
    COLLAB_MAX_SYNC_FRAME_BYTES + COLLAB_FORWARDED_HEADER_LEN + COLLAB_MAX_ROUTED_PEER_ID_BYTES,
  /** Limite portável por mensagem no DataChannel `sync` (16 KiB; ignora `a=max-message-size`). */
  RTC_CHUNK_MAX_FRAME_BYTES: COLLAB_RTC_CHUNK_MAX_FRAME_BYTES,
  RTC_CHUNK_FIRST_HEADER_BYTES: COLLAB_RTC_CHUNK_FIRST_HEADER_BYTES,
  RTC_CHUNK_CONT_HEADER_BYTES: COLLAB_RTC_CHUNK_CONT_HEADER_BYTES,
  /** Carga máxima no fragmento `FIRST` (`16_384 - 6`). */
  RTC_CHUNK_PAYLOAD_BYTES: COLLAB_RTC_CHUNK_MAX_FRAME_BYTES - COLLAB_RTC_CHUNK_FIRST_HEADER_BYTES,
  /** Carga máxima nos fragmentos `MID` e `LAST` (`16_384 - 2`). */
  RTC_CHUNK_CONT_PAYLOAD_BYTES:
    COLLAB_RTC_CHUNK_MAX_FRAME_BYTES - COLLAB_RTC_CHUNK_CONT_HEADER_BYTES,
  /** Marca alta de backpressure `bufferedAmount` do DataChannel `sync` (256 KiB). */
  RTC_BUFFERED_HIGH_WATER: 256 * 1024,
  /** Marca baixa (`bufferedAmountLowThreshold`) de histerese do DataChannel `sync` (64 KiB). */
  RTC_BUFFERED_LOW_WATER: 64 * 1024,
  /** Capacidade máxima de chunks enfileirados em memória aguardando `bufferedamountlow`. */
  RTC_OUTBOUND_QUEUE_MAX_CHUNKS: 256,
  MAX_ROOM_PEERS: COLLAB_MAX_ROOM_PEERS,
  MAX_RTC_PEERS: COLLAB_MAX_ROOM_PEERS,
  MAX_PENDING_UPGRADES: 16,
  MAX_PENDING_DIRECT_INVITES: 16,
  /** Timeout de uma tentativa de upgrade WebRTC ou ICE restart em ms. */
  RTC_UPGRADE_TIMEOUT_MS: 10_000,
  /** Backoff antes de tentar novamente um upgrade WebRTC em ms. */
  RTC_RETRY_BACKOFF_MS: 5_000,
  /** Limite de tentativas de upgrade / ICE restart por sessão. */
  RTC_MAX_UPGRADE_ATTEMPTS: 3,
  /** Janela de tolerância em `iceConnectionState === 'disconnected'` antes de voltar ao WS. */
  RTC_ICE_DISCONNECTED_GRACE_MS: 3_000,
  /** Prazo de encerramento dos links RTC ao parar a sala. */
  RTC_SHUTDOWN_GRACE_MS: 1_000,
  /** Validade de um convite direto de uso único (10 min). */
  DIRECT_INVITE_TTL_MS: 600_000,
  /** Keepalive STUN para convites diretos pendentes. */
  STUN_KEEPALIVE_MS: 15_000,
  MAX_COMPACT_CANDIDATES: 6,
  MAX_COMPACT_SDP_B64_CHARS: 320,
  MAX_DISPLAY_NAME_BYTES: 48,
  AWARENESS_THROTTLE_MS: 50,
  AWARENESS_STALE_PEER_MS: 15_000,
  /** Intervalo da varredura de peers sem awareness recente. */
  PRUNE_INTERVAL_MS: 3_000,
  RECONNECT_BASE_MS: 800,
  RECONNECT_MAX_MS: 15_000,
  /** Tentativas seguidas de reconexão antes de desistir (estado `closed` com código exposto). */
  MAX_RECONNECT_ATTEMPTS: 8,
  /** Casas decimais preservadas nas posições de tabela (`round(x * 100) / 100`). */
  POSITION_ROUNDING: 100,
} as const;

/** Códigos de fechamento do WebSocket da sala (espelham `crates/cli/src/room/ws.rs`). */
export const COLLAB_CLOSE_CODE = {
  NORMAL: 1000,
  SLOW_CONSUMER: 4008,
  UNAUTHORIZED: 4401,
  ROOM_FULL: 4409,
  ROOM_CLOSED: 4410,
} as const;

/** Códigos que encerram de vez o ciclo de reconexão (credencial inválida, sala cheia ou fechada). */
export const COLLAB_TERMINAL_CLOSE_CODES: readonly number[] = [
  COLLAB_CLOSE_CODE.UNAUTHORIZED,
  COLLAB_CLOSE_CODE.ROOM_FULL,
  COLLAB_CLOSE_CODE.ROOM_CLOSED,
];

export const COLLAB_CLOSE_REASON = {
  CLIENT_LEFT: 'Client left room',
  RECONNECT_EXHAUSTED: 'Reconnect attempts exhausted',
} as const;

/** Códigos de erro de `parseInviteLinkOrThrow` (a UI escolhe a mensagem traduzida). */
export const COLLAB_INVITE_ERROR = {
  EMPTY: 'empty',
  MISSING_ROOM: 'missing_room',
  MISSING_TOKEN: 'missing_token',
  MISSING_KEY: 'missing_key',
  INVALID_KEY: 'invalid_key',
  INVALID_HOST_KEY: 'invalid_host_key',
} as const;

/** SDP compacto da sala direta (espelha `crates/collab/src/constants.rs`, §5.1). */
export const COLLAB_COMPACT_SDP = {
  VERSION: 1,
  MAX_ICE_FIELD_BYTES: 256,
  MAX_MID_BYTES: 16,
  FINGERPRINT_LEN: 32,
  /** Limite rígido (caracteres base64url) de um SDP compacto cifrado na decodificação. */
  HARD_B64_CHARS: 1024,
  SCTP_PORT: 5000,
  MAX_MESSAGE_SIZE: 262_144,
  UPGRADE_ID_BYTES_LEN: 16,
  /** base64url sem padding: `ceil(bytes * 4 / 3)` = `(bytes * NUM + ROUNDING) / DEN` (espelha o Rust). */
  BASE64_BITS_PER_CHAR_NUM: 4,
  BASE64_BITS_PER_CHAR_DEN: 3,
  BASE64_UNPADDED_ROUNDING: 2,
  /** Maior valor de `u32`/`u16` aceito pelos varints do `postcard`. */
  U32_MAX: 0xffff_ffff,
  U16_MAX: 0xffff,
  /** Bytes máximos de um varint `u32` em LEB128. */
  VARINT_U32_MAX_BYTES: 5,
  VARINT_PAYLOAD_BITS: 7,
  VARINT_PAYLOAD_MASK: 0x7f,
  VARINT_CONTINUE_BIT: 0x80,
  IPV4_LEN: 4,
  IPV6_LEN: 16,
  IPV6_GROUPS: 8,
  /** Índices das variantes (ordem idêntica à dos `enum` Rust). */
  KIND_HOST: 0,
  KIND_SRFLX: 1,
  KIND_PRFLX: 2,
  SETUP_ACTPASS: 0,
  SETUP_ACTIVE: 1,
  SETUP_PASSIVE: 2,
  IP_V4_TAG: 0,
  IP_V6_TAG: 1,
  CRLF: '\r\n',
  FINGERPRINT_ALGO: 'sha-256',
  MEDIA_LINE: 'm=application 9 UDP/DTLS/SCTP webrtc-datachannel',
  CONNECTION_LINE: 'c=IN IP4 0.0.0.0',
  ORIGIN_LINE: 'o=- 0 2 IN IP4 127.0.0.1',
  END_OF_CANDIDATES: 'a=end-of-candidates',
  CONCEALED_RADDR_V4: '0.0.0.0',
  CONCEALED_RADDR_V6: '::',
} as const;

/** Constantes WebRTC / P2P (canais, STUN padrão, motivos de queda e status de transporte). */
export const COLLAB_RTC = {
  CHANNEL_SYNC: 'sync',
  CHANNEL_PRESENCE: 'presence',
  PRESENCE_ORDERED: false,
  PRESENCE_MAX_RETRANSMITS: 0,
  DATA_CHANNEL_BINARY_TYPE: 'arraybuffer',
  DATA_CHANNEL_OPEN: 'open',
  DEFAULT_STUN_SERVERS: [
    'stun:stun.cloudflare.com:3478',
    'stun:stun.l.google.com:19302',
  ] as readonly string[],
  DIRECT_ANSWER_PREFIX: 'dbml-answer:',
  REASON_CHUNK_PROTOCOL: 'chunk_protocol',
  REASON_RTC_QUEUE_FULL: 'rtc_queue_full',
  REASON_RTC_CLOSED: 'rtc_closed',
  REASON_RTC_DETACHED: 'rtc_detached',
  /** Sala direta: o link não abriu (ou não voltou) dentro das retentativas/prazo do convite. */
  REASON_DIRECT_RECONNECT_EXHAUSTED: 'direct_reconnect_exhausted',
  VIA_RTC: 'rtc',
  VIA_WS: 'ws',
  STATUS_WS: 'ws',
  STATUS_CONNECTING: 'connecting',
  STATUS_RTC: 'rtc',
  ABORT_BUSY: 'busy',
  ABORT_DISABLED: 'disabled',
  ABORT_LIMIT: 'limit',
  ABORT_ERROR: 'error',
  ABORT_BAD_SIGNATURE: 'bad_signature',
  ICE_STATE_CONNECTED: 'connected',
  ICE_STATE_COMPLETED: 'completed',
  ICE_STATE_DISCONNECTED: 'disconnected',
  ICE_STATE_FAILED: 'failed',
  ICE_STATE_CLOSED: 'closed',
} as const;

/** `readyState` aberto do WebSocket (igual no navegador e no Node 22). */
export const WS_READY_STATE_OPEN = 1;
export const WS_BINARY_TYPE = 'arraybuffer';

export const COLLAB_DOC_KEYS = {
  TEXT_DBML: 'dbml',
  MAP_LAYOUT_TABLES: 'layout_tables',
  MAP_LAYOUT_GROUPS: 'layout_groups',
  PREFIX_POS: 'pos:',
  PREFIX_COLOR: 'color:',
  PREFIX_COLLAPSED: 'collapsed:',
  DETAIL_DEFAULT: 'detail_default',
  PREFIX_DETAIL: 'detail:',
} as const;

export const COLLAB_DETAIL_LEVEL = {
  FULL: 'full',
  KEYS_ONLY: 'keys_only',
  COLLAPSED: 'collapsed',
} as const;

export const COLLAB_DETAIL_ALIASES: Readonly<Record<string, typeof COLLAB_DETAIL_LEVEL[keyof typeof COLLAB_DETAIL_LEVEL]>> = {
  full: COLLAB_DETAIL_LEVEL.FULL,
  keys_only: COLLAB_DETAIL_LEVEL.KEYS_ONLY,
  keys: COLLAB_DETAIL_LEVEL.KEYS_ONLY,
  collapsed: COLLAB_DETAIL_LEVEL.COLLAPSED,
  header: COLLAB_DETAIL_LEVEL.COLLAPSED,
};

export const COLLAB_ORIGIN = {
  LOCAL: 'local',
  REMOTE: 'remote',
  EXTERNAL_DISK: 'external_disk',
} as const;

export const COLLAB_HASH_PARAM = {
  ROOM: 'room',
  TOKEN: 't',
  KEY: 'k',
  RELAY: 'relay',
  HOST_KEY: 'h',
  OFFER: 'o',
  /** Assinatura ECDSA P-256 do Host sobre o offer direto (`#os=`). */
  OFFER_SIG: 'os',
} as const;

/** Rotas HTTP/WS da sala (espelham `crates/cli/src/constants.rs`). */
export const COLLAB_ROUTES = {
  WS_ROOM_PREFIX: '/ws/room/',
  /** Sufixo aceito na URL do relay (`wss://relay/ws/room`). */
  WS_ROOM_SUFFIX: '/ws/room',
  API_ROOM_START: '/api/room/start',
  API_ROOM_STOP: '/api/room/stop',
  API_ROOM_STATUS: '/api/room/status',
  API_RELAY_ROOMS: '/api/relay/rooms',
  HEALTH: '/health',
} as const;

export const COLLAB_URL_SCHEME = {
  HTTP: 'http:',
  HTTPS: 'https:',
  WS: 'ws:',
  WSS: 'wss:',
} as const;

/** Nome usado quando o participante não informou um. */
export const COLLAB_DEFAULT_DISPLAY_NAME = 'Anonymous';

/** Papel assumido antes do `Welcome` quando o chamador não informa `initialRole`. */
export const COLLAB_DEFAULT_ROLE = 'viewer';

/** Cor local antes do `Welcome` (primeira da paleta). */
export const COLLAB_DEFAULT_PEER_COLOR = '#589aed';

/** Cor de peer aceita vinda do awareness (hex `#rrggbb`); o resto cai na paleta por índice. */
export const COLLAB_PEER_COLOR_PATTERN = /^#[0-9a-fA-F]{6}$/;

/** Paleta de 8 cores dos participantes (espelha `collab::PEER_COLORS`). */
export const COLLAB_PEER_COLORS = [
  '#589aed',
  '#00b1ba',
  '#4eb068',
  '#8ea432',
  '#c09000',
  '#df784e',
  '#d771a4',
  '#9f85e5',
] as const;
