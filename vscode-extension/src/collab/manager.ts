/**
 * Sala colaborativa ao vivo na extensão (ADR 0013, UI nativa da ADR 0012).
 *
 * Uma `CollabSession` por documento `.dbml` aberto no editor de diagrama. A UI é nativa: comandos
 * na palette, item na status bar (papel + participantes; clique abre as ações) e a view
 * "Participantes" no container DB Modeling. O webview só desenha a presença (`collab_state`).
 */
import * as vscode from 'vscode';
import {
  COLLAB_ROUTES,
  CollabCipher,
  WsCollabTransport,
  buildInviteLink,
  buildRelayRegistration,
  clampDisplayName,
  generateRoomCredentials,
  parseInviteLink,
  relayHttpOrigin,
  resolveRoomWsUrl,
  type CollabTransport,
} from '../../../packages/collab-protocol/src/index.js';
import { DIAGRAM_EVENT, type CollabPeerView, type HostToDiagram, type PresenceBody } from '../../shared/protocol.js';
import {
  BUILTIN_COMMAND,
  COLLAB_COMMAND,
  COLLAB_CONTEXT_KEY,
  COLLAB_EOL,
  COLLAB_HTTP,
  COLLAB_TIMING,
  COLLAB_PEER_ICON,
  COLLAB_RELAY_CLI,
  COLLAB_ROLE_LABEL,
  COLLAB_SETTING,
  COLLAB_TEXT,
  COLLAB_TREE_CONTEXT,
  STATUS_BAR_PRIORITY,
  VIEW_ID,
} from '../constants.js';
import type { CollabEditorHooks } from '../customEditor.js';
import type { DiagramEditorStore } from '../diagramStore.js';
import { CollabSession, NOTICE_KIND, type NoticeKind, type SessionLinks, type SessionUi } from './session.js';
import type { DocumentPort } from './textBinding.js';

/** Relay `dbml relay` iniciado pela extensão para hospedar na rede local. */
export interface LocalRelay {
  readonly port: number;
  /** Endereço da máquina na LAN usado nos links de convite. */
  readonly lanHost: string;
  stop(): void;
  /** Avisa se o processo terminar depois de anunciar a porta (a sala não tem mais relay). */
  onExit?(listener: () => void): void;
}

/** O que o manager pede ao editor de diagrama (implementado por `DbmlCustomEditorProvider`). */
export interface CollabEditorBridge {
  postToDocument(documentId: string, message: HostToDiagram): void;
  readLayout(documentId: string): unknown;
  setLayout(documentId: string, layout: Record<string, unknown>): void;
  persistLayout(documentId: string, layout: Record<string, unknown>): Promise<void>;
}

type FetchLike = (url: string, init: { method: string; headers: Record<string, string>; body?: string; signal?: AbortSignal }) => Promise<{ status: number; text(): Promise<string> }>;

/** Credenciais do Host para encerrar a sala no relay (`DELETE /api/relay/rooms/{id}`). */
interface HostedRoom {
  origin: string;
  roomId: string;
  hostToken: string;
}

export interface CollabManagerDeps {
  /** Sobe o `dbml relay` local (só no host Node). */
  launchRelay?: (cliPath: string) => Promise<LocalRelay>;
  /** Caminho confiável da CLI (`getTrustedCliPath`). */
  resolveCliPath?: () => Promise<string>;
  fetch?: FetchLike;
  /** Transporte da sala; padrão: `WsCollabTransport` sobre o WebSocket global (Node 22). */
  createTransport?: (wsUrl: string, token: string, displayName: string) => CollabTransport;
}

/** Item da view Participantes. */
export interface ParticipantNode {
  peerId: string | null;
  name: string;
  color: string;
  role: string;
  self: boolean;
}

/** Item do QuickPick de ações da sala. */
interface ActionItem extends vscode.QuickPickItem {
  command: string;
}

function documentPort(document: vscode.TextDocument): DocumentPort {
  return {
    getText: () => document.getText(),
    eol: () => (document.eol === vscode.EndOfLine.CRLF ? COLLAB_EOL.CRLF : COLLAB_EOL.LF),
    replace: async (start, end, insert) => {
      const edit = new vscode.WorkspaceEdit();
      edit.replace(document.uri, new vscode.Range(document.positionAt(start), document.positionAt(end)), insert);
      return vscode.workspace.applyEdit(edit);
    },
  };
}

function peerIcon(color: string): vscode.Uri {
  return vscode.Uri.parse(COLLAB_PEER_ICON.DATA_URI_PREFIX + encodeURIComponent(COLLAB_PEER_ICON.svg(color)));
}

const roleLabel = (role: string | null | undefined): string => (role ? (COLLAB_ROLE_LABEL[role] ?? role) : COLLAB_TEXT.ROLE_PENDING);

export class CollabManager implements CollabEditorHooks, vscode.TreeDataProvider<ParticipantNode> {
  private readonly sessions = new Map<string, CollabSession>();
  /** Salas hospedadas por esta janela, para encerrá-las no relay antes de fechar o socket. */
  private readonly hostedRooms = new Map<string, HostedRoom>();
  private readonly treeEmitter = new vscode.EventEmitter<ParticipantNode | undefined>();
  readonly onDidChangeTreeData = this.treeEmitter.event;
  private statusItem: vscode.StatusBarItem | undefined;

  constructor(
    private readonly store: DiagramEditorStore,
    private readonly bridge: CollabEditorBridge,
    private readonly deps: CollabManagerDeps = {}
  ) {}

  /** Registra comandos, status bar, view Participantes e ouvintes; devolve os disposables. */
  register(context: vscode.ExtensionContext): void {
    this.statusItem = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left, STATUS_BAR_PRIORITY.COLLAB);
    this.statusItem.command = COLLAB_COMMAND.SHOW_ACTIONS;
    context.subscriptions.push(
      this.statusItem,
      vscode.window.createTreeView(VIEW_ID.PARTICIPANTS, { treeDataProvider: this }),
      vscode.commands.registerCommand(COLLAB_COMMAND.HOST_RELAY, () => this.hostViaRelay()),
      vscode.commands.registerCommand(COLLAB_COMMAND.HOST_LAN, () => this.hostOnLan()),
      vscode.commands.registerCommand(COLLAB_COMMAND.JOIN, (link?: string) => this.join(link)),
      vscode.commands.registerCommand(COLLAB_COMMAND.COPY_EDITOR_LINK, () => this.copyLink('editor')),
      vscode.commands.registerCommand(COLLAB_COMMAND.COPY_VIEWER_LINK, () => this.copyLink('viewer')),
      vscode.commands.registerCommand(COLLAB_COMMAND.LEAVE, () => this.leave()),
      vscode.commands.registerCommand(COLLAB_COMMAND.FOLLOW, (node?: ParticipantNode | string) => this.follow(node)),
      vscode.commands.registerCommand(COLLAB_COMMAND.SHOW_ACTIONS, () => this.showActions()),
      vscode.workspace.onDidChangeTextDocument((e) => this.sessions.get(e.document.uri.toString())?.handleDocumentChange()),
      vscode.workspace.onDidCloseTextDocument((document) => {
        const session = this.sessions.get(document.uri.toString());
        if (session) void this.endSession(session);
      }),
      vscode.workspace.onDidChangeConfiguration((e) => {
        if (e.affectsConfiguration(`${COLLAB_SETTING.SECTION}.${COLLAB_SETTING.DISPLAY_NAME}`)) {
          const name = this.configuredName();
          if (name) for (const s of this.sessions.values()) s.client.displayName = name;
        }
      }),
      this.store.onDidChange(() => this.refresh()),
      { dispose: () => this.disposeAll() }
    );
    this.refresh();
  }

  // --- ganchos do editor de diagrama -----------------------------------------------------------

  suppressSidecarWrite(documentId: string): boolean {
    const session = this.sessions.get(documentId);
    return session !== undefined && !session.isHost;
  }

  onLocalLayout(documentId: string, layout: Record<string, unknown>, moved: readonly string[]): void {
    this.sessions.get(documentId)?.onLocalLayout(layout, moved);
  }

  onPresence(documentId: string, presence: PresenceBody): void {
    this.sessions.get(documentId)?.onPresence(presence);
  }

  onFollowStopped(documentId: string): void {
    this.sessions.get(documentId)?.setFollowing(null);
  }

  hasSession(documentId: string): boolean {
    return this.sessions.has(documentId);
  }

  /** O último diagrama do documento fechou: o Host é avisado (a sala segue ativa) e pode encerrá-la. */
  onEditorClosed(documentId: string, remaining: number): void {
    const session = this.sessions.get(documentId);
    if (!session?.isHost || remaining > 0) return;
    void vscode.window.showWarningMessage(COLLAB_TEXT.HOST_EDITOR_CLOSED, COLLAB_TEXT.BUTTON_STOP).then((picked) => {
      if (picked === COLLAB_TEXT.BUTTON_STOP && this.sessions.get(documentId) === session) return this.endSession(session);
      return undefined;
    });
  }

  onEditorReady(documentId: string): void {
    const session = this.sessions.get(documentId);
    if (session) this.bridge.postToDocument(documentId, { type: DIAGRAM_EVENT.COLLAB_STATE, ...session.stateMessage() });
  }

  // --- estado ---------------------------------------------------------------------------------

  /** Sessão do diagrama ativo (ou a única aberta). */
  get current(): CollabSession | undefined {
    const active = this.store.active?.documentId;
    if (active && this.sessions.has(active)) return this.sessions.get(active);
    return this.sessions.size === 1 ? [...this.sessions.values()][0] : undefined;
  }

  sessionFor(documentId: string): CollabSession | undefined {
    return this.sessions.get(documentId);
  }

  getTreeItem(node: ParticipantNode): vscode.TreeItem {
    const item = new vscode.TreeItem(node.self ? `${node.name} ${COLLAB_TEXT.YOU}` : node.name);
    const following = !node.self && this.current?.following === node.peerId;
    item.description = following ? `${roleLabel(node.role)} · ${COLLAB_TEXT.FOLLOWING}` : roleLabel(node.role);
    item.iconPath = peerIcon(node.color);
    item.contextValue = node.self ? COLLAB_TREE_CONTEXT.SELF : COLLAB_TREE_CONTEXT.PEER;
    item.id = node.peerId ?? COLLAB_TREE_CONTEXT.SELF;
    return item;
  }

  getChildren(node?: ParticipantNode): ParticipantNode[] {
    const session = this.current;
    if (node || !session) return [];
    const self: ParticipantNode = {
      peerId: null,
      name: session.client.displayName,
      color: session.client.color,
      role: session.role ?? '',
      self: true,
    };
    return [self, ...session.peers().map((p: CollabPeerView) => ({ peerId: p.id, name: p.name, color: p.color, role: p.role, self: false }))];
  }

  // --- comandos -------------------------------------------------------------------------------

  async hostViaRelay(): Promise<void> {
    const documentId = await this.requireFreeDiagram();
    if (!documentId) return;
    const name = await this.ensureDisplayName();
    if (!name) return;
    const relayUrl = await this.ensureRelayUrl();
    if (!relayUrl) return;
    await this.host(documentId, name, relayHttpOrigin(relayUrl), relayUrl, relayHttpOrigin(relayUrl));
  }

  async hostOnLan(): Promise<void> {
    if (!this.deps.launchRelay || !this.deps.resolveCliPath) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.LAN_UNAVAILABLE);
      return;
    }
    const documentId = await this.requireFreeDiagram();
    if (!documentId) return;
    const name = await this.ensureDisplayName();
    if (!name) return;
    let relay: LocalRelay;
    try {
      relay = await this.deps.launchRelay(await this.deps.resolveCliPath());
    } catch (err) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.lanFailed(err instanceof Error ? err.message : String(err)));
      return;
    }
    const local = `${COLLAB_RELAY_CLI.HTTP_SCHEME}${COLLAB_RELAY_CLI.LOOPBACK}:${relay.port}`;
    const lan = `${COLLAB_RELAY_CLI.HTTP_SCHEME}${relay.lanHost}:${relay.port}`;
    // Host fala com o relay por loopback; os convites apontam para o IP da LAN (sem `relay=`).
    const ok = await this.host(documentId, name, local, undefined, lan, () => relay.stop());
    if (!ok) {
      relay.stop();
      return;
    }
    // O relay filho caiu com a sala em uso: sem ele a sessão não tem mais para onde falar.
    relay.onExit?.(() => {
      const session = this.sessions.get(documentId);
      if (!session) return;
      void vscode.window.showErrorMessage(COLLAB_TEXT.RELAY_LAN_EXITED);
      session.dispose();
    });
  }

  async join(rawLink?: string): Promise<void> {
    const documentId = await this.requireFreeDiagram();
    if (!documentId) return;
    const clip = await Promise.resolve(vscode.env.clipboard.readText()).catch(() => '');
    const input =
      rawLink ??
      (await vscode.window.showInputBox({
        prompt: COLLAB_TEXT.ASK_LINK_PROMPT,
        placeHolder: COLLAB_TEXT.ASK_LINK_PLACEHOLDER,
        value: parseInviteLink(clip) ? clip.trim() : '',
        ignoreFocusOut: true,
      }));
    if (input === undefined) return;
    const link = parseInviteLink(input);
    if (!link || !link.key || (!link.baseUrl && !link.relay)) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.INVALID_LINK);
      return;
    }
    const name = await this.ensureDisplayName();
    if (!name) return;
    await this.startSession(documentId, {
      mode: 'joiner',
      roomId: link.roomId,
      wsUrl: resolveRoomWsUrl(link.roomId, link.relay, link.baseUrl),
      token: link.token,
      key: link.key,
      name,
    });
  }

  async copyLink(kind: 'editor' | 'viewer'): Promise<void> {
    const session = this.current;
    if (!session) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.NOT_IN_ROOM);
      return;
    }
    if (!session.links) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.NOT_HOST);
      return;
    }
    await vscode.env.clipboard.writeText(kind === 'editor' ? session.links.editor : session.links.viewer);
    void vscode.window.showInformationMessage(kind === 'editor' ? COLLAB_TEXT.EDITOR_LINK_COPIED : COLLAB_TEXT.VIEWER_LINK_COPIED);
  }

  async leave(): Promise<void> {
    const session = this.current;
    if (!session) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.NOT_IN_ROOM);
      return;
    }
    await this.endSession(session);
    void vscode.window.showInformationMessage(COLLAB_TEXT.LEFT);
  }

  async follow(target?: ParticipantNode | string): Promise<void> {
    const session = this.current;
    if (!session) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.NOT_IN_ROOM);
      return;
    }
    let peerId = typeof target === 'string' ? target : target?.peerId ?? undefined;
    if (!peerId) {
      const peers = session.peers();
      if (peers.length === 0) {
        void vscode.window.showInformationMessage(COLLAB_TEXT.NO_PEERS);
        return;
      }
      const picked = await vscode.window.showQuickPick(
        peers.map((p) => ({ label: p.name, description: roleLabel(p.role), peerId: p.id })),
        { placeHolder: COLLAB_TEXT.FOLLOW_PLACEHOLDER }
      );
      peerId = (picked as { peerId?: string } | undefined)?.peerId;
      if (!peerId) return;
    }
    session.setFollowing(session.following === peerId ? null : peerId);
  }

  async showActions(): Promise<void> {
    const session = this.current;
    const items: ActionItem[] = session
      ? [
          ...(session.links
            ? [
                { label: COLLAB_TEXT.ACTION_COPY_EDITOR, command: COLLAB_COMMAND.COPY_EDITOR_LINK },
                { label: COLLAB_TEXT.ACTION_COPY_VIEWER, command: COLLAB_COMMAND.COPY_VIEWER_LINK },
              ]
            : []),
          { label: COLLAB_TEXT.ACTION_FOLLOW, command: COLLAB_COMMAND.FOLLOW },
          { label: session.isHost ? COLLAB_TEXT.ACTION_STOP : COLLAB_TEXT.ACTION_LEAVE, command: COLLAB_COMMAND.LEAVE },
        ]
      : [
          { label: COLLAB_TEXT.ACTION_HOST_RELAY, command: COLLAB_COMMAND.HOST_RELAY },
          ...(this.deps.launchRelay ? [{ label: COLLAB_TEXT.ACTION_HOST_LAN, command: COLLAB_COMMAND.HOST_LAN }] : []),
          { label: COLLAB_TEXT.ACTION_JOIN, command: COLLAB_COMMAND.JOIN },
        ];
    const picked = (await vscode.window.showQuickPick(items, { placeHolder: COLLAB_TEXT.ACTIONS_PLACEHOLDER })) as ActionItem | undefined;
    if (picked) await vscode.commands.executeCommand(picked.command);
  }

  // --- internos -------------------------------------------------------------------------------

  /** Cria a sala no relay (só hashes dos tokens) e entra como Host. */
  private async host(
    documentId: string,
    name: string,
    relayOrigin: string,
    relayParam: string | undefined,
    inviteBase: string,
    onDisposed?: () => void
  ): Promise<boolean> {
    const creds = generateRoomCredentials();
    try {
      const registration = await buildRelayRegistration(creds);
      const res = await this.fetchImpl()(`${relayOrigin}${COLLAB_ROUTES.API_RELAY_ROOMS}`, {
        method: COLLAB_HTTP.METHOD_POST,
        headers: { [COLLAB_HTTP.CONTENT_TYPE]: COLLAB_HTTP.JSON },
        body: JSON.stringify(registration),
      });
      if (res.status !== COLLAB_HTTP.STATUS_CREATED) {
        const detail = (await res.text().catch(() => '')).trim();
        void vscode.window.showErrorMessage(COLLAB_TEXT.relayFailed(`HTTP ${res.status}${detail ? ` — ${detail}` : ''}`));
        return false;
      }
    } catch (err) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.relayFailed(err instanceof Error ? err.message : String(err)));
      return false;
    }
    const invite = (token: string) => buildInviteLink({ baseUrl: inviteBase, roomId: creds.roomId, token, key: creds.key, relay: relayParam });
    this.hostedRooms.set(documentId, { origin: relayOrigin, roomId: creds.roomId, hostToken: creds.hostToken });
    const started = await this.startSession(documentId, {
      mode: 'host',
      roomId: creds.roomId,
      wsUrl: resolveRoomWsUrl(creds.roomId, relayParam, relayOrigin),
      token: creds.hostToken,
      key: creds.key,
      name,
      links: { editor: invite(creds.editorToken), viewer: invite(creds.viewerToken) },
      onDisposed,
    });
    if (started) void vscode.window.showInformationMessage(COLLAB_TEXT.HOSTING);
    else this.hostedRooms.delete(documentId);
    return started;
  }

  /**
   * Encerra a sessão. Como Host, antes avisa o relay (`DELETE`), para os peers receberem `RoomClosed`;
   * só depois fecha o socket e (LAN) mata o relay filho. Falha do relay não impede o encerramento local.
   */
  private async endSession(session: CollabSession): Promise<void> {
    if (session.isHost) await this.closeHostedRoom(session.documentId);
    session.dispose();
  }

  private async closeHostedRoom(documentId: string): Promise<void> {
    const room = this.hostedRooms.get(documentId);
    if (!room) return;
    this.hostedRooms.delete(documentId);
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), COLLAB_TIMING.CLOSE_ROOM_TIMEOUT_MS);
    try {
      const res = await this.fetchImpl()(`${room.origin}${COLLAB_ROUTES.API_RELAY_ROOMS}/${encodeURIComponent(room.roomId)}`, {
        method: COLLAB_HTTP.METHOD_DELETE,
        headers: { [COLLAB_HTTP.AUTHORIZATION]: `${COLLAB_HTTP.BEARER_PREFIX}${room.hostToken}` },
        signal: controller.signal,
      });
      if (res.status !== COLLAB_HTTP.STATUS_NO_CONTENT && res.status !== COLLAB_HTTP.STATUS_NOT_FOUND) {
        void vscode.window.showWarningMessage(COLLAB_TEXT.CLOSE_ROOM_FAILED);
      }
    } catch {
      void vscode.window.showWarningMessage(COLLAB_TEXT.CLOSE_ROOM_FAILED);
    } finally {
      clearTimeout(timer);
    }
  }

  private async startSession(
    documentId: string,
    opts: {
      mode: 'host' | 'joiner';
      roomId: string;
      wsUrl: string;
      token: string;
      key?: string;
      name: string;
      links?: SessionLinks;
      onDisposed?: () => void;
    }
  ): Promise<boolean> {
    let document: vscode.TextDocument;
    let transport: CollabTransport;
    try {
      document = await vscode.workspace.openTextDocument(vscode.Uri.parse(documentId));
      transport = this.deps.createTransport
        ? this.deps.createTransport(opts.wsUrl, opts.token, opts.name)
        : new WsCollabTransport(opts.wsUrl, opts.token, opts.name);
    } catch (err) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.relayFailed(err instanceof Error ? err.message : String(err)));
      return false;
    }
    const bridge = this.bridge;
    const ui: SessionUi = {
      document: documentPort(document),
      readLayout: () => bridge.readLayout(documentId),
      applyLayout: (layout, tables) => {
        bridge.setLayout(documentId, layout);
        bridge.postToDocument(documentId, { type: DIAGRAM_EVENT.COLLAB_LAYOUT, tables });
      },
      persistLayout: (layout) => bridge.persistLayout(documentId, layout).catch(() => undefined),
      postState: (state) => bridge.postToDocument(documentId, { type: DIAGRAM_EVENT.COLLAB_STATE, ...state }),
      changed: () => this.refresh(),
      notify: (kind, text) => this.notify(kind, text),
    };
    const session = new CollabSession(
      {
        documentId,
        mode: opts.mode,
        roomId: opts.roomId,
        transport,
        cipher: opts.key ? CollabCipher.fromBase64Url(opts.key) : null,
        displayName: opts.name,
        links: opts.links,
        onDisposed: () => {
          if (this.sessions.get(documentId) === session) this.sessions.delete(documentId);
          this.hostedRooms.delete(documentId);
          opts.onDisposed?.();
          this.refresh();
        },
      },
      ui
    );
    this.sessions.set(documentId, session);
    this.refresh();
    return true;
  }

  private notify(kind: NoticeKind, text: string): void {
    if (kind === NOTICE_KIND.ERROR) void vscode.window.showErrorMessage(text);
    else if (kind === NOTICE_KIND.WARNING) void vscode.window.showWarningMessage(text);
    else void vscode.window.showInformationMessage(text);
  }

  /** Documento do diagrama ativo, sem sala; avisa e devolve `undefined` caso contrário. */
  private async requireFreeDiagram(): Promise<string | undefined> {
    const documentId = this.store.active?.documentId;
    if (!documentId) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.NO_DIAGRAM);
      return undefined;
    }
    if (this.sessions.has(documentId)) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.ALREADY_IN_ROOM);
      return undefined;
    }
    return documentId;
  }

  private configuredName(): string {
    const raw = vscode.workspace.getConfiguration(COLLAB_SETTING.SECTION).get<string>(COLLAB_SETTING.DISPLAY_NAME, '') ?? '';
    return raw.trim() ? clampDisplayName(raw) : '';
  }

  /** Nome de exibição; na primeira vez pergunta e grava no nível do usuário. */
  private async ensureDisplayName(): Promise<string | undefined> {
    const current = this.configuredName();
    if (current) return current;
    const typed = await vscode.window.showInputBox({ prompt: COLLAB_TEXT.ASK_NAME_PROMPT, placeHolder: COLLAB_TEXT.ASK_NAME_PLACEHOLDER, ignoreFocusOut: true });
    if (!typed?.trim()) return undefined;
    const name = clampDisplayName(typed);
    await vscode.workspace.getConfiguration(COLLAB_SETTING.SECTION).update(COLLAB_SETTING.DISPLAY_NAME, name, vscode.ConfigurationTarget.Global);
    return name;
  }

  /** URL do relay configurado; sem ela, pergunta e grava no nível do usuário. */
  private async ensureRelayUrl(): Promise<string | undefined> {
    const config = vscode.workspace.getConfiguration(COLLAB_SETTING.SECTION);
    const current = (config.get<string>(COLLAB_SETTING.RELAY_URL, '') ?? '').trim();
    if (current) return current;
    const typed = (await vscode.window.showInputBox({ prompt: COLLAB_TEXT.ASK_RELAY_PROMPT, ignoreFocusOut: true }))?.trim();
    if (!typed) return undefined;
    await config.update(COLLAB_SETTING.RELAY_URL, typed, vscode.ConfigurationTarget.Global);
    return typed;
  }

  private fetchImpl(): FetchLike {
    return this.deps.fetch ?? ((url, init) => globalThis.fetch(url, init));
  }

  private refresh(): void {
    const session = this.current;
    const item = this.statusItem;
    if (item) {
      if (!this.store.active && !session) {
        item.hide();
      } else if (!session) {
        item.text = COLLAB_TEXT.STATUS_IDLE;
        item.tooltip = COLLAB_TEXT.STATUS_IDLE_TOOLTIP;
        item.show();
      } else if (session.transportState === 'reconnecting') {
        item.text = COLLAB_TEXT.STATUS_RECONNECTING;
        item.tooltip = COLLAB_TEXT.STATUS_RECONNECTING;
        item.show();
      } else {
        const count = session.peers().length + 1;
        item.text = COLLAB_TEXT.status(roleLabel(session.role), count);
        item.tooltip = COLLAB_TEXT.statusTooltip(roleLabel(session.role), count);
        item.show();
      }
    }
    void vscode.commands.executeCommand(BUILTIN_COMMAND.SET_CONTEXT, COLLAB_CONTEXT_KEY.ACTIVE, session !== undefined);
    void vscode.commands.executeCommand(BUILTIN_COMMAND.SET_CONTEXT, COLLAB_CONTEXT_KEY.HOST, session?.links !== undefined);
    this.treeEmitter.fire(undefined);
  }

  private disposeAll(): void {
    // Melhor esforço: o `DELETE` do Host sai antes do socket fechar, mas a desativação não espera a resposta.
    for (const session of [...this.sessions.values()]) void this.endSession(session);
  }
}
