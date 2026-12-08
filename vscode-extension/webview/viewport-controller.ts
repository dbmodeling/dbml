import { CLS, EVENT, KEY_SPACE, POINTER_BUTTON, VIEW } from './constants.js';
import type { Viewport } from './viewport.js';

/** Elemento que recebe os gestos (o `<svg>`). */
type GestureTarget = Pick<
  SVGElement,
  'addEventListener' | 'classList' | 'getBoundingClientRect' | 'setPointerCapture' | 'releasePointerCapture'
>;
type KeyTarget = Pick<Window, 'addEventListener'>;

const EDITABLE_TAGS: readonly string[] = ['INPUT', 'TEXTAREA', 'SELECT'];
/** Elementos em que a barra de espaço significa "ativar" (botões da barra), não "mão". */
const SPACE_ACTIVATED_TAGS: readonly string[] = [...EDITABLE_TAGS, 'BUTTON'];

const hasTag = (target: EventTarget | null, tags: readonly string[]): boolean => {
  const el = target as Partial<HTMLElement> | null;
  return Boolean(el && (el.isContentEditable || (el.tagName && tags.includes(el.tagName))));
};

/** Campo de texto: atalhos de canvas não valem enquanto o usuário digita. */
export const isTypingTarget = (target: EventTarget | null): boolean => hasTag(target, EDITABLE_TAGS);

/**
 * Pan e zoom por gestos: roda (pan), Ctrl/Meta+roda e pinça (zoom no cursor), arrastar com a
 * Mão, com espaço ou com o botão do meio. Altera o `Viewport` e avisa por `onChange`; não desenha.
 * Seleção e arrasto de cartões são de outro componente (ticket 06): o botão primário só vira pan
 * quando a Mão está ativa.
 */
export class ViewportController {
  private hand = false;
  private space = false;
  private drag: { pointerId: number; x: number; y: number } | undefined;

  constructor(
    private readonly target: GestureTarget,
    win: KeyTarget,
    private readonly viewport: Viewport,
    private readonly onChange: () => void
  ) {
    target.addEventListener(EVENT.WHEEL, (e) => this.onWheel(e as WheelEvent), { passive: false });
    target.addEventListener(EVENT.POINTER_DOWN, (e) => this.onPointerDown(e as PointerEvent));
    target.addEventListener(EVENT.POINTER_MOVE, (e) => this.onPointerMove(e as PointerEvent));
    target.addEventListener(EVENT.POINTER_UP, (e) => this.endDrag(e as PointerEvent));
    target.addEventListener(EVENT.POINTER_CANCEL, (e) => this.endDrag(e as PointerEvent));
    win.addEventListener(EVENT.KEY_DOWN, (e) => this.onKeyDown(e as KeyboardEvent));
    win.addEventListener(EVENT.KEY_UP, (e) => this.onKeyUp(e as KeyboardEvent));
    win.addEventListener(EVENT.BLUR, () => this.setSpace(false));
  }

  /** Ferramenta Mão da toolbar (ticket 06). */
  setHandTool(active: boolean): void {
    this.hand = active;
    this.refreshCursor();
  }

  get handActive(): boolean {
    return this.hand || this.space;
  }

  private refreshCursor(): void {
    this.target.classList.toggle(CLS.SVG_HAND, this.handActive);
  }

  private setSpace(held: boolean): void {
    if (this.space === held) return;
    this.space = held;
    this.refreshCursor();
  }

  private onKeyDown(e: KeyboardEvent): void {
    if (e.key !== KEY_SPACE || hasTag(e.target, SPACE_ACTIVATED_TAGS)) return;
    e.preventDefault();
    this.setSpace(true);
  }

  private onKeyUp(e: KeyboardEvent): void {
    if (e.key === KEY_SPACE) this.setSpace(false);
  }

  private onWheel(e: WheelEvent): void {
    e.preventDefault();
    if (e.ctrlKey || e.metaKey) {
      const rect = this.target.getBoundingClientRect();
      const gain = Math.abs(e.deltaY) < VIEW.PINCH_DELTA_THRESHOLD && e.deltaMode === 0 ? VIEW.PINCH_ZOOM_GAIN : VIEW.WHEEL_ZOOM_GAIN;
      this.viewport.zoomAt({ x: e.clientX - rect.left, y: e.clientY - rect.top }, Math.exp(-e.deltaY * gain));
    } else if (e.shiftKey && e.deltaX === 0) {
      this.viewport.panBy(-e.deltaY, 0);
    } else {
      this.viewport.panBy(-e.deltaX, -e.deltaY);
    }
    this.onChange();
  }

  private onPointerDown(e: PointerEvent): void {
    const wantsPan = e.button === POINTER_BUTTON.MIDDLE || (e.button === POINTER_BUTTON.PRIMARY && this.handActive);
    if (!wantsPan) return;
    e.preventDefault();
    this.drag = { pointerId: e.pointerId, x: e.clientX, y: e.clientY };
    this.target.setPointerCapture(e.pointerId);
    this.target.classList.add(CLS.SVG_PANNING);
  }

  private onPointerMove(e: PointerEvent): void {
    if (!this.drag || this.drag.pointerId !== e.pointerId) return;
    this.viewport.panBy(e.clientX - this.drag.x, e.clientY - this.drag.y);
    this.drag.x = e.clientX;
    this.drag.y = e.clientY;
    this.onChange();
  }

  private endDrag(e: PointerEvent): void {
    if (!this.drag || this.drag.pointerId !== e.pointerId) return;
    this.target.releasePointerCapture(e.pointerId);
    this.drag = undefined;
    this.target.classList.remove(CLS.SVG_PANNING);
  }
}
