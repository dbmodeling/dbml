/**
 * Rótulos de relações compartilhados entre o host (árvore Relationships) e o webview (seleção e
 * `reveal` de arestas). Sem dependência de `vscode` nem do DOM.
 */
import type { OutlineRef, OutlineRefEnd } from './protocol.js';

export const REF_ARROW = '→';
export const REF_END_SEPARATOR = '.';
export const REF_COLUMNS_JOIN = ', ';

function refEndLabel(end: OutlineRefEnd): string {
  const columns = end.columns.length === 1 ? end.columns[0] : `(${end.columns.join(REF_COLUMNS_JOIN)})`;
  return `${end.table}${REF_END_SEPARATOR}${columns}`;
}

/** Rótulo de uma ref: `orders.user_id → users.id`. */
export function refLabel(ref: OutlineRef): string {
  return `${refEndLabel(ref.from)} ${REF_ARROW} ${refEndLabel(ref.to)}`;
}

/** Nome com o qual o host pede ao diagrama para revelar a ref: o nome declarado, ou o próprio rótulo. */
export const refElementName = (ref: OutlineRef): string => ref.name ?? refLabel(ref);
