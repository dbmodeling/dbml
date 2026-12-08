import {
  INSPECTOR_METRICS as M,
  SQL_TYPES,
  TYPE_OPTION_KIND,
  type InspectorText,
  type TypeOptionKind,
} from './inspector-constants.js';
import type { SchemaTable } from './scene-types.js';

/** Uma sugestão do combobox de Tipo. */
export interface TypeOption {
  value: string;
  kind: TypeOptionKind;
  description: string;
}

export interface TypeOptionsInput {
  /** O que o usuário digitou; vazio lista tudo. */
  query: string;
  /** Nomes dos enums do esquema. */
  enums: readonly string[];
  /** Tipos que já aparecem em colunas do esquema. */
  used: readonly string[];
  text: InspectorText;
  limit?: number;
}

/** Nomes de entidade DBML aceitos nos campos de nome (letras, números e `_`, como o Desktop). */
const IDENTIFIER = /^[\p{L}\p{N}_]+$/u;

export function isValidIdentifier(name: string): boolean {
  return IDENTIFIER.test(name);
}

/** Tipos distintos usados nas colunas do esquema, na ordem em que aparecem. */
export function usedColumnTypes(tables: readonly SchemaTable[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const table of tables) {
    for (const col of table.columns) {
      if (!col.ty || seen.has(col.ty)) continue;
      seen.add(col.ty);
      out.push(col.ty);
    }
  }
  return out;
}

/**
 * Sugestões de Tipo: tipos SQL comuns, enums do esquema e tipos já usados nas colunas.
 * A busca ignora a caixa; quem começa com a consulta vem antes de quem só a contém.
 */
export function buildTypeOptions(input: TypeOptionsInput): TypeOption[] {
  const { text, enums, used, query } = input;
  const limit = input.limit ?? M.TYPE_OPTIONS_MAX;
  const q = query.trim().toLowerCase();

  const all: TypeOption[] = [
    ...SQL_TYPES.map((t) => ({ value: t.value, kind: TYPE_OPTION_KIND.SQL, description: text[t.descKey] })),
    ...enums.map((value) => ({ value, kind: TYPE_OPTION_KIND.ENUM, description: text.TYPE_KIND_ENUM })),
    ...used.map((value) => ({ value, kind: TYPE_OPTION_KIND.USED, description: text.TYPE_KIND_USED })),
  ];

  const seen = new Set<string>();
  const unique = all.filter((o) => {
    const key = o.value.toLowerCase();
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });

  if (!q) return unique.slice(0, limit);
  const starts = unique.filter((o) => o.value.toLowerCase().startsWith(q));
  const contains = unique.filter((o) => !o.value.toLowerCase().startsWith(q) && o.value.toLowerCase().includes(q));
  return [...starts, ...contains].slice(0, limit);
}
