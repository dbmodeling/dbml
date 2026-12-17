/**
 * Padrões de abertura do diagrama, puros e testáveis (#251/#252): minimapa por limiar de tabelas,
 * modo estreito e área livre para a tabela nova. A busca de área livre espelha
 * `crates/core/layout/src/free_spot.rs::find_free_spot`.
 */

import { VIEW_DEFAULTS } from './constants';

export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

interface Point {
  x: number;
  y: number;
}

/** Sem escolha do usuário, o minimapa só abre em diagramas grandes. */
export function minimapOpenByDefault(tableCount: number): boolean {
  return tableCount >= VIEW_DEFAULTS.MINIMAP_AUTO_MIN_TABLES;
}

/** `pref` = escolha do usuário (`null` = nunca escolheu). */
export function effectiveMinimap(pref: boolean | null, tableCount: number): boolean {
  return pref ?? minimapOpenByDefault(tableCount);
}

/** Largura `0` é desconhecida (elemento ainda sem layout): não conta como estreita. */
export function isNarrowWidth(width: number): boolean {
  return width > 0 && width < VIEW_DEFAULTS.NARROW_MAX_WIDTH_PX;
}

/** Retângulo em px do canvas (relativo à superfície) para unidades do mundo. */
export function screenBoxToWorld(box: Box, pan: Point, zoom: number): Box {
  return { x: (box.x - pan.x) / zoom, y: (box.y - pan.y) / zoom, w: box.w / zoom, h: box.h / zoom };
}

export interface FreeSpotOptions {
  gap: number;
  maxRing: number;
  /** Parte visível (mundo): candidatos inteiros dentro dela têm preferência. */
  visible?: Box;
}

const DEFAULT_DESIRED: Point = { x: 0, y: 0 };

function pointIsFinite(p: Point): boolean {
  return Number.isFinite(p.x) && Number.isFinite(p.y);
}

function boxIsFinite(r: Box): boolean {
  return Number.isFinite(r.x) && Number.isFinite(r.y) && Number.isFinite(r.w) && Number.isFinite(r.h);
}

/**
 * Ponto livre mais próximo de `desired` para um cartão de `size`, sem encostar (com `gap`) em
 * nenhum obstáculo. Com `visible`, prefere o ponto livre mais perto dentro da parte visível
 * (candidatos encostados nas bordas dos obstáculos e da vista); sem nenhum, procura em anéis de
 * passos do tamanho do cartão em volta de `desired`. Sem nenhum livre, devolve `desired`.
 */
export function findFreeSpot(desired: Point, size: { w: number; h: number }, obstacles: Box[], opts: FreeSpotOptions): Point {
  const safeDesired = pointIsFinite(desired) ? desired : DEFAULT_DESIRED;
  const { gap, maxRing, visible } = opts;
  if (!Number.isFinite(size.w) || !Number.isFinite(size.h) || size.w <= 0 || size.h <= 0 || !Number.isFinite(gap)) {
    return safeDesired;
  }
  const validObstacles = obstacles.filter(boxIsFinite);
  const validVisible = visible && boxIsFinite(visible) ? visible : undefined;
  const free = (x: number, y: number): boolean =>
    !validObstacles.some((r) => x < r.x + r.w + gap && x + size.w + gap > r.x && y < r.y + r.h + gap && y + size.h + gap > r.y);
  if (validVisible) {
    const spot = nearestVisibleSpot(safeDesired, size, validObstacles, gap, validVisible, free);
    if (spot) return spot;
  }
  if (free(safeDesired.x, safeDesired.y)) return safeDesired;
  const stepX = size.w + gap;
  const stepY = size.h + gap;
  for (let ring = 1; ring <= maxRing; ring++) {
    for (let dy = -ring; dy <= ring; dy++) {
      for (let dx = -ring; dx <= ring; dx++) {
        if (Math.abs(dx) !== ring && Math.abs(dy) !== ring) continue;
        const x = Math.round(safeDesired.x + dx * stepX);
        const y = Math.round(safeDesired.y + dy * stepY);
        if (free(x, y)) return { x, y };
      }
    }
  }
  return safeDesired;
}

function nearestVisibleSpot(
  desired: Point,
  size: { w: number; h: number },
  obstacles: Box[],
  gap: number,
  visible: Box,
  free: (x: number, y: number) => boolean,
): Point | null {
  const near = obstacles.filter(
    (r) => r.x - gap < visible.x + visible.w && r.x + r.w + gap > visible.x && r.y - gap < visible.y + visible.h && r.y + r.h + gap > visible.y,
  );
  const xs = [
    Math.round(desired.x),
    Math.ceil(visible.x),
    Math.floor(visible.x + visible.w - size.w),
    ...near.flatMap((r) => [Math.floor(r.x - size.w - gap), Math.ceil(r.x + r.w + gap)]),
  ].filter((x) => x >= visible.x && x + size.w <= visible.x + visible.w);
  const ys = [
    Math.round(desired.y),
    Math.ceil(visible.y),
    Math.floor(visible.y + visible.h - size.h),
    ...near.flatMap((r) => [Math.floor(r.y - size.h - gap), Math.ceil(r.y + r.h + gap)]),
  ].filter((y) => y >= visible.y && y + size.h <= visible.y + visible.h);
  let best: Point | null = null;
  let bestDist = Infinity;
  for (const x of xs) {
    for (const y of ys) {
      const dist = (x - desired.x) ** 2 + (y - desired.y) ** 2;
      if (dist < bestDist && free(x, y)) {
        best = { x, y };
        bestDist = dist;
      }
    }
  }
  return best;
}
