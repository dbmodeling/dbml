import { SIDECAR } from './constants.js';
import type { WorldPoint } from './scene-types.js';
import { Viewport } from './viewport.js';

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const isCoord = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);

/** Posições salvas (`tables` no sidecar); entradas malformadas são descartadas. */
export function readSidecarPositions(layout: unknown): Record<string, WorldPoint> {
  const out: Record<string, WorldPoint> = {};
  const tables = isRecord(layout) ? layout[SIDECAR.TABLES] : undefined;
  if (!isRecord(tables)) return out;
  for (const [name, pos] of Object.entries(tables)) {
    if (isRecord(pos) && isCoord(pos.x) && isCoord(pos.y)) out[name] = { x: pos.x, y: pos.y };
  }
  return out;
}

export function readSidecarViewport(layout: unknown): Viewport | undefined {
  return isRecord(layout) ? Viewport.fromLayout(layout[SIDECAR.VIEWPORT]) : undefined;
}

/** Sidecar com o viewport trocado, preservando posições, cores, arestas e o que mais houver. */
export function withViewport(layout: unknown, viewport: Viewport): Record<string, unknown> {
  return { ...(isRecord(layout) ? layout : {}), [SIDECAR.VIEWPORT]: viewport.toLayout() };
}
