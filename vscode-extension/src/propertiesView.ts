import * as vscode from 'vscode';
import {
  DIAGRAM_COMMAND,
  DIAGRAM_EVENT,
  type DiagramToHost,
  type HostToProperties,
} from '../shared/protocol.js';
import {
  BUILTIN_COMMAND,
  CSP_NONCE_BYTES,
  HEX_PAD_CHAR,
  HEX_PAD_LEN,
  HEX_RADIX,
  PATCH_TEXT,
  TREE_COMMAND,
  VIEW_ID,
  WEBVIEW_CODICON_STYLE,
  WEBVIEW_CODICONS_BUNDLED,
  WEBVIEW_DIST_DIR,
  WEBVIEW_PROPERTIES_BUNDLE,
  WEBVIEW_WASM_BUNDLE,
} from './constants.js';
import { buildDiagramHtml } from './diagramHtml.js';
import { STORE_CHANGE, type DiagramEditorStore, type StoreChange } from './diagramStore.js';
import { ackFor, runSharedCommand, type SharedCommandContext } from './hostCommands.js';
import { parseDiagramMessage } from './messages.js';

function generateNonce(): string {
  const bytes = new Uint8Array(CSP_NONCE_BYTES);
  globalThis.crypto.getRandomValues(bytes);
  return Array.from(bytes, (b) => b.toString(HEX_RADIX).padStart(HEX_PAD_LEN, HEX_PAD_CHAR)).join('');
}

/**
 * `WebviewViewProvider` da view Properties (ticket 13, fase 2).
 * Segue sempre o diagrama ativo no `DiagramEditorStore`, envia `properties_state` com o texto
 * e a seleção atuais, e aplica edições (`apply_patch`) diretamente no `TextDocument` ativo.
 * Nunca se comunica diretamente com o webview do diagrama.
 */
export class PropertiesViewProvider implements vscode.WebviewViewProvider, vscode.Disposable {
  private view: vscode.WebviewView | undefined;
  private readonly revealSub: { dispose(): void };
  /** Diagramas (por `editorId`) em que a view já foi revelada: só a primeira seleção revela. */
  private readonly revealedEditors = new Set<string>();
  private warned = false;

  constructor(
    private readonly context: vscode.ExtensionContext,
    private readonly store: DiagramEditorStore
  ) {
    // Fora do `resolveWebviewView`: com o container fechado a view nem foi criada, e é justo aí que ela precisa abrir.
    this.revealSub = this.store.onDidChange((change) => {
      if (change.kind === STORE_CHANGE.CLOSED && change.editorId) this.revealedEditors.delete(change.editorId);
      if (change.kind !== STORE_CHANGE.SELECTION || change.editorId !== this.store.active?.editorId) return;
      if (!change.state || !this.shouldReveal(change)) return;
      this.revealedEditors.add(change.state.editorId);
      void this.reveal();
    });
  }

  dispose(): void {
    this.revealSub.dispose();
  }

  /**
   * Revela a view só quando faz sentido, para não brigar com o Chat (ou outra view) na Secondary Sidebar:
   * - há seleção e é a primeira revelação deste diagrama (depois disso o usuário decide se a view fica aberta);
   * - a seleção veio do canvas, não do `reveal` da árvore (`fromHost`);
   * - o painel do diagrama tem o foco: sem ele `focusView` tiraria o foco de onde o usuário está e
   *   não haveria para onde devolvê-lo.
   */
  private shouldReveal(change: StoreChange): boolean {
    const state = change.state;
    if (!state?.selection || change.fromHost || !state.focused) return false;
    return !this.revealedEditors.has(state.editorId);
  }

  /**
   * Mostra a view Properties sem roubar o foco do diagrama. View já criada: `show(true)`. Container fechado
   * (a view ainda não existe): só o comando `focus` a abre, então o foco volta ao editor logo em seguida.
   */
  private async reveal(): Promise<void> {
    if (this.view) {
      this.view.show(true);
      return;
    }
    await vscode.commands.executeCommand(BUILTIN_COMMAND.focusView(VIEW_ID.PROPERTIES));
    await vscode.commands.executeCommand(BUILTIN_COMMAND.FOCUS_ACTIVE_EDITOR_GROUP);
  }

  resolveWebviewView(webviewView: vscode.WebviewView): void {
    this.view = webviewView;
    const webview = webviewView.webview;
    webview.options = {
      enableScripts: true,
      localResourceRoots: [vscode.Uri.joinPath(this.context.extensionUri, WEBVIEW_DIST_DIR)],
    };
    webview.html = this.buildHtml(webview);

    const msgSub = webview.onDidReceiveMessage((raw: unknown) => {
      void this.onMessage(raw, webview);
    });
    const storeSub = this.store.onDidChange((change: StoreChange) => {
      if (
        change.kind === STORE_CHANGE.ACTIVE ||
        change.kind === STORE_CHANGE.SELECTION ||
        change.kind === STORE_CHANGE.OUTLINE ||
        change.kind === STORE_CHANGE.CLOSED
      ) {
        void this.syncState();
      }
    });
    const docSub = vscode.workspace.onDidChangeTextDocument((e) => {
      if (this.store.active && e.document.uri.toString() === this.store.active.documentId) {
        void this.syncState();
      }
    });

    webviewView.onDidDispose(() => {
      if (this.view === webviewView) this.view = undefined;
      msgSub.dispose();
      storeSub.dispose();
      docSub.dispose();
    });
  }

  /** Envia o estado do documento e seleção ativos para a view Properties. */
  async syncState(): Promise<void> {
    if (!this.view) return;
    const active = this.store.active;
    if (!active) {
      await this.post({
        type: DIAGRAM_EVENT.PROPERTIES_STATE,
        documentId: null,
        version: 0,
        source: '',
        selection: null,
      });
      return;
    }
    try {
      const doc = await vscode.workspace.openTextDocument(vscode.Uri.parse(active.documentId));
      await this.post({
        type: DIAGRAM_EVENT.PROPERTIES_STATE,
        documentId: active.documentId,
        version: doc.version,
        source: doc.getText(),
        selection: active.selection,
      });
    } catch {
      await this.post({
        type: DIAGRAM_EVENT.PROPERTIES_STATE,
        documentId: null,
        version: 0,
        source: '',
        selection: null,
      });
    }
  }

  /** Aviso de edição recusada: uma vez por view (não a cada tecla digitada num arquivo somente leitura). */
  private warnOnce(text: string): void {
    if (this.warned) return;
    this.warned = true;
    void vscode.window.showWarningMessage(text);
  }

  private async post(message: HostToProperties): Promise<void> {
    await this.view?.webview.postMessage(message);
  }

  private async onMessage(raw: unknown, webview: vscode.Webview): Promise<void> {
    const parsed = parseDiagramMessage(raw);
    if (!parsed.ok) {
      if (parsed.id != null) {
        await webview.postMessage({ type: DIAGRAM_EVENT.RESULT, id: parsed.id, error: `Invalid message (${parsed.reason})` });
      }
      return;
    }
    const message: DiagramToHost = parsed.message;
    // O documento do diagrama ativo só é aberto se o comando o usa; guardado para a confirmação com a versão nova.
    let doc: vscode.TextDocument | undefined;
    const ctx: SharedCommandContext = {
      getDocument: async () => {
        const active = this.store.active;
        if (!active) throw new Error(PATCH_TEXT.NO_ACTIVE_DIAGRAM);
        doc = await vscode.workspace.openTextDocument(vscode.Uri.parse(active.documentId));
        return doc;
      },
      resync: () => this.syncState(),
      warn: (text) => this.warnOnce(text),
    };
    try {
      if (await runSharedCommand(message, ctx)) {
        const result = doc && ackFor(message, doc.version);
        if (result) await webview.postMessage(result);
        return;
      }
      switch (message.command) {
        case DIAGRAM_COMMAND.READY:
          await this.syncState();
          break;
        case DIAGRAM_COMMAND.NEW_TABLE:
          await vscode.commands.executeCommand(TREE_COMMAND.NEW_TABLE);
          break;
        default:
          break;
      }
    } catch (err) {
      if (message.id != null) {
        await webview.postMessage({
          type: DIAGRAM_EVENT.RESULT,
          id: message.id,
          error: err instanceof Error ? err.message : String(err),
        });
      }
    }
  }

  private buildHtml(webview: vscode.Webview): string {
    const wasmUri = webview.asWebviewUri(vscode.Uri.joinPath(this.context.extensionUri, WEBVIEW_DIST_DIR, WEBVIEW_WASM_BUNDLE));
    const scriptUri = webview.asWebviewUri(
      vscode.Uri.joinPath(this.context.extensionUri, WEBVIEW_DIST_DIR, WEBVIEW_PROPERTIES_BUNDLE)
    );
    const codiconsUri = WEBVIEW_CODICONS_BUNDLED
      ? webview.asWebviewUri(vscode.Uri.joinPath(this.context.extensionUri, WEBVIEW_DIST_DIR, WEBVIEW_CODICON_STYLE)).toString()
      : undefined;
    return buildDiagramHtml({
      cspSource: webview.cspSource,
      nonce: generateNonce(),
      wasmScriptUri: wasmUri.toString(),
      diagramScriptUri: scriptUri.toString(),
      codiconStyleUri: codiconsUri,
      lang: vscode.env.language,
    });
  }
}

/** Registra a view Properties (`WebviewViewProvider`, ticket 13). */
export function registerPropertiesView(context: vscode.ExtensionContext, store: DiagramEditorStore): PropertiesViewProvider {
  const provider = new PropertiesViewProvider(context, store);
  context.subscriptions.push(vscode.window.registerWebviewViewProvider(VIEW_ID.PROPERTIES, provider), provider);
  return provider;
}
