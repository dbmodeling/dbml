/**
 * Barrel da camada de transporte: a implementação vive em `./transport/` (base + WebSocket).
 * Mantém a API exportada e os imports existentes (`src/index.ts`, workbench, testes e CLI).
 */
export {
  RECONNECT_BASE_MS,
  RECONNECT_MAX_MS,
  RoomOnlyTransport,
  WebSocketTransport,
  createShellTransport,
  isRoomOnlyShell,
  parseGitBaseResult,
  reconnectDelay,
  resolveSessionToken,
  resolveWsUrl,
} from './transport/index';
