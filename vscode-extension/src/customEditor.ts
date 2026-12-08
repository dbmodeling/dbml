import * as vscode from 'vscode';
import { DIAGRAM_COMMAND, DIAGRAM_EVENT, type DocumentSnapshot, type ExportImageFormat, type HostToDiagram } from '../shared/protocol.js';
import { base64ToBytes } from './base64.js';
import type { AcpHost, AcpSessionBridge } from './acpHost.js';
import { webAcpHost } from './acpHost.web.js';
import type { CliHost } from './cliHost.js';
import { getTrustedCliPath } from './cliPath.js';
import {
  ACKNOWLEDGED_COMMANDS,
  ACTIVE_WEBVIEW_HTML_MODE,
  CSP_NONCE_BYTES,
  DELTA_OVERHEAD_BYTES,
  DELTA_SIZE_RATIO,
  GIT_BASE_ERROR,
  GLOBAL_STATE_KEY,
  HEX_PAD_CHAR,
  HEX_PAD_LEN,
  HEX_RADIX,
  OUTPUT_CHANNEL_NAME,
  NATIVE_FLOW_COMMAND,
  NATIVE_FLOW_TEXT,
  SERIALIZED_COMMANDS,
  TEXT_CHANGE_DEBOUNCE_MS,
  WEBVIEW_APP_ROOT_ID,
  WEBVIEW_BG_COLOR,
  WEBVIEW_CANVAS_BUNDLE,
  WEBVIEW_COMMAND,
  WEBVIEW_DIAGRAM_BUNDLE,
  WEBVIEW_DIST_DIR,
  WEBVIEW_HTML_LANG,
  WEBVIEW_HTML_MODE,
  WEBVIEW_OUTBOUND_TYPE,
  WEBVIEW_TITLE,
  WEBVIEW_CODICON_STYLE,
  WEBVIEW_CODICONS_BUNDLED,
  WEBVIEW_WASM_BUNDLE,
  type WebviewHtmlMode,
} from './constants.js';
import { buildDiagramHtml } from './diagramHtml.js';
import { DiagramEditorStore } from './diagramStore.js';
import { ExportRequests, type ExportDataReply } from './exportRequests.js';
import { gitHeadError, type GitHeadResult } from './gitBase.js';
import { parseDiagramMessage, parseWebviewMessage, type WebviewMessage } from './messages.js';
import { sanitizeSession } from './session.js';
import { isAllowedDbmlUri } from './uriPolicy.js';
import { byPath, displayPath, findDbmlFiles } from './workspaceFiles.js';

/** Lista os `.dbml` do workspace no formato esperado pela aba Arquivos do Workbench. */
async function listDbmlFiles(active?: vscode.Uri): Promise<Array<{ name: string; path: string; active: boolean }>> {
  const uris = await findDbmlFiles();
  return uris
    .sort(byPath)
    .map((u) => ({
      name: vscode.workspace.asRelativePath(u, (vscode.workspace.workspaceFolders?.length ?? 0) > 1),
      path: u.toString(),
      active: !!active && u.toString() === active.toString(),
    }));
}

/** Destino das mensagens descartadas e avisos do host (satisfeito por `OutputChannel`). */
export interface HostLog {
  appendLine(line: string): void;
}

export class DbmlCustomEditorProvider implements vscode.CustomTextEditorProvider {
  public static readonly viewType = 'dbmodeling.editor';

  private readonly verifiedClis = new Set<string>();

  constructor(
    private readonly context: vscode.ExtensionContext,
    private readonly cli: CliHost,
    private readonly acp: AcpHost = webAcpHost,
    private readonly htmlMode: WebviewHtmlMode = ACTIVE_WEBVIEW_HTML_MODE,
    /** Estado por editor (outline/seleção/status) para as views nativas e a status bar. */
    public readonly store: DiagramEditorStore = new DiagramEditorStore(),
    private log: HostLog | undefined = undefined
  ) {}

  /** Canal "DB Modeling": criado só quando há algo a registrar. */
  private logLine(line: string): void {
    this.log ??= vscode.window.createOutputChannel(OUTPUT_CHANNEL_NAME);
    this.log.appendLine(line);
  }

  /** Caminho confiável da CLI, já verificado (presença + versão mínima) — a checagem é feita uma vez por caminho. */
  private async ensureCli(): Promise<string> {
    if (this.cli.unavailableReason) throw new Error(this.cli.unavailableReason);
    const path = await getTrustedCliPath(this.context);
    if (!this.verifiedClis.has(path)) {
      await this.cli.checkCli(path);
      this.verifiedClis.add(path);
    }
    return path;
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

  /** Como `register`, mas devolve também o provider (a status bar fala com os editores por ele). */
  public static registerWithProvider(
    context: vscode.ExtensionContext,
    diagnostics: vscode.DiagnosticCollection,
    cli: CliHost,
    acp: AcpHost = webAcpHost,
    store: DiagramEditorStore = new DiagramEditorStore(),
    log?: HostLog
  ): { provider: DbmlCustomEditorProvider; disposable: vscode.Disposable } {
    const provider = new DbmlCustomEditorProvider(context, cli, acp, ACTIVE_WEBVIEW_HTML_MODE, store, log);
    provider.diagnostics = diagnostics;
    context.subscriptions.push(vscode.workspace.onDidCloseTextDocument((document) => diagnostics.delete(document.uri)));
    const disposable = vscode.window.registerCustomEditorProvider(DbmlCustomEditorProvider.viewType, provider, {
      // Webview oculta é descartada (libera DOM, canvas e instância Wasm); ao voltar, 'ready' reenvia texto, layout e sessão.
      webviewOptions: { retainContextWhenHidden: false },
      supportsMultipleEditorsPerDocument: true,
    });
    return { provider, disposable };
  }

  /** Coleção do Problems; a status bar lê a contagem de erros do documento ativo. */
  public diagnostics?: vscode.DiagnosticCollection;
  /** Webviews dos editores NATIVE abertos, para o host falar com o diagrama ativo (ex.: `set_zoom`). */
  private readonly webviews = new Map<string, vscode.Webview>();

  /** Envia uma mensagem ao diagrama de um editor aberto; `false` se o editor já fechou. */
  public async postToEditor(editorId: string, message: HostToDiagram): Promise<boolean> {
    return (await this.webviews.get(editorId)?.postMessage(message)) ?? false;
  }
  private readonly exportRequests = new ExportRequests();

  /** Pede ao diagrama de um editor aberto a imagem do esquema (ticket 11); rejeita se ele não responder. */
  public async requestExport(editorId: string, format: ExportImageFormat): Promise<ExportDataReply> {
    const { id, reply } = this.exportRequests.begin(format);
    if (!(await this.postToEditor(editorId, { type: DIAGRAM_EVENT.EXPORT_REQUEST, id, format }))) {
      this.exportRequests.fail(id, new Error(NATIVE_FLOW_TEXT.IMAGE_NOT_DELIVERED));
    }
    return reply;
  }
  private readonly edits = new WeakMap<vscode.TextDocument, Promise<void>>();

  public async resolveCustomTextEditor(
    document: vscode.TextDocument,
    webviewPanel: vscode.WebviewPanel,
    _token: vscode.CancellationToken
  ): Promise<void> {
    const webview = webviewPanel.webview;
    const native = this.htmlMode === WEBVIEW_HTML_MODE.NATIVE;
    const editorId = native ? this.store.register(document.uri.toString()) : undefined;
    if (editorId) this.webviews.set(editorId, webview);
    const viewStateSub = native
      ? webviewPanel.onDidChangeViewState(() => {
          if (webviewPanel.active) this.store.setActive(editorId);
          else if (this.store.active?.editorId === editorId) this.store.setActive(undefined);
        })
      : undefined;
    if (native && webviewPanel.active) this.store.setActive(editorId);
    webview.options = {
      enableScripts: true,
      localResourceRoots: [vscode.Uri.joinPath(this.context.extensionUri, 'dist')],
    };
    webview.html = this.getHtmlForWebview(webview);

    const sidecarUri = this.getSidecarUri(document.uri);
    let acpSession: AcpSessionBridge | null = null;
    const ensureAcpSession = (): AcpSessionBridge => {
      if (acpSession) return acpSession;
      const folder =
        vscode.workspace.getWorkspaceFolder(document.uri)?.uri.fsPath ??
        vscode.workspace.workspaceFolders?.[0]?.uri.fsPath ??
        (document.uri.scheme === 'file' ? document.uri.fsPath.replace(/[/\\][^/\\]+$/, '') : '');
      acpSession = this.acp.createSession(folder, {
        emitEvent: (payload) => {
          void webview.postMessage({ type: WEBVIEW_OUTBOUND_TYPE.ACP_EVENT, payload });
        },
        readActiveDocument: async (fsPath) => {
          if (document.uri.scheme === 'file' && document.uri.fsPath === fsPath) {
            return document.getText();
          }
          return undefined;
        },
        writeActiveDocument: async (fsPath, content) => {
          if (document.uri.scheme !== 'file' || document.uri.fsPath !== fsPath) return false;
          const edit = new vscode.WorkspaceEdit();
          const lastLine = document.lineAt(Math.max(0, document.lineCount - 1));
          const fullRange = new vscode.Range(new vscode.Position(0, 0), lastLine.range.end);
          edit.replace(document.uri, fullRange, content);
          return vscode.workspace.applyEdit(edit);
        },
      });
      return acpSession;
    };
    // Sidecar em `file:` e em workspaces virtuais (mesmo esquema de uma pasta aberta, via workspace.fs); `untitled:`, `git:` etc. ficam sem.
    const canSidecar =
      document.uri.scheme === 'file' ||
      (vscode.workspace.workspaceFolders ?? []).some((f) => f.uri.scheme === document.uri.scheme);
    let layoutData: unknown = null;
    if (canSidecar) {
      try {
        const bytes = await vscode.workspace.fs.readFile(sidecarUri);
        layoutData = JSON.parse(new TextDecoder().decode(bytes));
      } catch {
        // Sidecar ainda não existe; será criado quando o usuário mover tabelas
      }
    }

    const sessionKey = `dbmodeling.docSession:${document.uri.toString()}`;
    const documentId = document.uri.toString();
    const title = () => vscode.workspace.asRelativePath(document.uri, (vscode.workspace.workspaceFolders?.length ?? 0) > 1);
    const snapshot = (): Omit<DocumentSnapshot, 'layout'> => ({
      documentId,
      version: document.version,
      saved: !document.isDirty,
      title: title(),
      source: document.getText(),
    });
    const sendUpdate = async (withLayout: boolean) => {
      if (native) {
        lastPosted = { source: document.getText(), saved: !document.isDirty, version: document.version };
        void webview.postMessage({ type: DIAGRAM_EVENT.INIT, ...snapshot(), layout: layoutData });
        return;
      }
      const files = await listDbmlFiles(document.uri);
      let savedSource: string | undefined;
      if (withLayout && document.isDirty) {
        try {
          savedSource = canSidecar
            ? new TextDecoder().decode(await vscode.workspace.fs.readFile(document.uri))
            : '';
        } catch { /* The host still reports its dirty state. */ }
      }
      lastPosted = { source: document.getText(), saved: !document.isDirty, version: document.version };
      webview.postMessage({
        type: 'update',
        documentId,
        version: document.version,
        saved: !document.isDirty,
        savedSource,
        autosave: !document.isUntitled,
        source: document.getText(),
        layout: withLayout ? layoutData : undefined,
        title: title(),
        files,
        session: withLayout ? sanitizeSession(this.context.workspaceState.get(sessionKey)) : undefined,
        guideState: withLayout
          ? {
              onboardingDone: this.context.globalState.get<boolean>(GLOBAL_STATE_KEY.ONBOARDING_DONE, false),
              lastSeenVersion: this.context.globalState.get<string | null>(GLOBAL_STATE_KEY.LAST_SEEN_VERSION, null),
            }
          : undefined,
      });
    };

    // Alterações textuais (digitação no editor nativo, Ctrl+Z, outros editores): reenviadas com debounce.
    // O Workbench ignora o eco quando o texto já é idêntico ao que ele aplicou. Atualizações levam só texto/estado
    // (a lista de arquivos só é recalculada em criar/excluir/renomear) e são puladas quando nada mudou ou a
    // aba está oculta (ao reaparecer, o 'ready' reenvia tudo).
    // `version` (document.version) também conta: texto igual com versão nova (digitou e desfez) precisa
    // chegar à Webview, senão o próximo patch dela sairia com a versão velha e seria rejeitado.
    let lastPosted: { source: string; saved: boolean; version: number } | null = null;
    type TextDelta = { rangeOffset: number; rangeLength: number; text: string };
    let pendingDeltas: TextDelta[] | null = null;
    const postTextUpdate = (extra: Record<string, unknown> = {}, force = false) => {
      if (!force && !webviewPanel.visible) {
        pendingDeltas = null;
        return;
      }
      const source = document.getText();
      const saved = !document.isDirty;
      const version = document.version;
      const deltas = pendingDeltas;
      pendingDeltas = null;
      if (!force && lastPosted && lastPosted.source === source && lastPosted.saved === saved && lastPosted.version === version) return;
      if (!native && !force && lastPosted && deltas && deltas.length > 0) {
        const deltaBytes = deltas.reduce((acc, d) => acc + d.text.length + DELTA_OVERHEAD_BYTES, 0);
        if (deltaBytes < source.length * DELTA_SIZE_RATIO) {
          lastPosted = { source, saved, version };
          void webview.postMessage({ type: WEBVIEW_OUTBOUND_TYPE.DELTA, changes: deltas, documentId, saved, version, ...extra });
          return;
        }
      }
      lastPosted = { source, saved, version };
      void webview.postMessage(
        native
          ? { type: DIAGRAM_EVENT.EXTERNAL_CHANGE, ...snapshot() }
          : { type: WEBVIEW_OUTBOUND_TYPE.UPDATE, source, documentId, saved, version, ...extra }
      );
    };
    let changeTimer: ReturnType<typeof setTimeout> | null = null;
    const changeSub = vscode.workspace.onDidChangeTextDocument((e) => {
      if (e.document.uri.toString() !== document.uri.toString()) return;
      if (webviewPanel.visible && lastPosted && e.contentChanges && e.contentChanges.length > 0) {
        if (pendingDeltas === null) pendingDeltas = [];
        for (const c of e.contentChanges) {
          pendingDeltas.push({ rangeOffset: c.rangeOffset, rangeLength: c.rangeLength, text: c.text });
        }
      } else {
        pendingDeltas = null;
      }
      if (changeTimer) clearTimeout(changeTimer);
      changeTimer = setTimeout(() => postTextUpdate({ title: title() }), TEXT_CHANGE_DEBOUNCE_MS);
    });
    const saveSub = vscode.workspace.onDidSaveTextDocument((savedDocument) => {
      if (savedDocument.uri.toString() !== documentId) return;
      postTextUpdate();
    });
    const filesSub = [
      vscode.workspace.onDidCreateFiles(() => void refreshFiles()),
      vscode.workspace.onDidDeleteFiles(() => void refreshFiles()),
      vscode.workspace.onDidRenameFiles(() => void refreshFiles()),
    ];
    const refreshFiles = async () => {
      webview.postMessage({
        type: 'workspace_files',
        files: await listDbmlFiles(document.uri),
        title: title(),
      });
    };

    // Falhas de gravação aparecem uma vez por arquivo e tipo (não a cada arraste de tabela).
    const warned = new Set<string>();
    const warnOnce = (kind: 'sidecar' | 'edit', text: string) => {
      if (warned.has(kind)) return;
      warned.add(kind);
      void vscode.window.showWarningMessage(text);
    };

    /** Patch/salvamento calculado sobre uma versão que já passou: nada é aplicado; a Webview recebe o estado atual. */
    const rejectStale = (baseVersion: number): never => {
      postTextUpdate({ title: title() }, true);
      throw new Error(`Document version changed (webview has ${baseVersion}, current is ${document.version}); state resynced, reapply your change`);
    };

    const handleMessage = async (message: WebviewMessage) => {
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
            if (!await vscode.workspace.applyEdit(edit)) {
              warnOnce('edit', `Could not apply the change to ${title()}: the editor rejected the edit (is the file read-only?).`);
              throw new Error('Could not apply edit');
            }
            break;
          }
          case 'save_document': {
            if (message.base_version !== document.version) rejectStale(message.base_version);
            if (message.expected_source !== document.getText()) throw new Error('Document changed outside this editor; reload or reconcile changes');
            if (!await document.save()) throw new Error('Could not save document');
            break;
          }
          case DIAGRAM_COMMAND.SAVE_LAYOUT: {
            if (!canSidecar) {
              layoutData = message.layout;
              break;
            }
            const temp = sidecarUri.with({ path: `${sidecarUri.path}.tmp-${Date.now()}-${Math.random().toString(36).slice(2)}` });
            try {
              const json = JSON.stringify(message.layout, (_key, value) =>
                value && typeof value === 'object' && !Array.isArray(value)
                  ? Object.fromEntries(Object.keys(value).sort().map((key) => [key, value[key]]))
                  : value, 2);
              await vscode.workspace.fs.writeFile(temp, new TextEncoder().encode(json));
              await vscode.workspace.fs.rename(temp, sidecarUri, { overwrite: true });
              layoutData = message.layout;
            } catch (err) {
              try { await vscode.workspace.fs.delete(temp); } catch { /* temporary file may not exist */ }
              const cause = err instanceof Error ? err.message : String(err);
              warnOnce('sidecar', `Could not save the layout of ${title()} (${cause}). Table positions will not be kept.`);
              throw err;
            }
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
          case 'check_cli': {
            await this.ensureCli();
            break;
          }
          case 'test_connection': {
            try {
              const result = await this.cli.testConnection(await this.ensureCli(), message.request);
              webview.postMessage({ type: 'test_connection_result', id: message.id, result });
            } catch (e) {
              webview.postMessage({
                type: 'test_connection_result',
                id: message.id,
                error: e instanceof Error ? e.message : String(e),
              });
            }
            break;
          }
          case 'introspect': {
            try {
              const result = await this.cli.introspect(await this.ensureCli(), message.request);
              webview.postMessage({ type: 'introspect_result', id: message.id, result });
            } catch (e) {
              webview.postMessage({
                type: 'introspect_result',
                id: message.id,
                error: e instanceof Error ? e.message : String(e),
              });
            }
            break;
          }
          case WEBVIEW_COMMAND.GIT_BASE: {
            // Modo Comparar: leitura do arquivo no HEAD do git. Só arquivos locais, só em workspace confiável.
            let result: GitHeadResult;
            try {
              if (document.uri.scheme !== 'file') result = gitHeadError(GIT_BASE_ERROR.NOT_A_REPO);
              else if (!vscode.workspace.isTrusted) {
                result = { ok: false, code: GIT_BASE_ERROR.OTHER, message: 'Compare mode is disabled in untrusted workspaces. Trust this workspace to use it.' };
              } else result = await this.cli.readGitHead(document.uri.fsPath);
            } catch (e) {
              result = { ok: false, code: GIT_BASE_ERROR.OTHER, message: e instanceof Error ? e.message : String(e) };
            }
            void webview.postMessage(
              result.ok
                ? { type: WEBVIEW_OUTBOUND_TYPE.GIT_BASE_RESULT, id: message.id, source: result.source }
                : { type: WEBVIEW_OUTBOUND_TYPE.GIT_BASE_RESULT, id: message.id, error: result.message, error_code: result.code }
            );
            break;
          }
          case 'open_file': {
            let target: vscode.Uri;
            try {
              target = vscode.Uri.parse(message.path, true);
            } catch {
              throw new Error('Invalid file path');
            }
            const isCurrent = target.toString() === documentId;
            if (!isCurrent && !isAllowedDbmlUri(target, vscode.workspace.workspaceFolders?.map((f) => f.uri) ?? [])) {
              throw new Error('Only .dbml files inside the workspace can be opened');
            }
            await vscode.commands.executeCommand('vscode.openWith', target, DbmlCustomEditorProvider.viewType);
            break;
          }
          case 'new_file': {
            await vscode.commands.executeCommand('dbmodeling.newFile');
            break;
          }
          case 'save_session': {
            await this.context.workspaceState.update(sessionKey, sanitizeSession(message.session));
            break;
          }
          case WEBVIEW_COMMAND.SAVE_GUIDE_STATE: {
            await this.context.globalState.update(GLOBAL_STATE_KEY.ONBOARDING_DONE, message.state.onboardingDone);
            await this.context.globalState.update(GLOBAL_STATE_KEY.LAST_SEEN_VERSION, message.state.lastSeenVersion);
            break;
          }
          case WEBVIEW_COMMAND.ACP_COMMAND: {
            if (!vscode.workspace.isTrusted) {
              void webview.postMessage({
                type: WEBVIEW_OUTBOUND_TYPE.ACP_EVENT,
                payload: {
                  type: 'error',
                  message: 'ACP agents are disabled in untrusted workspaces. Trust this workspace to use them.',
                },
              });
              break;
            }
            await ensureAcpSession().handleCommand(message.payload);
            break;
          }
          case DIAGRAM_COMMAND.OUTLINE: {
            if (editorId) this.store.setOutline(editorId, { groups: message.groups, tables: message.tables, enums: message.enums, refs: message.refs });
            break;
          }
          case DIAGRAM_COMMAND.SELECTION_CHANGED: {
            if (editorId) this.store.setSelection(editorId, message.selection);
            break;
          }
          case DIAGRAM_COMMAND.STATUS: {
            if (editorId) this.store.setStatus(editorId, { tables: message.tables, refs: message.refs, zoom: message.zoom });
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
            break;
          }
        }
        if (message.id != null && ACKNOWLEDGED_COMMANDS.includes(message.command)) {
          // Patch e salvamento confirmam com a versão resultante (a Webview a usa no próximo patch).
          const versioned = message.command === DIAGRAM_COMMAND.APPLY_PATCH || message.command === 'save_document';
          await webview.postMessage(
            versioned
              ? { type: DIAGRAM_EVENT.RESULT, id: message.id, version: document.version }
              : { type: DIAGRAM_EVENT.RESULT, id: message.id }
          );
        }
      } catch (err) {
        if (message.id != null) await webview.postMessage({ type: DIAGRAM_EVENT.RESULT, id: message.id, error: err instanceof Error ? err.message : String(err) });
        else console.error(err);
      }
    };
    webview.onDidReceiveMessage((raw: unknown) => {
      const parsed = native ? parseDiagramMessage(raw) : parseWebviewMessage(raw);
      if (!parsed.ok) {
        if (native) this.logLine(`Mensagem do diagrama descartada: ${parsed.reason}`);
        else console.warn(`[dbmodeling] mensagem da Webview descartada: ${parsed.reason}`);
        if (parsed.id != null) {
          const type = parsed.command === 'introspect' || parsed.command === 'test_connection' ? `${parsed.command}_result` : DIAGRAM_EVENT.RESULT;
          void webview.postMessage({ type, id: parsed.id, error: `Invalid message (${parsed.reason})` });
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
      viewStateSub?.dispose();
      if (editorId) {
        this.webviews.delete(editorId);
        this.store.unregister(editorId);
      }
      if (changeTimer) clearTimeout(changeTimer);
      acpSession?.dispose();
      acpSession = null;
      changeSub.dispose();
      saveSub.dispose();
      filesSub.forEach((s) => s.dispose());
    });
  }

  private getSidecarUri(documentUri: vscode.Uri): vscode.Uri {
    return documentUri.with({ path: `${documentUri.path}.layout.json` });
  }

  private getHtmlForWebview(webview: vscode.Webview): string {
    if (this.htmlMode === WEBVIEW_HTML_MODE.NATIVE) return this.getNativeHtml(webview);
    return this.getLegacyHtml(webview);
  }

  /** Componente próprio (ADR 0012): só o dbml-wasm e o `diagram.js`. */
  private getNativeHtml(webview: vscode.Webview): string {
    const distUri = (file: string) =>
      webview.asWebviewUri(vscode.Uri.joinPath(this.context.extensionUri, WEBVIEW_DIST_DIR, file)).toString();
    return buildDiagramHtml({
      nonce: generateNonce(),
      cspSource: webview.cspSource,
      wasmScriptUri: distUri(WEBVIEW_WASM_BUNDLE),
      diagramScriptUri: distUri(WEBVIEW_DIAGRAM_BUNDLE),
      codiconStyleUri: WEBVIEW_CODICONS_BUNDLED ? distUri(WEBVIEW_CODICON_STYLE) : undefined,
    });
  }

  /** Workbench antigo do canvas-web; sai no ticket 12 (design D9). */
  private getLegacyHtml(webview: vscode.Webview): string {
    const wasmScriptUri = webview.asWebviewUri(
      vscode.Uri.joinPath(this.context.extensionUri, WEBVIEW_DIST_DIR, WEBVIEW_WASM_BUNDLE)
    );
    const canvasScriptUri = webview.asWebviewUri(
      vscode.Uri.joinPath(this.context.extensionUri, WEBVIEW_DIST_DIR, WEBVIEW_CANVAS_BUNDLE)
    );
    const nonce = generateNonce();
    const csp = [
      "default-src 'none'",
      `img-src ${webview.cspSource} data: blob:`,
      `style-src ${webview.cspSource} 'unsafe-inline'`,
      `script-src 'nonce-${nonce}' 'wasm-unsafe-eval'`,
      `connect-src ${webview.cspSource}`,
    ].join('; ');

    return `<!DOCTYPE html>
<html lang="${WEBVIEW_HTML_LANG}">
<head>
  <meta charset="UTF-8">
  <meta http-equiv="Content-Security-Policy" content="${csp}">
  <meta name="viewport" content="width=device-width, initial-scale=1.0">
  <title>${WEBVIEW_TITLE}</title>
  <style>
    html, body, #${WEBVIEW_APP_ROOT_ID} { margin: 0; padding: 0; width: 100%; height: 100%; overflow: hidden; background: ${WEBVIEW_BG_COLOR}; }
  </style>
</head>
<body>
  <div id="${WEBVIEW_APP_ROOT_ID}"></div>
  <script nonce="${nonce}" src="${wasmScriptUri}"></script>
  <script nonce="${nonce}" src="${canvasScriptUri}"></script>
  <script nonce="${nonce}">
    (function () {
      const transport = new DbModelingCanvasLib.VsCodeTransport();
      DbModelingCanvasLib.mountWorkbench(document.getElementById(${JSON.stringify(WEBVIEW_APP_ROOT_ID)}), transport, window.DbModelingParser);
      transport.ready();
    })();
  </script>
</body>
</html>`;
  }
}

function generateNonce(): string {
  const bytes = new Uint8Array(CSP_NONCE_BYTES);
  globalThis.crypto.getRandomValues(bytes);
  return Array.from(bytes, (b) => b.toString(HEX_RADIX).padStart(HEX_PAD_LEN, HEX_PAD_CHAR)).join('');
}
