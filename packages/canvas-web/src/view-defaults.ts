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

/**
 * Ponto livre mais próximo de `desired` para um cartão de `size`, sem encostar (com `gap`) em
 * nenhum obstáculo. Com `visible`, prefere o ponto livre mais perto dentro da parte visível
 * (candidatos encostados nas bordas dos obstáculos e da vista); sem nenhum, procura em anéis de
 * passos do tamanho do cartão em volta de `desired`. Sem nenhum livre, devolve `desired`.
 */
export function findFreeSpot(desired: Point, size: { w: number; h: number }, obstacles: Box[], opts: FreeSpotOptions): Point {
  const { gap, maxRing, visible } = opts;
  const free = (x: number, y: number): boolean =>
    !obstacles.some((r) => x < r.x + r.w + gap && x + size.w + gap > r.x && y < r.y + r.h + gap && y + size.h + gap > r.y);
  if (visible) {
    const spot = nearestVisibleSpot(desired, size, obstacles, gap, visible, free);
    if (spot) return spot;
  }
  if (free(desired.x, desired.y)) return desired;
  const stepX = size.w + gap;
  const stepY = size.h + gap;
  for (let ring = 1; ring <= maxRing; ring++) {
    for (let dy = -ring; dy <= ring; dy++) {
      for (let dx = -ring; dx <= ring; dx++) {
        if (Math.abs(dx) !== ring && Math.abs(dy) !== ring) continue;
        const x = Math.round(desired.x + dx * stepX);
        const y = Math.round(desired.y + dy * stepY);
        if (free(x, y)) return { x, y };
      }
    }
  }
  return desired;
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
  const xs = [desired.x, visible.x, visible.x + visible.w - size.w, ...near.flatMap((r) => [r.x - size.w - gap, r.x + r.w + gap])];
  const ys = [desired.y, visible.y, visible.y + visible.h - size.h, ...near.flatMap((r) => [r.y - size.h - gap, r.y + r.h + gap])];
  let best: Point | null = null;
  let bestDist = Infinity;
  for (const rawX of xs) {
    const x = Math.round(rawX);
    if (x < visible.x || x + size.w > visible.x + visible.w) continue;
    for (const rawY of ys) {
      const y = Math.round(rawY);
      if (y < visible.y || y + size.h > visible.y + visible.h) continue;
      const dist = (x - desired.x) ** 2 + (y - desired.y) ** 2;
      if (dist < bestDist && free(x, y)) {
        best = { x, y };
        bestDist = dist;
      }
    }
  }
  return best;
}
