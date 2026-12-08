/**
 * Conversão entre o sidecar `<schema>.dbml.layout.json` e o layout da sala
 * (`layout_tables` / `layout_groups`, espelhando `collab::SidecarLayoutSnapshot`).
 *
 * Formato do sidecar: `tables[nome] = { x, y, ... }`, `colors[nome] = "#rrggbb"`,
 * `groups[nome] = { color?, collapsed? }`; o resto (viewport, arestas) não entra na sala.
 */
import type { CollabLayoutSnapshot } from '../../../packages/collab-protocol/src/index.js';

export const SIDECAR_KEY = {
  TABLES: 'tables',
  COLORS: 'colors',
  GROUPS: 'groups',
} as const;

type Point = { x: number; y: number };

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const isCoord = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);

function pointOf(v: unknown): Point | null {
  return isRecord(v) && isCoord(v.x) && isCoord(v.y) ? { x: v.x, y: v.y } : null;
}

/** Layout da sala a partir do sidecar (entradas malformadas ou não finitas são descartadas). */
export function sidecarToSnapshot(layout: unknown): CollabLayoutSnapshot {
  const snap: CollabLayoutSnapshot = { tables: {}, colors: {}, groups: {} };
  if (!isRecord(layout)) return snap;
  const tables = layout[SIDECAR_KEY.TABLES];
  if (isRecord(tables)) {
    for (const [name, pos] of Object.entries(tables)) {
      const point = pointOf(pos);
      if (point) snap.tables[name] = point;
    }
  }
  const colors = layout[SIDECAR_KEY.COLORS];
  if (isRecord(colors)) {
    for (const [name, color] of Object.entries(colors)) if (typeof color === 'string') snap.colors[name] = color;
  }
  const groups = layout[SIDECAR_KEY.GROUPS];
  if (isRecord(groups)) {
    for (const [name, group] of Object.entries(groups)) {
      if (!isRecord(group)) continue;
      const entry: { color?: string; collapsed?: boolean } = {};
      if (typeof group.color === 'string') entry.color = group.color;
      if (typeof group.collapsed === 'boolean') entry.collapsed = group.collapsed;
      snap.groups[name] = entry;
    }
  }
  return snap;
}

/**
 * Sidecar com o layout da sala aplicado: `x`/`y` de cada tabela trocados (o resto da entrada fica),
 * `colors` e `groups` substituídos (omitidos quando vazios), viewport e demais chaves preservados.
 */
export function mergeSnapshotIntoSidecar(layout: unknown, snap: CollabLayoutSnapshot): Record<string, unknown> {
  const base = isRecord(layout) ? { ...layout } : {};
  const current = isRecord(base[SIDECAR_KEY.TABLES]) ? (base[SIDECAR_KEY.TABLES] as Record<string, unknown>) : {};
  const tables: Record<string, unknown> = { ...current };
  for (const [name, pos] of Object.entries(snap.tables)) {
    const previous = isRecord(tables[name]) ? (tables[name] as Record<string, unknown>) : {};
    tables[name] = { ...previous, x: pos.x, y: pos.y };
  }
  base[SIDECAR_KEY.TABLES] = tables;
  if (Object.keys(snap.colors).length > 0) base[SIDECAR_KEY.COLORS] = { ...snap.colors };
  else delete base[SIDECAR_KEY.COLORS];
  if (Object.keys(snap.groups).length > 0) base[SIDECAR_KEY.GROUPS] = { ...snap.groups };
  else delete base[SIDECAR_KEY.GROUPS];
  return base;
}

/** Posições finitas das chaves `moved` no sidecar enviado pelo webview. */
export function movedPositions(layout: unknown, moved: readonly string[]): Record<string, Point> {
  const out: Record<string, Point> = {};
  const tables = isRecord(layout) ? layout[SIDECAR_KEY.TABLES] : undefined;
  if (!isRecord(tables)) return out;
  for (const key of moved) {
    const point = pointOf(tables[key]);
    if (point) out[key] = point;
  }
  return out;
}

export const STYLE_CHANGE = {
  TABLE_COLOR: 'table_color',
  GROUP_COLOR: 'group_color',
  GROUP_COLLAPSED: 'group_collapsed',
} as const;

/** Uma mudança local de cor/collapse a publicar na sala. */
export type StyleChange =
  | { kind: typeof STYLE_CHANGE.TABLE_COLOR; key: string; color: string | null }
  | { kind: typeof STYLE_CHANGE.GROUP_COLOR; key: string; color: string | null }
  | { kind: typeof STYLE_CHANGE.GROUP_COLLAPSED; key: string; collapsed: boolean };

/**
 * Mudanças de cor de tabela/grupo e collapse entre dois layouts LOCAIS consecutivos (`prev` → `next`).
 * Compara com o layout local anterior, não com a sala: um webview defasado (que nunca viu a cor remota)
 * não "apaga" nada, porque a chave também não existia no layout anterior dele.
 */
export function diffStyle(prev: CollabLayoutSnapshot, next: CollabLayoutSnapshot): StyleChange[] {
  const out: StyleChange[] = [];
  for (const key of new Set([...Object.keys(prev.colors), ...Object.keys(next.colors)])) {
    const before = prev.colors[key];
    const after = next.colors[key];
    if (before !== after) out.push({ kind: STYLE_CHANGE.TABLE_COLOR, key, color: after ?? null });
  }
  for (const key of new Set([...Object.keys(prev.groups), ...Object.keys(next.groups)])) {
    const before = prev.groups[key];
    const after = next.groups[key];
    if (before?.color !== after?.color) out.push({ kind: STYLE_CHANGE.GROUP_COLOR, key, color: after?.color ?? null });
    if ((before?.collapsed ?? false) !== (after?.collapsed ?? false)) {
      out.push({ kind: STYLE_CHANGE.GROUP_COLLAPSED, key, collapsed: after?.collapsed ?? false });
    }
  }
  return out;
}
