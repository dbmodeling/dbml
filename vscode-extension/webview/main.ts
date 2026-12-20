import {
  ACTION_ID,
  DIAGRAM_COMMAND,
  DIAGRAM_EVENT,
  DIAGRAM_PLACEHOLDER_CLASS,
  DIAGRAM_ROOT_ID,
  ELEMENT_KIND,
  parseHostMessage,
  type ActionId,
  type CollabStateBody,
  type DiagramOutline,
  type DiagramSelection,
  type DiagramToHost,
  type DocumentSnapshot,
  type ExportImageFormat,
  type ElementKind,
  type HostToDiagram,
  type ZoomValue,
} from '../shared/protocol.js';
import { ActionRegistry } from './actions.js';
import {
  addColumn,
  addEnum,
  addRef,
  addTable,
  deleteEnum,
  deleteRef,
  deleteTables,
  duplicateTables,
  groupTables,
  pasteTables,
  renameEnum,
  renameTable,
  ungroupTables,
  type EditCommand,
} from './commands.js';
import {
  ARRANGE,
  ARRANGE_MIN_TABLES,
  ATTR,
  ATTR_CLASS,
  ATTR_ROLE,
  CLIPBOARD_MIME,
  CLS,
  COLLAB_DRAW,
  COLLAB_LABEL,
  CONTEXT_MENU,
  DISTRIBUTE_MIN_TABLES,
  DRAW,
  EVENT,
  groupCollapseText,
  HTML_TAG,
  linkNeedsColumnText,
  KEY,
  LABEL,
  ERROR_EDIT_PREFIX,
  ERROR_NO_PARSER,
  ERROR_RENDER_PREFIX,
  INTERACTION,
  LOADING_TEXT,
  MOUSE_BUTTON_SECONDARY,
  NODE_KIND,
  NOTICE,
  NUDGE,
  PLACEHOLDER_TAG,
  POSITION_UNDO_LIMIT,
  QUALIFIER_SEPARATOR,
  ROLE_ALERT,
  ROLE_STATUS,
  VIEW,
  WINDOW_MESSAGE_EVENT,
  WINDOW_RESIZE_EVENT,
  type ArrangeHow,
  type Direction,
  type NodeKind,
} from './constants.js';
import { browserExportEnv, exportDiagramImage, type ExportEnv } from './export.js';
import { installThemeTokens, type ThemeDocument } from './theme-tokens.js';
import { DiagramView } from './diagram-view.js';
import { focusBlockKey, FocusMode } from './focus-mode.js';
import { hitNode, InteractionController, type ColumnRef, type NodeMove } from './interaction-controller.js';
import { KeyboardController } from './keyboard.js';
import {
  cycleDetailConfig,
  readCollapsedGroups,
  readShowLineage,
  readSidecarDetail,
  readSidecarViewport,
  renameDetailKey,
  renameGroupKey,
  withDetail,
  withGroupCollapsed,
  withPositions,
  withRawSidecarDetail,
  withRawSidecarGroups,
  withShowLineage,
  withViewport,
} from './layout-sidecar.js';
import { nextNode, type NavNode } from './navigation.js';
import { newTableSpotRequest } from './new-table-spot.js';
import { buildDiagnostics, buildOutline, edgeSelectionName, findEdgeByName } from './outline.js';
import { PatchQueue } from './patch-queue.js';
import { CursorSmoother, PresenceOverlay, followViewport, presenceFrame } from './presence.js';
import { boundsOfNode, boundsOfTableOrBlock, cardPositions, columnAnchorY, enumPositionKey, type SceneModel } from './scene-model.js';
import { ScenePipeline } from './scene-pipeline.js';
import type { LinkTarget } from './scene-renderer.js';
import type { DbmParser, Rect, Size, SnapGuide, TextPatch, WorldPoint } from './scene-types.js';
import { SelectionController, type SelectedNode } from './selection.js';
import { Toolbar } from './toolbar.js';
import { isTypingTarget } from './viewport-controller.js';
import { rectsIntersect, unionRects } from './viewport.js';

/** API devolvida por `acquireVsCodeApi()` (só o que o componente usa). */
export interface VsCodeApi {
  postMessage(message: DiagramToHost): void;
  getState?(): unknown;
  setState?(state: unknown): void;
}

export const DIAGRAM_PHASE = {
  LOADING: 'loading',
  INITIALIZED: 'initialized',
} as const;
export type DiagramPhase = (typeof DIAGRAM_PHASE)[keyof typeof DIAGRAM_PHASE];

/** Evento de área de transferência (o que o componente usa de `ClipboardEvent`). */
interface ClipboardLike {
  target: EventTarget | null;
  clipboardData: Pick<DataTransfer, 'getData' | 'setData'> | null;
  preventDefault(): void;
}

/** Eventos DOM de área de transferência que o VS Code entrega ao webview com Ctrl+C / Ctrl+X / Ctrl+V. */
const CLIPBOARD_EVENTS = [EVENT.COPY, EVENT.CUT, EVENT.PASTE] as const;

const isDistribute = (how: ArrangeHow): boolean => how === ARRANGE.DISTRIBUTE_X || how === ARRANGE.DISTRIBUTE_Y;

/** `window` do webview: eventos e, quando o bundle Wasm já carregou, o `DbModelingParser`. */
export interface DiagramWindow extends Pick<Window, 'addEventListener'> {
  DbModelingParser?: DbmParser;
  /** Quadros da animação dos cursores remotos (ausente nos testes: cai para `setTimeout`). */
  requestAnimationFrame?: (cb: () => void) => number;
}

declare function acquireVsCodeApi(): VsCodeApi;

/** Descarta o discriminante e fica só com os dados do documento. */
function withoutType<T extends { type: string }>(message: T): Omit<T, 'type'> {
  const { type: _type, ...data } = message;
  return data;
}

/** Canal de deduplicação das mensagens publicadas: o próprio `command` de cada uma. */
type Channel = typeof DIAGRAM_COMMAND.OUTLINE | typeof DIAGRAM_COMMAND.DIAGNOSTICS | typeof DIAGRAM_COMMAND.STATUS | typeof DIAGRAM_COMMAND.SELECTION_CHANGED;

/** Um passo da pilha local de desfazer: posições dos cartões e grupos recolhidos (estado bruto do sidecar). */
interface LayoutStep {
  positions: Record<string, WorldPoint>;
  collapsed: string[];
  /** Grupos cujo recolhimento este passo mudou (em sala ao vivo, desfazer/refazer só mexe neles). */
  collapsedChanged?: string[];
}
const positionKey = (move: NodeMove): string => (move.kind === NODE_KIND.ENUM ? enumPositionKey(move.id) : move.id);
const selectionKey = (s: DiagramSelection | null): string => (s ? `${s.kind}\u0000${s.name}` : '');
const contains = (r: Rect, p: WorldPoint): boolean => p.x >= r.x && p.x <= r.x + r.w && p.y >= r.y && p.y <= r.y + r.h;
const px = (n: number): string => `${n}px`;

/** Campo de texto do renomear no cartão (o que o componente usa do `<input>`). */
type RenameInput = Pick<HTMLInputElement, 'value' | 'setAttribute' | 'addEventListener' | 'focus' | 'remove' | 'style'> &
  Partial<Pick<HTMLInputElement, 'select'>>;

/**
 * Raiz do diagrama no webview: fala o protocolo com o host, interpreta o DBML com o `dbml-wasm`, entrega a
 * cena ao `DiagramView` (SVG, pan/zoom, culling) e liga seleção, arrasto, teclado e barra ao mesmo
 * `ActionRegistry`. Toda edição do DBML sai como `apply_patch` com patch do núcleo; mover cartões grava
 * só o sidecar (`save_layout`).
 */
export class DiagramApp {
  private currentPhase: DiagramPhase = DIAGRAM_PHASE.LOADING;
  private snapshot: DocumentSnapshot | undefined;
  private zoom: ZoomValue | undefined;
  /** Sidecar mais recente (do host, ou com o viewport/posições que gravamos por cima). */
  private layoutData: unknown;
  private pipeline: ScenePipeline | undefined;
  /** Nomes dos grupos da última análise, para levar o recolhimento quando um grupo é renomeado. */
  private groupNames: readonly string[] | undefined;
  private view: DiagramView | undefined;
  private selection: SelectionController | undefined;
  private interaction: InteractionController | undefined;
  private renameInput: RenameInput | undefined;
  /** Encerra o campo de renomear aberto (`false` descarta o texto digitado). */
  private renameFinish: ((commit: boolean) => void) | undefined;
  private toolbar: Toolbar | undefined;
  private mounted = false;
  private saveTimer: ReturnType<typeof setTimeout> | undefined;
  private statusTimer: ReturnType<typeof setTimeout> | undefined;
  private outline: DiagramOutline | undefined;
  private readonly sent: Record<Channel, string> = {
    [DIAGRAM_COMMAND.OUTLINE]: '',
    [DIAGRAM_COMMAND.DIAGNOSTICS]: '',
    [DIAGRAM_COMMAND.STATUS]: '',
    [DIAGRAM_COMMAND.SELECTION_CHANGED]: '',
  };
  private pendingReveal: SelectedNode | undefined;
  private readonly focus = new FocusMode();
  /** Sala ao vivo (ADR 0013): estado vindo do host, presença local e camada dos outros participantes. */
  private collab: CollabStateBody | undefined;
  private readonly smoother = new CursorSmoother();
  private overlay: PresenceOverlay | undefined;
  private frameScheduled = false;
  private cursorWorld: WorldPoint | null = null;
  private dragging: string | null = null;
  private presenceTimer: ReturnType<typeof setTimeout> | undefined;
  private lastPresenceAt = Number.NEGATIVE_INFINITY;
  /** Chaves de `tables` movidas pelo usuário desde o último `save_layout` (a sala publica só estas). */
  private readonly pendingMoved = new Set<string>();
  private readonly registry: ActionRegistry;
  private readonly queue: PatchQueue;
  /** Tabelas a selecionar depois que o texto colado/duplicado for desenhado. */
  private pendingSelection: SelectedNode[] | undefined;
  /**
   * Pilha local de desfazer/refazer do layout (Alt+seta, Alinhar/Distribuir e recolher/expandir grupos);
   * limpa ao mudar o texto DBML.
   */
  private positionUndo: LayoutStep[] = [];
  private positionRedo: LayoutStep[] = [];
  /** Grupo de cada tabela agrupada na última análise (para expandir quando uma tabela entra num grupo recolhido). */
  private groupMembers: Map<string, string> | undefined;
  /**
   * Pedidos de área de transferência ao host. Os ids são negativos (-1, -2...) para nunca colidir com os
   * ids dos patches (positivos), que compartilham o mesmo `result`.
   */
  private clipboardSeq = 0;
  private readonly writeAcks = new Map<number, (ok: boolean) => void>();
  private readonly readReplies = new Map<number, (text: string) => void>();
  private noticeEl: HTMLElement | undefined;
  private noticeTimer: ReturnType<typeof setTimeout> | undefined;

  constructor(
    private readonly root: HTMLElement,
    private readonly host: VsCodeApi,
    private readonly win: DiagramWindow,
    private readonly parser?: DbmParser,
    /** Ambiente da exportação de imagem (cores do tema e rasterização); padrão: o do navegador do webview. */
    private readonly exportEnv?: ExportEnv
  ) {
    this.registry = new ActionRegistry(this.handlers());
    this.queue = new PatchQueue({
      apply: (source, command) => this.requireParser().apply_command(source, command),
      state: {
        read: () => (this.snapshot ? { source: this.snapshot.source, version: this.snapshot.version } : undefined),
        write: (next) => {
          if (this.snapshot) this.snapshot = { ...this.snapshot, ...next };
        },
      },
      post: (message) => this.host.postMessage(message),
      onApplied: () => this.draw(),
      onError: (message) => console.error(ERROR_EDIT_PREFIX + message),
    });
  }

  get phase(): DiagramPhase {
    return this.currentPhase;
  }

  /** Último estado do documento recebido do host (`init`, `update` ou `externalChange`). */
  get document(): DocumentSnapshot | undefined {
    return this.snapshot;
  }

  /** Viewer da sala ao vivo: sem edições nem arrastes (pan, zoom e Seguir continuam). */
  get readOnly(): boolean {
    return this.collab?.readOnly === true;
  }

  /** Último `set_zoom` recebido (número = fator de escala, 1 = 100%; ou `'fit'`). */
  get requestedZoom(): ZoomValue | undefined {
    return this.zoom;
  }

  /** Executa uma ação do diagrama: o mesmo caminho da barra, dos atalhos e do `run_action` do host. */
  runAction(id: string): boolean {
    return this.registry.run(id);
  }

  start(): void {
    // Ouve antes de avisar: o host pode responder ao `ready` de imediato.
    this.win.addEventListener(WINDOW_MESSAGE_EVENT, (event: MessageEvent) => this.onMessage(event.data));
    this.win.addEventListener(WINDOW_RESIZE_EVENT, () => this.view?.resize(this.measure()));
    new KeyboardController(this.win, {
      run: (id) => this.registry.run(id),
      clearSelection: () => {
        if (!this.interaction?.cancel()) this.selection?.clear();
      },
      rename: () => {
        const node = this.selection?.primary;
        if (node) this.startRename(node);
      },
      navigate: (direction) => this.navigate(direction),
      nudge: (direction, fine) => this.nudge(direction, fine),
      activate: (target) => this.expandSelectedBlocks(target),
      undoPosition: () => this.undoPosition(),
      redoPosition: () => this.redoPosition(),
    });
    for (const type of CLIPBOARD_EVENTS) this.win.addEventListener(type, (e) => this.onClipboardEvent(type, e as unknown as ClipboardLike));
    this.showPlaceholder(LOADING_TEXT, ROLE_STATUS);
    this.host.postMessage({ command: DIAGRAM_COMMAND.READY });
  }

  private onMessage(data: unknown): void {
    const message = parseHostMessage(data);
    if (message) this.handle(message);
  }

  private handle(message: HostToDiagram): void {
    switch (message.type) {
      case DIAGRAM_EVENT.INIT:
        this.snapshot = withoutType(message);
        this.layoutData = message.layout;
        this.groupNames = undefined;
        this.groupMembers = undefined;
        this.clearPositionHistory();
        this.currentPhase = DIAGRAM_PHASE.INITIALIZED;
        this.draw();
        break;
      case DIAGRAM_EVENT.UPDATE:
        this.snapshot = withoutType(message);
        this.layoutData = message.layout;
        this.clearPositionHistory();
        this.draw();
        break;
      case DIAGRAM_EVENT.EXTERNAL_CHANGE:
        this.snapshot = { ...this.snapshot, ...withoutType(message) };
        this.clearPositionHistory();
        this.draw();
        break;
      case DIAGRAM_EVENT.SET_ZOOM:
        this.zoom = message.value;
        this.view?.zoomTo(message.value);
        break;
      case DIAGRAM_EVENT.RUN_ACTION:
        this.registry.run(message.id);
        break;
      case DIAGRAM_EVENT.EXPORT_REQUEST:
        void this.exportImage(message.id, message.format);
        break;
      case DIAGRAM_EVENT.REVEAL:
        this.reveal(message.kind, message.name);
        break;
      case DIAGRAM_EVENT.RESULT:
        if (!this.queue.handleResult(message)) this.settleClipboardWrite(message.id, message.error === undefined);
        break;
      case DIAGRAM_EVENT.CLIPBOARD_TEXT:
        this.settleClipboardRead(message.id, message.text);
        break;
      case DIAGRAM_EVENT.COLLAB_STATE:
        this.applyCollabState(withoutType(message));
        break;
      case DIAGRAM_EVENT.COLLAB_LAYOUT:
        // Posições e detalhe de outro participante: só o sidecar em memória muda (nada volta ao host).
        this.layoutData = withPositions(this.layoutData, message.tables);
        if (message.detail !== undefined) {
          this.layoutData = withRawSidecarDetail(this.layoutData, message.detail);
        }
        if (message.groups !== undefined) {
          this.layoutData = withRawSidecarGroups(this.layoutData, message.groups);
        }
        this.draw();
        break;
    }
  }

  // --- sala ao vivo ----------------------------------------------------------------------------

  private applyCollabState(state: CollabStateBody): void {
    if (!state.active) {
      this.collab = undefined;
      this.smoother.step(new Map(), COLLAB_DRAW.LERP_FACTOR);
      this.overlay?.clear();
      return;
    }
    this.collab = state;
    this.applyFollow();
    this.renderPresence();
  }

  /** Modo Seguir: a câmera acompanha o viewport publicado pelo participante seguido. */
  private applyFollow(): void {
    const vp = this.collab ? followViewport(this.collab.following, this.collab.peers) : undefined;
    if (!vp || !this.view) return;
    this.view.setViewport(vp);
    this.toolbar?.setZoom(this.view.viewport.zoom);
  }

  /** Um quadro da presença: LERP dos cursores, halos e selo (Viewer / Seguindo). */
  private renderPresence(): void {
    const collab = this.collab;
    const view = this.view;
    if (!collab || !view || !this.overlay) return;
    const targets = new Map<string, WorldPoint>();
    for (const peer of collab.peers) if (peer.cursor) targets.set(peer.id, peer.cursor);
    const settled = this.smoother.step(targets, COLLAB_DRAW.LERP_FACTOR);
    const scene = this.scene;
    // Tabela escondida por um grupo recolhido: a presença aparece no bloco.
    const frame = presenceFrame(collab.peers, (id) => this.smoother.get(id), view.viewport, (table) =>
      scene ? boundsOfTableOrBlock(scene, table) : undefined
    );
    const followed = collab.following ? collab.peers.find((p) => p.id === collab.following) : undefined;
    const badge = collab.readOnly ? COLLAB_LABEL.READ_ONLY : followed ? COLLAB_LABEL.following(followed.name) : null;
    this.overlay.render(frame, badge);
    if (!settled) this.scheduleFrame();
  }

  private scheduleFrame(): void {
    if (this.frameScheduled) return;
    this.frameScheduled = true;
    const run = (): void => {
      this.frameScheduled = false;
      this.renderPresence();
    };
    if (this.win.requestAnimationFrame) this.win.requestAnimationFrame(run);
    else setTimeout(run, COLLAB_DRAW.FRAME_FALLBACK_MS);
  }

  /** Cursor, seleção, arraste e câmera locais para o host, com throttle (só dentro de uma sala). */
  private schedulePresence(): void {
    if (!this.collab) return;
    const elapsed = Date.now() - this.lastPresenceAt;
    if (elapsed >= COLLAB_DRAW.PRESENCE_THROTTLE_MS) {
      this.sendPresence();
    } else if (this.presenceTimer === undefined) {
      this.presenceTimer = setTimeout(() => {
        this.presenceTimer = undefined;
        this.sendPresence();
      }, COLLAB_DRAW.PRESENCE_THROTTLE_MS - elapsed);
    }
  }

  private sendPresence(): void {
    if (!this.collab || !this.view) return;
    this.lastPresenceAt = Date.now();
    const primary = this.selection?.primary;
    const vp = this.view.viewport;
    this.host.postMessage({
      command: DIAGRAM_COMMAND.PRESENCE,
      cursor: this.cursorWorld,
      selected: primary?.kind === NODE_KIND.TABLE ? primary.id : null,
      dragging: this.dragging,
      viewport: { pan_x: vp.panX, pan_y: vp.panY, zoom: vp.zoom },
    });
  }

  private trackPointer(clientX: number, clientY: number): void {
    const view = this.view;
    if (!this.collab || !view) return;
    const box = view.element.getBoundingClientRect();
    const world = view.viewport.screenToWorld({ x: clientX - box.left, y: clientY - box.top });
    if (!Number.isFinite(world.x) || !Number.isFinite(world.y)) return;
    this.cursorWorld = world;
    this.schedulePresence();
  }

  // --- desenho ---------------------------------------------------------------------------------

  private draw(): void {
    const source = this.snapshot?.source;
    const parser = this.parser ?? this.win.DbModelingParser;
    if (source === undefined) return;
    if (!parser) {
      this.showPlaceholder(ERROR_NO_PARSER, ROLE_ALERT);
      return;
    }
    try {
      this.cancelRename();
      this.pipeline ??= new ScenePipeline(parser);
      const prevTables = this.scene?.tables.map((t) => t.id);
      let model = this.pipeline.compute(source, this.layoutData);
      if (prevTables && this.carryRenamedDetail(prevTables, model.tables.map((t) => t.id))) {
        model = this.pipeline.compute(source, this.layoutData);
      }
      if (this.carryRenamedGroup(this.groupNames, (this.groupNames = this.currentGroupNames()))) {
        model = this.pipeline.compute(source, this.layoutData);
      }
      if (this.reopenJoinedGroups()) model = this.pipeline.compute(source, this.layoutData);
      const view = this.ensureView();
      view.setScene(model, readSidecarViewport(this.layoutData));
      if (!this.mounted) {
        this.root.replaceChildren(view.element as unknown as Node, this.toolbar!.element, this.overlay!.element);
        this.mounted = true;
        this.applyFollow();
      }
      this.selection?.refresh();
      this.consumePendingSelection();
      this.focus.apply(model, view.renderer);
      this.toolbar?.setZoom(view.viewport.zoom);
      this.toolbar?.setPressed(ACTION_ID.TOGGLE_LINEAGE, readShowLineage(this.layoutData));
      this.publish();
      this.consumePendingReveal();
      this.renderPresence();
    } catch (err) {
      const reason = err instanceof Error ? err.message : String(err);
      if (this.mounted) console.error(ERROR_RENDER_PREFIX + reason);
      else this.showPlaceholder(ERROR_RENDER_PREFIX + reason, ROLE_ALERT);
    }
  }

  /** Responde ao `export_request` do host com a imagem (ou o motivo da falha). */
  private async exportImage(id: number, format: ExportImageFormat): Promise<void> {
    const source = this.snapshot?.source;
    const model = source === undefined ? undefined : this.pipeline?.compute(source, this.layoutData);
    const env = this.exportEnv ?? browserExportEnv(this.root.ownerDocument);
    const body = await exportDiagramImage(format, model, env);
    this.host.postMessage({ command: DIAGRAM_COMMAND.EXPORT_DATA, id, ...body });
  }

  private ensureView(): DiagramView {
    if (this.view) return this.view;
    const view = new DiagramView(this.root.ownerDocument, this.win, this.measure(), () => this.onViewportChange());
    this.view = view;
    this.selection = new SelectionController(view.renderer, () => this.onSelectionChange());
    const selection = this.selection;
    this.interaction = new InteractionController(view.element, selection, {
      zoom: () => view.viewport.zoom,
      handActive: () => view.handActive,
      position: (node) => this.positionOf(node),
      onDragMove: (moves, altBypass) => this.dragMove(moves, altBypass),
      onDragEnd: (moves, altBypass) => this.dragEnd(moves, altBypass),
      toWorld: (clientX, clientY) => {
        const box = view.element.getBoundingClientRect();
        return view.viewport.screenToWorld({ x: clientX - box.left, y: clientY - box.top });
      },
      linkTarget: (from, at) => this.linkTarget(from, at),
      onLinkMove: (from, at, target) => {
        const start = this.portPosition(from);
        if (start) view.renderer.showLinkGhost(start, at, target !== undefined);
        view.renderer.setLinkTarget(target);
      },
      onLink: (from, target) => this.link(from, target),
      onMarquee: (rect) => view.renderer.showMarquee(rect),
      marqueeHits: (rect) => this.marqueeHits(rect),
      clearOverlay: () => view.renderer.clearOverlay(),
      onAddColumn: (table) => {
        selection.set([{ kind: NODE_KIND.TABLE, id: table }]);
        this.edit(addColumn(table));
      },
      onRename: (node) => this.startRename(node),
      onToggleGroup: (group) => this.toggleGroups([group]),
      onExpandBlock: (group) => this.editCollapsed([[group, false]]),
      onLinkMiss: (_from, at) => {
        if (this.scene?.blocks.some((b) => contains(b, at))) this.notify(this.collapseText.LINK_ON_BLOCK);
      },
    });
    this.toolbar = new Toolbar(this.root.ownerDocument, this.registry);
    this.toolbar.setPressed(ACTION_ID.SELECT_TOOL, true);
    this.overlay = new PresenceOverlay(this.root.ownerDocument);
    view.element.addEventListener(EVENT.POINTER_MOVE, (e) => {
      const ev = e as PointerEvent;
      this.trackPointer(ev.clientX, ev.clientY);
    });
    view.element.addEventListener(EVENT.CONTEXT_MENU, (e) => this.onContextMenu(e as MouseEvent));
    view.element.addEventListener(EVENT.POINTER_LEAVE, () => {
      if (!this.collab) return;
      this.cursorWorld = null;
      this.schedulePresence();
    });
    return view;
  }

  private measure(): Size {
    return { w: this.root.clientWidth || VIEW.FALLBACK_W, h: this.root.clientHeight || VIEW.FALLBACK_H };
  }

  private requireParser(): DbmParser {
    const parser = this.parser ?? this.win.DbModelingParser;
    if (!parser) throw new Error(ERROR_NO_PARSER);
    return parser;
  }

  private get scene(): SceneModel | undefined {
    return this.view?.scene;
  }

  // --- publicação para o host (outline, diagnostics, status, seleção) -------------------------------

  private post(message: DiagramToHost, channel: Channel, key: string): void {
    if (this.sent[channel] === key) return;
    this.sent[channel] = key;
    this.host.postMessage(message);
  }

  /** `outline`, `diagnostics` e `status` depois de cada parse bem-sucedido (só quando mudam). */
  private publish(): void {
    const analysis = this.pipeline?.analysis;
    if (!analysis) return;
    const outline = buildOutline(analysis);
    this.outline = outline;
    this.post({ command: DIAGRAM_COMMAND.OUTLINE, ...outline }, DIAGRAM_COMMAND.OUTLINE, JSON.stringify(outline));
    const diagnostics = buildDiagnostics(analysis);
    this.post({ command: DIAGRAM_COMMAND.DIAGNOSTICS, diagnostics }, DIAGRAM_COMMAND.DIAGNOSTICS, JSON.stringify(diagnostics));
    this.publishStatus();
  }

  private publishStatus(): void {
    if (!this.outline || !this.view) return;
    const status = { tables: this.outline.tables.length, refs: this.outline.refs.length, zoom: this.view.viewport.zoom };
    this.post({ command: DIAGRAM_COMMAND.STATUS, ...status }, DIAGRAM_COMMAND.STATUS, JSON.stringify(status));
  }

  private onViewportChange(): void {
    this.cancelRename();
    this.toolbar?.setZoom(this.view?.viewport.zoom ?? 1);
    this.scheduleLayoutSave();
    if (this.collab?.following) {
      // Pan/zoom manual: sai do modo Seguir.
      this.collab = { ...this.collab, following: null };
      this.host.postMessage({ command: DIAGRAM_COMMAND.FOLLOW_STOPPED });
    }
    this.schedulePresence();
    this.renderPresence();
    clearTimeout(this.statusTimer);
    this.statusTimer = setTimeout(() => this.publishStatus(), INTERACTION.STATUS_DEBOUNCE_MS);
  }

  /** Pan/zoom e posições dos cartões viram `save_layout` (sidecar), agrupados por debounce. */
  private scheduleLayoutSave(): void {
    clearTimeout(this.saveTimer);
    this.saveTimer = setTimeout(() => this.saveLayout(), VIEW.SAVE_DEBOUNCE_MS);
  }

  private saveLayout(): void {
    if (!this.view) return;
    const layout = withViewport(this.layoutData, this.view.viewport);
    this.layoutData = layout;
    const moved = [...this.pendingMoved];
    this.pendingMoved.clear();
    this.host.postMessage(
      this.collab && moved.length > 0
        ? { command: DIAGRAM_COMMAND.SAVE_LAYOUT, layout, moved }
        : { command: DIAGRAM_COMMAND.SAVE_LAYOUT, layout }
    );
  }

  // --- seleção ---------------------------------------------------------------------------------

  private toDiagramSelection(node: SelectedNode | undefined): DiagramSelection | null {
    if (!node) return null;
    switch (node.kind) {
      case NODE_KIND.TABLE:
        return { kind: ELEMENT_KIND.TABLE, name: node.id };
      case NODE_KIND.ENUM:
        return { kind: ELEMENT_KIND.ENUM, name: node.id };
      case NODE_KIND.EDGE: {
        const edge = this.scene?.edges.find((e) => e.id === node.id);
        return edge ? { kind: ELEMENT_KIND.REF, name: edgeSelectionName(edge, this.outline) } : null;
      }
      default:
        // Grupos não existem no protocolo (`ElementKind`): selecionam no canvas, mas o host vê "nada".
        return null;
    }
  }

  private onSelectionChange(): void {
    this.schedulePresence();
    const selection = this.toDiagramSelection(this.selection?.primary);
    this.post({ command: DIAGRAM_COMMAND.SELECTION_CHANGED, selection }, DIAGRAM_COMMAND.SELECTION_CHANGED, selectionKey(selection));
    if (this.focus.active) {
      const tables = this.focusSeeds();
      if (tables.length > 0) this.focus.reseed(tables);
      if (this.scene && this.view) this.focus.apply(this.scene, this.view.renderer);
    }
  }

  /**
   * Ids selecionados de um tipo. Tabela escondida por grupo recolhido nunca entra (defesa contra
   * Excluir/Copiar/Recortar alcançarem o que o usuário não vê).
   */
  private selectedIds(kind: NodeKind): string[] {
    const hidden = new Set(kind === NODE_KIND.TABLE ? (this.scene?.hidden ?? []).map((t) => t.id) : []);
    return (this.selection?.all ?? []).filter((n) => n.kind === kind && !hidden.has(n.id)).map((n) => n.id);
  }

  /** Centro do modo Foco: tabelas e blocos selecionados. */
  private focusSeeds(): string[] {
    return [...this.selectedIds(NODE_KIND.TABLE), ...this.selectedIds(NODE_KIND.BLOCK).map(focusBlockKey)];
  }

  /** `reveal` do host: seleciona e centraliza. A seleção que o host já conhece não volta como eco. */
  private reveal(kind: ElementKind, name: string): void {
    const scene = this.scene;
    if (!scene || !this.selection || !this.view) return;
    let node: SelectedNode | undefined;
    if (kind === ELEMENT_KIND.REF) {
      const edge = findEdgeByName(name, scene.edges, this.outline);
      node = edge ? { kind: NODE_KIND.EDGE, id: edge.id } : undefined;
    } else {
      const nodeKind = kind === ELEMENT_KIND.ENUM ? NODE_KIND.ENUM : NODE_KIND.TABLE;
      // Tabela escondida por um grupo recolhido: expande o grupo antes de focar (um passo de desfazer).
      const group = nodeKind === NODE_KIND.TABLE ? scene.hidden.find((t) => t.id === name)?.collapsedIn : undefined;
      if (group !== undefined && !this.editCollapsed([[group, false]])) {
        // Viewer da sala não expande: foca o bloco que esconde a tabela.
        const block = boundsOfNode(scene, NODE_KIND.BLOCK, group);
        if (block) this.view.centerOn(block);
        return;
      }
      node = this.view.renderer.elementFor(nodeKind, name) ? { kind: nodeKind, id: name } : undefined;
    }
    if (!node || !this.scene) return;
    this.sent[DIAGRAM_COMMAND.SELECTION_CHANGED] = selectionKey({ kind, name });
    this.selection.set([node]);
    const bounds = boundsOfNode(this.scene, node.kind, node.id);
    if (bounds) this.view.centerOn(bounds);
  }

  /** Seleciona e centraliza o cartão criado por um patch, assim que o texto novo é desenhado. */
  private consumePendingReveal(): void {
    const node = this.pendingReveal;
    if (!node || !this.view || !this.scene) return;
    this.pendingReveal = undefined;
    if (!this.view.renderer.elementFor(node.kind, node.id)) return;
    this.selection?.set([node]);
    const bounds = boundsOfNode(this.scene, node.kind, node.id);
    if (bounds) this.view.centerOn(bounds);
  }

  /** Seleciona as tabelas que um colar/duplicar acabou de criar (some o que o texto não trouxe). */
  private consumePendingSelection(): void {
    const nodes = this.pendingSelection;
    if (!nodes || !this.view || !this.selection) return;
    this.pendingSelection = undefined;
    this.selection.set(nodes.filter((n) => this.view?.renderer.elementFor(n.kind, n.id) !== undefined));
  }

  // --- teclado ---------------------------------------------------------------------------------

  private navigate(direction: Direction): void {
    const scene = this.scene;
    const view = this.view;
    if (!scene || !view || !this.selection) return;
    const nodes: NavNode[] = [
      ...scene.tables.map((t) => ({ kind: NODE_KIND.TABLE, id: t.id, x: t.x, y: t.y, w: t.w, h: t.h })),
      ...scene.enums.map((e) => ({ kind: NODE_KIND.ENUM, id: e.id, x: e.x, y: e.y, w: e.w, h: e.h })),
      ...scene.blocks.map((b) => ({ kind: NODE_KIND.BLOCK, id: b.id, x: b.x, y: b.y, w: b.w, h: b.h })),
    ];
    const focused = hitNode(this.root.ownerDocument.activeElement);
    const navigable: readonly NodeKind[] = [NODE_KIND.TABLE, NODE_KIND.ENUM, NODE_KIND.BLOCK];
    const from = focused && navigable.includes(focused.kind) ? focused : this.selection.primary;
    const next = nextNode(nodes, from, direction);
    if (!next) return;
    this.selection.set([{ kind: next.kind, id: next.id }]);
    view.renderer.elementFor(next.kind, next.id)?.focus();
    const visible = view.viewport.visibleRect(this.measure());
    const inside = next.x >= visible.x && next.y >= visible.y && next.x + next.w <= visible.x + visible.w && next.y + next.h <= visible.y + visible.h;
    if (!inside) view.centerOn(next);
  }

  // --- arrasto ---------------------------------------------------------------------------------

  private positionOf(node: SelectedNode): WorldPoint | undefined {
    const scene = this.scene;
    const list = node.kind === NODE_KIND.TABLE ? scene?.tables : node.kind === NODE_KIND.BLOCK ? scene?.blocks : scene?.enums;
    const card = list?.find((c) => c.id === node.id);
    return card ? { x: card.x, y: card.y } : undefined;
  }

  /** Quadro do arrasto: move só os cartões e re-roteia as arestas (`route_edges`), sem reparse. */
  private snapTableMoves(
    moves: readonly NodeMove[],
    altBypass: boolean,
  ): { moves: NodeMove[]; guides: SnapGuide[] } {
    const scene = this.scene;
    if (!scene || altBypass || !this.parser?.snap_drag_rect) {
      return { moves: [...moves], guides: [] };
    }
    const draggedIds = new Set(moves.filter((m) => m.kind === NODE_KIND.TABLE).map((m) => m.id));
    if (draggedIds.size === 0) return { moves: [...moves], guides: [] };

    let minX = Number.POSITIVE_INFINITY;
    let minY = Number.POSITIVE_INFINITY;
    let maxX = Number.NEGATIVE_INFINITY;
    let maxY = Number.NEGATIVE_INFINITY;
    const moveById = new Map(moves.filter((m) => m.kind === NODE_KIND.TABLE).map((m) => [m.id, m]));
    const others: Rect[] = [];

    for (const t of scene.tables) {
      if (draggedIds.has(t.id)) {
        const m = moveById.get(t.id);
        if (!m) continue;
        minX = Math.min(minX, m.x);
        minY = Math.min(minY, m.y);
        maxX = Math.max(maxX, m.x + t.w);
        maxY = Math.max(maxY, m.y + t.h);
      } else {
        others.push({ x: t.x, y: t.y, w: t.w, h: t.h });
      }
    }
    if (!Number.isFinite(minX)) return { moves: [...moves], guides: [] };

    const moving: Rect = { x: minX, y: minY, w: maxX - minX, h: maxY - minY };
    try {
      const res = this.parser.snap_drag_rect(moving, others, { smart_guides: true, grid_snap: false });
      const snapDx = res.x - moving.x;
      const snapDy = res.y - moving.y;
      const snapped = moves.map((m) =>
        m.kind === NODE_KIND.TABLE ? { ...m, x: m.x + snapDx, y: m.y + snapDy } : m,
      );
      return { moves: snapped, guides: res.guides };
    } catch {
      return { moves: [...moves], guides: [] };
    }
  }

  private dragMove(moves: readonly NodeMove[], altBypass = false): void {
    const scene = this.scene;
    const view = this.view;
    if (!scene || !view || !this.pipeline || this.readOnly) return;
    const { moves: snapped, guides } = this.snapTableMoves(moves, altBypass);
    const table = snapped.find((m) => m.kind === NODE_KIND.TABLE);
    if (table && this.dragging !== table.id) {
      this.dragging = table.id;
      this.schedulePresence();
    }
    const positions = this.dragFrame(scene, snapped);
    for (const move of snapped) view.renderer.moveNode(move.kind, move.id, move.x, move.y);
    view.renderer.showSnapGuides(guides);
    view.renderer.replaceEdges(this.pipeline.routeEdges(positions));
    view.renderer.replaceGroupedLinks(this.pipeline.routeGroupedLinks(positions));
    if (readShowLineage(this.layoutData)) view.renderer.replaceLineage(this.pipeline.routeLineage(positions));
    this.selection?.refresh();
    if (this.scene) this.focus.apply(this.scene, view.renderer);
  }

  /**
   * Posições de um quadro do arrasto, a partir das da cena: cartões vão para onde o gesto pede; o bloco
   * leva todas as tabelas escondidas do grupo pelo mesmo deslocamento (`translate_group`, D4).
   */
  private dragFrame(scene: SceneModel, moves: readonly NodeMove[]): Record<string, WorldPoint> {
    let positions = cardPositions(scene);
    for (const move of moves) {
      if (move.kind !== NODE_KIND.BLOCK) {
        positions[positionKey(move)] = { x: move.x, y: move.y };
        continue;
      }
      const block = scene.blocks.find((b) => b.id === move.id);
      if (block) positions = this.pipeline?.translateGroup(positions, move.id, move.x - block.x, move.y - block.y) ?? positions;
    }
    return positions;
  }

  /** Soltou: grava as posições no sidecar (nunca no DBML) e redesenha com grupos e rotas finais. */
  private dragEnd(moves: readonly NodeMove[], altBypass = false): void {
    const scene = this.scene;
    this.view?.renderer.clearOverlay();
    if (this.dragging !== null) {
      this.dragging = null;
      this.schedulePresence();
    }
    if (!scene || this.readOnly) {
        return;
    }
    const { moves: snapped } = this.snapTableMoves(moves, altBypass);
    const before = cardPositions(scene);
    const positions = this.dragFrame(scene, snapped);
    for (const [key, p] of Object.entries(positions)) {
      if (before[key]?.x !== p.x || before[key]?.y !== p.y) this.pendingMoved.add(key);
    }
    this.layoutData = withPositions(this.layoutData, positions);
    this.draw();
    this.scheduleLayoutSave();
  }

  // --- relação, retângulo e renomear no cartão ----------------------------------------------------

  /** Como o Desktop (`link_target`): coluna (ou cartão) de outra tabela sob o cursor. */
  private linkTarget(from: ColumnRef, at: WorldPoint): LinkTarget | undefined {
    const scene = this.scene;
    if (!scene) return undefined;
    // Bloco não é alvo de relação: a dica sai no `onLinkMiss`.
    if (scene.blocks.some((b) => contains(b, at))) return undefined;
    const table = [...scene.tables].reverse().find((t) => contains(t, at));
    if (!table || table.id === from.table) return undefined;
    const index = Math.floor((at.y - table.y - scene.rowTop) / scene.metrics.row_h);
    const row = index >= 0 ? table.rows[index] : undefined;
    return row ? { table: table.id, column: row.name } : { table: table.id };
  }

  /** Relação por arraste (issue 307): a recusa do núcleo (ex.: destino sem PK única) vira aviso. */
  private link(from: ColumnRef, target: LinkTarget): void {
    if (this.readOnly) return;
    const lang = this.root.ownerDocument.documentElement?.lang;
    this.queue.submit({
      command: addRef(from.table, target.table, from.column, target.column),
      onError: (message) => this.notify(target.column ? message : linkNeedsColumnText(lang, target.table)),
    });
  }

  /** Centro da alça (borda direita da linha) de onde a linha-fantasma sai. */
  private portPosition(from: ColumnRef): WorldPoint | undefined {
    const scene = this.scene;
    const table = scene?.tables.find((t) => t.id === from.table);
    const index = table?.rows.findIndex((r) => r.name === from.column) ?? -1;
    if (!scene || !table || index < 0) return undefined;
    return { x: table.x + table.w, y: table.y + columnAnchorY(scene.metrics, index) };
  }

  private marqueeHits(rect: Rect): SelectedNode[] {
    const scene = this.scene;
    if (!scene) return [];
    return [
      ...scene.tables.filter((t) => rectsIntersect(t, rect)).map((t) => ({ kind: NODE_KIND.TABLE, id: t.id })),
      ...scene.enums.filter((e) => rectsIntersect(e, rect)).map((e) => ({ kind: NODE_KIND.ENUM, id: e.id })),
      ...scene.blocks.filter((b) => rectsIntersect(b, rect)).map((b) => ({ kind: NODE_KIND.BLOCK, id: b.id })),
    ];
  }

  /** Campo de texto sobre o cabeçalho do cartão. Enter/sair grava (`rename_*`); Esc desiste. */
  private startRename(node: SelectedNode): void {
    const scene = this.scene;
    const view = this.view;
    if (!scene || !view || this.readOnly || (node.kind !== NODE_KIND.TABLE && node.kind !== NODE_KIND.ENUM)) return;
    const bounds = boundsOfNode(scene, node.kind, node.id);
    if (!bounds) return;
    this.closeRename();
    const input = this.root.ownerDocument.createElement(HTML_TAG.INPUT) as unknown as RenameInput;
    input.setAttribute(ATTR_CLASS, CLS.RENAME_INPUT);
    input.setAttribute(ATTR.ARIA_LABEL, `${LABEL.RENAME} ${node.id}`);
    input.value = node.id;
    const { zoom } = view.viewport;
    const topLeft = view.viewport.worldToScreen(bounds);
    Object.assign(input.style, {
      left: px(topLeft.x + DRAW.RENAME_PAD_PX),
      top: px(topLeft.y + DRAW.RENAME_PAD_PX),
      width: px(bounds.w * zoom - 2 * DRAW.RENAME_PAD_PX),
      height: px(scene.metrics.header_h * zoom - 2 * DRAW.RENAME_PAD_PX),
    });
    let done = false;
    const finish = (commit: boolean): void => {
      if (done) return;
      done = true;
      const name = input.value.trim();
      this.closeRename();
      if (!commit || name === '' || name === node.id) return;
      const command = node.kind === NODE_KIND.TABLE ? renameTable(node.id, name) : renameEnum(node.id, name);
      // O nível de detalhe é do nome da tabela: renomear leva a preferência junto.
      this.edit(command, () => name, node.kind, (patch) => {
        if (patch.renamed_table) this.carryDetail(patch.renamed_table[0], patch.renamed_table[1]);
      });
    };
    input.addEventListener(EVENT.KEY_DOWN, (e) => {
      const key = (e as KeyboardEvent).key;
      if (key === KEY.ENTER) finish(true);
      else if (key === KEY.ESCAPE) finish(false);
    });
    input.addEventListener(EVENT.BLUR, () => finish(true));
    this.root.appendChild(input as unknown as Node);
    this.renameInput = input;
    this.renameFinish = finish;
    input.focus();
    input.select?.();
  }

  private closeRename(): void {
    const input = this.renameInput;
    this.renameInput = undefined;
    this.renameFinish = undefined;
    input?.remove();
  }

  /**
   * Campo de renomear aberto e a câmera ou a cena mudaram (zoom/pan, documento redesenhado): o campo
   * ficaria solto no lugar antigo (ou apontando para um cartão que pode nem existir mais). Descarta, sem gravar.
   */
  private cancelRename(): void {
    this.renameFinish?.(false);
  }

  // --- ações -----------------------------------------------------------------------------------

  private handlers(): Record<ActionId, () => void> {
    return {
      [ACTION_ID.SELECT_TOOL]: () => this.setTool(false),
      [ACTION_ID.HAND_TOOL]: () => this.setTool(true),
      [ACTION_ID.NEW_TABLE]: () =>
        this.edit(addTable(), (created) => created.created_table, NODE_KIND.TABLE, (patch) => this.placeNewTable(patch.created_table)),
      [ACTION_ID.NEW_ENUM]: () => this.edit(addEnum(), (created) => created.created_enum, NODE_KIND.ENUM),
      [ACTION_ID.GROUP_SELECTION]: () => this.groupSelection(),
      [ACTION_ID.DELETE_SELECTION]: () => this.deleteSelection(),
      [ACTION_ID.RELAYOUT]: () => this.relayout(),
      [ACTION_ID.FOCUS_MODE]: () => this.cycleFocus(),
      [ACTION_ID.TOGGLE_LINEAGE]: () => this.toggleLineage(),
      [ACTION_ID.ZOOM_OUT]: () => this.view?.zoomBy(1 / VIEW.ZOOM_STEP),
      [ACTION_ID.ZOOM_IN]: () => this.view?.zoomBy(VIEW.ZOOM_STEP),
      [ACTION_ID.ZOOM_FIT]: () => this.view?.fit(),
      [ACTION_ID.ZOOM_TO_SELECTION]: () => this.zoomToSelection(),
      [ACTION_ID.COPY]: () => this.copySelection(false),
      [ACTION_ID.CUT]: () => this.copySelection(true),
      [ACTION_ID.PASTE]: () => this.requestPaste(),
      [ACTION_ID.DUPLICATE]: () => this.duplicateSelection(),
      [ACTION_ID.SELECT_ALL]: () => this.selectAllTables(),
      [ACTION_ID.RENAME_SELECTION]: () => this.renameSelection(),
      [ACTION_ID.UNGROUP_SELECTION]: () => this.ungroupSelection(),
      [ACTION_ID.ALIGN_LEFT]: () => this.arrange(ARRANGE.LEFT),
      [ACTION_ID.ALIGN_CENTER_X]: () => this.arrange(ARRANGE.CENTER_X),
      [ACTION_ID.ALIGN_RIGHT]: () => this.arrange(ARRANGE.RIGHT),
      [ACTION_ID.ALIGN_TOP]: () => this.arrange(ARRANGE.TOP),
      [ACTION_ID.ALIGN_CENTER_Y]: () => this.arrange(ARRANGE.CENTER_Y),
      [ACTION_ID.ALIGN_BOTTOM]: () => this.arrange(ARRANGE.BOTTOM),
      [ACTION_ID.DISTRIBUTE_X]: () => this.arrange(ARRANGE.DISTRIBUTE_X),
      [ACTION_ID.DISTRIBUTE_Y]: () => this.arrange(ARRANGE.DISTRIBUTE_Y),
      [ACTION_ID.TOGGLE_CARD_DETAIL]: () => this.toggleDetail(false),
      [ACTION_ID.TOGGLE_ALL_CARD_DETAIL]: () => this.toggleDetail(true),
      [ACTION_ID.TOGGLE_GROUP_COLLAPSE]: () => this.toggleGroups(this.selectionGroups()),
      [ACTION_ID.COLLAPSE_ALL_GROUPS]: () => this.setAllGroupsCollapsed(true),
      [ACTION_ID.EXPAND_ALL_GROUPS]: () => this.setAllGroupsCollapsed(false),
    };
  }

  private setTool(hand: boolean): void {
    this.view?.setHandTool(hand);
    this.toolbar?.setPressed(ACTION_ID.SELECT_TOOL, !hand);
    this.toolbar?.setPressed(ACTION_ID.HAND_TOOL, hand);
  }

  /** Comando semântico -> patch do núcleo -> `apply_patch`. `reveal` escolhe o que selecionar depois. */
  private edit(
    command: EditCommand,
    created?: (patch: TextPatch) => string | undefined,
    kind?: NodeKind,
    applied?: (patch: TextPatch) => void
  ): void {
    if (this.readOnly) return;
    this.queue.submit({
      command,
      after: (patch) => {
        const id = created?.(patch);
        if (id !== undefined && kind !== undefined) this.pendingReveal = { kind, id };
        applied?.(patch);
      },
    });
  }

  private groupSelection(): void {
    const tables = this.selectedIds(NODE_KIND.TABLE);
    if (tables.length > 0) this.edit(groupTables(tables));
  }

  private deleteSelection(): void {
    const scene = this.scene;
    const selected = this.selection?.all ?? [];
    if (!scene || selected.length === 0) return;
    const tables = this.selectedIds(NODE_KIND.TABLE);
    if (tables.length > 0) this.edit(deleteTables(tables));
    for (const id of this.selectedIds(NODE_KIND.ENUM)) this.edit(deleteEnum(id));
    for (const id of this.selectedIds(NODE_KIND.EDGE)) {
      const edge = scene.edges.find((e) => e.id === id);
      if (edge) this.edit(deleteRef({ fromTable: edge.fromTable, fromCol: edge.fromCol, toTable: edge.toTable, toCol: edge.toCol }));
    }
    for (const name of this.selectedIds(NODE_KIND.GROUP)) {
      const members = this.pipeline?.analysis?.schema.groups.find((g) => g.name === name)?.tables ?? [];
      if (members.length > 0) this.edit(ungroupTables(members));
    }
  }

  /** Auto-layout oficial do núcleo: só o sidecar muda (nenhum patch no DBML). */
  private relayout(): void {
    const source = this.snapshot?.source;
    if (source === undefined || !this.pipeline || !this.view || this.readOnly) return;
    const positions = this.pipeline.autoLayout(source, this.scene ? cardPositions(this.scene) : undefined);
    for (const key of Object.keys(positions)) this.pendingMoved.add(key);
    this.layoutData = withPositions(this.layoutData, positions);
    this.draw();
    this.view.fit();
    this.scheduleLayoutSave();
  }

  /** Só o sidecar muda (nenhum patch no DBML). */
  private toggleLineage(): void {
    this.layoutData = withShowLineage(this.layoutData, !readShowLineage(this.layoutData));
    this.draw();
    this.scheduleLayoutSave();
  }

  private cycleFocus(): void {
    this.focus.cycle(this.focusSeeds());
    if (this.scene && this.view) this.focus.apply(this.scene, this.view.renderer);
    this.toolbar?.setPressed(ACTION_ID.FOCUS_MODE, this.focus.active);
  }

  private zoomToSelection(): void {
    const scene = this.scene;
    if (!scene || !this.view) return;
    const rects = (this.selection?.all ?? []).map((n) => boundsOfNode(scene, n.kind, n.id)).filter((r): r is Rect => r !== undefined);
    const bounds = unionRects(rects);
    if (bounds) this.view.fitRect(bounds);
    else this.view.fit();
  }

  // --- área de transferência, seleção e menu de contexto --------------------------------------------

  /** DBML das tabelas selecionadas (`copy_tables` do núcleo); `undefined` sem tabelas selecionadas. */
  private copyText(): string | undefined {
    const source = this.snapshot?.source;
    const names = this.selectedIds(NODE_KIND.TABLE);
    if (source === undefined || names.length === 0) return undefined;
    return this.requireParser().copy_tables(source, names);
  }

  /** Há texto selecionado na página fora do canvas: copiar é do navegador, não do diagrama. */
  private foreignSelection(): boolean {
    const selection = this.root.ownerDocument.getSelection?.();
    if (!selection || selection.isCollapsed || selection.rangeCount === 0) return false;
    const inside = selection.anchorNode ? this.view?.element.contains?.(selection.anchorNode) : false;
    return !inside;
  }

  /** `copy`/`cut`/`paste` do DOM (atalhos do VS Code): nunca toma o evento de um campo de texto nem de texto selecionado. */
  private onClipboardEvent(type: (typeof CLIPBOARD_EVENTS)[number], e: ClipboardLike): void {
    if (isTypingTarget(e.target)) return;
    if (type === EVENT.PASTE) {
      if (this.readOnly) return;
      e.preventDefault();
      this.pasteText(e.clipboardData?.getData(CLIPBOARD_MIME) ?? '');
      return;
    }
    const cut = type === EVENT.CUT;
    if ((cut && this.readOnly) || this.foreignSelection() || !e.clipboardData) return;
    const text = this.copyText();
    if (text === undefined) return;
    e.clipboardData.setData(CLIPBOARD_MIME, text);
    e.preventDefault();
    // Recortar só exclui depois de a cópia ter saído.
    if (cut) this.edit(deleteTables(this.selectedIds(NODE_KIND.TABLE)));
  }

  /** Copiar/Recortar vindos da paleta ou do menu: o host escreve na área de transferência do sistema. */
  private copySelection(cut: boolean): void {
    if (cut && this.readOnly) return;
    const text = this.copyText();
    if (text === undefined) return;
    const names = this.selectedIds(NODE_KIND.TABLE);
    const id = --this.clipboardSeq;
    this.writeAcks.set(id, (ok) => {
      if (!ok) this.notify(NOTICE.CLIPBOARD_UNAVAILABLE);
      else if (cut) this.edit(deleteTables(names));
    });
    this.host.postMessage({ command: DIAGRAM_COMMAND.CLIPBOARD_WRITE, id, text });
  }

  private settleClipboardWrite(id: number, ok: boolean): void {
    const done = this.writeAcks.get(id);
    this.writeAcks.delete(id);
    done?.(ok);
  }

  /** Colar vindo da paleta ou do menu: pede o texto ao host e cola o que chegar. */
  private requestPaste(): void {
    if (this.readOnly) return;
    const id = --this.clipboardSeq;
    this.readReplies.set(id, (text) => this.pasteText(text));
    this.host.postMessage({ command: DIAGRAM_COMMAND.CLIPBOARD_READ, id });
  }

  private settleClipboardRead(id: number, text: string): void {
    const reply = this.readReplies.get(id);
    this.readReplies.delete(id);
    reply?.(text);
  }

  /** `paste_tables` do núcleo; sem tabela no texto avisa e não muda nada. */
  private pasteText(text: string): void {
    if (this.readOnly) return;
    if (text.trim() === '') {
      this.notify(NOTICE.PASTE_NO_TABLES);
      return;
    }
    this.submitCreatingTables(pasteTables(text), () => this.notify(NOTICE.PASTE_NO_TABLES));
  }

  private duplicateSelection(): void {
    const names = this.selectedIds(NODE_KIND.TABLE);
    if (names.length > 0) this.submitCreatingTables(duplicateTables(names));
  }

  /** Tabela nova numa área livre da parte visível (issue 251), e não onde o auto-layout a deixaria. */
  private placeNewTable(name: string | undefined): void {
    const scene = this.scene;
    const view = this.view;
    const parser = this.parser ?? this.win.DbModelingParser;
    if (!name || !scene || !view || !parser?.find_free_spot) return;
    const req = newTableSpotRequest(scene, view.viewport, view.viewSize, name);
    const at = parser.find_free_spot(req.card, req.obstacles, req.visible);
    this.layoutData = withPositions(this.layoutData, { [name]: { x: at.x, y: at.y } });
    this.pendingMoved.add(name);
    this.scheduleLayoutSave();
  }

  /** Comando que cria tabelas (colar/duplicar): ao confirmar, posiciona as novas e as seleciona. */
  private submitCreatingTables(command: EditCommand, onRejected?: () => void): void {
    if (this.readOnly) return;
    this.queue.submit({
      command,
      onError: onRejected ? () => onRejected() : undefined,
      after: (patch) => this.placeCreatedTables(patch.created_tables ?? []),
    });
  }

  /**
   * Cópia cuja origem existe no documento: posição da origem + `copy_offset` (x e y), que forma a cascata a
   * cada colar. As demais ficam sem posição salva e a colocação automática de tabela nova as acomoda.
   */
  private placeCreatedTables(created: ReadonlyArray<readonly [string, string]>): void {
    const scene = this.scene;
    if (!scene || created.length === 0) return;
    const origins = created.flatMap(([origin, name]) => {
      const table = scene.tables.find((t) => t.id === origin);
      return table ? [{ name, from: { x: table.x, y: table.y } }] : [];
    });
    if (origins.length > 0) {
      const taken = [...scene.tables, ...scene.enums].map((c) => ({ x: c.x, y: c.y }));
      const offset = this.requireParser().copy_offset(
        origins.map((o) => o.from),
        taken
      );
      const placed: Record<string, WorldPoint> = {};
      for (const { name, from } of origins) {
        placed[name] = { x: from.x + offset, y: from.y + offset };
        this.pendingMoved.add(name);
      }
      this.layoutData = withPositions(this.layoutData, placed);
      this.scheduleLayoutSave();
    }
    this.pendingSelection = created.map(([, name]) => ({ kind: NODE_KIND.TABLE, id: name }));
  }

  private selectAllTables(): void {
    const scene = this.scene;
    if (!scene || !this.selection) return;
    this.selection.set(scene.tables.map((t) => ({ kind: NODE_KIND.TABLE, id: t.id })));
  }

  private renameSelection(): void {
    const node = this.selection?.primary;
    if (node) this.startRename(node);
  }

  private ungroupSelection(): void {
    const tables = this.selectedIds(NODE_KIND.TABLE);
    if (tables.length > 0) this.edit(ungroupTables(tables));
  }

  /** Aviso curto e não modal no pé do canvas (`role=status`); some sozinho. */
  private notify(text: string): void {
    this.noticeEl?.remove();
    clearTimeout(this.noticeTimer);
    const el = this.root.ownerDocument.createElement(HTML_TAG.DIV);
    el.setAttribute(ATTR_CLASS, CLS.NOTICE);
    el.setAttribute(ATTR_ROLE, ROLE_STATUS);
    el.textContent = text;
    this.root.appendChild(el);
    this.noticeEl = el;
    this.noticeTimer = setTimeout(() => {
      el.remove();
      if (this.noticeEl === el) this.noticeEl = undefined;
    }, NOTICE.DURATION_MS);
  }

  /**
   * Botão direito: o VS Code monta o menu nativo a partir de `data-vscode-context` do elemento clicado.
   * Tabela fora da seleção a seleciona; dentro dela, a seleção múltipla fica. O atributo vai sempre no
   * `<svg>` (ancestral de qualquer alvo), então nunca sobra um contexto velho num elemento mais profundo.
   */
  private onContextMenu(e: MouseEvent): void {
    const view = this.view;
    const selection = this.selection;
    if (!view || !selection) return;
    const hit = hitNode(e.target);
    if (hit && !selection.has(hit)) selection.set([hit]);
    const tables = this.selectedIds(NODE_KIND.TABLE);
    const byKeyboard = e.button !== MOUSE_BUTTON_SECONDARY;
    const hitSection: Partial<Record<NodeKind, string>> = {
      [NODE_KIND.TABLE]: CONTEXT_MENU.SECTION.TABLE,
      [NODE_KIND.GROUP]: CONTEXT_MENU.SECTION.GROUP,
      [NODE_KIND.BLOCK]: CONTEXT_MENU.SECTION.BLOCK,
    };
    const section = hit
      ? (hitSection[hit.kind] ?? CONTEXT_MENU.SECTION.OTHER)
      : byKeyboard && tables.length > 0
        ? CONTEXT_MENU.SECTION.TABLE
        : CONTEXT_MENU.SECTION.CANVAS;
    const groups = this.pipeline?.analysis?.schema.groups ?? [];
    const context = {
      [CONTEXT_MENU.SECTION_KEY]: section,
      [CONTEXT_MENU.PREVENT_DEFAULT_KEY]: true,
      [CONTEXT_MENU.TABLE_COUNT_KEY]: tables.length,
      [CONTEXT_MENU.GROUPED_KEY]: groups.some((g) => g.tables.some((t) => tables.includes(t))),
      [CONTEXT_MENU.READ_ONLY_KEY]: this.readOnly,
      [CONTEXT_MENU.HAS_GROUPS_KEY]: groups.some((g) => g.tables.length > 0),
    };
    view.element.setAttribute(CONTEXT_MENU.ATTR, JSON.stringify(context));
  }

  // --- mover, alinhar e nível de detalhe ----------------------------------------------------------

  /** Grava as posições como o fim de um arrasto: sidecar (nunca o DBML), cartões parados incluídos. */
  private commitPositions(moved: Readonly<Record<string, WorldPoint>>): void {
    const scene = this.scene;
    if (!scene || this.readOnly) return;
    const current = cardPositions(scene);
    const changed = Object.entries(moved).filter(([key, p]) => current[key]?.x !== p.x || current[key]?.y !== p.y);
    if (changed.length === 0) return;
    this.pushLayoutStep();
    for (const [key] of changed) this.pendingMoved.add(key);
    this.layoutData = withPositions(this.layoutData, { ...current, ...Object.fromEntries(changed) });
    this.draw();
    this.scheduleLayoutSave();
  }

  private clearPositionHistory(): void {
    this.positionUndo = [];
    this.positionRedo = [];
  }

  /** Estado atual do layout que a pilha local de desfazer guarda. */
  private layoutStep(): LayoutStep | undefined {
    const scene = this.scene;
    return scene ? { positions: cardPositions(scene), collapsed: [...readCollapsedGroups(this.layoutData)] } : undefined;
  }

  /** Empilha o estado atual como um passo de desfazer (e descarta o refazer). */
  private pushLayoutStep(collapsedChanged?: string[]): void {
    const step = this.layoutStep();
    if (!step) return;
    if (collapsedChanged?.length) step.collapsedChanged = [...collapsedChanged];
    this.positionUndo.push(step);
    if (this.positionUndo.length > POSITION_UNDO_LIMIT) this.positionUndo.shift();
    this.positionRedo = [];
  }

  private undoPosition(): boolean {
    const current = this.layoutStep();
    if (!current || this.readOnly || this.positionUndo.length === 0) return false;
    const previous = this.positionUndo.pop()!;
    if (previous.collapsedChanged) current.collapsedChanged = [...previous.collapsedChanged];
    this.positionRedo.push(current);
    this.applyLayoutStep(previous);
    return true;
  }

  private redoPosition(): boolean {
    const current = this.layoutStep();
    if (!current || this.readOnly || this.positionRedo.length === 0) return false;
    const next = this.positionRedo.pop()!;
    if (next.collapsedChanged) current.collapsedChanged = [...next.collapsedChanged];
    this.positionUndo.push(current);
    this.applyLayoutStep(next);
    return true;
  }

  private applyLayoutStep(step: LayoutStep): void {
    for (const key of Object.keys(step.positions)) this.pendingMoved.add(key);
    this.layoutData = withPositions(this.layoutData, step.positions);
    const scope = this.collab ? (step.collapsedChanged ?? []) : undefined;
    this.layoutData = this.withCollapsedSet(this.layoutData, new Set(step.collapsed), scope);
    this.draw();
    this.scheduleLayoutSave();
  }

  /** Sidecar com exatamente `collapsed` recolhidos (preserva a cor e demais chaves); com `scope`, só mexe neles. */
  private withCollapsedSet(layout: unknown, collapsed: ReadonlySet<string>, scope?: readonly string[]): unknown {
    let next = layout;
    const current = readCollapsedGroups(layout);
    const keys = scope ?? [...new Set([...current, ...collapsed])];
    for (const name of keys) {
      if (current.has(name) !== collapsed.has(name)) next = withGroupCollapsed(next, name, collapsed.has(name));
    }
    return next;
  }

  /** Se exatamente uma tabela trocou de nome (ex.: pelo Properties ou texto), leva a chave de `detail` junto. */
  private carryRenamedDetail(prev: readonly string[], next: readonly string[]): boolean {
    const detail = readSidecarDetail(this.layoutData);
    if (Object.keys(detail.tables).length === 0) return false;
    const nextSet = new Set(next);
    const prevSet = new Set(prev);
    const removed = prev.filter((id) => !nextSet.has(id));
    const added = next.filter((id) => !prevSet.has(id));
    if (removed.length !== 1 || added.length !== 1 || !(removed[0] in detail.tables)) return false;
    this.carryDetail(removed[0], added[0]);
    return true;
  }

  /** Alt+seta (8) e Alt+Shift+seta (1): anda com as tabelas selecionadas. Relação ou grupo selecionados não se movem. */
  private nudge(direction: Direction, fine: boolean): void {
    const scene = this.scene;
    if (!scene || this.readOnly) return;
    const step = fine ? NUDGE.FINE : NUDGE.STEP;
    const moved: Record<string, WorldPoint> = {};
    for (const id of this.selectedIds(NODE_KIND.TABLE)) {
      const table = scene.tables.find((t) => t.id === id);
      if (table) moved[id] = { x: table.x + direction.x * step, y: table.y + direction.y * step };
    }
    // Bloco selecionado: as tabelas escondidas andam juntas (`translate_group`, D4).
    for (const group of this.selectedIds(NODE_KIND.BLOCK)) {
      const base = { ...cardPositions(scene), ...moved };
      const shifted = this.pipeline?.translateGroup(base, group, direction.x * step, direction.y * step) ?? base;
      for (const [key, p] of Object.entries(shifted)) if (base[key]?.x !== p.x || base[key]?.y !== p.y) moved[key] = p;
    }
    this.commitPositions(moved);
  }

  /** Alinhar (2+ tabelas) e distribuir (3+) pelo `arrange_cards` do núcleo. */
  private arrange(how: ArrangeHow): void {
    const scene = this.scene;
    if (!scene || this.readOnly) return;
    const tables = this.selectedIds(NODE_KIND.TABLE).flatMap((id) => scene.tables.filter((t) => t.id === id));
    if (tables.length < (isDistribute(how) ? DISTRIBUTE_MIN_TABLES : ARRANGE_MIN_TABLES)) return;
    const placed = this.requireParser().arrange_cards(
      tables.map(({ x, y, w, h }) => ({ x, y, w, h })),
      how
    );
    const moved: Record<string, WorldPoint> = {};
    tables.forEach((t, i) => (moved[t.id] = placed[i]));
    this.commitPositions(moved);
  }

  /**
   * Próximo nível de detalhe (todas as colunas, só chaves, só cabeçalho).
   * Com `all = true`, alterna o padrão do diagrama; com `all = false`, alterna a seleção
   * (seleção mista normaliza primeiro para `full`). Bloqueado para Viewer em sala ao vivo.
   */
  private toggleDetail(all: boolean): void {
    const scene = this.scene;
    if (!scene || this.readOnly) return;
    if (all && scene.tables.length === 0) return;
    const targets = all ? [] : this.selectedIds(NODE_KIND.TABLE);
    if (!all && targets.length === 0) return;
    const current = readSidecarDetail(this.layoutData);
    this.layoutData = withDetail(this.layoutData, cycleDetailConfig(current, targets));
    this.draw();
    this.scheduleLayoutSave();
  }

  /** Nomes dos grupos que a análise mais recente enxerga. */
  private currentGroupNames(): string[] {
    return (this.pipeline?.analysis?.schema.groups ?? []).map((g) => g.name);
  }

  /**
   * Grupos recolhidos que valem agora (estado de sessão): só os que o `.dbml` tem e que têm alguma
   * tabela. Entrada de grupo inexistente no sidecar é ignorada, mas preservada ao salvar.
   */
  collapsedGroups(): ReadonlySet<string> {
    const live = new Set((this.pipeline?.analysis?.schema.groups ?? []).filter((g) => g.tables.length > 0).map((g) => g.name));
    return new Set([...readCollapsedGroups(this.layoutData)].filter((name) => live.has(name)));
  }

  /**
   * Recolhe ou expande um grupo: só o sidecar muda (nunca o `.dbml`). Recolher grupo inexistente ou
   * vazio é ignorado; Viewer de sala não altera. Devolve `true` se o estado mudou.
   */
  setGroupCollapsed(name: string, collapsed: boolean): boolean {
    return this.editCollapsed([[name, collapsed]]);
  }

  /** Texto do recolhimento no idioma da página. */
  private get collapseText() {
    return groupCollapseText(this.root.ownerDocument.documentElement?.lang);
  }

  /**
   * Única porta de mudança do recolhimento pelo usuário: aplica `changes` (grupo, recolhido) como um
   * passo de desfazer, troca na seleção as tabelas recolhidas pelo bloco, redesenha e grava o sidecar.
   * Viewer de sala não altera; recolher grupo inexistente ou vazio é ignorado. `true` se algo mudou.
   */
  private editCollapsed(changes: ReadonlyArray<readonly [string, boolean]>): boolean {
    if (this.readOnly) return false;
    const live = new Map((this.pipeline?.analysis?.schema.groups ?? []).map((g) => [g.name, g.tables]));
    const raw = readCollapsedGroups(this.layoutData);
    const effective = changes.filter(([name, collapsed]) => raw.has(name) !== collapsed && (!collapsed || (live.get(name)?.length ?? 0) > 0));
    if (effective.length === 0) return false;
    this.pushLayoutStep(effective.map(([name]) => name));
    const collapsedNow = new Set(effective.filter(([, c]) => c).map(([name]) => name));
    const expandedNow = new Set(effective.filter(([, c]) => !c).map(([name]) => name));
    for (const [name, collapsed] of effective) this.layoutData = withGroupCollapsed(this.layoutData, name, collapsed);
    this.pendingSelection = this.selectionAfterCollapse(live, collapsedNow, expandedNow);
    this.draw();
    this.scheduleLayoutSave();
    return true;
  }

  /** Ao recolher, tabelas e molduras selecionadas do grupo dão lugar ao bloco; ao expandir, o bloco às tabelas. */
  private selectionAfterCollapse(
    members: ReadonlyMap<string, readonly string[]>,
    collapsed: ReadonlySet<string>,
    expanded: ReadonlySet<string>
  ): SelectedNode[] {
    const out: SelectedNode[] = [];
    const seen = new Set<string>();
    const push = (node: SelectedNode): void => {
      const key = `${node.kind}\u0000${node.id}`;
      if (seen.has(key)) return;
      seen.add(key);
      out.push(node);
    };
    for (const node of this.selection?.all ?? []) {
      const group =
        node.kind === NODE_KIND.TABLE
          ? [...collapsed].find((g) => members.get(g)?.includes(node.id))
          : node.kind === NODE_KIND.GROUP && collapsed.has(node.id)
            ? node.id
            : undefined;
      if (group !== undefined) push({ kind: NODE_KIND.BLOCK, id: group });
      else if (node.kind === NODE_KIND.BLOCK && expanded.has(node.id)) {
        for (const table of members.get(node.id) ?? []) push({ kind: NODE_KIND.TABLE, id: table });
      } else push(node);
    }
    return out;
  }

  /** Grupos que a seleção alcança: das tabelas, das molduras e dos blocos selecionados. */
  private selectionGroups(): string[] {
    const groups = this.pipeline?.analysis?.schema.groups ?? [];
    const out = new Set<string>([...this.selectedIds(NODE_KIND.GROUP), ...this.selectedIds(NODE_KIND.BLOCK)]);
    for (const table of this.selectedIds(NODE_KIND.TABLE)) {
      const group = groups.find((g) => g.tables.includes(table));
      if (group) out.add(group.name);
    }
    return [...out];
  }

  /** "Grupo: recolher/expandir" e os botões: cada grupo troca de estado, tudo num passo só. */
  private toggleGroups(names: readonly string[]): boolean {
    const raw = readCollapsedGroups(this.layoutData);
    return this.editCollapsed(names.map((name) => [name, !raw.has(name)] as const));
  }

  /** "Grupos: recolher todos" / "Grupos: expandir todos" (um passo). */
  private setAllGroupsCollapsed(collapsed: boolean): boolean {
    const names = (this.pipeline?.analysis?.schema.groups ?? []).map((g) => g.name);
    return this.editCollapsed(names.map((name) => [name, collapsed] as const));
  }

  /** `true` quando o alvo está no canvas (ou no fundo neutro), nunca num botão da barra ou campo fora do canvas. */
  private isCanvasTarget(target: EventTarget | null | undefined): boolean {
    if (!target) return true;
    const doc = this.root.ownerDocument;
    if (target === doc || target === doc.body || target === this.root) return true;
    return Boolean(this.view?.element.contains?.(target as Node));
  }

  /** Enter no canvas: expande os blocos selecionados e o bloco com o foco do teclado (Tab). */
  private expandSelectedBlocks(target?: EventTarget | null): boolean {
    if (!this.isCanvasTarget(this.root.ownerDocument.activeElement) || !this.isCanvasTarget(target)) return false;
    const focused = hitNode(this.root.ownerDocument.activeElement);
    const names = new Set(this.selectedIds(NODE_KIND.BLOCK));
    if (focused?.kind === NODE_KIND.BLOCK) names.add(focused.id);
    return this.editCollapsed([...names].map((name) => [name, false] as const));
  }

  /**
   * Tabela existente criada num grupo recolhido, ou movida para ele (texto ou Properties), expande o grupo,
   * como um passo de desfazer. Nomes que ainda não existem em `tables` e tabelas cujo grupo anterior sumiu
   * do texto (grupo renomeado) não contam. `true` se o sidecar mudou.
   */
  private reopenJoinedGroups(): boolean {
    const previous = this.groupMembers;
    const schema = this.pipeline?.analysis?.schema;
    const existingTables = new Set(
      (schema?.tables ?? []).map((t) => (t.schema ? `${t.schema}${QUALIFIER_SEPARATOR}${t.name}` : t.name))
    );
    const members = new Map<string, string>();
    for (const g of schema?.groups ?? []) {
      for (const t of g.tables) if (existingTables.has(t) && !members.has(t)) members.set(t, g.name);
    }
    this.groupMembers = members;
    if (!previous || this.readOnly) return false;
    const live = new Set(members.values());
    const collapsed = readCollapsedGroups(this.layoutData);
    const reopen = new Set<string>();
    for (const [table, group] of members) {
      const before = previous.get(table);
      if (before === group || !collapsed.has(group)) continue;
      if (before !== undefined && !live.has(before)) continue;
      reopen.add(group);
    }
    if (reopen.size === 0) return false;
    this.pushLayoutStep([...reopen]);
    for (const group of reopen) this.layoutData = withGroupCollapsed(this.layoutData, group, false);
    this.scheduleLayoutSave();
    return true;
  }

  /** Se exatamente um grupo trocou de nome (texto ou Properties), leva a entrada de `groups` junto. */
  private carryRenamedGroup(prev: readonly string[] | undefined, next: readonly string[]): boolean {
    if (!prev) return false;
    const nextSet = new Set(next);
    const prevSet = new Set(prev);
    const removed = prev.filter((name) => !nextSet.has(name));
    const added = next.filter((name) => !prevSet.has(name));
    if (removed.length !== 1 || added.length !== 1) return false;
    const carried = renameGroupKey(this.layoutData, removed[0], added[0]);
    if (carried === this.layoutData) return false;
    this.layoutData = carried;
    this.scheduleLayoutSave();
    return true;
  }

  private carryDetail(oldName: string, newName: string): void {
    this.layoutData = renameDetailKey(this.layoutData, oldName, newName);
    this.scheduleLayoutSave();
  }

  private showPlaceholder(text: string, role: string): void {
    const placeholder = this.root.ownerDocument.createElement(PLACEHOLDER_TAG);
    placeholder.setAttribute(ATTR_CLASS, DIAGRAM_PLACEHOLDER_CLASS);
    placeholder.setAttribute(ATTR_ROLE, role);
    placeholder.textContent = text;
    this.root.replaceChildren(placeholder);
    this.mounted = false;
  }
}

if (typeof document !== 'undefined' && typeof acquireVsCodeApi === 'function') {
  const root = document.getElementById(DIAGRAM_ROOT_ID);
  if (root) {
    installThemeTokens(document as unknown as ThemeDocument);
    new DiagramApp(root, acquireVsCodeApi(), window as unknown as DiagramWindow).start();
  }
}
