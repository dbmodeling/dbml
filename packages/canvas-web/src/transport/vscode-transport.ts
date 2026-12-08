/** Transporte para execução dentro da Webview do VS Code (`postMessage` com o host da extensão). */

import type { AgentCommand } from '../acp-protocol';
import { TRANSPORT_COMMAND, TRANSPORT_ERROR, TRANSPORT_EVENT, TRANSPORT_LOG } from '../constants';
import type {
  Diagnostic,
  GitBaseResult,
  IntrospectRequest,
  IntrospectResult,
  SessionSnapshot,
  SidecarLayout,
  TestConnectionResult,
  TextPatch,
  WorkspaceFileEntry,
} from '../types';
import { BaseHostTransport, type Waiter, rejectAll } from './base-transport';

declare function acquireVsCodeApi(): {
  postMessage(message: unknown): void;
  getState(): unknown;
  setState(state: unknown): void;
};

type VsCodeApi = ReturnType<typeof acquireVsCodeApi>;

let cachedVsCodeApi: VsCodeApi | null = null;
function getVsCodeApi(): VsCodeApi {
  if (cachedVsCodeApi) return cachedVsCodeApi;
  cachedVsCodeApi =
    typeof acquireVsCodeApi === 'function'
      ? acquireVsCodeApi()
      : {
          postMessage: (msg: unknown) => console.log(TRANSPORT_LOG.MOCK_VSCODE_POST, msg),
          getState: () => null,
          setState: () => {},
        };
  return cachedVsCodeApi;
}

/** Mudança incremental do `TextDocument` (offsets UTF-16) enviada pelo host em `delta`. */
type ContentChange = { rangeOffset: number; rangeLength: number; text: string };

/** Mensagem do host (formato livre, validado campo a campo como antes). */
type HostMessage = any;

/** Transporte para execução dentro da Webview do VS Code */
export class VsCodeTransport extends BaseHostTransport {
  private syncedSource: string | null = null;
  private vscode: VsCodeApi;
  private workspaceFilesCallback?: (files: WorkspaceFileEntry[], activeTitle?: string) => void;
  private errorCallback?: (diagnostics: Diagnostic[]) => void;
  private readonly pendingIntrospect = new Map<number, Waiter<IntrospectResult>>();
  private readonly pendingTest = new Map<number, Waiter<TestConnectionResult>>();
  private introspectSeq = 0;

  constructor() {
    super();
    this.vscode = getVsCodeApi();
    window.addEventListener('message', (event) => this.handleMessage(event.data), { signal: this.abort.signal });
  }

  private request(command: string, payload: object = {}): Promise<void> {
    const id = ++this.requestSeq;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.vscode.postMessage({ command, id, ...payload });
    });
  }

  private handleMessage(message: HostMessage): void {
    if (!message) return;
    switch (message.type) {
      case TRANSPORT_EVENT.ACP_EVENT:
        this.emitAcpEvent(message.payload);
        break;
      case TRANSPORT_EVENT.RESULT:
        this.settleResult(message);
        break;
      case TRANSPORT_EVENT.UPDATE:
        this.handleUpdate(message);
        break;
      case TRANSPORT_EVENT.DELTA:
        this.handleDelta(message);
        break;
      case TRANSPORT_EVENT.WORKSPACE_FILES:
        if (this.workspaceFilesCallback) {
          this.workspaceFilesCallback(message.files || [], message.title);
        }
        break;
      case TRANSPORT_EVENT.VSCODE_EXTERNAL_CHANGE:
        if (this.externalChangeCallback) {
          this.externalChangeCallback(message.source);
        }
        break;
      case TRANSPORT_EVENT.DIAGNOSTICS:
        if (this.errorCallback) {
          this.errorCallback(message.diagnostics);
        }
        break;
      case TRANSPORT_EVENT.GIT_BASE_RESULT:
        this.settleGitBase(message);
        break;
      case TRANSPORT_EVENT.TEST_CONNECTION_RESULT:
        VsCodeTransport.settleHostResult(this.pendingTest, message);
        break;
      case TRANSPORT_EVENT.INTROSPECT_RESULT:
        VsCodeTransport.settleHostResult(this.pendingIntrospect, message);
        break;
    }
  }

  /** `update`: documento inteiro. Também responde a um patch recusado (versão velha) e ressincroniza. */
  private handleUpdate(message: HostMessage): void {
    this.version.adopt(message.version);
    if (typeof message.source === 'string') this.syncedSource = message.source;
    if (this.updateCallback) {
      this.updateCallback(message.source, message.layout, {
        title: message.title,
        files: message.files,
        session: message.session,
        guideState: message.guideState,
        saved: message.saved,
        savedSource: message.savedSource,
        autosave: message.autosave,
        documentId: message.documentId,
        version: message.version,
      });
    }
    if (message.files && this.workspaceFilesCallback) {
      this.workspaceFilesCallback(message.files, message.title);
    }
  }

  /** `delta`: aplica as mudanças sobre o último texto sincronizado; sem base, pede o documento de novo. */
  private handleDelta(message: HostMessage): void {
    if (this.syncedSource === null || !Array.isArray(message.changes)) {
      this.ready();
      return;
    }
    let next = this.syncedSource;
    for (const ch of message.changes as ContentChange[]) {
      next = next.slice(0, ch.rangeOffset) + ch.text + next.slice(ch.rangeOffset + ch.rangeLength);
    }
    this.syncedSource = next;
    this.version.adopt(message.version);
    if (this.updateCallback) {
      this.updateCallback(next, undefined, {
        title: message.title,
        saved: message.saved,
        documentId: message.documentId,
        version: message.version,
      });
    }
  }

  /** Resolve/rejeita um pedido `test_connection`/`introspect` pelo `id`. */
  private static settleHostResult<T>(map: Map<number, Waiter<T>>, message: HostMessage): void {
    const p = map.get(message.id);
    map.delete(message.id);
    if (!p) return;
    if (message.error) p.reject(new Error(message.error));
    else p.resolve(message.result as T);
  }

  /** Remove o listener de mensagens e rejeita o que ainda aguarda resposta do host. */
  public close(): void {
    if (this.abort.signal.aborted) return;
    this.abort.abort();
    const error = new Error(TRANSPORT_ERROR.CONNECTION_CLOSED);
    const sameError = () => error;
    rejectAll(this.pending, sameError);
    rejectAll(this.pendingIntrospect, sameError);
    rejectAll(this.pendingTest, sameError);
    rejectAll(this.pendingGitBase, sameError);
  }

  /** O host da extensão lê o arquivo no `HEAD` (`git cat-file`); a Webview não executa processos. */
  public requestGitBase(): Promise<GitBaseResult> {
    const id = ++this.requestSeq;
    return new Promise((resolve, reject) => {
      this.pendingGitBase.set(id, { resolve, reject });
      this.vscode.postMessage({ command: TRANSPORT_COMMAND.GIT_BASE, id });
    });
  }

  public checkDatabaseSupport(): Promise<void> {
    return this.request(TRANSPORT_COMMAND.CHECK_CLI);
  }

  public testConnection(req: IntrospectRequest, signal?: AbortSignal): Promise<TestConnectionResult> {
    return this.hostRequest(this.pendingTest, TRANSPORT_COMMAND.TEST_CONNECTION, req, signal);
  }

  /** O host da extensão executa `dbml import --url` (a Webview não abre sockets). */
  public introspect(req: IntrospectRequest, signal?: AbortSignal): Promise<IntrospectResult> {
    return this.hostRequest(this.pendingIntrospect, TRANSPORT_COMMAND.INTROSPECT, req, signal);
  }

  /** Pedido cancelável de introspecção (`test_connection`/`introspect`), numerado à parte. */
  private hostRequest<T>(
    map: Map<number, Waiter<T>>,
    command: string,
    req: IntrospectRequest,
    signal?: AbortSignal
  ): Promise<T> {
    const id = ++this.introspectSeq;
    return new Promise((resolve, reject) => {
      map.set(id, { resolve, reject });
      signal?.addEventListener('abort', () => {
        if (map.delete(id)) reject(new Error(TRANSPORT_ERROR.INTROSPECT_CANCELLED));
      }, { once: true });
      this.vscode.postMessage({ command, id, request: req });
    });
  }

  public async sendPatch(patch: TextPatch): Promise<void> {
    await this.request(TRANSPORT_COMMAND.APPLY_PATCH, { patch, base_version: this.version.base() });
  }

  public async saveDocument(expected_source: string): Promise<void> {
    await this.request(TRANSPORT_COMMAND.SAVE_DOCUMENT, { expected_source, base_version: this.version.base() });
  }

  public saveLayout(layout: SidecarLayout): Promise<void> {
    return this.request(TRANSPORT_COMMAND.SAVE_LAYOUT, { layout });
  }

  public async exportFile(filename: string, content: string, isBinary: boolean): Promise<void> {
    await this.request(TRANSPORT_COMMAND.EXPORT_FILE, { filename, content, isBinary });
  }

  public async openFile(path: string): Promise<void> {
    await this.request(TRANSPORT_COMMAND.OPEN_FILE, { path });
  }

  /** Avisa o host que a Webview está montada e pronta para receber o documento. */
  public ready(): void {
    this.vscode.postMessage({ command: TRANSPORT_COMMAND.READY });
  }

  /** Publica os diagnósticos do Wasm na aba nativa Problems do VS Code. */
  public sendDiagnostics(diagnostics: Diagnostic[]): void {
    this.vscode.postMessage({ command: TRANSPORT_COMMAND.DIAGNOSTICS, diagnostics });
  }

  public async createNewFile(): Promise<void> {
    this.vscode.postMessage({
      command: TRANSPORT_COMMAND.NEW_FILE,
    });
  }

  public saveGuideState(state: { onboardingDone: boolean; lastSeenVersion: string | null }): void {
    this.vscode.postMessage({ command: TRANSPORT_COMMAND.SAVE_GUIDE_STATE, state });
  }

  public getSession(): SessionSnapshot | null {
    const s = this.vscode.getState();
    return s && typeof s === 'object' ? (s as SessionSnapshot) : null;
  }

  public saveSession(session: SessionSnapshot): void {
    this.vscode.setState(session);
    this.vscode.postMessage({
      command: TRANSPORT_COMMAND.SAVE_SESSION,
      session,
    });
  }

  public onWorkspaceFilesUpdated(callback: (files: WorkspaceFileEntry[], activeTitle?: string) => void): void {
    this.workspaceFilesCallback = callback;
  }

  public onError(callback: (diagnostics: Diagnostic[]) => void): void {
    this.errorCallback = callback;
  }

  public sendAcpCommand(command: AgentCommand): void {
    this.vscode.postMessage({ command: TRANSPORT_COMMAND.ACP_COMMAND, payload: command });
  }
}
