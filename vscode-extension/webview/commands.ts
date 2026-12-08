import { EDIT_ACTION } from './constants.js';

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

export const deleteEnum = (name: string): EditCommand => ({ action: EDIT_ACTION.DELETE_ENUM, payload: { name } });

export interface RefEnds {
  fromTable: string;
  fromCol: string;
  toTable: string;
  toCol: string;
}

export const deleteRef = (ends: RefEnds): EditCommand => ({
  action: EDIT_ACTION.DELETE_REF,
  payload: { from_table: ends.fromTable, from_col: ends.fromCol, to_table: ends.toTable, to_col: ends.toCol },
});

export const groupTables = (tables: readonly string[]): EditCommand => ({
  action: EDIT_ACTION.GROUP_TABLES,
  payload: { name: null, tables: [...tables] },
});

export const ungroupTables = (tables: readonly string[]): EditCommand => ({
  action: EDIT_ACTION.UNGROUP_TABLES,
  payload: { tables: [...tables] },
});
