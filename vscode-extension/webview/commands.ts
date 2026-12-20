import { EDIT_ACTION, NULL_LITERAL } from './constants.js';
import type { SchemaIndex } from './scene-types.js';

/**
 * Comando semântico entregue ao `apply_command` do `dbml-wasm` (serde adjacente: `action` + `payload`).
 * Quem converte em texto é o núcleo; o webview nunca monta patch à mão (design D6).
 */
export interface EditCommand {
  action: string;
  payload: Record<string, unknown>;
}

export const addTable = (): EditCommand => ({ action: EDIT_ACTION.ADD_TABLE, payload: { name: null } });

export const addEnum = (): EditCommand => ({ action: EDIT_ACTION.ADD_ENUM, payload: { name: null } });

export const deleteTables = (names: readonly string[]): EditCommand => ({
  action: EDIT_ACTION.DELETE_TABLES,
  payload: { names: [...names] },
});

export const renameTable = (oldName: string, newName: string): EditCommand => ({
  action: EDIT_ACTION.RENAME_TABLE,
  payload: { old_name: oldName, new_name: newName },
});

export const setTableColor = (table: string, color: string | null): EditCommand => ({
  action: EDIT_ACTION.SET_TABLE_COLOR,
  payload: { table, color },
});

export const setTableNote = (table: string, note: string | null): EditCommand => ({
  action: EDIT_ACTION.SET_TABLE_NOTE,
  payload: { table, note },
});

export const addColumn = (table: string, name: string | null = null, ty: string | null = null): EditCommand => ({
  action: EDIT_ACTION.ADD_COLUMN,
  payload: { table, name, ty },
});

export const deleteColumn = (table: string, column: string): EditCommand => ({
  action: EDIT_ACTION.DELETE_COLUMN,
  payload: { table, column },
});

export const renameColumn = (table: string, oldName: string, newName: string): EditCommand => ({
  action: EDIT_ACTION.RENAME_COLUMN,
  payload: { table, old_name: oldName, new_name: newName },
});

export const setColumnType = (table: string, column: string, ty: string): EditCommand => ({
  action: EDIT_ACTION.SET_COLUMN_TYPE,
  payload: { table, column, ty },
});

export const setColumnFlag = (table: string, column: string, flag: string, value: boolean): EditCommand => ({
  action: EDIT_ACTION.SET_COLUMN_FLAG,
  payload: { table, column, flag, value },
});

/** FK de `table.column` para a PK de `toTable`, escolhida pelo usuário (issue 239). */
export const addFkRef = (table: string, column: string, toTable: string): EditCommand => ({
  action: EDIT_ACTION.ADD_FK_REF,
  payload: { table, column, to_table: toTable },
});

export const setColumnDefault = (table: string, column: string, defaultValue: string | null): EditCommand => ({
  action: EDIT_ACTION.SET_COLUMN_DEFAULT,
  payload: { table, column, default_value: defaultValue },
});

export const setColumnCheck = (table: string, column: string, check: string | null): EditCommand => ({
  action: EDIT_ACTION.SET_COLUMN_CHECK,
  payload: { table, column, check },
});

export const setColumnNote = (table: string, column: string, note: string | null): EditCommand => ({
  action: EDIT_ACTION.SET_COLUMN_NOTE,
  payload: { table, column, note },
});

export const addIndex = (table: string, index: SchemaIndex): EditCommand => ({
  action: EDIT_ACTION.ADD_INDEX,
  payload: { table, index },
});

export const updateIndex = (table: string, indexIdx: number, index: SchemaIndex): EditCommand => ({
  action: EDIT_ACTION.UPDATE_INDEX,
  payload: { table, index_idx: indexIdx, index },
});

export const deleteIndex = (table: string, indexIdx: number): EditCommand => ({
  action: EDIT_ACTION.DELETE_INDEX,
  payload: { table, index_idx: indexIdx },
});

export const deleteEnum = (name: string): EditCommand => ({ action: EDIT_ACTION.DELETE_ENUM, payload: { name } });

export const renameEnum = (oldName: string, newName: string): EditCommand => ({
  action: EDIT_ACTION.RENAME_ENUM,
  payload: { old_name: oldName, new_name: newName },
});

export const addEnumValue = (enumName: string, value: string | null = null): EditCommand => ({
  action: EDIT_ACTION.ADD_ENUM_VALUE,
  payload: { enum_name: enumName, value },
});

export const deleteEnumValue = (enumName: string, value: string): EditCommand => ({
  action: EDIT_ACTION.DELETE_ENUM_VALUE,
  payload: { enum_name: enumName, value },
});

export const renameEnumValue = (enumName: string, oldValue: string, newValue: string): EditCommand => ({
  action: EDIT_ACTION.RENAME_ENUM_VALUE,
  payload: { enum_name: enumName, old_value: oldValue, new_value: newValue },
});

export const reorderEnumValue = (enumName: string, value: string, up: boolean): EditCommand => ({
  action: EDIT_ACTION.REORDER_ENUM_VALUE,
  payload: { enum_name: enumName, value, up },
});

/** Move a coluna `delta` posições dentro da tabela (-1 sobe, +1 desce); fora dos limites o núcleo não muda nada. */
export const moveColumn = (table: string, column: string, delta: number): EditCommand => ({
  action: EDIT_ACTION.MOVE_COLUMN,
  payload: { table, column, delta },
});

/** Cola as tabelas do DBML `dbml` (renomeia as que colidem); lança erro se o texto não tem tabela. */
export const pasteTables = (dbml: string): EditCommand => ({
  action: EDIT_ACTION.PASTE_TABLES,
  payload: { dbml },
});

export const duplicateTables = (names: readonly string[]): EditCommand => ({
  action: EDIT_ACTION.DUPLICATE_TABLES,
  payload: { names: [...names] },
});

export interface RefEnds {
  fromTable: string;
  fromCol: string;
  toTable: string;
  toCol: string;
}

/**
 * Sem `fromCol`: "Ligar tabela" (o núcleo cria a FK no destino). Com ela: relação por arraste (issue 307),
 * para `toCol` ou, sem ela, para a PK única do destino.
 */
export const addRef = (fromTable: string, toTable: string, fromCol = '', toCol = ''): EditCommand => ({
  action: EDIT_ACTION.ADD_REF,
  payload: { from_table: fromTable, from_col: fromCol, to_table: toTable, to_col: toCol },
});

export const deleteRef = (ends: RefEnds): EditCommand => ({
  action: EDIT_ACTION.DELETE_REF,
  payload: { from_table: ends.fromTable, from_col: ends.fromCol, to_table: ends.toTable, to_col: ends.toCol },
});

export const updateRef = (
  ends: RefEnds,
  kind: string,
  onDelete: string | null,
  onUpdate: string | null
): EditCommand => ({
  action: EDIT_ACTION.UPDATE_REF,
  payload: {
    from_table: ends.fromTable,
    from_col: ends.fromCol,
    to_table: ends.toTable,
    to_col: ends.toCol,
    kind,
    on_delete: onDelete,
    on_update: onUpdate,
  },
});

export const groupTables = (tables: readonly string[], name: string | null = null): EditCommand => ({
  action: EDIT_ACTION.GROUP_TABLES,
  payload: { name, tables: [...tables] },
});

export const ungroupTable = (table: string): EditCommand => ({
  action: EDIT_ACTION.UNGROUP_TABLE,
  payload: { table },
});

export const ungroupTables = (tables: readonly string[]): EditCommand => ({
  action: EDIT_ACTION.UNGROUP_TABLES,
  payload: { tables: [...tables] },
});

export const addColumnPreset = (table: string, preset: string): EditCommand => ({
  action: EDIT_ACTION.ADD_COLUMN_PRESET,
  payload: { table, preset },
});

export const createJunctionTable = (leftTable: string, rightTable: string, junctionName: string | null = null): EditCommand => ({
  action: EDIT_ACTION.CREATE_JUNCTION_TABLE,
  payload: { left_table: leftTable, right_table: rightTable, junction_name: junctionName },
});

/** Dono de uma propriedade customizada (`target_kind` do núcleo). */
export interface PropertyOwner {
  target_kind: 'table' | 'column' | 'group';
  target: string;
  column?: string;
}

export const addCustomProperty = (owner: PropertyOwner): EditCommand => ({
  action: EDIT_ACTION.ADD_CUSTOM_PROPERTY,
  payload: { ...owner },
});

/** `null` remove a propriedade; texto que não é literal DBML é colocado entre aspas pelo núcleo. */
export const setCustomProperty = (owner: PropertyOwner, key: string, value: string | null): EditCommand => ({
  action: EDIT_ACTION.SET_CUSTOM_PROPERTY,
  payload: { ...owner, key, value },
});

export const renameCustomProperty = (owner: PropertyOwner, oldKey: string, newKey: string): EditCommand => ({
  action: EDIT_ACTION.RENAME_CUSTOM_PROPERTY,
  payload: { ...owner, old_key: oldKey, new_key: newKey },
});

export const addRecordRow = (table: string, columns: readonly string[]): EditCommand => ({
  action: EDIT_ACTION.ADD_RECORD_ROW,
  payload: { table, columns: [...columns], values: columns.map(() => NULL_LITERAL) },
});

export const deleteRecordRow = (table: string, rowIndex: number): EditCommand => ({
  action: EDIT_ACTION.DELETE_RECORD_ROW,
  payload: { table, row_index: rowIndex },
});

export const updateRecordCell = (table: string, rowIndex: number, columnIndex: number, input: string): EditCommand => ({
  action: EDIT_ACTION.UPDATE_RECORD_CELL,
  payload: { table, row_index: rowIndex, column_index: columnIndex, input },
});

/** Coluna herdada de `TablePartial`: some do partial (todas as tabelas) ou só desta tabela. */
export const deleteInheritedColumn = (table: string, column: string, fromPartial: boolean): EditCommand => ({
  action: EDIT_ACTION.DELETE_INHERITED_COLUMN,
  payload: { table, column, from_partial: fromPartial },
});
