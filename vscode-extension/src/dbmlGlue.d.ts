/**
 * `dbml-wasm-glue` é o JS gerado pelo wasm-bindgen (`packages/canvas-web/src/wasm/dbml_wasm.js`).
 * O esbuild (`esbuild.js`) e o vitest (`vitest.config.ts`) apontam este nome para o arquivo real;
 * aqui só ficam as funções que o host usa.
 */
declare module 'dbml-wasm-glue' {
  export function initSync(module: { module: BufferSource }): unknown;
  export function import_sql_ddl(sql: string, dialect: string): unknown;
  export function export_sql_ddl(source: string, dialect: string): string;
  export function export_sql_with_records(source: string, dialect: string, includeRecords: boolean): string;
  export function parse_and_analyze(source: string): unknown;
  export function export_docs_markdown(source: string, title: string): string;
  export function import_conflicts(existing: string, incoming: string): string[];
  export function migration_sql(request: unknown): unknown;
  export function drift_report(model: string, database: string, dialect: string, schemas: string[]): unknown;
  export function bring_to_model(model: string, changes: unknown): string;
}
