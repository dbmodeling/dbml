import { SIDECAR, VIEW } from './constants.js';
import type { Rect, Size, WorldPoint } from './scene-types.js';

export interface ViewportInit {
  zoom?: number;
  panX?: number;
  panY?: number;
}

/** Forma do viewport no sidecar (`<schema>.dbml.layout.json`). */
export interface ViewportLayout {
  [SIDECAR.ZOOM]: number;
  [SIDECAR.PAN_X]: number;
  [SIDECAR.PAN_Y]: number;
}

const clampZoom = (zoom: number): number => Math.min(VIEW.ZOOM_MAX, Math.max(VIEW.ZOOM_MIN, zoom));
const isFiniteNumber = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);

/** Interseção de retângulos (bordas que se tocam contam como interseção). */
export function rectsIntersect(a: Rect, b: Rect): boolean {
  return a.x <= b.x + b.w && b.x <= a.x + a.w && a.y <= b.y + b.h && b.y <= a.y + a.h;
}

/** Menor retângulo que contém todos; `undefined` para lista vazia. */
export function unionRects(rects: readonly Rect[]): Rect | undefined {
  if (rects.length === 0) return undefined;
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  for (const r of rects) {
    minX = Math.min(minX, r.x);
    minY = Math.min(minY, r.y);
    maxX = Math.max(maxX, r.x + r.w);
    maxY = Math.max(maxY, r.y + r.h);
  }
  return { x: minX, y: minY, w: maxX - minX, h: maxY - minY };
}

/**
 * Câmera 2D: tela = mundo * zoom + pan. Pura (sem DOM) para ser testada e reaproveitada
 * pelo culling e pela persistência.
 */
export class Viewport {
  zoom: number;
  panX: number;
  panY: number;

  constructor({ zoom = 1, panX = 0, panY = 0 }: ViewportInit = {}) {
    this.zoom = clampZoom(zoom);
    this.panX = panX;
    this.panY = panY;
  }

  worldToScreen(p: WorldPoint): WorldPoint {
    return { x: p.x * this.zoom + this.panX, y: p.y * this.zoom + this.panY };
  }

  screenToWorld(p: WorldPoint): WorldPoint {
    return { x: (p.x - this.panX) / this.zoom, y: (p.y - this.panY) / this.zoom };
  }

  panBy(dx: number, dy: number): void {
    this.panX += dx;
    this.panY += dy;
  }

  /** Multiplica o zoom por `factor` mantendo fixo o ponto de tela `at`. */
  zoomAt(at: WorldPoint, factor: number): void {
    this.setZoomAt(at, this.zoom * factor);
  }

  /** Define o zoom absoluto mantendo fixo o ponto de tela `at`. */
  setZoomAt(at: WorldPoint, zoom: number): void {
    const next = clampZoom(zoom);
    if (next === this.zoom) return;
    const ratio = next / this.zoom;
    this.panX = at.x - (at.x - this.panX) * ratio;
    this.panY = at.y - (at.y - this.panY) * ratio;
    this.zoom = next;
  }

  /** Enquadra `bounds` na janela `size` (centralizado, com margem). Sem conteúdo: origem em 100%. */
  fit(bounds: Rect | undefined, size: Size): void {
    if (!bounds || bounds.w <= 0 || bounds.h <= 0) {
      this.zoom = 1;
      this.panX = 0;
      this.panY = 0;
      return;
    }
    const availW = Math.max(1, size.w - 2 * VIEW.FIT_PADDING_PX);
    const availH = Math.max(1, size.h - 2 * VIEW.FIT_PADDING_PX);
    this.zoom = Math.min(VIEW.FIT_MAX_ZOOM, clampZoom(Math.min(availW / bounds.w, availH / bounds.h)));
    this.panX = (size.w - bounds.w * this.zoom) / 2 - bounds.x * this.zoom;
    this.panY = (size.h - bounds.h * this.zoom) / 2 - bounds.y * this.zoom;
  }

  /** Janela visível em coordenadas de mundo, ampliada por `marginPx` (px de tela) em cada lado. */
  visibleRect(size: Size, marginPx = 0): Rect {
    const topLeft = this.screenToWorld({ x: 0 - marginPx, y: 0 - marginPx });
    return { x: topLeft.x, y: topLeft.y, w: (size.w + 2 * marginPx) / this.zoom, h: (size.h + 2 * marginPx) / this.zoom };
  }

  cssTransform(): string {
    return `translate(${this.panX}px, ${this.panY}px) scale(${this.zoom})`;
  }

  toLayout(): ViewportLayout {
    return { [SIDECAR.ZOOM]: this.zoom, [SIDECAR.PAN_X]: this.panX, [SIDECAR.PAN_Y]: this.panY };
  }

  /** Lê o viewport do sidecar; valores inválidos devolvem `undefined` (o chamador ajusta à tela). */
  static fromLayout(raw: unknown): Viewport | undefined {
    if (typeof raw !== 'object' || raw === null) return undefined;
    const rec = raw as Record<string, unknown>;
    const zoom = rec[SIDECAR.ZOOM];
    const panX = rec[SIDECAR.PAN_X];
    const panY = rec[SIDECAR.PAN_Y];
    if (!isFiniteNumber(zoom) || zoom <= 0 || !isFiniteNumber(panX) || !isFiniteNumber(panY)) return undefined;
    return new Viewport({ zoom, panX, panY });
  }
}
