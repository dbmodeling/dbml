/**
 * Preview da migração SQL do modo Comparar: gera o script no Wasm (`migration_sql`) e desenha o
 * painel (dialeto, up/down, avisos e renomeações). Funções puras: o `DiffController` guarda o
 * estado e reage aos cliques.
 */

import { DIFF_ACT, MIGRATION_DIALECTS, MIGRATION_DIRECTION, MIGRATION_WARNING } from '../constants';
import { diagnosticMessage, t } from '../i18n';
import { iconSvg } from '../icons';
import { escHtml } from '../panels';
import type { MigrationResult, MigrationWarning, MigrationWarningCode, SqlDialectId, WasmApi } from '../types';
import type { DatabaseSource } from './state';

export type MigrationDirection = (typeof MIGRATION_DIRECTION)[keyof typeof MIGRATION_DIRECTION];

export interface MigrationState {
  dialect: SqlDialectId;
  direction: MigrationDirection;
  /** Renomeações declaradas (`antigo=novo`). */
  renames: string[];
  outcome: { ok: true; result: MigrationResult } | { ok: false; message: string };
}

/** Gera o script de `base` para `head`; a falha vira mensagem no próprio painel. */
export function generateMigration(
  wasm: Pick<WasmApi, 'migration_sql'> | undefined,
  base: string,
  head: string,
  choice: Pick<MigrationState, 'dialect' | 'renames'>,
  database?: DatabaseSource
): MigrationState['outcome'] {
  if (!wasm?.migration_sql) return { ok: false, message: t('Este ambiente não gera migrações.') };
  try {
    const result = wasm.migration_sql({
      base,
      head,
      dialect: database?.dialect ?? choice.dialect,
      renames: choice.renames,
      database: database !== undefined,
      schemas: database?.schemas ?? [],
    });
    return { ok: true, result };
  } catch (e) {
    return { ok: false, message: diagnosticMessage(e instanceof Error ? e.message : String(e)) };
  }
}

/** Texto do script na direção escolhida; vazio quando não há o que migrar. */
export function migrationScript(state: MigrationState): string {
  return state.outcome.ok ? state.outcome.result[state.direction] : '';
}

const WARNING_TEXT: Record<MigrationWarningCode, string> = {
  [MIGRATION_WARNING.TABLE_DROPPED]: 'Remove a tabela {} com todas as linhas.',
  [MIGRATION_WARNING.COLUMN_DROPPED]: 'Remove a coluna {} com os dados dela.',
  [MIGRATION_WARNING.TYPE_NARROWED]: 'Estreita o tipo de {}: valores atuais podem não caber.',
  [MIGRATION_WARNING.NOT_NULL_WITHOUT_DEFAULT]: '{} passa a ser not null sem default: falha se houver linhas sem valor.',
  [MIGRATION_WARNING.ENUM_VALUE_REMOVED]: 'Remove o valor de enum {}: as linhas que o usam ficam inválidas.',
  [MIGRATION_WARNING.POSSIBLE_RENAME]: 'Parece uma renomeação: {}',
  [MIGRATION_WARNING.UNSUPPORTED]: 'O dialeto não muda o auto-incremento de {}: faça à mão.',
  [MIGRATION_WARNING.TABLE_REBUILT]: 'Recria a tabela {}: os triggers e os índices parciais dela se perdem.',
  [MIGRATION_WARNING.CHECK_BLOCKS_RENAME]: 'Renomear {} falha se um check do banco usar a coluna: remova-o antes.',
  [MIGRATION_WARNING.NEEDS_EMPTY_COLUMN]: 'Muda o tipo de {}: o Oracle só aceita com a coluna vazia.',
};

const arrow = (hint: string): string => hint.replace('=', ' → ');

export const warningText = (w: MigrationWarning): string =>
  t(WARNING_TEXT[w.code] ?? '{}', w.code === MIGRATION_WARNING.POSSIBLE_RENAME ? arrow(w.target) : w.target);

const renameButton = (hint: string, on: boolean): string =>
  `<button type="button" class="btn sm" data-act="${DIFF_ACT.RENAME}" data-rename="${escHtml(hint)}" aria-pressed="${on}">${escHtml(t(on ? 'Desfazer renomeação' : 'Foi renomeado'))}</button>`;

function warningRow(w: MigrationWarning): string {
  const action = w.code === MIGRATION_WARNING.POSSIBLE_RENAME ? renameButton(w.target, false) : '';
  const color = w.destructive ? 'var(--danger)' : 'var(--warning)';
  return `<li class="mig-warn">${iconSvg('TriangleAlert', 13, color)}<div><div>${escHtml(warningText(w))}</div>${action}</div></li>`;
}

const renameRow = (hint: string): string =>
  `<li class="mig-warn">${iconSvg('CircleCheck', 13, 'var(--ok)')}<div><div>${escHtml(t('Renomeado: {}', arrow(hint)))}</div>${renameButton(hint, true)}</div></li>`;

const choices = (items: ReadonlyArray<{ id: string; label: string }>, current: string, act: string, label: string): string =>
  `<div class="mig-choices" role="group" aria-label="${escHtml(label)}">${items
    .map((i) => `<button type="button" class="mig-choice ${i.id === current ? 'on' : ''}" data-act="${act}" data-choice="${i.id}" aria-pressed="${i.id === current}">${escHtml(i.label)}</button>`)
    .join('')}</div>`;

/** Corpo do painel: controles, avisos e script. `database` fixa o dialeto no do banco. */
export function renderMigration(state: MigrationState, database?: DatabaseSource): string {
  const dialects = database ? '' : choices(MIGRATION_DIALECTS, state.dialect, DIFF_ACT.DIALECT, t('Dialeto SQL'));
  const directions = choices(
    [
      { id: MIGRATION_DIRECTION.UP, label: t('Aplicar (up)') },
      { id: MIGRATION_DIRECTION.DOWN, label: t('Desfazer (down)') },
    ],
    state.direction,
    DIFF_ACT.DIRECTION,
    t('Sentido da migração')
  );
  const back = `<button type="button" class="btn sm ghost" data-act="${DIFF_ACT.MIGRATION_CLOSE}">${iconSvg('ArrowLeft', 13)}${escHtml(t('Voltar às diferenças'))}</button>`;
  return `<div class="mig">${back}${dialects}${directions}${outcomeHtml(state)}</div>`;
}

function outcomeHtml(state: MigrationState): string {
  if (!state.outcome.ok) {
    return `<div class="pempty diff-note" role="alert">${iconSvg('TriangleAlert', 14, 'var(--warning)')}<span>${escHtml(state.outcome.message)}</span></div>`;
  }
  const up = state.direction === MIGRATION_DIRECTION.UP;
  const { result } = state.outcome;
  const warnings = up ? result.warnings : result.down_warnings;
  const rows = [
    ...(up ? state.renames.map(renameRow) : []),
    // A renomeação se declara uma vez só, no sentido do up.
    ...warnings.filter((w) => up || w.code !== MIGRATION_WARNING.POSSIBLE_RENAME).map(warningRow),
  ];
  const list = rows.length ? `<ul class="mig-warns" aria-label="${escHtml(t('Avisos da migração'))}">${rows.join('')}</ul>` : '';
  const script = migrationScript(state);
  if (!script) {
    return `${list}<div class="pempty diff-note" role="status">${iconSvg('CircleCheck', 14, 'var(--ok)')}<span>${escHtml(t('Nada muda no banco: não há o que migrar.'))}</span></div>`;
  }
  return `${list}<div class="mig-actions">
      <button type="button" class="btn sm" data-act="${DIFF_ACT.COPY_SQL}">${iconSvg('Copy', 13)}${escHtml(t('Copiar'))}</button>
      <button type="button" class="btn sm" data-act="${DIFF_ACT.SAVE_SQL}">${iconSvg('Download', 13)}${escHtml(t('Salvar .sql'))}</button>
    </div>
    <pre class="mig-sql" tabindex="0" aria-label="${escHtml(t('Script SQL'))}">${escHtml(script)}</pre>`;
}
