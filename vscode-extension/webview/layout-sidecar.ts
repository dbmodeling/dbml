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

/**
 * Sidecar com as posições dos cartões trocadas (`tables[nome] = { x, y }`), preservando o resto de cada
 * entrada (cores, etc.) e as tabelas que não foram informadas.
 */
export function withPositions(layout: unknown, positions: Readonly<Record<string, WorldPoint>>): Record<string, unknown> {
  const base = isRecord(layout) ? layout : {};
  const current = isRecord(base[SIDECAR.TABLES]) ? (base[SIDECAR.TABLES] as Record<string, unknown>) : {};
  const tables: Record<string, unknown> = { ...current };
  for (const [name, point] of Object.entries(positions)) {
    const previous = isRecord(tables[name]) ? (tables[name] as Record<string, unknown>) : {};
    tables[name] = { ...previous, x: Math.round(point.x), y: Math.round(point.y) };
  }
  return { ...base, [SIDECAR.TABLES]: tables };
}
