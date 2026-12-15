/**
 * Lógica pura do layout das barras (rail e ilha de ferramentas): leitura tolerante das preferências,
 * borda mais próxima no arrasto e regra de recolhimento automático. Sem DOM, testável em Vitest.
 */

import {
  BARS_DEFAULT,
  RAIL_ALWAYS_VISIBLE,
  RAIL_HIDEABLE,
  RAIL_SIDE,
  TOOLS_DOCK,
  TOOLS_ISLAND,
  type RailHideableId,
  type RailSide,
  type ToolsDock,
} from '../constants';

/** Ordem de desempate estável quando duas bordas ficam à mesma distância. */
const DOCK_ORDER: readonly ToolsDock[] = [TOOLS_DOCK.LEFT, TOOLS_DOCK.RIGHT, TOOLS_DOCK.TOP, TOOLS_DOCK.BOTTOM];

const ARROW_DOCK: Record<string, ToolsDock> = {
  ArrowLeft: TOOLS_DOCK.LEFT,
  ArrowRight: TOOLS_DOCK.RIGHT,
  ArrowUp: TOOLS_DOCK.TOP,
  ArrowDown: TOOLS_DOCK.BOTTOM,
};

export function parseRailSide(value: unknown): RailSide {
  return value === RAIL_SIDE.LEFT || value === RAIL_SIDE.RIGHT ? value : BARS_DEFAULT.RAIL_SIDE;
}

export function parseToolsDock(value: unknown): ToolsDock {
  return DOCK_ORDER.includes(value as ToolsDock) ? (value as ToolsDock) : BARS_DEFAULT.TOOLS_DOCK;
}

/** Descarta IDs desconhecidos (inclusive `palette`/`appearance`) e duplicados; mantém a ordem do rail. */
export function parseRailHidden(value: unknown): RailHideableId[] {
  if (!Array.isArray(value)) return [];
  const wanted = new Set(value.filter((v): v is string => typeof v === 'string'));
  return RAIL_HIDEABLE.filter((id) => wanted.has(id));
}

export function isRailHideable(id: string): id is RailHideableId {
  return (RAIL_HIDEABLE as readonly string[]).includes(id) && !(RAIL_ALWAYS_VISIBLE as readonly string[]).includes(id);
}

/** Liga/desliga a ocultação de um botão; IDs sempre visíveis ou desconhecidos não mudam nada. */
export function toggleRailHidden(hidden: readonly RailHideableId[], id: string): RailHideableId[] {
  if (!isRailHideable(id)) return [...hidden];
  return parseRailHidden(hidden.includes(id) ? hidden.filter((h) => h !== id) : [...hidden, id]);
}

export function isHorizontalDock(dock: ToolsDock): boolean {
  return dock === TOOLS_DOCK.TOP || dock === TOOLS_DOCK.BOTTOM;
}

/** Borda escolhida por Shift+Seta com a alça focada. */
export function dockFromArrowKey(key: string): ToolsDock | null {
  return ARROW_DOCK[key] ?? null;
}

/**
 * Borda do canvas mais próxima de `point` (coordenadas relativas ao canvas). No empate vale `current`;
 * se `current` não participa do empate, vale a ordem estável esquerda, direita, topo, base.
 */
export function nearestEdge(
  point: { x: number; y: number },
  area: { width: number; height: number },
  current: ToolsDock,
): ToolsDock {
  const distance: Record<ToolsDock, number> = {
    // sem módulo: ponto fora do canvas conta como "além" da borda (mesma regra do Desktop)
    [TOOLS_DOCK.LEFT]: point.x,
    [TOOLS_DOCK.RIGHT]: area.width - point.x,
    [TOOLS_DOCK.TOP]: point.y,
    [TOOLS_DOCK.BOTTOM]: area.height - point.y,
  };
  const best = Math.min(...DOCK_ORDER.map((d) => distance[d]));
  if (distance[current] === best) return current;
  return DOCK_ORDER.find((d) => distance[d] === best) ?? current;
}

/** Espaço útil (px) ao longo da ilha: largura nas bordas horizontais, altura nas verticais, sem folgas e reservas. */
export function usefulSpan(canvas: { width: number; height: number }, dock: ToolsDock): number {
  const gap = TOOLS_ISLAND.EDGE_GAP_PX;
  switch (dock) {
    case TOOLS_DOCK.TOP: return canvas.width - gap * 2;
    case TOOLS_DOCK.BOTTOM: return canvas.width - gap - TOOLS_ISLAND.BOTTOM_RESERVE_PX;
    case TOOLS_DOCK.LEFT: return canvas.height - gap * 2;
    case TOOLS_DOCK.RIGHT: return canvas.height - gap - TOOLS_ISLAND.RIGHT_RESERVE_BOTTOM_PX;
  }
}

/** Só o recolhimento por falta de espaço (sem a preferência): dimensão 0 (sem layout) não recolhe. */
export function tooLittleRoom(canvas: { width: number; height: number }, dock: ToolsDock): boolean {
  const known = isHorizontalDock(dock) ? canvas.width > 0 : canvas.height > 0;
  const min = isHorizontalDock(dock) ? TOOLS_ISLAND.AUTO_COLLAPSE_BELOW_PX : TOOLS_ISLAND.AUTO_COLLAPSE_BELOW_HEIGHT_PX;
  return known && usefulSpan(canvas, dock) < min;
}

/**
 * Recolhida de fato: a preferência salva ou o espaço útil pequeno demais para a ilha, sem tocar na
 * preferência. `tempExpanded` desfaz só o recolhimento automático (clique na ilha recolhida por falta de espaço).
 */
export function effectiveCollapsed(
  collapsedPref: boolean,
  canvas: { width: number; height: number },
  dock: ToolsDock,
  tempExpanded = false,
): boolean {
  if (collapsedPref) return true;
  if (tempExpanded) return false;
  return tooLittleRoom(canvas, dock);
}
