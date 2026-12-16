/**
 * Nível de detalhe do cartão de tabela (todas as colunas, só chaves, só cabeçalho): leitura do
 * sidecar (formato canônico `{ default, tables }` e legado `{ tabela: nível }`), ciclo, normalização
 * e altura/colunas visíveis. A altura e as colunas escondidas vêm da cena do núcleo; aqui só há o
 * helper único que as lê.
 */

import { cardH } from './glass';
import type { CardDetail, CardDetailConfig, Table, TableVisual } from './types';

/** Identificadores canônicos de nível de detalhe (espelham `schema::DetailLevel`). */
export const DETAIL_LEVEL = {
  FULL: 'full',
  KEYS_ONLY: 'keys_only',
  COLLAPSED: 'collapsed',
} as const;

const DETAIL_LEGACY = {
  KEYS: 'keys',
  HEADER: 'header',
} as const;

const DETAIL_FIELD = {
  DEFAULT: 'default',
  TABLES: 'tables',
} as const;

/** Configuração normalizada em memória (espelha `schema::DetailConfig`). */
export interface DetailConfig {
  default: CardDetail;
  tables: Record<string, CardDetail>;
}

const LEVEL_ALIASES: Readonly<Record<string, CardDetail>> = {
  [DETAIL_LEVEL.FULL]: DETAIL_LEVEL.FULL,
  [DETAIL_LEVEL.KEYS_ONLY]: DETAIL_LEVEL.KEYS_ONLY,
  [DETAIL_LEGACY.KEYS]: DETAIL_LEVEL.KEYS_ONLY,
  [DETAIL_LEVEL.COLLAPSED]: DETAIL_LEVEL.COLLAPSED,
  [DETAIL_LEGACY.HEADER]: DETAIL_LEVEL.COLLAPSED,
};

const NEXT_LEVEL: Readonly<Record<CardDetail, CardDetail>> = {
  [DETAIL_LEVEL.FULL]: DETAIL_LEVEL.KEYS_ONLY,
  [DETAIL_LEVEL.KEYS_ONLY]: DETAIL_LEVEL.COLLAPSED,
  [DETAIL_LEVEL.COLLAPSED]: DETAIL_LEVEL.FULL,
};

const isPlainObject = (v: unknown): v is Record<string, unknown> =>
  typeof v === 'object' && v !== null && !Array.isArray(v);

export function emptyDetailConfig(): DetailConfig {
  return { default: DETAIL_LEVEL.FULL, tables: {} };
}

export function isEmptyDetail(cfg: DetailConfig): boolean {
  return cfg.default === DETAIL_LEVEL.FULL && Object.keys(cfg.tables).length === 0;
}

/** Converte `raw` (canônico ou legado `keys`/`header`) em `CardDetail`. */
export function parseDetailLevel(raw: unknown): CardDetail | null {
  return typeof raw === 'string' ? (LEVEL_ALIASES[raw] ?? null) : null;
}

/** Próximo nível do ciclo: todas as colunas, só chaves, só cabeçalho e de volta (`DetailLevel::next`). */
export function nextDetail(level: CardDetail): CardDetail {
  return NEXT_LEVEL[level];
}

/** Remove overrides redundantes que já coincidem com `cfg.default`. */
export function normalizeDetail(cfg: DetailConfig): DetailConfig {
  const defaultLevel = cfg?.default ?? DETAIL_LEVEL.FULL;
  const rawTables = cfg?.tables ?? {};
  const tables: Record<string, CardDetail> = {};
  for (const key of Object.keys(rawTables).sort()) {
    const lvl = rawTables[key];
    if (lvl && lvl !== defaultLevel) tables[key] = lvl;
  }
  return { default: defaultLevel, tables };
}

/** Converte para o formato canônico do sidecar/WASM (`undefined` quando vazio). */
export function toSidecarDetail(cfg: DetailConfig): CardDetailConfig | undefined {
  const norm = normalizeDetail(cfg);
  if (isEmptyDetail(norm)) return undefined;
  const out: CardDetailConfig = {};
  if (norm.default !== DETAIL_LEVEL.FULL) out.default = norm.default;
  if (Object.keys(norm.tables).length > 0) out.tables = norm.tables;
  return out;
}

/**
 * Lê o campo `detail` do sidecar; aceita formato canônico `{ default?, tables? }` e legado
 * `{ tabela: 'keys' | 'header' }`. Valor inválido é ignorado.
 */
export function parseDetail(raw: unknown): DetailConfig {
  if (!isPlainObject(raw)) return emptyDetailConfig();
  const keys = Object.keys(raw);
  const hasCanonicalTables = isPlainObject(raw[DETAIL_FIELD.TABLES]);
  const hasCanonicalDefault =
    DETAIL_FIELD.DEFAULT in raw &&
    keys.every((k) => k === DETAIL_FIELD.DEFAULT || k === DETAIL_FIELD.TABLES) &&
    typeof raw[DETAIL_FIELD.DEFAULT] === 'string';
  const isCanonical = hasCanonicalTables || hasCanonicalDefault;

  const cfg: DetailConfig = emptyDetailConfig();
  if (isCanonical) {
    const def = parseDetailLevel(raw[DETAIL_FIELD.DEFAULT]);
    if (def) cfg.default = def;
    const rawTables = raw[DETAIL_FIELD.TABLES];
    if (isPlainObject(rawTables)) {
      for (const [table, val] of Object.entries(rawTables)) {
        const lvl = parseDetailLevel(val);
        if (lvl) cfg.tables[table] = lvl;
      }
    }
  } else {
    for (const [table, val] of Object.entries(raw)) {
      const lvl = parseDetailLevel(val);
      if (lvl) cfg.tables[table] = lvl;
    }
  }
  return normalizeDetail(cfg);
}

/** Nível efetivo de `table` (override por tabela ou padrão do diagrama). */
export function detailOf(cfg: DetailConfig, table: string): CardDetail {
  return cfg.tables[table] ?? cfg.default;
}

/** Retorna `true` quando `table` tem override explícito diferente do padrão do diagrama. */
export function hasDetailOverride(cfg: DetailConfig, table: string): boolean {
  return table in cfg.tables;
}

/** Copia `cfg` com o padrão do diagrama alterado para `level` (e normaliza overrides). */
export function withDetailDefault(cfg: DetailConfig, level: CardDetail): DetailConfig {
  return normalizeDetail({ default: level, tables: { ...cfg.tables } });
}

/** Copia `cfg` com `table` no nível `level` (remove override quando igual ao padrão). */
export function withDetail(cfg: DetailConfig, table: string, level: CardDetail): DetailConfig {
  const tables = { ...cfg.tables };
  if (level === cfg.default) delete tables[table];
  else tables[table] = level;
  return normalizeDetail({ default: cfg.default, tables });
}

/** Remove o override explícito de `table`, fazendo-a seguir `cfg.default`. */
export function clearTableDetail(cfg: DetailConfig, table: string): DetailConfig {
  if (!(table in cfg.tables)) return cfg;
  const { [table]: _removed, ...rest } = cfg.tables;
  return normalizeDetail({ default: cfg.default, tables: rest });
}

/** Remove todos os overrides por tabela. */
export function clearAllDetailOverrides(cfg: DetailConfig): DetailConfig {
  if (Object.keys(cfg.tables).length === 0) return cfg;
  return { default: cfg.default, tables: {} };
}

/** Migra o override de uma tabela renomeada (`oldName` → `newName`). */
export function renameDetail(cfg: DetailConfig, oldName: string, newName: string): DetailConfig {
  if (oldName === newName || !(oldName in cfg.tables)) return cfg;
  const { [oldName]: level, ...rest } = cfg.tables;
  return normalizeDetail({ default: cfg.default, tables: { ...rest, [newName]: level } });
}

/**
 * Alterna o detalhe para `targets` (ou o padrão do diagrama quando `targets` é vazio).
 * Seleção mista normaliza para `full` na primeira alternância (espelha `DetailConfig::cycle_for`).
 */
export function cycleDetailFor(
  cfg: DetailConfig,
  targets: readonly string[],
): { config: DetailConfig; target: CardDetail } {
  if (targets.length === 0) {
    const target = nextDetail(cfg.default);
    return { config: withDetailDefault(cfg, target), target };
  }
  const first = detailOf(cfg, targets[0]);
  const mixed = targets.slice(1).some((t) => detailOf(cfg, t) !== first);
  const target: CardDetail = mixed ? DETAIL_LEVEL.FULL : nextDetail(first);
  const next = targets.reduce((acc, name) => withDetail(acc, name, target), cfg);
  return { config: next, target };
}

/** Colunas escondidas do cartão (conjunto vazio sem cena ou sem nível de detalhe). */
export function hiddenColumns(visual: Pick<TableVisual, 'hidden_columns'> | undefined): ReadonlySet<string> {
  return new Set(visual?.hidden_columns);
}

/** Colunas que o cartão desenha. */
export function visibleColumns<T extends { name: string }>(
  columns: readonly T[],
  visual: Pick<TableVisual, 'hidden_columns'> | undefined,
): T[] {
  const hidden = hiddenColumns(visual);
  return hidden.size ? columns.filter((c) => !hidden.has(c.name)) : [...columns];
}

/** Altura visível do cartão: a da cena quando há colunas escondidas, senão a do cartão completo. */
export function cardHeightOf(table: Pick<Table, 'columns'>, visual: Pick<TableVisual, 'h' | 'hidden_columns'> | undefined): number {
  return visual?.hidden_columns?.length ? visual.h : cardH(table.columns.length);
}
