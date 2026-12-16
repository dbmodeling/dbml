import {
  DETAIL_ALIASES,
  DETAIL_FIELD,
  DETAIL_LEVEL,
  DETAIL_NEXT,
  SIDECAR,
  SIDECAR_GROUP,
  type DetailLevel,
} from './constants.js';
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

/** Configuração normalizada de detalhe em memória (espelha `schema::DetailConfig`). */
export interface DetailConfig {
  default: DetailLevel;
  tables: Record<string, DetailLevel>;
}

/** Formato canônico gravado no sidecar e enviado a `Session.set_detail`. */
export interface SidecarDetailConfig {
  default?: DetailLevel;
  tables?: Record<string, DetailLevel>;
}

export function parseDetailLevel(v: unknown): DetailLevel | null {
  return typeof v === 'string' ? (DETAIL_ALIASES[v] ?? null) : null;
}

export function emptyDetailConfig(): DetailConfig {
  return { default: DETAIL_LEVEL.FULL, tables: {} };
}

export function normalizeDetail(cfg: DetailConfig): DetailConfig {
  const defaultLevel = cfg?.default ?? DETAIL_LEVEL.FULL;
  const rawTables = cfg?.tables ?? {};
  const tables: Record<string, DetailLevel> = {};
  for (const key of Object.keys(rawTables).sort()) {
    const level = parseDetailLevel(rawTables[key]);
    if (level && level !== defaultLevel) tables[key] = level;
  }
  return { default: defaultLevel, tables };
}

export function toSidecarDetail(cfg: DetailConfig): SidecarDetailConfig | undefined {
  const norm = normalizeDetail(cfg);
  const out: SidecarDetailConfig = {};
  if (norm.default !== DETAIL_LEVEL.FULL) out.default = norm.default;
  if (Object.keys(norm.tables).length > 0) out.tables = norm.tables;
  return Object.keys(out).length > 0 ? out : undefined;
}

/**
 * Lê `detail` do sidecar: aceita formato canônico `{ default?, tables? }` e legado `{ tabela: nível }`.
 * Valores inválidos são ignorados e as chaves de `tables` saem em ordem determinística.
 */
export function readSidecarDetail(layout: unknown): DetailConfig {
  const raw = isRecord(layout) ? layout[SIDECAR.DETAIL] : undefined;
  if (!isRecord(raw)) return emptyDetailConfig();
  const keys = Object.keys(raw);
  const hasCanonicalTables = isRecord(raw[DETAIL_FIELD.TABLES]);
  const hasCanonicalDefault =
    DETAIL_FIELD.DEFAULT in raw &&
    keys.every((k) => k === DETAIL_FIELD.DEFAULT || k === DETAIL_FIELD.TABLES) &&
    typeof raw[DETAIL_FIELD.DEFAULT] === 'string';
  const isCanonical = hasCanonicalTables || hasCanonicalDefault;

  const cfg = emptyDetailConfig();
  if (isCanonical) {
    const def = parseDetailLevel(raw[DETAIL_FIELD.DEFAULT]);
    if (def) cfg.default = def;
    const rawTables = raw[DETAIL_FIELD.TABLES];
    if (isRecord(rawTables)) {
      for (const table of Object.keys(rawTables).sort()) {
        const lvl = parseDetailLevel(rawTables[table]);
        if (lvl) cfg.tables[table] = lvl;
      }
    }
  } else {
    for (const table of keys.sort()) {
      const lvl = parseDetailLevel(raw[table]);
      if (lvl) cfg.tables[table] = lvl;
    }
  }
  return normalizeDetail(cfg);
}

/**
 * Sidecar com o nível de detalhe trocado no formato canônico `{ default?, tables? }`, preservando
 * as demais chaves. Quando vazio (`default: full` e sem overrides), remove a chave `detail`.
 */
export function withDetail(layout: unknown, detail: DetailConfig): Record<string, unknown> {
  const { [SIDECAR.DETAIL]: _, ...rest } = isRecord(layout) ? layout : {};
  const stored = toSidecarDetail(detail);
  return stored ? { ...rest, [SIDECAR.DETAIL]: stored } : rest;
}

/** Aplica um `detail` bruto (vindo de atualização remota de collab) no sidecar em memória. */
export function withRawSidecarDetail(layout: unknown, rawDetail: unknown): Record<string, unknown> {
  return withDetail(layout, readSidecarDetail({ [SIDECAR.DETAIL]: rawDetail }));
}

/** Renomear tabela leva o override de `detail` junto (a preferência não se perde). */
export function renameDetailKey(layout: unknown, oldName: string, newName: string): Record<string, unknown> {
  const detail = readSidecarDetail(layout);
  const level = detail.tables[oldName];
  if (level === undefined || oldName === newName) return isRecord(layout) ? layout : {};
  const { [oldName]: _, ...rest } = detail.tables;
  return withDetail(layout, { default: detail.default, tables: { ...rest, [newName]: level } });
}

/** Alterna o detalhe para `targets` (ou o padrão do diagrama quando `targets` é vazio). */
export function cycleDetailConfig(cfg: DetailConfig, targets: readonly string[]): DetailConfig {
  if (targets.length === 0) {
    return normalizeDetail({ default: DETAIL_NEXT[cfg.default], tables: { ...cfg.tables } });
  }
  const effective = (id: string) => cfg.tables[id] ?? cfg.default;
  const first = effective(targets[0]);
  const mixed = targets.slice(1).some((id) => effective(id) !== first);
  const next = mixed ? DETAIL_LEVEL.FULL : DETAIL_NEXT[first];
  const tables = { ...cfg.tables };
  for (const id of targets) {
    if (next === cfg.default) delete tables[id];
    else tables[id] = next;
  }
  return normalizeDetail({ default: cfg.default, tables });
}

/** Entradas de `groups` do sidecar que são objetos (o resto é lixo e some). */
function groupEntries(layout: unknown): Record<string, Record<string, unknown>> {
  const raw = isRecord(layout) ? layout[SIDECAR.GROUPS] : undefined;
  const out: Record<string, Record<string, unknown>> = {};
  if (!isRecord(raw)) return out;
  for (const [name, entry] of Object.entries(raw)) if (isRecord(entry)) out[name] = entry;
  return out;
}

/** Sidecar com `groups` trocado; mapa vazio remove a chave e preserva as demais. */
function withGroupEntries(layout: unknown, groups: Record<string, Record<string, unknown>>): Record<string, unknown> {
  const { [SIDECAR.GROUPS]: _, ...rest } = isRecord(layout) ? layout : {};
  return Object.keys(groups).length > 0 ? { ...rest, [SIDECAR.GROUPS]: groups } : rest;
}

/** Nomes dos grupos com `collapsed: true`. Não confere se o grupo existe no `.dbml`. */
export function readCollapsedGroups(layout: unknown): Set<string> {
  const names = new Set<string>();
  for (const [name, entry] of Object.entries(groupEntries(layout))) {
    if (entry[SIDECAR_GROUP.COLLAPSED] === true) names.add(name);
  }
  return names;
}

/**
 * Sidecar com o recolhimento de um grupo trocado, preservando a cor e o resto do sidecar.
 * `collapsed: false` não é gravado e a entrada que fica sem campos some (e `groups` vazio sai).
 */
export function withGroupCollapsed(layout: unknown, name: string, collapsed: boolean): Record<string, unknown> {
  const groups = groupEntries(layout);
  const { [SIDECAR_GROUP.COLLAPSED]: _, ...rest } = groups[name] ?? {};
  const entry = collapsed ? { ...rest, [SIDECAR_GROUP.COLLAPSED]: true } : rest;
  if (Object.keys(entry).length > 0) groups[name] = entry;
  else delete groups[name];
  return withGroupEntries(layout, groups);
}

/** Renomear grupo leva a entrada inteira (cor e recolhimento) para o novo nome. */
export function renameGroupKey(layout: unknown, oldName: string, newName: string): Record<string, unknown> {
  const groups = groupEntries(layout);
  if (oldName === newName || !(oldName in groups)) return (isRecord(layout) ? layout : {}) as Record<string, unknown>;
  const { [oldName]: entry, ...rest } = groups;
  return withGroupEntries(layout, { ...rest, [newName]: entry });
}

/** Aplica `groups` bruto (atualização remota da sala) no sidecar em memória; `collapsed: false` e entradas vazias saem. */
export function withRawSidecarGroups(layout: unknown, rawGroups: unknown): Record<string, unknown> {
  const clean: Record<string, Record<string, unknown>> = {};
  for (const [name, entry] of Object.entries(isRecord(rawGroups) ? rawGroups : {})) {
    if (!isRecord(entry)) continue;
    const { [SIDECAR_GROUP.COLLAPSED]: collapsed, ...rest } = entry;
    const next = collapsed === true ? { ...rest, [SIDECAR_GROUP.COLLAPSED]: true } : rest;
    if (Object.keys(next).length > 0) clean[name] = next;
  }
  return withGroupEntries(layout, clean);
}
