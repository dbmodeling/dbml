/**
 * Camada de transporte do Canvas: base comum (`BaseHostTransport`) e as implementações para a
 * Webview do VS Code (`VsCodeTransport`) e para o servidor `dbml run` (`WebSocketTransport`).
 */
export { BaseHostTransport, DocumentVersion, parseGitBaseResult } from './base-transport';
export { VsCodeTransport } from './vscode-transport';
export { RECONNECT_BASE_MS, RECONNECT_MAX_MS, ReconnectPolicy, WebSocketTransport, reconnectDelay } from './websocket-transport';
