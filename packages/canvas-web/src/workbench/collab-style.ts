/**
 * Diferença de estilo (cor de tabela/grupo e collapse) entre dois layouts LOCAIS consecutivos, para
 * publicar na sala só o que o usuário mudou (espelha `vscode-extension/src/collab/layoutSync.ts`).
 */

import type { CollabLayoutSnapshot } from '../../../collab-protocol/src/index';

export const STYLE_CHANGE = {
  TABLE_COLOR: 'table_color',
  GROUP_COLOR: 'group_color',
  GROUP_COLLAPSED: 'group_collapsed',
} as const;

export type StyleChange =
  | { kind: typeof STYLE_CHANGE.TABLE_COLOR; key: string; color: string | null }
  | { kind: typeof STYLE_CHANGE.GROUP_COLOR; key: string; color: string | null }
  | { kind: typeof STYLE_CHANGE.GROUP_COLLAPSED; key: string; collapsed: boolean };

type Style = Pick<CollabLayoutSnapshot, 'colors' | 'groups'>;

/**
 * Compara com o layout local anterior, não com a sala: um layout defasado (que nunca viu a cor
 * remota) não "apaga" nada, porque a chave também não existia no anterior.
 */
export function diffStyle(prev: Style, next: Style): StyleChange[] {
  const out: StyleChange[] = [];
  for (const key of new Set([...Object.keys(prev.colors), ...Object.keys(next.colors)])) {
    if (prev.colors[key] !== next.colors[key]) out.push({ kind: STYLE_CHANGE.TABLE_COLOR, key, color: next.colors[key] ?? null });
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
