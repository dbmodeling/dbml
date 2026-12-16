/**
 * Conversão entre o sidecar `<schema>.dbml.layout.json` e o layout da sala
 * (`layout_tables` / `layout_groups`, espelhando `collab::SidecarLayoutSnapshot`).
 *
 * Formato do sidecar: `tables[nome] = { x, y, ... }`, `colors[nome] = "#rrggbb"`,
 * `groups[nome] = { color?, collapsed? }`; o resto (viewport, arestas) não entra na sala.
 */
import {
  COLLAB_DETAIL_ALIASES,
  COLLAB_DETAIL_LEVEL,
  type CollabDetailConfig,
  type CollabDetailLevel,
  type CollabLayoutSnapshot,
} from '../../../packages/collab-protocol/src/index.js';

export const SIDECAR_KEY = {
  TABLES: 'tables',
  COLORS: 'colors',
  GROUPS: 'groups',
  DETAIL: 'detail',
} as const;

const SIDECAR_DETAIL_FIELD = {
  DEFAULT: 'default',
  TABLES: 'tables',
} as const;

type Point = { x: number; y: number };

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const isCoord = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);

function pointOf(v: unknown): Point | null {
  return isRecord(v) && isCoord(v.x) && isCoord(v.y) ? { x: v.x, y: v.y } : null;
}

function parseSidecarDetail(raw: unknown): CollabDetailConfig | undefined {
  if (!isRecord(raw)) return undefined;
  const keys = Object.keys(raw);
  const hasCanonicalTables = isRecord(raw[SIDECAR_DETAIL_FIELD.TABLES]);
  const hasCanonicalDefault =
    SIDECAR_DETAIL_FIELD.DEFAULT in raw &&
    keys.every((k) => k === SIDECAR_DETAIL_FIELD.DEFAULT || k === SIDECAR_DETAIL_FIELD.TABLES) &&
    typeof raw[SIDECAR_DETAIL_FIELD.DEFAULT] === 'string';
  const isCanonical = hasCanonicalTables || hasCanonicalDefault;

  let defaultLevel: CollabDetailLevel = COLLAB_DETAIL_LEVEL.FULL;
  const tables: Record<string, CollabDetailLevel> = {};
  if (isCanonical) {
    const rawDefault = raw[SIDECAR_DETAIL_FIELD.DEFAULT];
    if (typeof rawDefault === 'string') {
      const parsed = COLLAB_DETAIL_ALIASES[rawDefault];
      if (parsed) defaultLevel = parsed;
    }
    const rawTables = raw[SIDECAR_DETAIL_FIELD.TABLES];
    if (isRecord(rawTables)) {
      for (const name of Object.keys(rawTables).sort()) {
        const val = rawTables[name];
        const parsed = typeof val === 'string' ? COLLAB_DETAIL_ALIASES[val] : undefined;
        if (parsed && parsed !== defaultLevel) tables[name] = parsed;
      }
    }
  } else {
    for (const name of keys.sort()) {
      const val = raw[name];
      const parsed = typeof val === 'string' ? COLLAB_DETAIL_ALIASES[val] : undefined;
      if (parsed && parsed !== defaultLevel) tables[name] = parsed;
    }
  }
  const out: CollabDetailConfig = {};
  if (defaultLevel !== COLLAB_DETAIL_LEVEL.FULL) out.default = defaultLevel;
  if (Object.keys(tables).length > 0) out.tables = tables;
  return Object.keys(out).length > 0 ? out : undefined;
}

/** Campos de cada entrada de `groups` no sidecar e na sala. */
const GROUP_FIELD = {
  COLOR: 'color',
  COLLAPSED: 'collapsed',
} as const;

type GroupLayout = { color?: string; collapsed?: boolean };

/** Entrada de grupo normalizada: `collapsed: false` não é guardado e entrada sem campos fica vazia. */
function groupLayoutOf(group: Record<string, unknown>): GroupLayout {
  const entry: GroupLayout = {};
  if (typeof group[GROUP_FIELD.COLOR] === 'string') entry.color = group[GROUP_FIELD.COLOR] as string;
  if (group[GROUP_FIELD.COLLAPSED] === true) entry.collapsed = true;
  return entry;
}

/** `groups` da sala prontos para o sidecar (sem `collapsed: false` e sem entradas vazias). */
function groupsForSidecar(groups: CollabLayoutSnapshot['groups']): Record<string, GroupLayout> {
  const out: Record<string, GroupLayout> = {};
  for (const [name, group] of Object.entries(groups)) {
    const entry = groupLayoutOf(group as Record<string, unknown>);
    if (Object.keys(entry).length > 0) out[name] = entry;
  }
  return out;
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
      const entry = groupLayoutOf(group);
      if (Object.keys(entry).length > 0) snap.groups[name] = entry;
    }
  }
  const detail = parseSidecarDetail(layout[SIDECAR_KEY.DETAIL]);
  if (detail) snap.detail = detail;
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
  const groups = groupsForSidecar(snap.groups);
  if (Object.keys(groups).length > 0) base[SIDECAR_KEY.GROUPS] = groups;
  else delete base[SIDECAR_KEY.GROUPS];
  if (snap.detail && (snap.detail.default || (snap.detail.tables && Object.keys(snap.detail.tables).length > 0))) {
    base[SIDECAR_KEY.DETAIL] = structuredClone(snap.detail);
  } else {
    delete base[SIDECAR_KEY.DETAIL];
  }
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
  DETAIL_DEFAULT: 'detail_default',
  TABLE_DETAIL: 'table_detail',
  GROUP_COLOR: 'group_color',
  GROUP_COLLAPSED: 'group_collapsed',
} as const;

/** Uma mudança local de cor/detalhe/collapse a publicar na sala. */
export type StyleChange =
  | { kind: typeof STYLE_CHANGE.TABLE_COLOR; key: string; color: string | null }
  | { kind: typeof STYLE_CHANGE.DETAIL_DEFAULT; level: CollabDetailLevel | null }
  | { kind: typeof STYLE_CHANGE.TABLE_DETAIL; key: string; level: CollabDetailLevel | null }
  | { kind: typeof STYLE_CHANGE.GROUP_COLOR; key: string; color: string | null }
  | { kind: typeof STYLE_CHANGE.GROUP_COLLAPSED; key: string; collapsed: boolean };

/**
 * Mudanças de cor de tabela/grupo, detalhe e collapse entre dois layouts LOCAIS consecutivos (`prev` → `next`).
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
  const prevDefault = prev.detail?.default ?? COLLAB_DETAIL_LEVEL.FULL;
  const nextDefault = next.detail?.default ?? COLLAB_DETAIL_LEVEL.FULL;
  if (prevDefault !== nextDefault) {
    out.push({
      kind: STYLE_CHANGE.DETAIL_DEFAULT,
      level: nextDefault === COLLAB_DETAIL_LEVEL.FULL ? null : nextDefault,
    });
  }
  const prevTables = prev.detail?.tables ?? {};
  const nextTables = next.detail?.tables ?? {};
  for (const key of new Set([...Object.keys(prevTables), ...Object.keys(nextTables)])) {
    if (prevTables[key] !== nextTables[key]) {
      out.push({ kind: STYLE_CHANGE.TABLE_DETAIL, key, level: nextTables[key] ?? null });
    }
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
