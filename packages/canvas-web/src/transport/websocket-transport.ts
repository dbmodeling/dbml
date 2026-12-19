/** Transporte para execução no navegador conectado ao servidor Axum CLI (`dbml run`) via WebSocket. */

import type { AgentCommand } from '../acp-protocol';
import {
  CONNECTIONS_HTTP,
  EXPORT_DOWNLOAD,
  SESSION_TOKEN,
  TRANSPORT_COMMAND,
  TRANSPORT_ERROR,
  TRANSPORT_EVENT,
  TRANSPORT_HTTP,
  TRANSPORT_LOG,
  transportRequestFailed,
} from '../constants';
import type {
  ConnectionDeleteResponse,
  ConnectionMutationResponse,
  ConnectionState,
  ConnectionsApiError,
  ConnectionsSnapshot,
  CreateSavedConnectionRequest,
  GitBaseResult,
  GroupDeleteResponse,
  GroupMutationResponse,
  IntrospectPayload,
  IntrospectResult,
  SidecarLayout,
  TestConnectionResult,
  TextPatch,
  UpdateSavedConnectionRequest,
} from '../types';
import { BaseHostTransport, rejectAll } from './base-transport';

export const RECONNECT_BASE_MS = 1000;
export const RECONNECT_MAX_MS = 30000;

/**
 * Espera antes da próxima tentativa de reconexão: backoff exponencial com
 * jitter ("equal jitter": metade fixa + metade aleatória), limitado a 30 s.
 */
export function reconnectDelay(attempt: number, random: () => number = Math.random): number {
  const ceiling = Math.min(RECONNECT_MAX_MS, RECONNECT_BASE_MS * 2 ** Math.max(0, attempt));
  return Math.round(ceiling / 2 + (random() * ceiling) / 2);
}

/**
 * Agenda reconexões com backoff (`reconnectDelay`). Com a aba oculta não agenda nada: espera o
 * `visibilitychange` e recomeça do zero.
 */
export class ReconnectPolicy {
  private timer: number | null = null;
  private attempts = 0;
  /** Aba oculta: nenhuma tentativa agendada até `visibilitychange`. */
  private waitingVisible = false;

  constructor(private readonly reconnect: () => void) {}

  /** Conexão aberta: a próxima queda recomeça o backoff. */
  public reset(): void {
    this.attempts = 0;
  }

  public schedule(): void {
    if (this.timer !== null) return;
    if (document.hidden) {
      this.waitingVisible = true;
      return;
    }
    const delay = reconnectDelay(this.attempts++);
    this.timer = window.setTimeout(() => {
      this.timer = null;
      this.reconnect();
    }, delay);
  }

  /** Aba voltou a ficar visível: devolve `true` se havia reconexão aguardando (e zera o backoff). */
  public takeVisible(): boolean {
    if (document.hidden || !this.waitingVisible) return false;
    this.waitingVisible = false;
    this.attempts = 0;
    return true;
  }

  public cancel(): void {
    if (this.timer !== null) window.clearTimeout(this.timer);
    this.timer = null;
  }
}

type QueuedPatch = { patch: TextPatch; resolve: () => void; reject: (e: Error) => void };

// Mensagem do servidor (JSON livre, validado campo a campo como antes).
type ServerMessage = any;

/**
 * Lê o token de sessão na ordem: memória (`__DBML_TOKEN__`), URL inicial (`?token=`, salvo em
 * memória e `sessionStorage` e removido com `history.replaceState`), e `sessionStorage`.
 * Nunca recoloca o token na URL nem em query strings.
 */
export function resolveSessionToken(): string | null {
  const win = typeof window !== 'undefined' ? (window as unknown as Record<string, unknown>) : null;
  if (win) {
    const inMem = win[SESSION_TOKEN.GLOBAL_NAME];
    if (typeof inMem === 'string' && inMem.length > 0) return inMem;
  }
  if (typeof window !== 'undefined' && window.location) {
    try {
      const params = new URLSearchParams(window.location.search);
      const fromUrl = params.get(SESSION_TOKEN.QUERY_PARAM);
      if (fromUrl) {
        if (win) win[SESSION_TOKEN.GLOBAL_NAME] = fromUrl;
        try {
          window.sessionStorage?.setItem(SESSION_TOKEN.STORAGE_KEY, fromUrl);
        } catch {
          // ignore storage errors
        }
        params.delete(SESSION_TOKEN.QUERY_PARAM);
        const rest = params.toString();
        const cleanUrl = `${window.location.pathname}${rest ? `?${rest}` : ''}${window.location.hash}`;
        window.history?.replaceState(null, '', cleanUrl);
        return fromUrl;
      }
    } catch {
      // ignore URL/history errors
    }
  }
  try {
    const fromStorage = typeof sessionStorage !== 'undefined'
      ? sessionStorage.getItem(SESSION_TOKEN.STORAGE_KEY)
      : null;
    if (fromStorage) {
      if (win) win[SESSION_TOKEN.GLOBAL_NAME] = fromStorage;
      return fromStorage;
    }
  } catch {
    // ignore storage errors
  }
  return null;
}

/** URL do `/ws` do servidor que serviu a página: `wss://` quando a página é HTTPS (atrás de proxy TLS). */
export function resolveWsUrl(loc: Pick<Location, 'protocol' | 'host'> = window.location): string {
  const scheme = loc.protocol === TRANSPORT_HTTP.PAGE_PROTOCOL_SECURE ? TRANSPORT_HTTP.WS_SCHEME_SECURE : TRANSPORT_HTTP.WS_SCHEME;
  return `${scheme}${loc.host}${TRANSPORT_HTTP.WS_PATH}`;
}

/** Transporte para execução dentro do navegador conectado ao servidor Axum CLI */
export class WebSocketTransport extends BaseHostTransport {
  private ws: WebSocket | null = null;
  private url: string;
  private readonly sessionToken: string | null;
  private connectionState: ConnectionState = 'connecting';
  private connectionCallback?: (state: ConnectionState) => void;
  private readonly reconnect = new ReconnectPolicy(() => this.connect());
  private closed = false;
  private hasSynced = false;
  /** O socket já abriu alguma vez (antes disso, falhas seguidas indicam que não há `/ws` neste servidor). */
  private everOpened = false;
  private initialFailures = 0;
  /** Edições feitas enquanto o socket estava fora do ar, aguardando reconexão (#75). */
  private offlinePatches: QueuedPatch[] = [];
  private pendingLayout: { layout: SidecarLayout; expected_file?: string } | null = null;

  constructor(
    url = resolveWsUrl(),
    sessionToken: string | null = resolveSessionToken(),
  ) {
    super();
    this.url = url;
    this.sessionToken = sessionToken;
    document.addEventListener('visibilitychange', () => this.onVisibility(), { signal: this.abort.signal });
    window.addEventListener(
      'beforeunload',
      (e) => {
        if (this.offlinePatches.length > 0 || this.pendingLayout !== null) {
          e.preventDefault();
          e.returnValue = '';
        }
      },
      { signal: this.abort.signal }
    );
    this.connect();
  }

  private isOpen(): boolean {
    return this.ws !== null && this.ws.readyState === WebSocket.OPEN;
  }

  private request(type: string, payload: unknown): Promise<void> {
    if (!this.isOpen()) return Promise.reject(new Error(TRANSPORT_ERROR.DISCONNECTED_SAVE));
    const id = ++this.requestSeq;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      try { this.ws!.send(JSON.stringify({ type, payload, id })); }
      catch (error) { this.pending.delete(id); reject(error); }
    });
  }

  /** Encerra o socket e impede novas reconexões (idempotente). */
  public close(): void {
    if (this.closed) return;
    this.closed = true;
    this.abort.abort();
    this.reconnect.cancel();
    const ws = this.ws;
    this.ws = null;
    if (ws) {
      ws.onopen = ws.onmessage = ws.onclose = null;
      ws.close();
    }
    const closedError = () => new Error(TRANSPORT_ERROR.CONNECTION_CLOSED);
    rejectAll(this.pending, closedError);
    rejectAll(this.pendingGitBase, closedError);
    for (const q of this.offlinePatches.splice(0)) q.reject(closedError());
    this.pendingLayout = null;
    this.connectionCallback = undefined;
  }

  private onVisibility(): void {
    if (this.closed || !this.reconnect.takeVisible()) return;
    this.connect();
  }

  private scheduleReconnect(): void {
    if (this.closed) return;
    this.reconnect.schedule();
  }

  private setConnectionState(state: ConnectionState): void {
    if (state === this.connectionState) return;
    this.connectionState = state;
    this.connectionCallback?.(state);
  }

  public onConnectionChange(callback: (state: ConnectionState) => void): void {
    this.connectionCallback = callback;
    callback(this.connectionState);
  }

  private connect(): void {
    this.setConnectionState('connecting');
    try {
      this.ws = new WebSocket(this.url);
      this.ws.onopen = () => this.handleOpen();
      this.ws.onmessage = (event) => this.handleRawMessage(event.data);
      this.ws.onclose = (event) => this.handleClose(event);
    } catch (e) {
      console.warn(TRANSPORT_LOG.WS_CONNECT_ERROR, e);
      this.setConnectionState('offline');
      this.scheduleReconnect();
    }
  }

  private handleOpen(): void {
    this.everOpened = true;
    this.reconnect.reset();
    if (this.sessionToken) {
      this.ws?.send(JSON.stringify({
        type: TRANSPORT_COMMAND.AUTH,
        payload: { token: this.sessionToken },
      }));
    }
    this.setConnectionState('online');
  }

  private handleRawMessage(data: string): void {
    try {
      this.handleMessage(JSON.parse(data));
    } catch (e) {
      console.error(TRANSPORT_LOG.WS_MESSAGE_ERROR, e);
    }
  }

  private handleMessage(msg: ServerMessage): void {
    if (msg.type === TRANSPORT_EVENT.RESULT) {
      this.settleResult(msg);
    } else if (msg.type === TRANSPORT_EVENT.GIT_BASE_RESULT) {
      this.settleGitBase(msg);
    } else if (
      msg.type === TRANSPORT_EVENT.INIT ||
      msg.type === TRANSPORT_EVENT.UPDATE ||
      msg.type === TRANSPORT_EVENT.PATCH_REJECTED
    ) {
      this.handleDocumentMessage(msg);
    } else if (msg.type === TRANSPORT_EVENT.EXTERNAL_CHANGE) {
      this.version.adopt(msg.version);
      if (this.externalChangeCallback) {
        this.externalChangeCallback(msg.source, msg.documentId);
      }
    } else if (msg.type === TRANSPORT_EVENT.ACP_EVENT && msg.payload) {
      this.acpEventCallback?.(msg.payload);
    } else if (msg.type === TRANSPORT_EVENT.CONNECTIONS_CHANGED) {
      this.connectionsChangedCallback?.();
    }
  }

  /**
   * `init` abre uma conexão nova (o servidor pode ter reiniciado): a versão é a dele.
   * `patch_rejected` traz o estado atual do documento para o cliente ressincronizar; o erro
   * do pedido chega em seguida no `result` (e é ele que avisa o usuário).
   */
  private handleDocumentMessage(msg: ServerMessage): void {
    const isInit = msg.type === TRANSPORT_EVENT.INIT;
    this.version.adopt(msg.version, isInit);
    if (isInit && this.handleInit(msg.source)) return;
    if (this.updateCallback) {
      this.updateCallback(msg.source, msg.layout, {
        title: msg.title,
        files: msg.files,
        session: msg.session,
        saved: msg.saved,
        documentId: msg.documentId,
        version: msg.version,
        emptyWorkspace: msg.emptyWorkspace === true,
      });
    }
  }

  /**
   * Conexão (re)aberta: reenvia as edições feitas offline se o documento não mudou nesse meio-tempo
   * (senão as rejeita) e o layout pendente. Devolve `true` quando reenviou, sem repassar o `init`.
   */
  private handleInit(source: unknown): boolean {
    this.hasSynced = true;
    if (this.offlinePatches.length > 0) {
      const queued = this.offlinePatches.splice(0);
      if (queued[0].patch.expected_source === source) {
        void this.flushOfflinePatches(queued);
        this.flushPendingLayout();
        return true;
      }
      for (const q of queued) {
        q.reject(new Error(TRANSPORT_ERROR.OFFLINE_CONFLICT));
      }
    }
    this.flushPendingLayout();
    return false;
  }

  private handleClose(event?: CloseEvent): void {
    rejectAll(this.pending, () => new Error(TRANSPORT_ERROR.CONNECTION_LOST_SAVE));
    rejectAll(this.pendingGitBase, () => new Error(TRANSPORT_ERROR.CONNECTION_LOST_COMPARE));
    this.setConnectionState('offline');
    // o servidor encerra a sessão do agente junto com o socket: o painel não pode seguir em Ready/Busy
    this.emitAcpEvent({ type: 'stateChanged', state: 'disconnected' });
    if (event?.code === SESSION_TOKEN.WS_CLOSE_UNAUTHORIZED) return;
    // Nunca abriu e falhou de novo: o servidor não expõe `/ws` (ex.: shell do `dbml relay`, que responde
    // 404). Desiste em silêncio, sem laço de reconexão.
    if (!this.everOpened && ++this.initialFailures >= TRANSPORT_HTTP.MAX_INITIAL_CONNECT_FAILURES) return;
    this.scheduleReconnect();
  }

  private async flushOfflinePatches(queued: QueuedPatch[]): Promise<void> {
    for (let i = 0; i < queued.length; i++) {
      const item = queued[i];
      try {
        await this.request(TRANSPORT_COMMAND.APPLY_PATCH, this.patchPayload(item.patch));
        item.resolve();
      } catch (err) {
        const e = err instanceof Error ? err : new Error(String(err));
        item.reject(e);
        for (let j = i + 1; j < queued.length; j++) queued[j].reject(e);
        return;
      }
    }
  }

  /** Payload de `apply_patch`: `base_version` primeiro, como o servidor sempre recebeu. */
  private patchPayload(patch: TextPatch): object {
    const { byte_start, byte_end, new_text, expected_source, expected_file } = patch;
    const base_version = this.version.base();
    return { base_version, byte_start, byte_end, new_text, expected_source, expected_file };
  }

  private flushPendingLayout(): void {
    const pending = this.pendingLayout;
    if (!pending || !this.isOpen()) return;
    this.pendingLayout = null;
    void this.request(TRANSPORT_COMMAND.SAVE_LAYOUT, pending).catch(() => {});
  }

  public async sendPatch(patch: TextPatch): Promise<void> {
    const payload = this.patchPayload(patch);
    if (this.hasSynced && !this.isOpen()) {
      return new Promise((resolve, reject) => {
        this.offlinePatches.push({ patch, resolve, reject });
      });
    }
    await this.request(TRANSPORT_COMMAND.APPLY_PATCH, payload);
  }

  public async saveDocument(expected_source: string, expected_file?: string): Promise<void> {
    const base_version = this.version.base();
    await this.request(TRANSPORT_COMMAND.SAVE_DOCUMENT, { base_version, expected_source, expected_file });
  }

  /** Pede ao servidor local (`dbml run`) o arquivo ativo no `HEAD` do git; somente leitura. */
  public requestGitBase(documentId?: string): Promise<GitBaseResult> {
    if (!this.isOpen()) return Promise.reject(new Error(TRANSPORT_ERROR.DISCONNECTED_COMPARE));
    const id = ++this.requestSeq;
    return new Promise((resolve, reject) => {
      this.pendingGitBase.set(id, { resolve, reject });
      try { this.ws!.send(JSON.stringify({ type: TRANSPORT_COMMAND.GIT_BASE, payload: { expected_file: documentId ?? '' }, id })); }
      catch (error) { this.pendingGitBase.delete(id); reject(error); }
    });
  }

  public testConnection(req: IntrospectPayload, signal?: AbortSignal): Promise<TestConnectionResult> {
    return WebSocketTransport.postJson<TestConnectionResult>(TRANSPORT_HTTP.INTROSPECT_TEST_URL, req, signal);
  }

  /** POST no servidor local (`dbml run`), que conecta ao banco; a senha só vai no corpo. */
  public introspect(req: IntrospectPayload, signal?: AbortSignal): Promise<IntrospectResult> {
    return WebSocketTransport.postJson<IntrospectResult>(TRANSPORT_HTTP.INTROSPECT_URL, req, signal);
  }

  public listConnections(): Promise<ConnectionsSnapshot> {
    return WebSocketTransport.requestJson<ConnectionsSnapshot>(CONNECTIONS_HTTP.METHOD_GET, CONNECTIONS_HTTP.BASE);
  }

  public createConnection(req: CreateSavedConnectionRequest): Promise<ConnectionMutationResponse> {
    return WebSocketTransport.requestJson<ConnectionMutationResponse>(
      CONNECTIONS_HTTP.METHOD_POST,
      CONNECTIONS_HTTP.BASE,
      req
    );
  }

  public updateConnection(
    id: string,
    expectedRev: number,
    req: UpdateSavedConnectionRequest
  ): Promise<ConnectionMutationResponse> {
    return WebSocketTransport.requestJson<ConnectionMutationResponse>(
      CONNECTIONS_HTTP.METHOD_PATCH,
      CONNECTIONS_HTTP.connectionUrl(id),
      req,
      expectedRev
    );
  }

  public deleteConnection(id: string, expectedRev: number): Promise<ConnectionDeleteResponse> {
    return WebSocketTransport.requestJson<ConnectionDeleteResponse>(
      CONNECTIONS_HTTP.METHOD_DELETE,
      CONNECTIONS_HTTP.connectionUrl(id),
      undefined,
      expectedRev
    );
  }

  public restoreConnection(id: string): Promise<ConnectionMutationResponse> {
    return WebSocketTransport.requestJson<ConnectionMutationResponse>(
      CONNECTIONS_HTTP.METHOD_POST,
      CONNECTIONS_HTTP.restoreUrl(id),
      {}
    );
  }

  public createConnectionGroup(name: string): Promise<GroupMutationResponse> {
    return WebSocketTransport.requestJson<GroupMutationResponse>(
      CONNECTIONS_HTTP.METHOD_POST,
      CONNECTIONS_HTTP.GROUPS,
      { name }
    );
  }

  public updateConnectionGroup(
    id: string,
    expectedRev: number,
    req: { name?: string; collapsed?: boolean }
  ): Promise<GroupMutationResponse> {
    return WebSocketTransport.requestJson<GroupMutationResponse>(
      CONNECTIONS_HTTP.METHOD_PATCH,
      CONNECTIONS_HTTP.groupUrl(id),
      req,
      expectedRev
    );
  }

  public deleteConnectionGroup(id: string, expectedRev: number): Promise<GroupDeleteResponse> {
    return WebSocketTransport.requestJson<GroupDeleteResponse>(
      CONNECTIONS_HTTP.METHOD_DELETE,
      CONNECTIONS_HTTP.groupUrl(id),
      undefined,
      expectedRev
    );
  }

  private static async requestJson<T>(
    method: string,
    url: string,
    bodyPayload?: unknown,
    ifMatchRev?: number,
    signal?: AbortSignal
  ): Promise<T> {
    const token = resolveSessionToken();
    const headers: Record<string, string> = {};
    if (bodyPayload !== undefined) {
      headers[TRANSPORT_HTTP.CONTENT_TYPE_HEADER] = TRANSPORT_HTTP.CONTENT_TYPE_JSON;
    }
    if (ifMatchRev !== undefined) {
      headers[CONNECTIONS_HTTP.HEADER_IF_MATCH] = String(ifMatchRev);
    }
    if (token) {
      headers[SESSION_TOKEN.HEADER_NAME] = token;
    }
    const res = await fetch(url, {
      signal,
      method,
      headers,
      body: bodyPayload !== undefined ? JSON.stringify(bodyPayload) : undefined,
    });
    const body = (await res.json().catch(() => ({}))) as {
      error?: string;
      code?: string;
      connection_id?: string;
    };
    if (!res.ok) {
      const err = new Error(body.error || transportRequestFailed(res.status)) as ConnectionsApiError;
      err.status = res.status;
      if (typeof body.code === 'string') err.code = body.code;
      if (typeof body.connection_id === 'string') err.connection_id = body.connection_id;
      throw err;
    }
    return body as T;
  }

  private static async postJson<T>(url: string, req: IntrospectPayload, signal?: AbortSignal): Promise<T> {
    return WebSocketTransport.requestJson<T>(TRANSPORT_HTTP.METHOD_POST, url, req, undefined, signal);
  }

  public saveLayout(layout: SidecarLayout, expected_file?: string): Promise<void> {
    if (!this.isOpen()) {
      this.pendingLayout = { layout, expected_file };
      return Promise.resolve();
    }
    return this.request(TRANSPORT_COMMAND.SAVE_LAYOUT, { layout, expected_file });
  }

  public async exportFile(filename: string, content: string, isBinary: boolean): Promise<void> {
    const blob = isBinary ? WebSocketTransport.binaryBlob(filename, content) : WebSocketTransport.textBlob(filename, content);
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = filename;
    document.body.appendChild(a);
    a.click();
    document.body.removeChild(a);
    URL.revokeObjectURL(url);
  }

  /** PNG/JPEG chegam em base64. */
  private static binaryBlob(filename: string, content: string): Blob {
    const binaryString = atob(content);
    const bytes = new Uint8Array(binaryString.length);
    for (let i = 0; i < binaryString.length; i++) {
      bytes[i] = binaryString.charCodeAt(i);
    }
    const mime =
      filename.endsWith(EXPORT_DOWNLOAD.JPG_EXT) || filename.endsWith(EXPORT_DOWNLOAD.JPEG_EXT)
        ? EXPORT_DOWNLOAD.MIME_JPEG
        : EXPORT_DOWNLOAD.MIME_PNG;
    return new Blob([bytes], { type: mime });
  }

  private static textBlob(filename: string, content: string): Blob {
    const mime = filename.endsWith(EXPORT_DOWNLOAD.SVG_EXT) ? EXPORT_DOWNLOAD.MIME_SVG : EXPORT_DOWNLOAD.MIME_TEXT;
    return new Blob([content], { type: mime });
  }

  public openFile(path: string): Promise<void> {
    return this.request(TRANSPORT_COMMAND.OPEN_FILE, path);
  }

  public sendAcpCommand(command: AgentCommand): void {
    if (!this.isOpen()) {
      this.emitAcpEvent({ type: 'error', message: TRANSPORT_ERROR.ACP_OFFLINE });
      return;
    }
    this.ws!.send(JSON.stringify({ type: TRANSPORT_COMMAND.ACP_COMMAND, payload: command }));
  }
}
