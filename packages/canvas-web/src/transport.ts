/**
 * Barrel da camada de transporte: a implementação vive em `./transport/` (base + VS Code + WebSocket).
 * Mantém a API exportada e os imports existentes (`src/index.ts`, workbench, testes, CLI e VS Code).
 */
export {
  RECONNECT_BASE_MS,
  RECONNECT_MAX_MS,
  VsCodeTransport,
  WebSocketTransport,
  parseGitBaseResult,
  reconnectDelay,
} from './transport/index';
