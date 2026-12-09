/** Transporte para execução no navegador conectado ao servidor Axum CLI (`dbml run`) via WebSocket. */

import type { AgentCommand } from '../acp-protocol';
import {
  EXPORT_DOWNLOAD,
  TRANSPORT_COMMAND,
  TRANSPORT_ERROR,
  TRANSPORT_EVENT,
  TRANSPORT_HTTP,
  TRANSPORT_LOG,
  transportRequestFailed,
} from '../constants';
import type {
  ConnectionState,
  GitBaseResult,
  IntrospectRequest,
  IntrospectResult,
  SidecarLayout,
  TestConnectionResult,
  TextPatch,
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

/** Transporte para execução dentro do navegador conectado ao servidor Axum CLI */
export class WebSocketTransport extends BaseHostTransport {
  private ws: WebSocket | null = null;
  private url: string;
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

  constructor(url = `${TRANSPORT_HTTP.WS_SCHEME}${window.location.host}${TRANSPORT_HTTP.WS_PATH}`) {
    super();
    this.url = url;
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
      this.ws.onclose = () => this.handleClose();
    } catch (e) {
      console.warn(TRANSPORT_LOG.WS_CONNECT_ERROR, e);
      this.setConnectionState('offline');
      this.scheduleReconnect();
    }
  }

  private handleOpen(): void {
    this.everOpened = true;
    this.reconnect.reset();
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

  private handleClose(): void {
    rejectAll(this.pending, () => new Error(TRANSPORT_ERROR.CONNECTION_LOST_SAVE));
    rejectAll(this.pendingGitBase, () => new Error(TRANSPORT_ERROR.CONNECTION_LOST_COMPARE));
    this.setConnectionState('offline');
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

  public testConnection(req: IntrospectRequest, signal?: AbortSignal): Promise<TestConnectionResult> {
    return WebSocketTransport.postJson<TestConnectionResult>(TRANSPORT_HTTP.INTROSPECT_TEST_URL, req, signal);
  }

  /** POST no servidor local (`dbml run`), que conecta ao banco; a senha só vai no corpo. */
  public introspect(req: IntrospectRequest, signal?: AbortSignal): Promise<IntrospectResult> {
    return WebSocketTransport.postJson<IntrospectResult>(TRANSPORT_HTTP.INTROSPECT_URL, req, signal);
  }

  private static async postJson<T>(url: string, req: IntrospectRequest, signal?: AbortSignal): Promise<T> {
    const res = await fetch(url, {
      signal,
      method: TRANSPORT_HTTP.METHOD_POST,
      headers: { [TRANSPORT_HTTP.CONTENT_TYPE_HEADER]: TRANSPORT_HTTP.CONTENT_TYPE_JSON },
      body: JSON.stringify(req),
    });
    const body = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(body.error || transportRequestFailed(res.status));
    return body as T;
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
    if (!this.isOpen()) return;
    this.ws!.send(JSON.stringify({ type: TRANSPORT_COMMAND.ACP_COMMAND, payload: command }));
  }
}
