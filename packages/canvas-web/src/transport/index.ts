/**
 * Camada de transporte do Canvas: base comum (`BaseHostTransport`) e implementação para o
 * servidor `dbml run` (`WebSocketTransport`).
 */
export { BaseHostTransport, DocumentVersion, parseGitBaseResult } from './base-transport';
export {
  RECONNECT_BASE_MS,
  RECONNECT_MAX_MS,
  ReconnectPolicy,
  WebSocketTransport,
  reconnectDelay,
  resolveSessionToken,
  resolveWsUrl,
} from './websocket-transport';
export { RoomOnlyTransport, createShellTransport, isRoomOnlyShell } from './room-only-transport';
