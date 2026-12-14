import { DETAIL_LEVEL, SIDECAR, type StoredDetailLevel } from './constants.js';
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

/** Linhagem visível? Ausente ou inválido = sim. */
export function readShowLineage(layout: unknown): boolean {
  return !(isRecord(layout) && layout[SIDECAR.SHOW_LINEAGE] === false);
}

/** Sidecar com a visibilidade da linhagem trocada; visível é o padrão e não ocupa a chave. */
export function withShowLineage(layout: unknown, visible: boolean): Record<string, unknown> {
  const { [SIDECAR.SHOW_LINEAGE]: _, ...rest } = isRecord(layout) ? layout : {};
  return visible ? rest : { ...rest, [SIDECAR.SHOW_LINEAGE]: false };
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

const isStoredDetail = (v: unknown): v is StoredDetailLevel => v === DETAIL_LEVEL.KEYS || v === DETAIL_LEVEL.HEADER;

/** Nível de detalhe por tabela (`detail` no sidecar); `full`, valor inválido e entrada malformada são ignorados. */
export function readSidecarDetail(layout: unknown): Record<string, StoredDetailLevel> {
  const out: Record<string, StoredDetailLevel> = {};
  const detail = isRecord(layout) ? layout[SIDECAR.DETAIL] : undefined;
  if (!isRecord(detail)) return out;
  for (const [table, level] of Object.entries(detail)) if (isStoredDetail(level)) out[table] = level;
  return out;
}

/**
 * Sidecar com o nível de detalhe trocado, preservando as demais chaves. Só `keys` e `header` são
 * gravados (`full` é o padrão) e um objeto vazio remove a chave.
 */
export function withDetail(layout: unknown, detail: Readonly<Record<string, StoredDetailLevel>>): Record<string, unknown> {
  const { [SIDECAR.DETAIL]: _, ...rest } = isRecord(layout) ? layout : {};
  const stored = Object.fromEntries(Object.entries(detail).filter(([, level]) => isStoredDetail(level)));
  return Object.keys(stored).length === 0 ? rest : { ...rest, [SIDECAR.DETAIL]: stored };
}

/** Renomear tabela leva a entrada de `detail` junto (a preferência não se perde). */
export function renameDetailKey(layout: unknown, oldName: string, newName: string): Record<string, unknown> {
  const detail = readSidecarDetail(layout);
  const level = detail[oldName];
  if (level === undefined) return isRecord(layout) ? layout : {};
  const { [oldName]: _, ...rest } = detail;
  return withDetail(layout, { ...rest, [newName]: level });
}
