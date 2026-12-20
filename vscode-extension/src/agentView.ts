/**
 * Agente ACP na extensão (ADR 0015): a view nativa "Agente" e os comandos da command palette.
 *
 * A extensão não tem cliente ACP. O `AgentController` inicia o `dbml acp-bridge` (ver `acpBridge.ts`)
 * e repassa eventos e comandos. Regras de segurança, todas aqui:
 * - só inicia processo em workspace confiável (`workspace.isTrusted`);
 * - o agente a executar é sempre um item da lista que o núcleo devolveu (`agentsUpdated`): a view
 *   só envia o `id`, nunca um comando (e `parseAgentViewMessage` descarta qualquer outro campo);
 * - sem o executável `dbml` (empacotado ou no PATH), nenhum processo é iniciado.
 */
import * as vscode from 'vscode';
import {
  AGENT_COMMAND,
  AGENT_EVENT,
  AGENT_HOST_MESSAGE,
  AGENT_HOST_STATUS,
  AGENT_VIEW_COMMAND,
  CONNECTION_STATE,
  applyAgentAction,
  createAgentViewState,
  parseAgentViewMessage,
  type AgentAction,
  type AgentHostStatus,
  type AgentViewState,
  type DiscoveredAgent,
  type PermissionDecision,
  type SchemaContext,
} from '../shared/agent.js';
import { ELEMENT_KIND } from '../shared/protocol.js';
import { AcpBridge, type BridgeFiles, type BridgeLog, type BridgeSpawner } from './acpBridge.js';
import type { BridgeBinary } from './acpBinary.js';
import { createBridgeFiles } from './acpBridgeFiles.js';
import {
  AGENT_COMMAND_ID,
  AGENT_CONTEXT_KEY,
  AGENT_FILE_SCHEME,
  AGENT_OUTPUT_CHANNEL_NAME,
  AGENT_SEVERITY_LABELS,
  AGENT_TEXT,
  AGENT_VIEW_ID,
  BUILTIN_COMMAND,
  CSP_NONCE_BYTES,
  HEX_PAD_CHAR,
  HEX_PAD_LEN,
  HEX_RADIX,
  WEBVIEW_AGENT_BUNDLE,
  WEBVIEW_CODICON_STYLE,
  WEBVIEW_CODICONS_BUNDLED,
  WEBVIEW_DIST_DIR,
} from './constants.js';
import { buildDiagramHtml } from './diagramHtml.js';
import { STORE_CHANGE, type DiagramEditorState, type DiagramEditorStore } from './diagramStore.js';

/** O que o host Node entrega: como iniciar o processo e onde está o `dbml`. Ausente no host web. */
export interface AgentLauncher {
  spawn: BridgeSpawner;
  resolveBinary(extensionPath: string): BridgeBinary | undefined;
}

export interface AgentControllerDeps {
  extensionPath: string;
  launcher: AgentLauncher;
  store: DiagramEditorStore;
  diagnostics(): vscode.DiagnosticCollection | undefined;
  log: BridgeLog;
  files?: BridgeFiles;
}

export class AgentController implements vscode.Disposable {
  private state: AgentViewState = createAgentViewState(AGENT_HOST_STATUS.NO_DOCUMENT);
  private bridge: AcpBridge | undefined;
  private view: vscode.WebviewView | undefined;
  private readonly subscriptions: vscode.Disposable[] = [];

  constructor(private readonly deps: AgentControllerDeps) {
    this.refreshHostStatus();
    this.subscriptions.push(
      deps.store.onDidChange((change) => {
        if (change.kind === STORE_CHANGE.CLOSED && deps.store.editorStates.length === 0) this.shutdown();
        else if (change.kind === STORE_CHANGE.OPENED || change.kind === STORE_CHANGE.ACTIVE) this.prepare();
      }),
      vscode.workspace.onDidGrantWorkspaceTrust(() => this.prepare())
    );
  }

  get snapshot(): AgentViewState {
    return this.state;
  }

  dispose(): void {
    this.subscriptions.splice(0).forEach((s) => s.dispose());
    this.bridge?.dispose();
    this.bridge = undefined;
  }

  // ---- view ----

  attach(view: vscode.WebviewView): void {
    this.view = view;
    view.onDidDispose(() => {
      if (this.view === view) this.view = undefined;
    });
  }

  /** O webview pediu o estado (abriu ou voltou a ficar visível). */
  sendSnapshot(): void {
    this.refreshHostStatus();
    void this.view?.webview.postMessage({ type: AGENT_HOST_MESSAGE.SNAPSHOT, state: this.state });
    this.prepare();
  }

  async handleViewMessage(raw: unknown): Promise<void> {
    const message = parseAgentViewMessage(raw);
    if (!message) return;
    switch (message.command) {
      case AGENT_VIEW_COMMAND.READY:
        this.sendSnapshot();
        break;
      case AGENT_VIEW_COMMAND.REFRESH_AGENTS:
        this.refreshAgents();
        break;
      case AGENT_VIEW_COMMAND.CONNECT:
        this.connect(message.agentId);
        break;
      case AGENT_VIEW_COMMAND.DISCONNECT:
        this.disconnect();
        break;
      case AGENT_VIEW_COMMAND.SEND_PROMPT:
        this.sendPrompt(message.text);
        break;
      case AGENT_VIEW_COMMAND.CANCEL_TURN:
        this.cancel();
        break;
      case AGENT_VIEW_COMMAND.AUTHENTICATE:
        this.authenticate(message.methodId);
        break;
      case AGENT_VIEW_COMMAND.RESOLVE_PERMISSION:
        this.resolvePermission(message.requestId, message.decision);
        break;
    }
  }

  // ---- ações (view e command palette) ----

  refreshAgents(): void {
    this.ensureBridge()?.send({ type: AGENT_COMMAND.LIST_AGENTS });
  }

  /** Conecta o agente `agentId` da lista do núcleo; um id fora dela é recusado e nada é iniciado. */
  connect(agentId: string): void {
    const agent = this.state.agents.find((a) => a.id === agentId);
    if (!agent) {
      this.dispatch({ type: AGENT_EVENT.ERROR, message: AGENT_TEXT.UNKNOWN_AGENT });
      return;
    }
    const bridge = this.ensureBridge();
    if (!bridge) return;
    bridge.send(agent.installed ? { type: AGENT_COMMAND.CONNECT, profile: toProfile(agent) } : { type: AGENT_COMMAND.INSTALL_AND_CONNECT, agent });
  }

  disconnect(): void {
    this.bridge?.send({ type: AGENT_COMMAND.DISCONNECT });
  }

  cancel(): void {
    this.bridge?.send({ type: AGENT_COMMAND.CANCEL_TURN });
  }

  authenticate(methodId: string): void {
    this.bridge?.send({ type: AGENT_COMMAND.AUTHENTICATE, methodId });
  }

  sendPrompt(text: string): void {
    if (!this.bridge?.running) {
      this.dispatch({ type: AGENT_EVENT.ERROR, message: AGENT_TEXT.NOT_RUNNING });
      return;
    }
    this.dispatch({ type: 'userPrompt', text });
    this.bridge.send({ type: AGENT_COMMAND.SEND_PROMPT, text, context: this.schemaContext() });
  }

  private resolvePermission(requestId: string, decision: PermissionDecision): void {
    this.bridge?.send({ type: AGENT_COMMAND.RESOLVE_PERMISSION, requestId, decision });
    this.dispatch({ type: 'permissionResolved', requestId });
  }

  // ---- estado do anfitrião ----

  private dispatch(action: AgentAction): void {
    applyAgentAction(this.state, action);
    void this.view?.webview.postMessage({ type: AGENT_HOST_MESSAGE.ACTION, action });
  }

  private documentUri(): vscode.Uri | undefined {
    const { store } = this.deps;
    const editor: DiagramEditorState | undefined = store.active ?? store.editorStates[0];
    if (!editor) return undefined;
    const uri = vscode.Uri.parse(editor.documentId);
    return uri.scheme === AGENT_FILE_SCHEME ? uri : undefined;
  }

  private hostStatus(): AgentHostStatus {
    if (!vscode.workspace.isTrusted) return AGENT_HOST_STATUS.UNTRUSTED;
    if (!this.deps.launcher.resolveBinary(this.deps.extensionPath)) return AGENT_HOST_STATUS.NO_BINARY;
    return this.documentUri() ? AGENT_HOST_STATUS.OK : AGENT_HOST_STATUS.NO_DOCUMENT;
  }

  private refreshHostStatus(): AgentHostStatus {
    const status = this.hostStatus();
    if (status !== this.state.host) this.dispatch({ type: 'hostStatus', status });
    return status;
  }

  /** Com a view aberta e tudo em ordem, descobre os agentes (um processo só enquanto há diagrama). */
  private prepare(): void {
    if (this.refreshHostStatus() === AGENT_HOST_STATUS.OK && this.view && this.state.agents.length === 0) this.refreshAgents();
  }

  /** O último diagrama fechou: nenhum processo do agente continua rodando. */
  private shutdown(): void {
    const had = this.bridge;
    this.bridge?.dispose();
    this.bridge = undefined;
    if (had) this.dispatch({ type: AGENT_EVENT.STATE_CHANGED, state: CONNECTION_STATE.DISCONNECTED });
    this.refreshHostStatus();
  }

  /** O bridge em execução para a raiz atual; inicia um novo (ou troca o de outra raiz) quando preciso. */
  private ensureBridge(): AcpBridge | undefined {
    if (this.refreshHostStatus() !== AGENT_HOST_STATUS.OK) return undefined;
    const uri = this.documentUri();
    const binary = this.deps.launcher.resolveBinary(this.deps.extensionPath);
    if (!uri || !binary) return undefined;
    const root = vscode.workspace.getWorkspaceFolder(uri)?.uri.fsPath ?? vscode.Uri.joinPath(uri, '..').fsPath;
    if (this.bridge?.running && this.bridge.root === root) return this.bridge;
    this.bridge?.dispose();
    this.bridge = new AcpBridge({
      spawn: this.deps.launcher.spawn,
      command: binary.command,
      root,
      files: this.deps.files ?? createBridgeFiles(),
      log: this.deps.log,
      onEvent: (event) => this.dispatch(event),
    });
    return this.bridge;
  }

  private schemaContext(): SchemaContext | undefined {
    const { store } = this.deps;
    const editor = store.active ?? store.editorStates[0];
    const uri = this.documentUri();
    if (!editor || !uri) return undefined;
    const diagnostics = this.deps.diagnostics()?.get(uri) ?? [];
    return {
      dbmlPath: uri.fsPath,
      ...(editor.selection?.kind === ELEMENT_KIND.TABLE ? { selectedTable: editor.selection.name } : {}),
      diagnostics: diagnostics.map((d) => ({
        severity: AGENT_SEVERITY_LABELS[d.severity] ?? AGENT_SEVERITY_LABELS[0],
        message: d.message,
        line: d.range.start.line + 1,
      })),
    };
  }
}

/** Perfil de lançamento de um agente da lista (o mesmo `to_profile` do núcleo). */
function toProfile(agent: DiscoveredAgent) {
  return { id: agent.id, label: agent.label, command: agent.command, args: [...agent.args], ...(agent.env ? { env: { ...agent.env } } : {}) };
}

function generateNonce(): string {
  const bytes = new Uint8Array(CSP_NONCE_BYTES);
  globalThis.crypto.getRandomValues(bytes);
  return Array.from(bytes, (b) => b.toString(HEX_RADIX).padStart(HEX_PAD_LEN, HEX_PAD_CHAR)).join('');
}

/** `WebviewViewProvider` da view "Agente": só monta o HTML e liga as mensagens ao controlador. */
export class AgentViewProvider implements vscode.WebviewViewProvider {
  constructor(
    private readonly context: vscode.ExtensionContext,
    private readonly controller: AgentController
  ) {}

  resolveWebviewView(webviewView: vscode.WebviewView): void {
    const webview = webviewView.webview;
    webview.options = { enableScripts: true, localResourceRoots: [vscode.Uri.joinPath(this.context.extensionUri, WEBVIEW_DIST_DIR)] };
    const script = webview.asWebviewUri(vscode.Uri.joinPath(this.context.extensionUri, WEBVIEW_DIST_DIR, WEBVIEW_AGENT_BUNDLE));
    const codicons = WEBVIEW_CODICONS_BUNDLED
      ? webview.asWebviewUri(vscode.Uri.joinPath(this.context.extensionUri, WEBVIEW_DIST_DIR, WEBVIEW_CODICON_STYLE)).toString()
      : undefined;
    webview.html = buildDiagramHtml({
      cspSource: webview.cspSource,
      nonce: generateNonce(),
      diagramScriptUri: script.toString(),
      codiconStyleUri: codicons,
      lang: vscode.env.language,
    });
    this.controller.attach(webviewView);
    const messages = webview.onDidReceiveMessage((raw: unknown) => void this.controller.handleViewMessage(raw));
    // A view oculta é descartada e refeita ao voltar: o `ready` dela pede o estado de novo.
    webviewView.onDidDispose(() => messages.dispose());
  }
}

/** Registra a view, o controlador e os comandos do agente. Só o host Node chama (o web não tem processos). */
export function registerAgent(
  context: vscode.ExtensionContext,
  store: DiagramEditorStore,
  diagnostics: () => vscode.DiagnosticCollection | undefined,
  launcher: AgentLauncher
): AgentController {
  let channel: vscode.OutputChannel | undefined;
  const log: BridgeLog = {
    appendLine: (line) => {
      channel ??= vscode.window.createOutputChannel(AGENT_OUTPUT_CHANNEL_NAME);
      channel.appendLine(line);
    },
  };
  const controller = new AgentController({ extensionPath: context.extensionPath, launcher, store, diagnostics, log });
  const show = (): Thenable<unknown> => vscode.commands.executeCommand(BUILTIN_COMMAND.focusView(AGENT_VIEW_ID));

  const connect = async (): Promise<void> => {
    await show();
    if (controller.snapshot.agents.length === 0) {
      controller.refreshAgents();
      void vscode.window.showInformationMessage(AGENT_TEXT.NO_AGENTS);
      return;
    }
    const picked = await vscode.window.showQuickPick(
      controller.snapshot.agents.map((agent) => ({ label: agent.label, description: agent.id, id: agent.id })),
      { placeHolder: AGENT_TEXT.PICK_AGENT }
    );
    if (picked) controller.connect(picked.id);
  };
  const authenticate = async (): Promise<void> => {
    const methods = controller.snapshot.pendingAuth;
    if (methods.length === 0) {
      void vscode.window.showInformationMessage(AGENT_TEXT.NO_AUTH);
      return;
    }
    const picked =
      methods.length === 1
        ? methods[0]
        : await vscode.window
            .showQuickPick(
              methods.map((m) => ({ label: m.name, description: m.description, id: m.id })),
              { placeHolder: AGENT_TEXT.PICK_AUTH }
            )
            .then((item) => item && { id: item.id });
    if (picked) controller.authenticate(picked.id);
  };

  context.subscriptions.push(
    controller,
    vscode.window.registerWebviewViewProvider(AGENT_VIEW_ID, new AgentViewProvider(context, controller)),
    vscode.commands.registerCommand(AGENT_COMMAND_ID.SHOW, show),
    vscode.commands.registerCommand(AGENT_COMMAND_ID.CONNECT, connect),
    vscode.commands.registerCommand(AGENT_COMMAND_ID.CANCEL, () => controller.cancel()),
    vscode.commands.registerCommand(AGENT_COMMAND_ID.DISCONNECT, () => controller.disconnect()),
    vscode.commands.registerCommand(AGENT_COMMAND_ID.AUTHENTICATE, authenticate)
  );
  void vscode.commands.executeCommand(BUILTIN_COMMAND.SET_CONTEXT, AGENT_CONTEXT_KEY, true);
  return controller;
}
