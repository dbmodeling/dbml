/**
 * Nível de detalhe do cartão de tabela (todas as colunas, só chaves, só cabeçalho): leitura do
 * sidecar, ciclo e altura/colunas visíveis. A altura e as colunas escondidas vêm da cena do núcleo;
 * aqui só há o helper único que as lê.
 */

import { cardH } from './glass';
import type { CardDetail, CardDetailSaved, Table, TableVisual } from './types';

/** Níveis gravados por tabela qualificada (`full` não é gravado). */
export type DetailMap = Record<string, CardDetailSaved>;

const SAVED_LEVELS: readonly CardDetailSaved[] = ['keys', 'header'];

const NEXT_LEVEL: Record<CardDetail, CardDetail> = { full: 'keys', keys: 'header', header: 'full' };

/** Próximo nível do ciclo: todas as colunas, só chaves, só cabeçalho e de volta (`DetailLevel::next`). */
export function nextDetail(level: CardDetail): CardDetail {
  return NEXT_LEVEL[level];
}

/** Lê o campo `detail` do sidecar; valor inválido (tabela ou nível) é ignorado. */
export function parseDetail(raw: unknown): DetailMap {
  const out: DetailMap = {};
  if (typeof raw !== 'object' || raw === null || Array.isArray(raw)) return out;
  for (const [table, level] of Object.entries(raw)) {
    if (SAVED_LEVELS.includes(level as CardDetailSaved)) out[table] = level as CardDetailSaved;
  }
  return out;
}

/** Nível de `table` (`full` quando não há entrada). */
export function detailOf(levels: DetailMap, table: string): CardDetail {
  return levels[table] ?? 'full';
}

/** Copia `levels` com `table` no nível `level`; `full` remove a entrada. */
export function withDetail(levels: DetailMap, table: string, level: CardDetail): DetailMap {
  const { [table]: _removed, ...rest } = levels;
  return level === 'full' ? rest : { ...rest, [table]: level };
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
