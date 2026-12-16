/**
 * Uma sessão de sala ao vivo para um documento `.dbml` aberto no editor de diagrama.
 *
 * Junta o `CollabClient` (Yjs + E2EE, `packages/collab-protocol`) ao documento de texto
 * (`TextBinding`), ao sidecar de layout (`layoutSync`) e à presença desenhada no webview.
 * Regra da sala (ADR 0013): só o Host grava o sidecar no disco; quem entra mantém o layout em memória.
 * A UI nativa (status bar, árvore, avisos) chega pela porta `SessionUi`; nada aqui importa `vscode`.
 */
import {
  COLLAB_CLOSE_CODE,
  COLLAB_ORIGIN,
  COLLAB_PEER_COLORS,
  CollabClient,
  type CollabCipher,
  type CollabLayoutSnapshot,
  type CollabTransport,
  type ControlMessage,
  type RemotePeerState,
  type TransportState,
} from '../../../packages/collab-protocol/src/index.js';
import {
  COLLAB_COLOR_RE,
  COLLAB_ROLE,
  type CollabPeerView,
  type CollabRole,
  type CollabStateBody,
  type PresenceBody,
} from '../../shared/protocol.js';
import { COLLAB_ROLE_LABEL, COLLAB_TEXT, COLLAB_TIMING } from '../constants.js';
import { STYLE_CHANGE, diffStyle, mergeSnapshotIntoSidecar, movedPositions, sidecarToSnapshot } from './layoutSync.js';
import { TextBinding, normalizeEol, type DocumentPort } from './textBinding.js';

type Point = { x: number; y: number };

export const NOTICE_KIND = {
  INFO: 'info',
  WARNING: 'warning',
  ERROR: 'error',
} as const;
export type NoticeKind = (typeof NOTICE_KIND)[keyof typeof NOTICE_KIND];

/** O que a sessão precisa do VS Code (implementado pelo `CollabManager`; falso nos testes). */
export interface SessionUi {
  readonly document: DocumentPort;
  /** Sidecar em memória do documento (o mesmo que os editores abertos usam). */
  readLayout(): unknown;
  /** Troca o sidecar em memória dos editores e manda as posições novas aos webviews (`collab_layout`). */
  applyLayout(layout: Record<string, unknown>, tables: Record<string, Point>): void;
  /** Grava o sidecar no disco (só o Host chama). */
  persistLayout(layout: Record<string, unknown>): Promise<void>;
  /** Manda `collab_state` aos webviews deste documento. */
  postState(state: CollabStateBody): void;
  /** Status bar e view Participantes devem se redesenhar. */
  changed(): void;
  notify(kind: NoticeKind, text: string): void;
}

export interface SessionLinks {
  editor: string;
  viewer: string;
}

export interface SessionOptions {
  documentId: string;
  /** `host` semeia a sala com o documento e o sidecar; `joiner` hidrata pelo `SyncStep1/2`. */
  mode: 'host' | 'joiner';
  roomId: string;
  transport: CollabTransport;
  cipher: CollabCipher | null;
  displayName: string;
  /** Links de convite (só quem hospeda). */
  links?: SessionLinks;
  /** Chamado uma vez quando a sessão termina (sair, sala encerrada, acesso negado). */
  onDisposed?: () => void;
}

/** Mensagem do fechamento terminal da conexão, escolhida pelo código (`undefined` = tentativas esgotadas). */
export function closedNotice(code: number | undefined): { kind: NoticeKind; text: string } {
  switch (code) {
    case COLLAB_CLOSE_CODE.UNAUTHORIZED:
      return { kind: NOTICE_KIND.ERROR, text: COLLAB_TEXT.UNAUTHORIZED };
    case COLLAB_CLOSE_CODE.ROOM_FULL:
      return { kind: NOTICE_KIND.ERROR, text: COLLAB_TEXT.ROOM_FULL };
    case COLLAB_CLOSE_CODE.ROOM_CLOSED:
      return { kind: NOTICE_KIND.INFO, text: COLLAB_TEXT.ROOM_CLOSED };
    default:
      return { kind: NOTICE_KIND.ERROR, text: COLLAB_TEXT.CONNECTION_LOST };
  }
}

const peerColor = (color: string, index: number): string =>
  COLLAB_COLOR_RE.test(color) ? color : COLLAB_PEER_COLORS[index % COLLAB_PEER_COLORS.length];

export class CollabSession {
  readonly documentId: string;
  readonly mode: 'host' | 'joiner';
  readonly links: SessionLinks | undefined;
  readonly client: CollabClient;
  readonly text: TextBinding;
  following: string | null = null;
  transportState: TransportState = 'connecting';
  private disposed = false;
  private flushTimer: ReturnType<typeof setTimeout> | undefined;
  private lastReadOnlyWarn = Number.NEGATIVE_INFINITY;
  /** Último layout LOCAL visto (cores/grupos): base para detectar o que o usuário mudou. */
  private localStyle: CollabLayoutSnapshot;

  constructor(
    private readonly options: SessionOptions,
    private readonly ui: SessionUi
  ) {
    this.documentId = options.documentId;
    this.mode = options.mode;
    this.links = options.links;
    this.client = new CollabClient({
      roomId: options.roomId,
      transport: options.transport,
      cipher: options.cipher,
      callbacks: {
        onDbmlChange: () => this.text.handleRemoteChange(),
        onLayoutChange: (layout) => this.applyRemoteLayout(layout),
        onPeersChange: () => this.publish(),
        onControlEvent: (msg) => this.handleControl(msg),
        onTransportState: (state) => this.handleTransportState(state),
        onHydrated: () => this.text.handleRemoteChange(),
      },
    });
    this.localStyle = sidecarToSnapshot(ui.readLayout());
    this.client.displayName = options.displayName;
    const client = this.client;
    this.text = new TextBinding(
      ui.document,
      {
        read: () => client.dbmlText.toString(),
        replace: (start, end, insert) =>
          client.doc.transact(() => {
            if (end > start) client.dbmlText.delete(start, end - start);
            if (insert) client.dbmlText.insert(start, insert);
          }, COLLAB_ORIGIN.LOCAL),
        // Antes do `Welcome` o papel ainda é desconhecido: o Host já pode editar (a sala nasce dele).
        canEdit: () => (client.peerId === null ? this.mode === 'host' : client.canEdit()),
      },
      { hydrated: options.mode === 'host', onReadOnlyEdit: () => this.warnReadOnly() }
    );
    if (options.mode === 'host') {
      this.client.seedInitial(normalizeEol(ui.document.getText()), this.localStyle);
    }
  }

  get isDisposed(): boolean {
    return this.disposed;
  }

  /** Papel confirmado pelo `Welcome` (ou `null` antes dele). */
  get role(): CollabRole | null {
    return this.client.peerId === null ? null : this.client.role;
  }

  get readOnly(): boolean {
    return this.role === COLLAB_ROLE.VIEWER;
  }

  get isHost(): boolean {
    return this.mode === 'host';
  }

  /** Participantes remotos no formato do webview e da árvore. */
  peers(): CollabPeerView[] {
    return this.client.getPeers().map((p: RemotePeerState, index: number) => {
      const aw = p.awareness;
      const view: CollabPeerView = {
        id: p.info.peer_id,
        name: p.info.display_name,
        color: peerColor(p.info.color, index),
        role: p.info.role,
      };
      if (aw?.cursor) view.cursor = { x: aw.cursor.x, y: aw.cursor.y };
      if (aw?.selected_table) view.selected = aw.selected_table;
      if (aw?.dragging_table) view.dragging = aw.dragging_table;
      if (aw?.viewport) view.viewport = { ...aw.viewport };
      return view;
    });
  }

  stateMessage(): CollabStateBody {
    return {
      active: !this.disposed,
      role: this.role,
      readOnly: this.readOnly,
      following: this.following,
      peers: this.disposed ? [] : this.peers(),
    };
  }

  /** `onDidChangeTextDocument` do documento desta sessão. */
  handleDocumentChange(): void {
    this.text.handleDocumentChange();
  }

  /**
   * `save_layout` do webview: publica na sala as tabelas que o usuário moveu e as mudanças de cor de
   * tabela/grupo e collapse (diferença para o layout local anterior, não para a sala).
   */
  onLocalLayout(layout: Record<string, unknown>, moved: readonly string[]): void {
    if (this.disposed) return;
    const next = sidecarToSnapshot(layout);
    const changes = diffStyle(this.localStyle, next);
    this.localStyle = next;
    if (!this.client.canEdit()) return;
    for (const [key, pos] of Object.entries(movedPositions(layout, moved))) this.client.setTablePos(key, pos.x, pos.y);
    for (const change of changes) {
      switch (change.kind) {
        case STYLE_CHANGE.TABLE_COLOR:
          this.client.setTableColor(change.key, change.color);
          break;
        case STYLE_CHANGE.DETAIL_DEFAULT:
          this.client.setDetailDefault(change.level);
          break;
        case STYLE_CHANGE.TABLE_DETAIL:
          this.client.setTableDetail(change.key, change.level);
          break;
        case STYLE_CHANGE.GROUP_COLOR:
          this.client.setGroupColor(change.key, change.color);
          break;
        case STYLE_CHANGE.GROUP_COLLAPSED:
          this.client.setGroupCollapsed(change.key, change.collapsed);
          break;
      }
    }
  }

  /** `presence` do webview: vira awareness (throttle de 50 ms no `CollabClient`). */
  onPresence(presence: PresenceBody): void {
    if (this.disposed) return;
    this.client.updateLocalAwareness({
      cursor: presence.cursor ?? undefined,
      selected_table: presence.selected ?? undefined,
      dragging_table: presence.dragging ?? undefined,
      viewport: presence.viewport ?? undefined,
    });
  }

  setFollowing(peerId: string | null): void {
    this.following = peerId;
    this.publish();
  }

  dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    clearTimeout(this.flushTimer);
    this.text.dispose();
    this.client.destroy();
    this.ui.postState(this.stateMessage());
    this.ui.changed();
    this.options.onDisposed?.();
  }

  private publish(): void {
    if (this.disposed) return;
    if (this.following && !this.client.getPeers().some((p) => p.info.peer_id === this.following)) this.following = null;
    this.ui.postState(this.stateMessage());
    this.ui.changed();
  }

  private applyRemoteLayout(snap: CollabLayoutSnapshot): void {
    if (this.disposed) return;
    const layout = mergeSnapshotIntoSidecar(this.ui.readLayout(), snap);
    this.ui.applyLayout(layout, snap.tables);
    if (!this.isHost) return;
    clearTimeout(this.flushTimer);
    this.flushTimer = setTimeout(() => {
      void this.ui.persistLayout(mergeSnapshotIntoSidecar(this.ui.readLayout(), this.client.exportLayout()));
    }, COLLAB_TIMING.SIDECAR_FLUSH_DEBOUNCE_MS);
  }

  private warnReadOnly(): void {
    const now = Date.now();
    if (now - this.lastReadOnlyWarn < COLLAB_TIMING.READ_ONLY_WARN_INTERVAL_MS) return;
    this.lastReadOnlyWarn = now;
    this.ui.notify(NOTICE_KIND.WARNING, COLLAB_TEXT.READ_ONLY);
  }

  private handleControl(msg: ControlMessage): void {
    if (this.disposed) return;
    switch (msg.type) {
      case 'welcome':
        if (!this.isHost) this.ui.notify(NOTICE_KIND.INFO, COLLAB_TEXT.JOINED(COLLAB_ROLE_LABEL[msg.role] ?? msg.role));
        this.publish();
        break;
      case 'host_disconnected':
        this.ui.notify(NOTICE_KIND.WARNING, COLLAB_TEXT.HOST_DISCONNECTED);
        this.publish();
        break;
      case 'host_reconnected':
        this.ui.notify(NOTICE_KIND.INFO, COLLAB_TEXT.HOST_RECONNECTED);
        this.publish();
        break;
      case 'room_closed':
        this.ui.notify(NOTICE_KIND.INFO, COLLAB_TEXT.ROOM_CLOSED);
        this.dispose();
        break;
      default:
        break;
    }
  }

  private handleTransportState(state: TransportState): void {
    if (this.disposed) return;
    this.transportState = state;
    if (state === 'closed') {
      // Fechou sem pedirmos (4401/4409/4410 ou limite de tentativas): não reconecta.
      const notice = closedNotice(this.client.closeInfo()?.code);
      this.ui.notify(notice.kind, notice.text);
      this.dispose();
      return;
    }
    this.ui.changed();
  }
}
