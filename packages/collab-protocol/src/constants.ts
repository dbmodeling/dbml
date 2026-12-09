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
  ENCRYPTED_FLAG: 0x80,
} as const;

const COLLAB_MAX_SYNC_FRAME_BYTES = 2 * 1024 * 1024;
const COLLAB_MAX_ROUTED_PEER_ID_BYTES = 64;
/** 1B tag + 1B comprimento do `peer_id`. */
const COLLAB_ROUTED_HEADER_LEN = 2;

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
  /** Algoritmo do hash dos tokens registrados no relay. */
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
} as const;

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
