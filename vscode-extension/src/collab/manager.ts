/**
 * Sala colaborativa ao vivo na extensão (ADR 0013, UI nativa da ADR 0012).
 *
 * Uma `CollabSession` por documento `.dbml` aberto no editor de diagrama. A UI é nativa: comandos
 * na palette, item na status bar (papel + participantes; clique abre as ações) e a view
 * "Participantes" no container DB Modeling. O webview só desenha a presença (`collab_state`).
 */
import * as vscode from 'vscode';
import {
  COLLAB_RTC,
  COLLAB_ROUTES,
  CollabCipher,
  WsCollabTransport,
  buildInviteLink,
  buildRelayRegistration,
  clampDisplayName,
  generateRandomToken,
  generateRoomCredentials,
  parseInviteLink,
  relayHttpOrigin,
  resolveRoomWsUrl,
  type CollabTransport,
  type PeerRole,
} from '../../../packages/collab-protocol/src/index.js';
import { DIAGRAM_EVENT, type CollabPeerView, type HostToDiagram, type PresenceBody } from '../../shared/protocol.js';
import {
  BUILTIN_COMMAND,
  COLLAB_COMMAND,
  COLLAB_CONTEXT_KEY,
  COLLAB_EOL,
  COLLAB_HTTP,
  COLLAB_P2P_VARIANT,
  COLLAB_TIMING,
  COLLAB_PEER_ICON,
  COLLAB_RELAY_CLI,
  COLLAB_RTC_EDGE,
  COLLAB_ROLE_LABEL,
  COLLAB_SETTING,
  COLLAB_TEXT,
  COLLAB_TREE_CONTEXT,
  STATUS_BAR_PRIORITY,
  VIEW_ID,
  type CollabP2pVariant,
} from '../constants.js';
import type { CollabEditorHooks } from '../customEditor.js';
import type { DiagramEditorStore } from '../diagramStore.js';
import {
  EdgeCollabTransport,
  RtcEdgeError,
  awaitEdgeEvent,
  requestDirectInvite,
  submitDirectAnswer,
  type DirectInvite,
  type EdgeTransportStatus,
  type RtcEdge,
  type RtcEdgeConfig,
} from './rtcEdge.js';
import { directErrorText } from './directErrors.js';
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
  /** Sobe o `dbml rtc-edge` com a configuração (segredos só por stdin); ausente no host web. */
  launchEdge?: (cliPath: string, config: RtcEdgeConfig) => Promise<RtcEdge>;
  /**
   * Transporte da sala; padrão: `EdgeCollabTransport` quando há `edge` e `WsCollabTransport` sobre o
   * WebSocket global (Node 22) no resto.
   */
  createTransport?: (wsUrl: string, token: string, displayName: string, edge?: RtcEdge) => CollabTransport;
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
  /** Argumentos do comando (ex.: a variante da Sala P2P). */
  args?: unknown[];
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

function peerIcon(color: string, direct = false): vscode.Uri {
  const svg = direct ? COLLAB_PEER_ICON.svgDirect(color) : COLLAB_PEER_ICON.svg(color);
  return vscode.Uri.parse(COLLAB_PEER_ICON.DATA_URI_PREFIX + encodeURIComponent(svg));
}

const isDirectMode = (mode: string): boolean => mode === COLLAB_RTC_EDGE.MODE.DIRECT_HOST || mode === COLLAB_RTC_EDGE.MODE.DIRECT_GUEST;

const roleLabel = (role: string | null | undefined): string => (role ? (COLLAB_ROLE_LABEL[role] ?? role) : COLLAB_TEXT.ROLE_PENDING);

export class CollabManager implements CollabEditorHooks, vscode.TreeDataProvider<ParticipantNode> {
  private readonly sessions = new Map<string, CollabSession>();
  /** Salas hospedadas por esta janela, para encerrá-las no relay antes de fechar o socket. */
  private readonly hostedRooms = new Map<string, HostedRoom>();
  /** `rtc-edge` de cada sessão que usa P2P (chave: documento). */
  private readonly edges = new Map<string, RtcEdge>();
  private readonly treeEmitter = new vscode.EventEmitter<ParticipantNode | undefined>();
  readonly onDidChangeTreeData = this.treeEmitter.event;
  private statusItem: vscode.StatusBarItem | undefined;
  private participantsView: vscode.TreeView<ParticipantNode> | undefined;
  /** P2P ligado na sessão (chave: documento): alimenta o "alternar conexão direta". */
  private readonly p2pOn = new Map<string, boolean>();
  /** Retentativa automática em curso da sala direta (convidado), por documento. */
  private readonly directRetry = new Map<string, { attempt: number; max: number }>();

  constructor(
    private readonly store: DiagramEditorStore,
    private readonly bridge: CollabEditorBridge,
    private readonly deps: CollabManagerDeps = {}
  ) {}

  /** Registra comandos, status bar, view Participantes e ouvintes; devolve os disposables. */
  register(context: vscode.ExtensionContext): void {
    this.statusItem = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left, STATUS_BAR_PRIORITY.COLLAB);
    this.statusItem.command = COLLAB_COMMAND.SHOW_ACTIONS;
    this.participantsView = vscode.window.createTreeView(VIEW_ID.PARTICIPANTS, { treeDataProvider: this });
    context.subscriptions.push(
      this.statusItem,
      this.participantsView,
      vscode.commands.registerCommand(COLLAB_COMMAND.HOST_RELAY, () => this.hostViaRelay()),
      vscode.commands.registerCommand(COLLAB_COMMAND.HOST_LAN, () => this.hostOnLan()),
      vscode.commands.registerCommand(COLLAB_COMMAND.JOIN, (link?: string) => this.join(link)),
      vscode.commands.registerCommand(COLLAB_COMMAND.COPY_EDITOR_LINK, () => this.copyLink('editor')),
      vscode.commands.registerCommand(COLLAB_COMMAND.COPY_VIEWER_LINK, () => this.copyLink('viewer')),
      vscode.commands.registerCommand(COLLAB_COMMAND.LEAVE, () => this.leave()),
      vscode.commands.registerCommand(COLLAB_COMMAND.FOLLOW, (node?: ParticipantNode | string) => this.follow(node)),
      vscode.commands.registerCommand(COLLAB_COMMAND.SHOW_ACTIONS, () => this.showActions()),
      vscode.commands.registerCommand(COLLAB_COMMAND.HOST_P2P, (variant?: unknown) => this.hostP2p(variant)),
      vscode.commands.registerCommand(COLLAB_COMMAND.TOGGLE_P2P, () => this.toggleP2p()),
      vscode.commands.registerCommand(COLLAB_COMMAND.FORCE_RELAY, () => this.forceRelay()),
      vscode.commands.registerCommand(COLLAB_COMMAND.INVITE_DIRECT, () => this.inviteDirect()),
      vscode.commands.registerCommand(COLLAB_COMMAND.ACCEPT_ANSWER, () => this.acceptAnswer()),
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
    const direct = this.isDirectPeer(node);
    const parts = [roleLabel(node.role), ...(following ? [COLLAB_TEXT.FOLLOWING] : []), ...(direct ? [COLLAB_TEXT.PEER_DIRECT] : [])];
    item.description = parts.join(' · ');
    item.iconPath = peerIcon(node.color, direct);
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
    if (link?.offer && link.key) {
      // Sala direta (D14): o convite carrega o offer; não há relay nem URL.
      const code = await this.joinDirect(input);
      if (code) {
        await vscode.env.clipboard.writeText(code);
        void vscode.window.showInformationMessage(COLLAB_TEXT.DIRECT_ANSWER_COPIED);
      }
      return;
    }
    if (!link || !link.key || (!link.baseUrl && !link.relay)) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.INVALID_LINK);
      return;
    }
    const name = await this.ensureDisplayName();
    if (!name) return;
    const wsUrl = resolveRoomWsUrl(link.roomId, link.relay, link.baseUrl);
    const allowP2p = this.p2pAllowedAsGuest();
    const edge = link.hostKey ? await this.launchEdgeOrHint(this.guestEdgeConfig(wsUrl, input.trim(), allowP2p), allowP2p) : undefined;
    const started = await this.startSession(documentId, {
      mode: 'joiner',
      roomId: link.roomId,
      wsUrl: edge ? edge.wsUrl(link.roomId) : wsUrl,
      token: link.token,
      key: link.key,
      name,
      edge,
      p2pOn: allowP2p,
    });
    // Sala P2P (com relay): o convidado vê o mesmo aviso de IP, com a saída "Forçar via relay".
    if (started && edge && allowP2p) this.announceP2p(documentId, true);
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
    const edge = session ? this.edges.get(session.documentId) : undefined;
    const items: ActionItem[] = session
      ? [
          ...(session.links
            ? [
                { label: COLLAB_TEXT.ACTION_COPY_EDITOR, command: COLLAB_COMMAND.COPY_EDITOR_LINK },
                { label: COLLAB_TEXT.ACTION_COPY_VIEWER, command: COLLAB_COMMAND.COPY_VIEWER_LINK },
              ]
            : []),
          ...(edge?.mode === COLLAB_RTC_EDGE.MODE.DIRECT_HOST
            ? [
                { label: COLLAB_TEXT.ACTION_INVITE_DIRECT, command: COLLAB_COMMAND.INVITE_DIRECT },
                { label: COLLAB_TEXT.ACTION_ACCEPT_ANSWER, command: COLLAB_COMMAND.ACCEPT_ANSWER },
              ]
            : []),
          ...(edge && !isDirectMode(edge.mode)
            ? [
                { label: COLLAB_TEXT.ACTION_TOGGLE_P2P, command: COLLAB_COMMAND.TOGGLE_P2P },
                { label: COLLAB_TEXT.ACTION_FORCE_RELAY, command: COLLAB_COMMAND.FORCE_RELAY },
              ]
            : []),
          { label: COLLAB_TEXT.ACTION_FOLLOW, command: COLLAB_COMMAND.FOLLOW },
          { label: session.isHost ? COLLAB_TEXT.ACTION_STOP : COLLAB_TEXT.ACTION_LEAVE, command: COLLAB_COMMAND.LEAVE },
        ]
      : [
          { label: COLLAB_TEXT.ACTION_HOST_RELAY, command: COLLAB_COMMAND.HOST_RELAY },
          ...(this.deps.launchRelay ? [{ label: COLLAB_TEXT.ACTION_HOST_LAN, command: COLLAB_COMMAND.HOST_LAN }] : []),
          ...(this.canSpawnEdge() ? this.p2pVariantItems() : []),
          { label: COLLAB_TEXT.ACTION_JOIN, command: COLLAB_COMMAND.JOIN },
        ];
    const picked = (await vscode.window.showQuickPick(items, { placeHolder: COLLAB_TEXT.ACTIONS_PLACEHOLDER })) as ActionItem | undefined;
    if (picked) await vscode.commands.executeCommand(picked.command, ...(picked.args ?? []));
  }

  /** As duas Salas P2P do seletor "Hospedar sala"; o `detail` já traz o aviso de exposição do IP. */
  private p2pVariantItems(): ActionItem[] {
    return [
      {
        label: COLLAB_TEXT.ACTION_HOST_P2P_RELAY,
        detail: `${COLLAB_TEXT.P2P_IP_WARNING} ${COLLAB_TEXT.P2P_RELAY_DETAIL}`,
        command: COLLAB_COMMAND.HOST_P2P,
        args: [COLLAB_P2P_VARIANT.RELAY],
      },
      {
        label: COLLAB_TEXT.ACTION_HOST_P2P_DIRECT,
        detail: `${COLLAB_TEXT.P2P_IP_WARNING} ${COLLAB_TEXT.P2P_DIRECT_DETAIL}`,
        command: COLLAB_COMMAND.HOST_P2P,
        args: [COLLAB_P2P_VARIANT.DIRECT],
      },
    ];
  }

  // --- P2P (ADR 0014): comandos da palette e API sobre o `rtc-edge` ----------------------------

  /** "Hospedar sala P2P": sem variante pergunta qual das duas (com relay de sinalização ou direta). */
  async hostP2p(variant?: unknown): Promise<void> {
    if (!this.canSpawnEdge()) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.P2P_UNAVAILABLE);
      return;
    }
    let chosen: CollabP2pVariant | undefined =
      variant === COLLAB_P2P_VARIANT.RELAY || variant === COLLAB_P2P_VARIANT.DIRECT ? variant : undefined;
    if (!chosen) {
      const picked = (await vscode.window.showQuickPick(this.p2pVariantItems(), { placeHolder: COLLAB_TEXT.HOST_P2P_PLACEHOLDER })) as ActionItem | undefined;
      chosen = picked?.args?.[0] as CollabP2pVariant | undefined;
      if (!chosen) return;
    }
    if (chosen === COLLAB_P2P_VARIANT.DIRECT) await this.hostDirect();
    else await this.hostP2pViaRelay();
  }

  /** "Alternar conexão direta (P2P)": liga/desliga o link direto da sala (desligado = via relay). */
  async toggleP2p(): Promise<void> {
    const documentId = this.requireRelayedP2p();
    if (!documentId) return;
    const enabled = !(this.p2pOn.get(documentId) ?? true);
    this.setP2pEnabled(enabled, documentId);
    void vscode.window.showInformationMessage(enabled ? COLLAB_TEXT.P2P_ENABLED : COLLAB_TEXT.P2P_DISABLED);
  }

  /** "Forçar via relay": fecha o link direto e segue pelo relay sem perder edições. */
  async forceRelay(): Promise<void> {
    const documentId = this.requireRelayedP2p();
    if (!documentId) return;
    this.setP2pEnabled(false, documentId);
    void vscode.window.showInformationMessage(COLLAB_TEXT.P2P_DISABLED);
  }

  /** "Convidar sem servidor": sem sala, hospeda uma sala direta antes; copia o convite de uso único. */
  async inviteDirect(): Promise<void> {
    if (!this.current && !(await this.hostDirect())) return;
    const documentId = this.requireDirectHost();
    if (!documentId) return;
    const role = await this.askInviteRole();
    if (!role) return;
    try {
      const invite = await this.createDirectInvite(role, documentId);
      await vscode.env.clipboard.writeText(invite.link);
      const minutes = Math.max(1, Math.round(invite.expiresInMs / COLLAB_TIMING.MS_PER_MINUTE));
      void vscode.window.showInformationMessage(COLLAB_TEXT.directInviteCopied(roleLabel(invite.role), minutes));
    } catch (err) {
      void vscode.window.showErrorMessage(directErrorText(err));
    }
  }

  /** "Aceitar resposta de convidado": cola o código `dbml-answer:...` devolvido pelo convidado. */
  async acceptAnswer(): Promise<void> {
    const documentId = this.requireDirectHost();
    if (!documentId) return;
    const clip = await Promise.resolve(vscode.env.clipboard.readText()).catch(() => '');
    const code = await vscode.window.showInputBox({
      prompt: COLLAB_TEXT.ASK_ANSWER_PROMPT,
      placeHolder: COLLAB_TEXT.ASK_ANSWER_PLACEHOLDER,
      value: clip.trim().startsWith(COLLAB_RTC.DIRECT_ANSWER_PREFIX) ? clip.trim() : '',
      ignoreFocusOut: true,
    });
    if (!code?.trim()) return;
    try {
      await this.acceptDirectAnswer(code, documentId);
      void vscode.window.showInformationMessage(COLLAB_TEXT.DIRECT_ANSWER_ACCEPTED);
    } catch (err) {
      void vscode.window.showErrorMessage(directErrorText(err));
    }
  }

  /** Hospeda via relay com P2P: o `rtc-edge` aceita os DataChannels e faz a ponte com o relay. */
  async hostP2pViaRelay(): Promise<void> {
    if (!this.canSpawnEdge()) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.P2P_UNAVAILABLE);
      return;
    }
    const documentId = await this.requireFreeDiagram();
    if (!documentId) return;
    const name = await this.ensureDisplayName();
    if (!name) return;
    const relayUrl = await this.ensureRelayUrl();
    if (!relayUrl) return;
    const started = await this.host(documentId, name, relayHttpOrigin(relayUrl), relayUrl, relayHttpOrigin(relayUrl), undefined, true);
    if (started) this.announceP2p(documentId, false);
  }

  /** Hospeda uma sala direta (sem servidor, D14): convites de uso único via `createDirectInvite`. */
  async hostDirect(): Promise<boolean> {
    if (!this.canSpawnEdge()) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.P2P_UNAVAILABLE);
      return false;
    }
    const documentId = await this.requireFreeDiagram();
    if (!documentId) return false;
    const name = await this.ensureDisplayName();
    if (!name) return false;
    const creds = generateRoomCredentials();
    const edge = await this.launchEdgeOrFail({
      mode: COLLAB_RTC_EDGE.MODE.DIRECT_HOST,
      edge_token: generateRandomToken(),
      room_id: creds.roomId,
      room_key: creds.key,
      tokens: { host: creds.hostToken, editor: creds.editorToken, viewer: creds.viewerToken },
      stun_servers: this.stunServers(),
    });
    if (!edge) return false;
    const started = await this.startSession(documentId, {
      mode: 'host',
      roomId: creds.roomId,
      wsUrl: edge.wsUrl(creds.roomId),
      token: creds.hostToken,
      key: creds.key,
      name,
      edge,
    });
    if (started) {
      void vscode.window.showInformationMessage(COLLAB_TEXT.HOSTING_DIRECT);
      this.announceP2p(documentId, false);
    }
    return started;
  }

  /** Sala direta (Host): emite um convite de uso único para `role`. */
  async createDirectInvite(role: PeerRole = 'editor', documentId?: string): Promise<DirectInvite> {
    return requestDirectInvite(this.directHostEdge(documentId), role);
  }

  /** Sala direta (Host): aceita o código de resposta (`dbml-answer:...`) e devolve o id do link. */
  async acceptDirectAnswer(code: string, documentId?: string): Promise<string> {
    return submitDirectAnswer(this.directHostEdge(documentId), code.trim());
  }

  /**
   * Entra numa sala direta com o convite (`#o=`/`#os=`) e devolve o código de resposta que o usuário
   * tem de entregar ao Host. A sessão já fica de pé: o `ClientHello` espera o link abrir no edge.
   */
  async joinDirect(rawLink?: string): Promise<string | undefined> {
    if (!this.canSpawnEdge()) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.P2P_UNAVAILABLE);
      return undefined;
    }
    const documentId = await this.requireFreeDiagram();
    if (!documentId) return undefined;
    const input =
      rawLink ?? (await vscode.window.showInputBox({ prompt: COLLAB_TEXT.ASK_LINK_PROMPT, placeHolder: COLLAB_TEXT.ASK_LINK_PLACEHOLDER, ignoreFocusOut: true }));
    if (input === undefined) return undefined;
    const link = parseInviteLink(input);
    if (!link?.key || !link.hostKey || !link.offer || !link.offerSig) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.INVALID_DIRECT_LINK);
      return undefined;
    }
    const name = await this.ensureDisplayName();
    if (!name) return undefined;
    const edge = await this.launchEdgeOrFail({
      mode: COLLAB_RTC_EDGE.MODE.DIRECT_GUEST,
      edge_token: generateRandomToken(),
      invite: input.trim(),
      stun_servers: this.stunServers(),
    });
    if (!edge) return undefined;
    let answerCode: string;
    try {
      answerCode = (await awaitEdgeEvent(edge, COLLAB_RTC_EDGE.EVENT.DIRECT_ANSWER, COLLAB_RTC_EDGE.ANSWER_TIMEOUT_MS, COLLAB_TEXT.EDGE_COMMAND_TIMEOUT, true)).code;
    } catch (err) {
      edge.stop();
      void vscode.window.showErrorMessage(directErrorText(err));
      return undefined;
    }
    const started = await this.startSession(documentId, {
      mode: 'joiner',
      roomId: link.roomId,
      wsUrl: edge.wsUrl(link.roomId),
      token: link.token,
      key: link.key,
      name,
      edge,
    });
    if (!started) return undefined;
    // Sala direta não tem relay: o aviso de IP vem sem a saída "Forçar via relay".
    this.announceP2p(documentId, false);
    return answerCode;
  }

  /** Caminho atual dos dados da sessão (`ws` / `connecting` / `rtc`); `undefined` sem sessão. */
  transportStatus(documentId?: string): EdgeTransportStatus | undefined {
    const id = documentId ?? this.current?.documentId;
    if (!id || !this.sessions.has(id)) return undefined;
    return this.edges.get(id)?.status ?? COLLAB_RTC.STATUS_WS;
  }

  /** Liga/desliga o P2P da sessão (`false` equivale a "forçar via relay"). Sem edge não faz nada. */
  setP2pEnabled(enabled: boolean, documentId?: string): void {
    const id = documentId ?? this.current?.documentId ?? '';
    const edge = this.edges.get(id);
    if (!edge) return;
    this.p2pOn.set(id, enabled);
    edge.send(enabled ? { cmd: COLLAB_RTC_EDGE.CMD.SET_P2P_ENABLED, enabled } : { cmd: COLLAB_RTC_EDGE.CMD.FORCE_RELAY });
  }

  // --- internos -------------------------------------------------------------------------------

  /** Cria a sala no relay (só hashes dos tokens) e entra como Host. */
  private async host(
    documentId: string,
    name: string,
    relayOrigin: string,
    relayParam: string | undefined,
    inviteBase: string,
    onDisposed?: () => void,
    p2p = false
  ): Promise<boolean> {
    const creds = generateRoomCredentials();
    const relayWsUrl = resolveRoomWsUrl(creds.roomId, relayParam, relayOrigin);
    let edge: RtcEdge | undefined;
    if (p2p) {
      edge = await this.launchEdgeOrFail({
        mode: COLLAB_RTC_EDGE.MODE.HOST,
        edge_token: generateRandomToken(),
        ws_url: relayWsUrl,
        room_id: creds.roomId,
        room_key: creds.key,
        stun_servers: this.stunServers(),
      });
      if (!edge) return false;
    }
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
        edge?.stop();
        return false;
      }
    } catch (err) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.relayFailed(err instanceof Error ? err.message : String(err)));
      edge?.stop();
      return false;
    }
    const invite = (token: string) =>
      buildInviteLink({ baseUrl: inviteBase, roomId: creds.roomId, token, key: creds.key, relay: relayParam, hostKey: edge?.hostKey });
    this.hostedRooms.set(documentId, { origin: relayOrigin, roomId: creds.roomId, hostToken: creds.hostToken });
    const started = await this.startSession(documentId, {
      mode: 'host',
      roomId: creds.roomId,
      wsUrl: edge ? edge.wsUrl(creds.roomId) : relayWsUrl,
      token: creds.hostToken,
      key: creds.key,
      name,
      links: { editor: invite(creds.editorToken), viewer: invite(creds.viewerToken) },
      onDisposed,
      edge,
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
      /** `rtc-edge` da sessão (P2P); o WebSocket local dele é o `wsUrl`. */
      edge?: RtcEdge;
      /** P2P ligado ao começar (padrão `true`; `false` quando a setting recusa o P2P como convidado). */
      p2pOn?: boolean;
    }
  ): Promise<boolean> {
    let document: vscode.TextDocument;
    let transport: CollabTransport;
    try {
      document = await vscode.workspace.openTextDocument(vscode.Uri.parse(documentId));
      transport = this.createTransport(opts);
    } catch (err) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.relayFailed(err instanceof Error ? err.message : String(err)));
      opts.edge?.stop();
      return false;
    }
    const bridge = this.bridge;
    const ui: SessionUi = {
      document: documentPort(document),
      readLayout: () => bridge.readLayout(documentId),
      applyLayout: (layout, tables) => {
        bridge.setLayout(documentId, layout);
        const detail =
          typeof layout.detail === 'object' && layout.detail !== null && !Array.isArray(layout.detail)
            ? (layout.detail as Record<string, unknown>)
            : null;
        const groups =
          typeof layout.groups === 'object' && layout.groups !== null && !Array.isArray(layout.groups)
            ? (layout.groups as Record<string, unknown>)
            : {};
        bridge.postToDocument(documentId, { type: DIAGRAM_EVENT.COLLAB_LAYOUT, tables, detail, groups });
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
          if (opts.edge && this.edges.get(documentId) === opts.edge) {
            this.edges.delete(documentId);
            this.directRetry.delete(documentId);
            this.p2pOn.delete(documentId);
          }
          opts.edge?.stop();
          opts.onDisposed?.();
          this.refresh();
        },
      },
      ui
    );
    this.sessions.set(documentId, session);
    if (opts.edge) {
      const edge = opts.edge;
      this.edges.set(documentId, edge);
      this.p2pOn.set(documentId, opts.p2pOn ?? true);
      edge.onEvent((event) => {
        if (this.sessions.get(documentId) !== session) return;
        if (event.event === COLLAB_RTC_EDGE.EVENT.TRANSPORT) {
          if (event.via === COLLAB_RTC.STATUS_RTC) this.directRetry.delete(documentId);
          this.refresh();
        } else if (event.event === COLLAB_RTC_EDGE.EVENT.DIRECT_RECONNECTING) {
          this.directRetry.set(documentId, { attempt: event.attempt, max: event.max });
          this.refresh();
        } else if (event.event === COLLAB_RTC_EDGE.EVENT.DIRECT_CLOSED && edge.mode === COLLAB_RTC_EDGE.MODE.DIRECT_GUEST) {
          this.directRetry.delete(documentId);
          const exhausted = event.reason === COLLAB_RTC_EDGE.REASON_DIRECT_RECONNECT_EXHAUSTED;
          void vscode.window.showErrorMessage(exhausted ? COLLAB_TEXT.DIRECT_RECONNECT_EXHAUSTED : COLLAB_TEXT.DIRECT_LOST);
        } else if (event.event === COLLAB_RTC_EDGE.EVENT.ERROR && event.code === COLLAB_RTC_EDGE.ERROR_INVITE_EXPIRED) {
          void vscode.window.showWarningMessage(COLLAB_TEXT.INVITE_EXPIRED);
        }
      });
      // O edge caiu com a sala em uso: sem ele a sessão não tem mais para onde falar.
      opts.edge.onExit(() => {
        if (this.sessions.get(documentId) !== session) return;
        void vscode.window.showErrorMessage(COLLAB_TEXT.EDGE_EXITED);
        session.dispose();
      });
    }
    this.refresh();
    return true;
  }

  private createTransport(opts: { roomId: string; wsUrl: string; token: string; name: string; edge?: RtcEdge }): CollabTransport {
    if (this.deps.createTransport) return this.deps.createTransport(opts.wsUrl, opts.token, opts.name, opts.edge);
    if (opts.edge) return new EdgeCollabTransport(opts.edge, opts.roomId, opts.token, opts.name);
    return new WsCollabTransport(opts.wsUrl, opts.token, opts.name);
  }

  private notify(kind: NoticeKind, text: string): void {
    if (kind === NOTICE_KIND.ERROR) void vscode.window.showErrorMessage(text);
    else if (kind === NOTICE_KIND.WARNING) void vscode.window.showWarningMessage(text);
    else void vscode.window.showInformationMessage(text);
  }

  /** O host Node tem como subir o `rtc-edge`; o web (vscode.dev) não tem processos e fica no WS. */
  private canSpawnEdge(): boolean {
    return Boolean(this.deps.launchEdge && this.deps.resolveCliPath);
  }

  private async launch(config: RtcEdgeConfig): Promise<RtcEdge> {
    const launch = this.deps.launchEdge;
    const resolveCli = this.deps.resolveCliPath;
    if (!launch || !resolveCli) throw new RtcEdgeError(COLLAB_TEXT.P2P_UNAVAILABLE, undefined);
    return launch(await resolveCli(), config);
  }

  /**
   * Convidado de sala P2P: sobe o edge; sem CLI (ou se ela falhar) a sala segue pelo WebSocket direto
   * e aparece a dica de instalação. No web nem tenta e não mostra a dica (não há CLI para instalar).
   */
  private async launchEdgeOrHint(config: RtcEdgeConfig, showHint = true): Promise<RtcEdge | undefined> {
    if (!this.canSpawnEdge()) return undefined;
    try {
      return await this.launch(config);
    } catch {
      // Com o P2P recusado pela setting o usuário não quer a conexão direta: sem dica de instalação.
      if (showHint) void vscode.window.showInformationMessage(COLLAB_TEXT.P2P_CLI_HINT);
      return undefined;
    }
  }

  /** Papéis que só existem com o edge (Host P2P, sala direta): sem ele o usuário vê o erro. */
  private async launchEdgeOrFail(config: RtcEdgeConfig): Promise<RtcEdge | undefined> {
    try {
      return await this.launch(config);
    } catch (err) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.edgeFailed(err instanceof Error ? err.message : String(err)));
      return undefined;
    }
  }

  private guestEdgeConfig(wsUrl: string, invite: string, allowP2p: boolean): RtcEdgeConfig {
    return {
      mode: COLLAB_RTC_EDGE.MODE.GUEST,
      edge_token: generateRandomToken(),
      ws_url: wsUrl,
      invite,
      stun_servers: this.stunServers(),
      allow_p2p: allowP2p,
    };
  }

  /** `dbmodeling.collab.p2p.allowAsGuest` (padrão `true`): `false` mantém o convidado no relay. */
  private p2pAllowedAsGuest(): boolean {
    const raw = vscode.workspace.getConfiguration(COLLAB_SETTING.SECTION).get<boolean>(COLLAB_SETTING.P2P_ALLOW_AS_GUEST, true);
    return raw !== false;
  }

  /** `dbmodeling.collab.p2p.stunServers`: lista de strings (`[]` desliga o STUN); valor inválido volta ao padrão. */
  private stunServers(): readonly string[] {
    const raw = vscode.workspace.getConfiguration(COLLAB_SETTING.SECTION).get<unknown>(COLLAB_SETTING.P2P_STUN_SERVERS, COLLAB_RTC.DEFAULT_STUN_SERVERS);
    if (!Array.isArray(raw) || !raw.every((item) => typeof item === 'string')) return COLLAB_RTC.DEFAULT_STUN_SERVERS;
    return raw.map((item: string) => item.trim()).filter((item) => item.length > 0);
  }

  /** Aviso não-modal de exposição do IP; `allowForceRelay` acrescenta o botão "Forçar via relay". */
  private announceP2p(documentId: string, allowForceRelay: boolean): void {
    const buttons = allowForceRelay ? [COLLAB_TEXT.BUTTON_FORCE_RELAY] : [];
    void Promise.resolve(vscode.window.showInformationMessage(COLLAB_TEXT.P2P_IP_WARNING, ...buttons)).then((picked) => {
      if (picked === COLLAB_TEXT.BUTTON_FORCE_RELAY && this.sessions.has(documentId)) this.setP2pEnabled(false, documentId);
    });
  }

  /** Sessão P2P com relay (alternar/forçar só fazem sentido nela); avisa e devolve `undefined` caso contrário. */
  private requireRelayedP2p(): string | undefined {
    const session = this.current;
    if (!session) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.NOT_IN_ROOM);
      return undefined;
    }
    const edge = this.edges.get(session.documentId);
    if (!edge) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.P2P_NOT_IN_ROOM);
      return undefined;
    }
    if (isDirectMode(edge.mode)) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.P2P_DIRECT_NO_RELAY);
      return undefined;
    }
    return session.documentId;
  }

  /** Sessão Host de sala direta (convite/resposta); avisa e devolve `undefined` caso contrário. */
  private requireDirectHost(): string | undefined {
    const session = this.current;
    if (!session) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.NOT_IN_ROOM);
      return undefined;
    }
    if (this.edges.get(session.documentId)?.mode !== COLLAB_RTC_EDGE.MODE.DIRECT_HOST) {
      void vscode.window.showErrorMessage(COLLAB_TEXT.EDGE_NOT_DIRECT_HOST);
      return undefined;
    }
    return session.documentId;
  }

  private async askInviteRole(): Promise<PeerRole | undefined> {
    const picked = (await vscode.window.showQuickPick(
      [
        { label: COLLAB_TEXT.INVITE_ROLE_EDITOR, role: 'editor' as PeerRole },
        { label: COLLAB_TEXT.INVITE_ROLE_VIEWER, role: 'viewer' as PeerRole },
      ],
      { placeHolder: COLLAB_TEXT.ASK_INVITE_ROLE_PLACEHOLDER }
    )) as { role: PeerRole } | undefined;
    return picked?.role;
  }

  /** O convidado de sala direta só vê o Host por link direto; o Host da sala direta vê todos. */
  private isDirectPeer(node: ParticipantNode): boolean {
    const session = this.current;
    const edge = session ? this.edges.get(session.documentId) : undefined;
    if (!session || !edge || node.self) return false;
    if (edge.mode === COLLAB_RTC_EDGE.MODE.DIRECT_HOST) return true;
    return session.role !== 'host' && node.role === 'host' && edge.status === COLLAB_RTC.STATUS_RTC;
  }

  /** Rótulo do caminho de dados da sessão; `undefined` em sala sem `rtc-edge` (modos LAN/relay intactos). */
  private transportLabel(documentId: string): string | undefined {
    const edge = this.edges.get(documentId);
    if (!edge) return undefined;
    if (edge.mode === COLLAB_RTC_EDGE.MODE.DIRECT_HOST) return COLLAB_TEXT.TRANSPORT_DIRECT;
    if (edge.mode === COLLAB_RTC_EDGE.MODE.DIRECT_GUEST) {
      if (edge.status === COLLAB_RTC.STATUS_RTC) return COLLAB_TEXT.TRANSPORT_DIRECT;
      const retry = this.directRetry.get(documentId);
      return retry ? COLLAB_TEXT.directRetrying(retry.attempt, retry.max) : COLLAB_TEXT.TRANSPORT_CONNECTING;
    }
    if (edge.status === COLLAB_RTC.STATUS_RTC) return COLLAB_TEXT.TRANSPORT_DIRECT;
    return edge.status === COLLAB_RTC.STATUS_CONNECTING ? COLLAB_TEXT.TRANSPORT_CONNECTING : COLLAB_TEXT.TRANSPORT_RELAY;
  }

  private directHostEdge(documentId?: string): RtcEdge {
    const edge = this.edges.get(documentId ?? this.current?.documentId ?? '');
    if (edge?.mode !== COLLAB_RTC_EDGE.MODE.DIRECT_HOST) throw new RtcEdgeError(COLLAB_TEXT.EDGE_NOT_DIRECT_HOST, undefined);
    return edge;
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
        const transport = this.transportLabel(session.documentId);
        const text = COLLAB_TEXT.status(roleLabel(session.role), count);
        const tooltip = COLLAB_TEXT.statusTooltip(roleLabel(session.role), count);
        item.text = transport ? COLLAB_TEXT.statusWithTransport(text, transport) : text;
        item.tooltip = transport ? COLLAB_TEXT.statusWithTransport(tooltip, transport) : tooltip;
        item.show();
      }
    }
    if (this.participantsView) this.participantsView.description = session ? this.transportLabel(session.documentId) : undefined;
    const edge = session ? this.edges.get(session.documentId) : undefined;
    void vscode.commands.executeCommand(BUILTIN_COMMAND.SET_CONTEXT, COLLAB_CONTEXT_KEY.P2P, edge !== undefined);
    void vscode.commands.executeCommand(BUILTIN_COMMAND.SET_CONTEXT, COLLAB_CONTEXT_KEY.DIRECT_HOST, edge?.mode === COLLAB_RTC_EDGE.MODE.DIRECT_HOST);
    void vscode.commands.executeCommand(BUILTIN_COMMAND.SET_CONTEXT, COLLAB_CONTEXT_KEY.ACTIVE, session !== undefined);
    void vscode.commands.executeCommand(BUILTIN_COMMAND.SET_CONTEXT, COLLAB_CONTEXT_KEY.HOST, session?.links !== undefined);
    this.treeEmitter.fire(undefined);
  }

  private disposeAll(): void {
    // Melhor esforço: o `DELETE` do Host sai antes do socket fechar, mas a desativação não espera a resposta.
    for (const session of [...this.sessions.values()]) void this.endSession(session);
  }
}
