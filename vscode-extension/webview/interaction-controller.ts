import { DATA, EVENT, INTERACTION, NODE_KIND, POINTER_BUTTON, type NodeKind } from './constants.js';
import type { WorldPoint } from './scene-types.js';
import type { SelectedNode, SelectionController } from './selection.js';

/** Elemento que recebe os gestos (o `<svg>`). */
type GestureTarget = Pick<SVGElement, 'addEventListener' | 'setPointerCapture' | 'releasePointerCapture'>;

/** Um cartão com a posição (mundo) que o arrasto quer que ele tenha agora. */
export interface NodeMove {
  kind: NodeKind;
  id: string;
  x: number;
  y: number;
}

export interface InteractionHost {
  /** Zoom atual (px de tela por px de mundo). */
  zoom(): number;
  /** Mão ou espaço ativos: o gesto é pan, não seleção. */
  handActive(): boolean;
  /** Posição de mundo do cartão, se for um cartão (tabela ou enum). */
  position(node: SelectedNode): WorldPoint | undefined;
  /** Durante o arrasto (a cada movimento): mover cartões e re-rotear arestas. */
  onDragMove(moves: readonly NodeMove[]): void;
  /** Soltou depois de arrastar: gravar posições. */
  onDragEnd(moves: readonly NodeMove[]): void;
}

interface Origin {
  node: SelectedNode;
  from: WorldPoint;
}

interface Drag {
  pointerId: number;
  startX: number;
  startY: number;
  started: boolean;
  origins: Origin[];
  /** Clicar (sem arrastar) num item de uma seleção múltipla reduz a seleção a ele. */
  collapseTo?: SelectedNode;
  moves: NodeMove[];
}

const MOVABLE: readonly NodeKind[] = [NODE_KIND.TABLE, NODE_KIND.ENUM];

/** Sobe da origem do evento até o primeiro elemento que o diagrama desenhou (`data-kind`). */
export function hitNode(target: EventTarget | null): SelectedNode | undefined {
  for (let el = target as Partial<Element> | null; el; el = el.parentNode as Partial<Element> | null) {
    const kind = el.getAttribute?.(DATA.KIND);
    const id = el.getAttribute?.(DATA.NAME);
    if (kind && id !== null && id !== undefined) return { kind: kind as NodeKind, id };
  }
  return undefined;
}

/**
 * Clique seleciona (Shift alterna), clique no fundo limpa, arrastar move os cartões selecionados.
 * Só o botão primário sem Mão/espaço; pan fica com o `ViewportController`. Não escreve no DBML:
 * o chamador grava as posições no sidecar em `onDragEnd`.
 */
export class InteractionController {
  private drag: Drag | undefined;

  constructor(
    private readonly target: GestureTarget,
    private readonly selection: SelectionController,
    private readonly host: InteractionHost
  ) {
    target.addEventListener(EVENT.POINTER_DOWN, (e) => this.onDown(e as PointerEvent));
    target.addEventListener(EVENT.POINTER_MOVE, (e) => this.onMove(e as PointerEvent));
    target.addEventListener(EVENT.POINTER_UP, (e) => this.onUp(e as PointerEvent));
    target.addEventListener(EVENT.POINTER_CANCEL, (e) => this.onUp(e as PointerEvent));
  }

  private onDown(e: PointerEvent): void {
    if (e.button !== POINTER_BUTTON.PRIMARY || this.host.handActive()) return;
    const hit = hitNode(e.target);
    if (!hit) {
      if (!e.shiftKey) this.selection.clear();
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
    this.drag = { pointerId: e.pointerId, startX: e.clientX, startY: e.clientY, started: false, origins, moves: [], ...(wasInMulti ? { collapseTo: hit } : {}) };
    this.target.setPointerCapture(e.pointerId);
  }

  private onMove(e: PointerEvent): void {
    const drag = this.drag;
    if (!drag || drag.pointerId !== e.pointerId) return;
    const dx = e.clientX - drag.startX;
    const dy = e.clientY - drag.startY;
    if (!drag.started && Math.hypot(dx, dy) < INTERACTION.DRAG_THRESHOLD_PX) return;
    drag.started = true;
    const zoom = this.host.zoom();
    drag.moves = drag.origins.map(({ node, from }) => ({
      kind: node.kind,
      id: node.id,
      x: from.x + dx / zoom,
      y: from.y + dy / zoom,
    }));
    this.host.onDragMove(drag.moves);
  }

  private onUp(e: PointerEvent): void {
    const drag = this.drag;
    if (!drag || drag.pointerId !== e.pointerId) return;
    this.drag = undefined;
    this.target.releasePointerCapture(e.pointerId);
    if (drag.started) this.host.onDragEnd(drag.moves);
    else if (drag.collapseTo) this.selection.set([drag.collapseTo]);
  }
}
