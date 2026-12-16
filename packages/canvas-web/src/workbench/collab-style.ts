/**
 * Diferença de estilo (cor de tabela/grupo, detalhe e collapse) entre dois layouts LOCAIS consecutivos,
 * para publicar na sala só o que o usuário mudou (espelha `vscode-extension/src/collab/layoutSync.ts`).
 */

import { COLLAB_DETAIL_LEVEL, type CollabDetailLevel, type CollabLayoutSnapshot } from '../../../collab-protocol/src/index';

export const STYLE_CHANGE = {
  TABLE_COLOR: 'table_color',
  DETAIL_DEFAULT: 'detail_default',
  TABLE_DETAIL: 'table_detail',
  GROUP_COLOR: 'group_color',
  GROUP_COLLAPSED: 'group_collapsed',
} as const;

export type StyleChange =
  | { kind: typeof STYLE_CHANGE.TABLE_COLOR; key: string; color: string | null }
  | { kind: typeof STYLE_CHANGE.DETAIL_DEFAULT; level: CollabDetailLevel | null }
  | { kind: typeof STYLE_CHANGE.TABLE_DETAIL; key: string; level: CollabDetailLevel | null }
  | { kind: typeof STYLE_CHANGE.GROUP_COLOR; key: string; color: string | null }
  | { kind: typeof STYLE_CHANGE.GROUP_COLLAPSED; key: string; collapsed: boolean };

export type LayoutStyleSnapshot = Pick<CollabLayoutSnapshot, 'colors' | 'groups' | 'detail'>;

/**
 * Compara com o layout local anterior, não com a sala: um layout defasado (que nunca viu a cor
 * remota) não "apaga" nada, porque a chave também não existia no anterior.
 */
export function diffStyle(prev: LayoutStyleSnapshot, next: LayoutStyleSnapshot): StyleChange[] {
  const out: StyleChange[] = [];
  for (const key of new Set([...Object.keys(prev.colors), ...Object.keys(next.colors)])) {
    if (prev.colors[key] !== next.colors[key]) {
      out.push({ kind: STYLE_CHANGE.TABLE_COLOR, key, color: next.colors[key] ?? null });
    }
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
    if (before?.color !== after?.color) {
      out.push({ kind: STYLE_CHANGE.GROUP_COLOR, key, color: after?.color ?? null });
    }
    if ((before?.collapsed ?? false) !== (after?.collapsed ?? false)) {
      out.push({ kind: STYLE_CHANGE.GROUP_COLLAPSED, key, collapsed: after?.collapsed ?? false });
    }
  }
  return out;
}
