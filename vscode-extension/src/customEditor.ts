import * as vscode from 'vscode';
import {
  DIAGRAM_COMMAND,
  DIAGRAM_EVENT,
  type DiagramToHost,
  type DocumentSnapshot,
  type ExportImageFormat,
  type HostToDiagram,
  type PresenceBody,
} from '../shared/protocol.js';
import type { AcpHost } from './acpHost.js';
import { webAcpHost } from './acpHost.web.js';
import { base64ToBytes } from './base64.js';
import type { CliHost } from './cliHost.js';
import {
  ACKNOWLEDGED_COMMANDS,
  CSP_NONCE_BYTES,
  HEX_PAD_CHAR,
  HEX_PAD_LEN,
  HEX_RADIX,
  NATIVE_FLOW_COMMAND,
  NATIVE_FLOW_TEXT,
  OUTPUT_CHANNEL_NAME,
  SERIALIZED_COMMANDS,
  TEXT_CHANGE_DEBOUNCE_MS,
  WEBVIEW_CODICON_STYLE,
  WEBVIEW_CODICONS_BUNDLED,
  WEBVIEW_DIAGRAM_BUNDLE,
  WEBVIEW_DIST_DIR,
  WEBVIEW_WASM_BUNDLE,
  UNTITLED_SCHEME,
} from './constants.js';
import { buildDiagramHtml } from './diagramHtml.js';
import { DiagramEditorStore } from './diagramStore.js';
import { ExportRequests, type ExportDataReply } from './exportRequests.js';
import { parseDiagramMessage } from './messages.js';
import { writeSidecarAtomic } from './sidecarFile.js';
import { displayPath } from './workspaceFiles.js';

/**
 * Ganchos da sala ao vivo (ADR 0013) que o editor chama; implementados pelo `CollabManager`.
 * Sem sala ativa para o documento, todos são no-op.
 */
export interface CollabEditorHooks {
  /** `true` quando o sidecar não deve ir ao disco (sala ativa e este peer não é o Host). */
  suppressSidecarWrite(documentId: string): boolean;
  onLocalLayout(documentId: string, layout: Record<string, unknown>, moved: readonly string[]): void;
  onPresence(documentId: string, presence: PresenceBody): void;
  onFollowStopped(documentId: string): void;
  /** Um diagrama do documento ficou pronto (reenviar o estado da sala). */
  onEditorReady(documentId: string): void;
  /** O documento tem sala ao vivo ativa. */
  hasSession(documentId: string): boolean;
  /** Um diagrama do documento fechou; `remaining` é quantos ainda restam abertos. */
  onEditorClosed(documentId: string, remaining: number): void;
}

/** Estado de um editor aberto que a sala ao vivo precisa ler e trocar. */
interface OpenEditor {
  documentId: string;
  sidecarUri: vscode.Uri | undefined;
  webview: vscode.Webview;
  getLayout(): unknown;
  setLayout(layout: unknown): void;
}

/** Destino das mensagens descartadas e avisos do host (satisfeito por `OutputChannel`). */
export interface HostLog {
  appendLine(line: string): void;
}

export class DbmlCustomEditorProvider implements vscode.CustomTextEditorProvider {
  public static readonly viewType = 'dbmodeling.editor';

  constructor(
    private readonly context: vscode.ExtensionContext,
    _cli?: CliHost,
    _acp: AcpHost = webAcpHost,
    /** Estado por editor (outline/seleção/status) para as views nativas e a status bar. */
    public readonly store: DiagramEditorStore = new DiagramEditorStore(),
    private log: HostLog | undefined = undefined
  ) {}

  /** Canal "DB Modeling": criado só quando há algo a registrar. */
  private logLine(line: string): void {
    this.log ??= vscode.window.createOutputChannel(OUTPUT_CHANNEL_NAME);
    this.log.appendLine(line);
  }

  public static register(
    context: vscode.ExtensionContext,
    diagnostics: vscode.DiagnosticCollection,
    cli: CliHost,
    acp: AcpHost = webAcpHost,
    store: DiagramEditorStore = new DiagramEditorStore(),
    log?: HostLog
  ): vscode.Disposable {
    return DbmlCustomEditorProvider.registerWithProvider(context, diagnostics, cli, acp, store, log).disposable;
  }

  /** Como `register`, mas devolve também o provider (as views nativas e a status bar falam com os editores por ele). */
  public static registerWithProvider(
    context: vscode.ExtensionContext,
    diagnostics: vscode.DiagnosticCollection,
    cli: CliHost,
    acp: AcpHost = webAcpHost,
    store: DiagramEditorStore = new DiagramEditorStore(),
    log?: HostLog
  ): { provider: DbmlCustomEditorProvider; disposable: vscode.Disposable } {
    const provider = new DbmlCustomEditorProvider(context, cli, acp, store, log);
    provider.diagnostics = diagnostics;
    context.subscriptions.push(vscode.workspace.onDidCloseTextDocument((document) => diagnostics.delete(document.uri)));
    const disposable = vscode.window.registerCustomEditorProvider(DbmlCustomEditorProvider.viewType, provider, {
      // Webview oculta é descartada (libera DOM, SVG e instância Wasm); ao voltar, 'ready' reenvia texto e layout.
      webviewOptions: { retainContextWhenHidden: false },
      supportsMultipleEditorsPerDocument: true,
    });
    return { provider, disposable };
  }

  /** Coleção do Problems; a status bar lê a contagem de erros do documento ativo. */
  public diagnostics?: vscode.DiagnosticCollection;
  /** Webviews dos editores abertos, para o host falar com o diagrama ativo (ex.: `set_zoom`, `run_action`, `reveal`). */
  private readonly webviews = new Map<string, vscode.Webview>();
  private readonly exportRequests = new ExportRequests();
  private readonly edits = new WeakMap<vscode.TextDocument, Promise<void>>();
  /** Editores abertos (para a sala ao vivo ler/trocar o sidecar em memória e falar com os webviews). */
  private readonly openEditors = new Map<string, OpenEditor>();
  private collab: CollabEditorHooks | undefined;
  /**
   * Último sidecar em memória de documentos em sala cujo último diagrama fechou: o layout remoto não se
   * perde (o Host ainda grava por cima dele) e reabrir o diagrama o recupera (quem entra nunca grava disco).
   */
  private readonly orphanLayouts = new Map<string, unknown>();

  /** Liga a sala ao vivo aos editores (chamado uma vez na ativação). */
  public setCollabHooks(hooks: CollabEditorHooks): void {
    this.collab = hooks;
  }

  private editorsOf(documentId: string): OpenEditor[] {
    return [...this.openEditors.values()].filter((e) => e.documentId === documentId);
  }

  /** Manda `message` a todos os diagramas abertos de um documento. */
  public postToDocument(documentId: string, message: HostToDiagram): void {
    for (const editor of this.editorsOf(documentId)) void editor.webview.postMessage(message);
  }

  /** Sidecar em memória do documento (o do primeiro editor aberto), ou `null`. */
  public readLayout(documentId: string): unknown {
    return this.editorsOf(documentId)[0]?.getLayout() ?? this.orphanLayouts.get(documentId) ?? null;
  }

  /** Troca o sidecar em memória de todos os editores do documento (sem gravar no disco). */
  public setLayout(documentId: string, layout: Record<string, unknown>): void {
    const editors = this.editorsOf(documentId);
    for (const editor of editors) editor.setLayout(layout);
    if (editors.length === 0) this.orphanLayouts.set(documentId, layout);
  }

  /** Grava o sidecar do documento no disco (escrita atômica, chaves ordenadas). */
  public async persistLayout(documentId: string, layout: Record<string, unknown>): Promise<void> {
    // Sem diagrama aberto o sidecar continua gravável: o caminho vem do próprio documento.
    const docUri = vscode.Uri.parse(documentId);
    const uri = this.editorsOf(documentId).find((e) => e.sidecarUri)?.sidecarUri ?? (docUri.scheme === UNTITLED_SCHEME ? undefined : this.getSidecarUri(docUri));
    if (uri) await writeSidecarAtomic(uri, layout);
  }

  /** Envia uma mensagem ao diagrama de um editor aberto; `false` se o editor já fechou. */
  public async postToEditor(editorId: string, message: HostToDiagram): Promise<boolean> {
    return (await this.webviews.get(editorId)?.postMessage(message)) ?? false;
  }

  /** Pede ao diagrama de um editor aberto a imagem do esquema (ticket 11); rejeita se ele não responder. */
  public async requestExport(editorId: string, format: ExportImageFormat): Promise<ExportDataReply> {
    const { id, reply } = this.exportRequests.begin(format);
    if (!(await this.postToEditor(editorId, { type: DIAGRAM_EVENT.EXPORT_REQUEST, id, format }))) {
      this.exportRequests.fail(id, new Error(NATIVE_FLOW_TEXT.IMAGE_NOT_DELIVERED));
    }
    return reply;
  }

  public async resolveCustomTextEditor(
    document: vscode.TextDocument,
    webviewPanel: vscode.WebviewPanel,
    _token: vscode.CancellationToken
  ): Promise<void> {
    const webview = webviewPanel.webview;
    const editorId = this.store.register(document.uri.toString());
    this.webviews.set(editorId, webview);
    // `active` vira false assim que outra webview/view (ex.: Properties) ganha o foco; limpar o diagrama ativo
    // aqui deixava o Properties sem documento. Quem limpa é `registerActiveDiagramTracking` (outra aba ativa)
    // e o `unregister` (painel fechado).
    const viewStateSub = webviewPanel.onDidChangeViewState(() => {
      this.store.setFocused(editorId, webviewPanel.active);
      if (webviewPanel.active) this.store.setActive(editorId);
    });
    this.store.setFocused(editorId, webviewPanel.active);
    if (webviewPanel.active) this.store.setActive(editorId);

    webview.options = {
      enableScripts: true,
      localResourceRoots: [vscode.Uri.joinPath(this.context.extensionUri, WEBVIEW_DIST_DIR)],
    };
    webview.html = this.getHtmlForWebview(webview);

    const sidecarUri = this.getSidecarUri(document.uri);
    const canSidecar = document.uri.scheme !== UNTITLED_SCHEME;
    let layoutData: unknown = null;
    if (canSidecar) {
      try {
        const bytes = await vscode.workspace.fs.readFile(sidecarUri);
        layoutData = JSON.parse(new TextDecoder().decode(bytes));
      } catch {
        // Sidecar ainda não existe — auto-layout na primeira abertura
      }
    }

    const title = () => document.uri.path.split('/').pop() || 'schema.dbml';
    const documentId = document.uri.toString();
    // Diagrama reaberto durante uma sala: volta o layout em memória (o do disco pode estar defasado).
    if (this.orphanLayouts.has(documentId)) {
      if (this.collab?.hasSession(documentId)) layoutData = this.orphanLayouts.get(documentId);
      this.orphanLayouts.delete(documentId);
    }
    const snapshot = (layout?: unknown): DocumentSnapshot => ({
      documentId,
      version: document.version,
      saved: !document.isDirty,
      title: title(),
      source: document.getText(),
      ...(layout !== undefined ? { layout } : {}),
    });

    let initialized = false;
    let lastPosted: { source: string; saved: boolean; version: number } | null = null;

    const sendUpdate = async (withLayout = false) => {
      const eventType = !initialized ? DIAGRAM_EVENT.INIT : DIAGRAM_EVENT.UPDATE;
      initialized = true;
      const snap = snapshot(withLayout ? layoutData : undefined);
      lastPosted = { source: snap.source, saved: snap.saved, version: snap.version };
      await webview.postMessage({ type: eventType, ...snap });
    };

    const postTextUpdate = (force = false) => {
      if (!force && !webviewPanel.visible) return;
      const snap = snapshot();
      if (!force && lastPosted && lastPosted.source === snap.source && lastPosted.saved === snap.saved && lastPosted.version === snap.version) {
        return;
      }
      lastPosted = { source: snap.source, saved: snap.saved, version: snap.version };
      void webview.postMessage({ type: DIAGRAM_EVENT.EXTERNAL_CHANGE, ...snap });
    };

    this.openEditors.set(editorId, {
      documentId,
      sidecarUri: canSidecar ? sidecarUri : undefined,
      webview,
      getLayout: () => layoutData,
      setLayout: (layout) => {
        layoutData = layout;
      },
    });

    let changeTimer: ReturnType<typeof setTimeout> | null = null;
    // Texto vindo da sala ao vivo também passa por aqui: o diagrama precisa vê-lo (o eco é tratado no `TextBinding`).
    const changeSub = vscode.workspace.onDidChangeTextDocument((e) => {
      if (e.document.uri.toString() !== documentId) return;
      if (changeTimer) clearTimeout(changeTimer);
      changeTimer = setTimeout(() => postTextUpdate(), TEXT_CHANGE_DEBOUNCE_MS);
    });
    const saveSub = vscode.workspace.onDidSaveTextDocument((savedDocument) => {
      if (savedDocument.uri.toString() !== documentId) return;
      postTextUpdate();
    });

    // Falhas de gravação aparecem uma vez por arquivo e tipo (não a cada arraste de tabela).
    const warned = new Set<string>();
    const warnOnce = (kind: 'sidecar' | 'edit', text: string) => {
      if (warned.has(kind)) return;
      warned.add(kind);
      void vscode.window.showWarningMessage(text);
    };

    /** Patch calculado sobre uma versão que já passou: nada é aplicado; a Webview recebe o estado atual. */
    const rejectStale = (baseVersion: number): never => {
      postTextUpdate(true);
      throw new Error(`Document version changed (webview has ${baseVersion}, current is ${document.version}); state resynced, reapply your change`);
    };

    const handleMessage = async (message: DiagramToHost) => {
      try {
        switch (message.command) {
          case DIAGRAM_COMMAND.APPLY_PATCH: {
            const patch = message.patch;
            if (message.base_version !== document.version) rejectStale(message.base_version);
            if (patch.expected_source !== document.getText()) throw new Error('Document changed outside this editor; reload or reconcile changes');
            const range = new vscode.Range(
              new vscode.Position(patch.range.start.line, patch.range.start.character),
              new vscode.Position(patch.range.end.line, patch.range.end.character)
            );
            const edit = new vscode.WorkspaceEdit();
            edit.replace(document.uri, range, patch.new_text);
            // Integra com o histórico nativo (Ctrl+Z / Ctrl+Y)
            if (!(await vscode.workspace.applyEdit(edit))) {
              warnOnce('edit', `Could not apply the change to ${title()}: the editor rejected the edit (is the file read-only?).`);
              throw new Error('Could not apply edit');
            }
            break;
          }
          case DIAGRAM_COMMAND.SAVE_LAYOUT: {
            // Sala ao vivo: as tabelas movidas vão para a sala; só o Host grava o sidecar no disco.
            this.collab?.onLocalLayout(documentId, message.layout, message.moved ?? []);
            if (!canSidecar || this.collab?.suppressSidecarWrite(documentId)) {
              layoutData = message.layout;
              break;
            }
            try {
              await writeSidecarAtomic(sidecarUri, message.layout);
              layoutData = message.layout;
            } catch (err) {
              const cause = err instanceof Error ? err.message : String(err);
              warnOnce('sidecar', `Could not save the layout of ${title()} (${cause}). Table positions will not be kept.`);
              throw err;
            }
            break;
          }
          case DIAGRAM_COMMAND.CLIPBOARD_WRITE: {
            // Ação da paleta/menu: o DOM `copy` do webview só roda com Ctrl+C, então a cópia passa pelo host.
            await vscode.env.clipboard.writeText(message.text);
            break;
          }
          case DIAGRAM_COMMAND.CLIPBOARD_READ: {
            const text = await vscode.env.clipboard.readText();
            if (message.id != null) await webview.postMessage({ type: DIAGRAM_EVENT.CLIPBOARD_TEXT, id: message.id, text });
            break;
          }
          case DIAGRAM_COMMAND.PRESENCE: {
            const { cursor, selected, dragging, viewport } = message;
            this.collab?.onPresence(documentId, { cursor, selected, dragging, viewport });
            break;
          }
          case DIAGRAM_COMMAND.FOLLOW_STOPPED: {
            this.collab?.onFollowStopped(documentId);
            break;
          }
          case DIAGRAM_COMMAND.DIAGNOSTICS: {
            const list = message.diagnostics.map((d) => {
              const sev =
                d.severity === 'error'
                  ? vscode.DiagnosticSeverity.Error
                  : d.severity === 'warning'
                    ? vscode.DiagnosticSeverity.Warning
                    : vscode.DiagnosticSeverity.Information;
              return new vscode.Diagnostic(
                new vscode.Range(d.range.start.line, d.range.start.character, d.range.end.line, d.range.end.character),
                d.message,
                sev
              );
            });
            this.diagnostics?.set(document.uri, list);
            break;
          }
          case DIAGRAM_COMMAND.EXPORT_FILE: {
            const { filename, content, isBinary } = message;
            const dir = document.uri.scheme === 'file' ? vscode.Uri.joinPath(document.uri, '..') : undefined;
            const saveUri = await vscode.window.showSaveDialog({
              defaultUri: dir ? vscode.Uri.joinPath(dir, filename) : undefined,
              saveLabel: 'Save export',
            });
            if (saveUri) {
              const data = isBinary ? base64ToBytes(content) : new TextEncoder().encode(content);
              await vscode.workspace.fs.writeFile(saveUri, data);
              vscode.window.showInformationMessage(`Arquivo exportado: ${displayPath(saveUri)}`);
            }
            break;
          }
          case DIAGRAM_COMMAND.OUTLINE: {
            this.store.setOutline(editorId, {
              groups: message.groups,
              tables: message.tables,
              enums: message.enums,
              refs: message.refs,
            });
            break;
          }
          case DIAGRAM_COMMAND.SELECTION_CHANGED: {
            this.store.setSelection(editorId, message.selection);
            break;
          }
          case DIAGRAM_COMMAND.STATUS: {
            this.store.setStatus(editorId, { tables: message.tables, refs: message.refs, zoom: message.zoom });
            break;
          }
          case DIAGRAM_COMMAND.EXPORT_DATA: {
            if (message.id !== undefined) this.exportRequests.settle(message.id, message);
            break;
          }
          case DIAGRAM_COMMAND.IMPORT_SQL: {
            await vscode.commands.executeCommand(NATIVE_FLOW_COMMAND.IMPORT_SQL);
            break;
          }
          case DIAGRAM_COMMAND.READY: {
            await sendUpdate(true);
            this.collab?.onEditorReady(documentId);
            break;
          }
        }
        if (message.id != null && ACKNOWLEDGED_COMMANDS.includes(message.command)) {
          const versioned = message.command === DIAGRAM_COMMAND.APPLY_PATCH;
          await webview.postMessage(
            versioned
              ? { type: DIAGRAM_EVENT.RESULT, id: message.id, version: document.version }
              : { type: DIAGRAM_EVENT.RESULT, id: message.id }
          );
        }
      } catch (err) {
        if (message.id != null) {
          await webview.postMessage({
            type: DIAGRAM_EVENT.RESULT,
            id: message.id,
            error: err instanceof Error ? err.message : String(err),
          });
        } else {
          console.error(err);
        }
      }
    };

    webview.onDidReceiveMessage((raw: unknown) => {
      const parsed = parseDiagramMessage(raw);
      if (!parsed.ok) {
        this.logLine(`Mensagem do diagrama descartada: ${parsed.reason}`);
        if (parsed.id != null) {
          void webview.postMessage({ type: DIAGRAM_EVENT.RESULT, id: parsed.id, error: `Invalid message (${parsed.reason})` });
        }
        return;
      }
      const message = parsed.message;
      if (SERIALIZED_COMMANDS.includes(message.command)) {
        const previous = this.edits.get(document) ?? Promise.resolve();
        const next = previous.then(() => handleMessage(message));
        this.edits.set(document, next.catch((error) => console.error(error)));
      } else {
        void handleMessage(message).catch((error) => console.error(error));
      }
    });

    webviewPanel.onDidDispose(() => {
      viewStateSub.dispose();
      this.webviews.delete(editorId);
      this.openEditors.delete(editorId);
      const remaining = this.editorsOf(documentId).length;
      if (remaining === 0 && this.collab?.hasSession(documentId)) this.orphanLayouts.set(documentId, layoutData);
      this.collab?.onEditorClosed(documentId, remaining);
      this.store.unregister(editorId);
      if (changeTimer) clearTimeout(changeTimer);
      changeSub.dispose();
      saveSub.dispose();
    });
  }

  private getSidecarUri(docUri: vscode.Uri): vscode.Uri {
    return docUri.with({ path: `${docUri.path}.layout.json` });
  }

  private getHtmlForWebview(webview: vscode.Webview): string {
    const wasmUri = webview.asWebviewUri(vscode.Uri.joinPath(this.context.extensionUri, WEBVIEW_DIST_DIR, WEBVIEW_WASM_BUNDLE));
    const diagramUri = webview.asWebviewUri(vscode.Uri.joinPath(this.context.extensionUri, WEBVIEW_DIST_DIR, WEBVIEW_DIAGRAM_BUNDLE));
    const codiconsUri = WEBVIEW_CODICONS_BUNDLED
      ? webview.asWebviewUri(vscode.Uri.joinPath(this.context.extensionUri, WEBVIEW_DIST_DIR, WEBVIEW_CODICON_STYLE)).toString()
      : undefined;
    return buildDiagramHtml({
      cspSource: webview.cspSource,
      nonce: generateNonce(),
      wasmScriptUri: wasmUri.toString(),
      diagramScriptUri: diagramUri.toString(),
      codiconStyleUri: codiconsUri,
    });
  }
}

function generateNonce(): string {
  const bytes = new Uint8Array(CSP_NONCE_BYTES);
  globalThis.crypto.getRandomValues(bytes);
  return Array.from(bytes, (b) => b.toString(HEX_RADIX).padStart(HEX_PAD_LEN, HEX_PAD_CHAR)).join('');
}
