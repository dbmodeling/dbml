/**
 * Presença dos outros participantes da sala ao vivo (ADR 0013): cursores com LERP e pílula de nome,
 * halo de 2 px nas tabelas que eles selecionam/arrastam e o modo Seguir. A lógica é pura (testável
 * sem DOM); `PresenceOverlay` só desenha o quadro numa camada HTML por cima do `<svg>`.
 */
import type { CollabPeerView } from '../shared/protocol.js';
import { ATTR_CLASS, COLLAB_ARROW_CLIP, COLLAB_CLS, COLLAB_DRAW, COLLAB_ELLIPSIS, HTML_TAG } from './constants.js';
import type { Rect, WorldPoint } from './scene-types.js';
import { Viewport } from './viewport.js';

export interface ScreenCursor {
  id: string;
  name: string;
  color: string;
  x: number;
  y: number;
}

export interface ScreenHalo extends Rect {
  id: string;
  name: string;
  color: string;
}

export interface PresenceFrame {
  cursors: ScreenCursor[];
  halos: ScreenHalo[];
}

export function truncateName(name: string): string {
  return name.length > COLLAB_DRAW.NAME_MAX_CHARS ? name.slice(0, COLLAB_DRAW.NAME_MAX_CHARS) + COLLAB_ELLIPSIS : name;
}

/** Suaviza o movimento dos cursores remotos (LERP em coordenadas de mundo). */
export class CursorSmoother {
  private readonly current = new Map<string, WorldPoint>();

  get(id: string): WorldPoint | undefined {
    return this.current.get(id);
  }

  /** Um quadro: aproxima cada cursor do alvo. Devolve `true` quando todos já chegaram. */
  step(targets: ReadonlyMap<string, WorldPoint>, factor: number): boolean {
    for (const id of [...this.current.keys()]) if (!targets.has(id)) this.current.delete(id);
    let settled = true;
    for (const [id, target] of targets) {
      const cur = this.current.get(id);
      if (!cur) {
        // Primeira aparição: nasce no alvo (não "voa" da origem).
        this.current.set(id, { ...target });
        continue;
      }
      const x = cur.x + (target.x - cur.x) * factor;
      const y = cur.y + (target.y - cur.y) * factor;
      if (Math.hypot(target.x - x, target.y - y) < COLLAB_DRAW.LERP_EPSILON) {
        this.current.set(id, { ...target });
      } else {
        this.current.set(id, { x, y });
        settled = false;
      }
    }
    return settled;
  }
}

/**
 * Quadro de presença em px de tela. `cursorAt` devolve a posição suavizada (ou `undefined` para usar
 * o alvo); `boundsOf` devolve o retângulo de mundo de uma tabela desenhada.
 */
export function presenceFrame(
  peers: readonly CollabPeerView[],
  cursorAt: (id: string) => WorldPoint | undefined,
  viewport: Viewport,
  boundsOf: (table: string) => Rect | undefined
): PresenceFrame {
  const cursors: ScreenCursor[] = [];
  const halos: ScreenHalo[] = [];
  const gap = COLLAB_DRAW.HALO_GAP;
  for (const peer of peers) {
    const name = truncateName(peer.name);
    if (peer.cursor) {
      const screen = viewport.worldToScreen(cursorAt(peer.id) ?? peer.cursor);
      cursors.push({ id: peer.id, name, color: peer.color, x: screen.x, y: screen.y });
    }
    const tableName = peer.dragging ?? peer.selected;
    const bounds = tableName ? boundsOf(tableName) : undefined;
    if (bounds) {
      const topLeft = viewport.worldToScreen(bounds);
      halos.push({
        id: peer.id,
        name,
        color: peer.color,
        x: topLeft.x - gap,
        y: topLeft.y - gap,
        w: bounds.w * viewport.zoom + 2 * gap,
        h: bounds.h * viewport.zoom + 2 * gap,
      });
    }
  }
  return { cursors, halos };
}

/** Viewport do participante seguido, se ele publicou um. */
export function followViewport(following: string | null, peers: readonly CollabPeerView[]): Viewport | undefined {
  if (!following) return undefined;
  const vp = peers.find((p) => p.id === following)?.viewport;
  return vp ? new Viewport({ zoom: vp.zoom, panX: vp.pan_x, panY: vp.pan_y }) : undefined;
}

const px = (n: number): string => `${n}px`;

/** O que a camada usa do `Document` (o teste usa um DOM mínimo). */
type OverlayDocument = Pick<Document, 'createElement'>;

/** Estilo da camada (cores do tema `--vscode-*`; cor de cada participante vem do protocolo). */
export const PRESENCE_STYLESHEET: string = [
  `.${COLLAB_CLS.LAYER} { position: absolute; inset: 0; overflow: hidden; pointer-events: none; z-index: ${COLLAB_DRAW.LAYER_Z};` +
    ' font-family: var(--vscode-font-family); }',
  `.${COLLAB_CLS.CURSOR} { position: absolute; left: 0; top: 0; will-change: transform; }`,
  `.${COLLAB_CLS.CURSOR_ARROW} { width: ${px(COLLAB_DRAW.ARROW_W)}; height: ${px(COLLAB_DRAW.ARROW_H)}; clip-path: ${COLLAB_ARROW_CLIP}; }`,
  `.${COLLAB_CLS.CURSOR_NAME}, .${COLLAB_CLS.HALO_TAG} { position: absolute; white-space: nowrap; color: ${COLLAB_DRAW.PILL_FG};` +
    ` font-size: ${px(COLLAB_DRAW.PILL_FONT)}; padding: ${px(COLLAB_DRAW.PILL_PAD_Y)} ${px(COLLAB_DRAW.PILL_PAD_X)}; border-radius: ${px(COLLAB_DRAW.PILL_RADIUS)}; }`,
  `.${COLLAB_CLS.CURSOR_NAME} { left: ${px(COLLAB_DRAW.NAME_OFFSET_X)}; top: ${px(COLLAB_DRAW.NAME_OFFSET_Y)}; }`,
  `.${COLLAB_CLS.HALO} { position: absolute; box-sizing: border-box; border: ${px(COLLAB_DRAW.HALO_W)} solid; border-radius: ${px(COLLAB_DRAW.HALO_RADIUS)}; }`,
  `.${COLLAB_CLS.HALO_TAG} { left: 0; bottom: 100%; }`,
  `.${COLLAB_CLS.BADGE} { position: absolute; left: ${px(COLLAB_DRAW.BADGE_OFFSET)}; bottom: ${px(COLLAB_DRAW.BADGE_OFFSET)};` +
    ` padding: ${px(COLLAB_DRAW.PILL_PAD_Y)} ${px(COLLAB_DRAW.PILL_PAD_X)}; border-radius: ${px(COLLAB_DRAW.PILL_RADIUS)};` +
    ` font-size: ${px(COLLAB_DRAW.PILL_FONT)}; background: var(--vscode-badge-background); color: var(--vscode-badge-foreground); }`,
].join('\n');

/** Camada HTML (sem eventos de ponteiro) onde cursores, halos e o selo de estado são desenhados. */
export class PresenceOverlay {
  readonly element: HTMLElement;

  constructor(private readonly doc: OverlayDocument) {
    this.element = this.create(HTML_TAG.DIV, COLLAB_CLS.LAYER);
  }

  /** Redesenha o quadro inteiro (poucos participantes: recriar é mais simples que reconciliar). */
  render(frame: PresenceFrame, badge: string | null): void {
    const style = this.create(HTML_TAG.STYLE);
    style.textContent = PRESENCE_STYLESHEET;
    const nodes: HTMLElement[] = [style];
    for (const halo of frame.halos) {
      const el = this.create(HTML_TAG.DIV, COLLAB_CLS.HALO);
      Object.assign(el.style, { left: px(halo.x), top: px(halo.y), width: px(halo.w), height: px(halo.h), borderColor: halo.color });
      const tag = this.create(HTML_TAG.SPAN, COLLAB_CLS.HALO_TAG);
      tag.textContent = halo.name;
      tag.style.background = halo.color;
      el.append(tag);
      nodes.push(el);
    }
    for (const cursor of frame.cursors) {
      const el = this.create(HTML_TAG.DIV, COLLAB_CLS.CURSOR);
      el.style.transform = `translate(${px(cursor.x)}, ${px(cursor.y)})`;
      const arrow = this.create(HTML_TAG.DIV, COLLAB_CLS.CURSOR_ARROW);
      arrow.style.background = cursor.color;
      const name = this.create(HTML_TAG.SPAN, COLLAB_CLS.CURSOR_NAME);
      name.textContent = cursor.name;
      name.style.background = cursor.color;
      el.append(arrow, name);
      nodes.push(el);
    }
    if (badge) {
      const el = this.create(HTML_TAG.DIV, COLLAB_CLS.BADGE);
      el.textContent = badge;
      nodes.push(el);
    }
    this.element.replaceChildren(...nodes);
  }

  clear(): void {
    this.element.replaceChildren();
  }

  private create(tag: string, cls?: string): HTMLElement {
    const el = this.doc.createElement(tag);
    if (cls) el.setAttribute(ATTR_CLASS, cls);
    return el;
  }
}
