import { CLS, DATA, EVENT, INTERACTION, NODE_KIND, POINTER_BUTTON, type NodeKind } from './constants.js';
import type { LinkTarget } from './scene-renderer.js';
import type { Rect, WorldPoint } from './scene-types.js';
import type { SelectedNode, SelectionController } from './selection.js';

/** Elemento que recebe os gestos (o `<svg>`). */
type GestureTarget = Pick<SVGElement, 'addEventListener' | 'classList' | 'setPointerCapture' | 'releasePointerCapture'>;

/** Um cartão com a posição (mundo) que o arrasto quer que ele tenha agora. */
export interface NodeMove {
  kind: NodeKind;
  id: string;
  x: number;
  y: number;
}

/** Coluna de origem de uma relação em arraste. */
export interface ColumnRef {
  table: string;
  column: string;
}

export interface InteractionHost {
  /** Zoom atual (px de tela por px de mundo). */
  zoom(): number;
  /** Mão ou espaço ativos: o gesto é pan, não seleção. */
  handActive(): boolean;
  /** Posição de mundo do cartão, se for um cartão (tabela ou enum). */
  position(node: SelectedNode): WorldPoint | undefined;
  /** Durante o arrasto (a cada movimento): mover cartões e re-rotear arestas. */
  onDragMove(moves: readonly NodeMove[], altBypass?: boolean): void;
  /** Soltou depois de arrastar: gravar posições. */
  onDragEnd(moves: readonly NodeMove[], altBypass?: boolean): void;
  /** Ponto de tela (`clientX/Y`) -> mundo. */
  toWorld(clientX: number, clientY: number): WorldPoint;
  /** Alvo válido de uma relação que sai de `from` com o cursor em `at` (outra tabela). */
  linkTarget(from: ColumnRef, at: WorldPoint): LinkTarget | undefined;
  /** Relação em arraste: desenhar a linha-fantasma e destacar o alvo. */
  onLinkMove(from: ColumnRef, at: WorldPoint, target: LinkTarget | undefined): void;
  /** Soltou sobre um alvo válido: criar a relação. */
  onLink(from: ColumnRef, target: LinkTarget): void;
  /** Retângulo de seleção (mundo) a desenhar. */
  onMarquee(rect: Rect): void;
  /** Cartões (tabelas e enums) que o retângulo toca. */
  marqueeHits(rect: Rect): SelectedNode[];
  /** Fim (ou cancelamento) de relação/retângulo: apagar linha, retângulo e destaque. */
  clearOverlay(): void;
  /** Botão "+" do cartão. */
  onAddColumn(table: string): void;
  /** Duplo clique num cartão. */
  onRename(node: SelectedNode): void;
  /** Botão de recolher/expandir na etiqueta do grupo ou no bloco. */
  onToggleGroup?(group: string): void;
  /** Duplo clique num bloco de grupo recolhido: expandir. */
  onExpandBlock?(group: string): void;
  /** Soltou uma relação fora de um alvo válido (o host pode explicar por quê). */
  onLinkMiss?(from: ColumnRef, at: WorldPoint): void;
}

interface Origin {
  node: SelectedNode;
  from: WorldPoint;
}

interface CardsDrag {
  kind: 'cards';
  pointerId: number;
  startX: number;
  startY: number;
  started: boolean;
  origins: Origin[];
  /** Clicar (sem arrastar) num item de uma seleção múltipla reduz a seleção a ele. */
  collapseTo?: SelectedNode;
  moves: NodeMove[];
}

interface LinkDrag {
  kind: 'link';
  pointerId: number;
  from: ColumnRef;
}

interface MarqueeDrag {
  kind: 'marquee';
  pointerId: number;
  startX: number;
  startY: number;
  started: boolean;
  start: WorldPoint;
  /** Seleção que o retângulo soma (Shift) ou nada. */
  base: SelectedNode[];
}

type Gesture = CardsDrag | LinkDrag | MarqueeDrag;

/** Arrastáveis: cartões e o bloco do grupo recolhido (que leva as tabelas escondidas junto). */
const MOVABLE: readonly NodeKind[] = [NODE_KIND.TABLE, NODE_KIND.ENUM, NODE_KIND.BLOCK];

type Walkable = Partial<Element> | null;
const parentOf = (el: Walkable): Walkable => (el?.parentNode as Walkable) ?? null;

/** Sobe da origem do evento até o primeiro elemento que o diagrama desenhou (`data-kind`). */
export function hitNode(target: EventTarget | null): SelectedNode | undefined {
  for (let el = target as Walkable; el; el = parentOf(el)) {
    const kind = el.getAttribute?.(DATA.KIND);
    const id = el.getAttribute?.(DATA.NAME);
    if (kind && id !== null && id !== undefined) return { kind: kind as NodeKind, id };
  }
  return undefined;
}

/** Primeiro ancestral (inclusive) com o atributo `attr`. */
function closestAttr(target: EventTarget | null, attr: string): string | undefined {
  for (let el = target as Walkable; el; el = parentOf(el)) {
    const value = el.getAttribute?.(attr);
    if (value !== null && value !== undefined) return value;
  }
  return undefined;
}

/** Alça de coluna sob o ponteiro: a coluna da linha e a tabela do cartão. */
export function hitPort(target: EventTarget | null): ColumnRef | undefined {
  if ((target as Walkable)?.getAttribute?.(DATA.PORT) == null) return undefined;
  const column = closestAttr(target, DATA.COLUMN);
  const card = hitNode(target);
  return column !== undefined && card?.kind === NODE_KIND.TABLE ? { table: card.id, column } : undefined;
}

const sameNode = (a: SelectedNode, b: SelectedNode): boolean => a.kind === b.kind && a.id === b.id;

/**
 * Gestos do botão primário (sem Mão/espaço; pan fica com o `ViewportController`): clique seleciona
 * (Shift alterna); arrastar um cartão move os selecionados; arrastar no fundo faz o retângulo de
 * seleção; arrastar da alça de uma coluna cria relação; "+" adiciona coluna; duplo clique renomeia.
 * Não escreve no DBML: o host decide (patch do núcleo ou sidecar).
 */
export class InteractionController {
  private gesture: Gesture | undefined;

  constructor(
    private readonly target: GestureTarget,
    private readonly selection: SelectionController,
    private readonly host: InteractionHost
  ) {
    target.addEventListener(EVENT.POINTER_DOWN, (e) => this.onDown(e as PointerEvent));
    target.addEventListener(EVENT.POINTER_MOVE, (e) => this.onMove(e as PointerEvent));
    target.addEventListener(EVENT.POINTER_UP, (e) => this.onUp(e as PointerEvent));
    target.addEventListener(EVENT.POINTER_CANCEL, (e) => this.onPointerCancel(e as PointerEvent));
    target.addEventListener(EVENT.DBLCLICK, (e) => this.onDoubleClick(e as MouseEvent));
  }

  /** Esc: cancela a relação ou o retângulo em curso. `false` se não havia nada para cancelar. */
  cancel(): boolean {
    const gesture = this.gesture;
    if (!gesture || gesture.kind === 'cards') return false;
    this.finish(gesture);
    return true;
  }

  /** O navegador tirou o ponteiro: arrasto de cartões grava o que já moveu; o resto é descartado. */
  private onPointerCancel(e: PointerEvent): void {
    const gesture = this.gesture;
    if (!gesture || gesture.pointerId !== e.pointerId) return;
    if (gesture.kind === 'cards') this.onUp(e);
    else this.finish(gesture);
  }

  /**
   * Um novo `pointerdown` com um gesto ainda aberto (segundo dedo, `pointerup` perdido) encerra o anterior
   * como um cancelamento do navegador: arrasto de cartões grava o que já moveu, o resto é descartado.
   */
  private abandonGesture(): void {
    const gesture = this.gesture;
    if (!gesture) return;
    if (gesture.kind === 'cards' && gesture.started) this.host.onDragEnd(gesture.moves);
    this.finish(gesture);
  }

  private onDown(e: PointerEvent): void {
    if (e.button !== POINTER_BUTTON.PRIMARY || this.host.handActive()) return;
    this.abandonGesture();
    const toggle = closestAttr(e.target, DATA.GROUP_TOGGLE);
    if (toggle !== undefined) {
      this.host.onToggleGroup?.(toggle);
      return;
    }
    const addColumn = closestAttr(e.target, DATA.ADD_COLUMN);
    if (addColumn !== undefined) {
      this.host.onAddColumn(addColumn);
      return;
    }
    const port = hitPort(e.target);
    if (port) {
      this.begin({ kind: 'link', pointerId: e.pointerId, from: port });
      this.target.classList.add(CLS.SVG_LINKING);
      return;
    }
    const hit = hitNode(e.target);
    if (!hit) {
      const base = e.shiftKey ? [...this.selection.all] : [];
      if (!e.shiftKey) this.selection.clear();
      const start = this.host.toWorld(e.clientX, e.clientY);
      this.begin({ kind: 'marquee', pointerId: e.pointerId, startX: e.clientX, startY: e.clientY, started: false, start, base });
      return;
    }
    if (e.shiftKey) {
      this.selection.toggle(hit);
      return;
    }
    const wasInMulti = this.selection.has(hit) && this.selection.all.length > 1;
    if (!this.selection.has(hit)) this.selection.set([hit]);
    if (!MOVABLE.includes(hit.kind)) return;

    const origins: Origin[] = [];
    for (const node of this.selection.all) {
      const from = MOVABLE.includes(node.kind) ? this.host.position(node) : undefined;
      if (from) origins.push({ node, from });
    }
    this.begin({
      kind: 'cards',
      pointerId: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      started: false,
      origins,
      moves: [],
      ...(wasInMulti ? { collapseTo: hit } : {}),
    });
  }

  private begin(gesture: Gesture): void {
    this.gesture = gesture;
    this.target.setPointerCapture(gesture.pointerId);
  }

  /** Encerra o gesto: solta o ponteiro e apaga o que estava desenhado por cima. */
  private finish(gesture: Gesture): void {
    this.gesture = undefined;
    this.target.releasePointerCapture(gesture.pointerId);
    this.target.classList.remove(CLS.SVG_LINKING);
    this.host.clearOverlay();
  }

  private onMove(e: PointerEvent): void {
    const gesture = this.gesture;
    if (!gesture || gesture.pointerId !== e.pointerId) return;
    if (gesture.kind === 'link') {
      const at = this.host.toWorld(e.clientX, e.clientY);
      this.host.onLinkMove(gesture.from, at, this.host.linkTarget(gesture.from, at));
      return;
    }
    const dx = e.clientX - gesture.startX;
    const dy = e.clientY - gesture.startY;
    if (!gesture.started && Math.hypot(dx, dy) < INTERACTION.DRAG_THRESHOLD_PX) return;
    gesture.started = true;
    if (gesture.kind === 'marquee') {
      this.host.onMarquee(this.marqueeRect(gesture, e));
      return;
    }
    const zoom = this.host.zoom();
    gesture.moves = gesture.origins.map(({ node, from }) => ({
      kind: node.kind,
      id: node.id,
      x: from.x + dx / zoom,
      y: from.y + dy / zoom,
    }));
    this.host.onDragMove(gesture.moves, e.altKey);
  }

  private onUp(e: PointerEvent): void {
    const gesture = this.gesture;
    if (!gesture || gesture.pointerId !== e.pointerId) return;
    this.finish(gesture);
    switch (gesture.kind) {
      case 'link': {
        const at = this.host.toWorld(e.clientX, e.clientY);
        const target = this.host.linkTarget(gesture.from, at);
        if (target) this.host.onLink(gesture.from, target);
        else this.host.onLinkMiss?.(gesture.from, at);
        break;
      }
      case 'marquee': {
        if (!gesture.started) break;
        const hits = this.host.marqueeHits(this.marqueeRect(gesture, e));
        this.selection.set([...gesture.base, ...hits.filter((h) => !gesture.base.some((b) => sameNode(b, h)))]);
        break;
      }
      case 'cards':
        if (gesture.started) this.host.onDragEnd(gesture.moves, e.altKey);
        else if (gesture.collapseTo) this.selection.set([gesture.collapseTo]);
        break;
    }
  }

  private marqueeRect(gesture: MarqueeDrag, e: PointerEvent): Rect {
    const now = this.host.toWorld(e.clientX, e.clientY);
    const x = Math.min(gesture.start.x, now.x);
    const y = Math.min(gesture.start.y, now.y);
    return { x, y, w: Math.abs(now.x - gesture.start.x), h: Math.abs(now.y - gesture.start.y) };
  }

  private onDoubleClick(e: MouseEvent): void {
    if (this.host.handActive()) return;
    // O "+" e a alça de coluna têm gesto próprio (adicionar coluna, criar relação), não renomeiam o cartão.
    if (closestAttr(e.target, DATA.ADD_COLUMN) !== undefined || closestAttr(e.target, DATA.PORT) !== undefined) return;
    if (closestAttr(e.target, DATA.GROUP_TOGGLE) !== undefined) return;
    const hit = hitNode(e.target);
    if (hit?.kind === NODE_KIND.BLOCK) this.host.onExpandBlock?.(hit.id);
    else if (hit && MOVABLE.includes(hit.kind)) this.host.onRename(hit);
  }
}
