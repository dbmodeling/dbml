/**
 * `dbml-wasm-glue` é o JS gerado pelo wasm-bindgen (`packages/canvas-web/src/wasm/dbml_wasm.js`).
 * O esbuild (`esbuild.js`) e o vitest (`vitest.config.ts`) apontam este nome para o arquivo real;
 * aqui só ficam as funções que o host usa.
 */
declare module 'dbml-wasm-glue' {
  export function initSync(module: { module: BufferSource }): unknown;
  export function import_sql_ddl(sql: string, dialect: string): unknown;
  export function import_sql_ddl_into(sql: string, dialect: string, existing: string): unknown;
  export function export_sql_ddl(source: string, dialect: string): string;
  export function export_sql_with_records(source: string, dialect: string, includeRecords: boolean): string;
  export function parse_and_analyze(source: string): unknown;
  export function export_docs_markdown(source: string, title: string): string;
  export function import_conflicts(existing: string, incoming: string): string[];
  export function migration_sql(request: unknown): unknown;
  export function drift_report(model: string, database: string, dialect: string, schemas: string[]): unknown;
  export function bring_to_model(model: string, changes: unknown): string;
  export function parse_connection_url(url: string): unknown;
  export function parse_saved_connections(json: string): unknown;
  export function apply_saved_op(state_json: string, op_val: unknown): unknown;
  export function suggest_connection_name(conn_val: unknown): string;
  export function search_saved_connections(state_val: unknown, query: string): unknown;
  export function sorted_saved_connections_view(state_val: unknown): unknown;
  export function find_duplicate_connection(state_val: unknown, candidate_val: unknown): unknown;
  export function has_connection_name_clash(
    state_val: unknown,
    name: string,
    group_id?: string | null,
    exclude_id?: string | null
  ): boolean;
  export function migrate_legacy_connection(
    dialect: string,
    connection_string: string,
    id: string,
    name?: string | null
  ): unknown;
}
