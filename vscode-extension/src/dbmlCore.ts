import * as glue from 'dbml-wasm-glue';
import type {
  ApplySavedOpResult,
  ConnectionCandidate,
  ConnectionId,
  GroupId,
  LegacyMigrationResult,
  SavedConnection,
  SavedConnections,
  SavedConnectionsWasmApi,
  SavedOp,
  SortedConnectionsView,
} from '../shared/saved-types.js';
import { MERMAID_DOC_TITLE, MERMAID_FENCE, type SqlDialect } from './constants.js';
import type { SchemaDiff } from './driftItems.js';

export interface SqlImportWarning {
  line: number;
  column: number;
  message: string;
}

export interface SqlImportResult {
  dbml: string;
  warnings: SqlImportWarning[];
}

export interface MigrationRequest {
  base: string;
  head: string;
  dialect: SqlDialect;
  /** Renomeações declaradas (`antigo=novo`). */
  renames: string[];
  /** `base` veio de um banco, com os nomes reais das constraints. */
  database: boolean;
  schemas: string[];
}

export interface MigrationWarning {
  code: string;
  target: string;
  destructive: boolean;
}

/** Scripts vazios quando nada muda no banco. */
export interface MigrationResult {
  up: string;
  down: string;
  warnings: MigrationWarning[];
  down_warnings: MigrationWarning[];
}

/** O que o host precisa do núcleo DBML (o mesmo `dbml-wasm` do diagrama). */
export interface DbmlCore extends SavedConnectionsWasmApi {
  /**
   * Com `existing` (DBML do documento ativo, modo Insert), FKs para as tabelas dele viram `Ref`;
   * sem ele, só o próprio SQL conta como destino.
   */
  importSql(sql: string, dialect: SqlDialect, existing?: string): SqlImportResult;
  /** DDL; `withRecords` acrescenta `INSERT` dos blocos `Records`. */
  exportSql(source: string, dialect: SqlDialect, withRecords: boolean): string;
  /** Alguma tabela tem dados de exemplo (`Records`). */
  hasRecords(source: string): boolean;
  exportMermaid(source: string): string;
  /** Nomes que já existem em `existing` e voltam a aparecer em `incoming`. */
  importConflicts(existing: string, incoming: string): string[];
  migration(request: MigrationRequest): MigrationResult;
  /** Diferenças do banco (base) para o modelo (head). */
  drift(model: string, database: string, dialect: SqlDialect, schemas: string[]): SchemaDiff;
  /** Texto do modelo com o lado do banco de `changes`. */
  bringToModel(model: string, changes: SchemaDiff): string;
}

/** Primeira cerca ```mermaid ... ``` do Markdown de documentação do núcleo. */
export function extractMermaid(markdown: string): string {
  const lines = markdown.split('\n');
  const start = lines.findIndex((line) => line.trim() === MERMAID_FENCE.OPEN);
  if (start < 0) return '';
  const body: string[] = [];
  for (const line of lines.slice(start + 1)) {
    if (line.trim() === MERMAID_FENCE.CLOSE) break;
    body.push(line);
  }
  return `${body.join('\n')}\n`;
}

let initialized = false;

/** Subconjunto de `DbmlCore` com a ponte Wasm de conexões salvas. */
export function createSavedConnectionsApi(wasmBytes: Uint8Array): SavedConnectionsWasmApi {
  if (!initialized) {
    glue.initSync({ module: wasmBytes });
    initialized = true;
  }
  return {
    parse_saved_connections: (json: string) => glue.parse_saved_connections(json) as SavedConnections,
    apply_saved_op: (stateJson: string, op: SavedOp) => glue.apply_saved_op(stateJson, op) as ApplySavedOpResult,
    suggest_connection_name: (conn: ConnectionCandidate) => glue.suggest_connection_name(conn),
    search_saved_connections: (state: SavedConnections, query: string) =>
      glue.search_saved_connections(state, query) as SavedConnection[],
    sorted_saved_connections_view: (state: SavedConnections) =>
      glue.sorted_saved_connections_view(state) as SortedConnectionsView,
    find_duplicate_connection: (state: SavedConnections, candidate: ConnectionCandidate) =>
      (glue.find_duplicate_connection(state, candidate) as SavedConnection | null) ?? null,
    has_connection_name_clash: (
      state: SavedConnections,
      name: string,
      groupId?: GroupId | null,
      excludeId?: ConnectionId | null
    ) => glue.has_connection_name_clash(state, name, groupId ?? undefined, excludeId ?? undefined),
    migrate_legacy_connection: (dialect: string, connectionString: string, id: ConnectionId, name?: string | null) =>
      glue.migrate_legacy_connection(dialect, connectionString, id, name ?? undefined) as LegacyMigrationResult,
  };
}

/** Instancia o Wasm uma única vez por processo e devolve o núcleo. */
export function createDbmlCore(wasmBytes: Uint8Array): DbmlCore {
  const savedApi = createSavedConnectionsApi(wasmBytes);
  return {
    ...savedApi,
    importSql: (sql, dialect, existing) =>
      (existing === undefined
        ? glue.import_sql_ddl(sql, dialect)
        : glue.import_sql_ddl_into(sql, dialect, existing)) as SqlImportResult,
    exportSql: (source, dialect, withRecords) => glue.export_sql_with_records(source, dialect, withRecords),
    hasRecords: (source) => {
      const { schema } = glue.parse_and_analyze(source) as { schema: { tables: Array<{ record_count?: number }> } };
      return schema.tables.some((t) => (t.record_count ?? 0) > 0);
    },
    exportMermaid: (source) => extractMermaid(glue.export_docs_markdown(source, MERMAID_DOC_TITLE)),
    importConflicts: (existing, incoming) => glue.import_conflicts(existing, incoming),
    migration: (request) => glue.migration_sql(request) as MigrationResult,
    drift: (model, database, dialect, schemas) => (glue.drift_report(model, database, dialect, schemas) as { diff: SchemaDiff }).diff,
    bringToModel: (model, changes) => glue.bring_to_model(model, changes),
  };
}
