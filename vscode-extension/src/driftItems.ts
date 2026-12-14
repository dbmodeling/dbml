/**
 * Diferenças entre o banco e o modelo em itens escolhíveis: cada um guarda a sua parte do
 * `SchemaDiff`, que o núcleo sabe levar sozinha para o DBML. Módulo puro.
 */

export type ChangeKind = 'added' | 'removed' | 'modified';

interface Named {
  name: string;
  schema?: string | null;
}
interface DiffColumn extends Named {
  ty: string;
}
interface DiffIndex {
  name?: string | null;
  columns: Array<{ value: string }>;
}
interface DiffRef {
  from: { table: string; schema?: string | null; columns: string[] };
  to: { table: string; schema?: string | null; columns: string[] };
}
type Change<T, M = { before: T; after: T }> =
  | { kind: 'added' | 'removed'; value: T }
  | { kind: 'modified'; value: M };
interface ModifiedTable extends Named {
  props: unknown;
  columns: Change<DiffColumn>[];
  indexes: Change<DiffIndex>[];
}
interface ModifiedEnum extends Named {
  values: Change<Named>[];
}

/** Espelho de `schema::SchemaDiff`, do banco (base) para o modelo (head). */
export interface SchemaDiff {
  tables: Change<Named, ModifiedTable>[];
  enums: Change<Named, ModifiedEnum>[];
  refs: Change<DiffRef>[];
}

export interface DriftItem {
  kind: ChangeKind;
  label: string;
  detail: string;
  change: SchemaDiff;
}

const qualified = (schema: string | null | undefined, name: string): string => (schema ? `${schema}.${name}` : name);
const after = <T>(change: Change<T>): T => (change.kind === 'modified' ? change.value.after : change.value);
const endpoint = (e: DiffRef['from']): string => `${qualified(e.schema, e.table)}.${e.columns.join(', ')}`;
const only = (part: Partial<SchemaDiff>): SchemaDiff => ({ tables: [], enums: [], refs: [], ...part });

function columnDetail(change: Change<DiffColumn>): string {
  if (change.kind !== 'modified') return change.value.ty;
  const { before, after: now } = change.value;
  return before.ty === now.ty ? now.ty : `${before.ty} → ${now.ty}`;
}

export function driftItems(diff: SchemaDiff): DriftItem[] {
  const items: DriftItem[] = [];
  const push = (kind: ChangeKind, label: string, detail: string, change: Partial<SchemaDiff>): void => {
    items.push({ kind, label, detail, change: only(change) });
  };
  for (const table of diff.tables) {
    const name = qualified(table.value.schema, table.value.name);
    if (table.kind !== 'modified') {
      push(table.kind, name, 'Table', { tables: [table] });
      continue;
    }
    const empty: ModifiedTable = { ...table.value, props: null, columns: [], indexes: [] };
    const part = (value: Partial<ModifiedTable>): Partial<SchemaDiff> => ({
      tables: [{ kind: 'modified', value: { ...empty, ...value } }],
    });
    if (table.value.props) push('modified', name, 'Table', part({ props: table.value.props }));
    for (const c of table.value.columns) push(c.kind, `${name}.${after(c).name}`, columnDetail(c), part({ columns: [c] }));
    for (const i of table.value.indexes) {
      const index = after(i);
      push(i.kind, `${name} · ${index.name || `(${index.columns.map((c) => c.value).join(', ')})`}`, 'index', part({ indexes: [i] }));
    }
  }
  for (const e of diff.enums) {
    const name = qualified(e.value.schema, e.value.name);
    if (e.kind !== 'modified') {
      push(e.kind, name, 'Enum', { enums: [e] });
      continue;
    }
    const value = e.value;
    for (const v of value.values) {
      push(v.kind, `${name}.${after(v).name}`, 'Enum', { enums: [{ kind: 'modified', value: { ...value, values: [v] } }] });
    }
  }
  for (const r of diff.refs) {
    const ref = after(r);
    push(r.kind, `${endpoint(ref.from)} → ${endpoint(ref.to)}`, 'Ref', { refs: [r] });
  }
  return items;
}

/** Junta as partes escolhidas num diff só; o núcleo aceita a mesma tabela mais de uma vez. */
export function mergeChanges(items: readonly DriftItem[]): SchemaDiff {
  return only({
    tables: items.flatMap((i) => i.change.tables),
    enums: items.flatMap((i) => i.change.enums),
    refs: items.flatMap((i) => i.change.refs),
  });
}
