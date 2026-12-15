/**
 * Definições de tipos TypeScript para a ponte Wasm de conexões salvas (`db-introspect::saved` / `dbml-wasm`).
 * Mantido em paridade 1:1 com `crates/db-introspect/src/saved/` e `crates/dbml-wasm/src/saved.rs`.
 */

/** Motores persistíveis no `connections.json` (Oracle ainda não é suportado). */
export type SavedConnectionDialect = 'postgres' | 'mysql' | 'sqlserver' | 'sqlite';

/** Política de proteção de transporte de uma conexão salva. */
export type SavedTlsMode = 'auto' | 'verify' | 'require' | 'disable';

/** Identificador estável de uma conexão salva (gerado externamente, ex.: `crypto.randomUUID()`). */
export type ConnectionId = string;

/** Identificador estável de um grupo de conexões (gerado externamente). */
export type GroupId = string;

/** Grupo/pasta que organiza conexões no painel Conexões. */
export interface ConnectionGroup {
  id: GroupId;
  name: string;
  collapsed: boolean;
  rev: number;
}

/** Entrada de conexão salva (nunca contém a senha). */
export interface SavedConnection {
  id: ConnectionId;
  name: string;
  group: GroupId | null;
  dialect: SavedConnectionDialect;
  host: string;
  port: number | null;
  database: string;
  user: string;
  path: string;
  schemas: string[];
  tls: SavedTlsMode;
  trust_server_certificate: boolean;
  password_saved: boolean;
  rev: number;
}

/** Documento raiz de `connections.json`. */
export interface SavedConnections {
  version: number;
  groups: ConnectionGroup[];
  connections: SavedConnection[];
}

/** Snapshot de vínculo de conexão carregado por `add_group` para desfazer `remove_group`. */
export interface GroupMemberRef {
  id: ConnectionId;
  expected_rev: number;
}

/** Operação atômica sobre `SavedConnections` (`db_introspect::saved::Op`). */
export type SavedOp =
  | { op: 'add_connection'; connection: SavedConnection }
  | { op: 'update_connection'; connection: SavedConnection; expected_rev: number }
  | { op: 'rename'; id: ConnectionId; name: string; expected_rev: number }
  | { op: 'move_to_group'; id: ConnectionId; group: GroupId | null; expected_rev: number }
  | { op: 'duplicate'; id: ConnectionId; new_id: ConnectionId; new_name?: string | null }
  | { op: 'remove_connection'; id: ConnectionId; expected_rev: number }
  | { op: 'add_group'; group: ConnectionGroup; members?: GroupMemberRef[] }
  | { op: 'rename_group'; id: GroupId; name: string; expected_rev: number }
  | { op: 'remove_group'; id: GroupId; expected_rev: number }
  | { op: 'set_collapsed'; id: GroupId; collapsed: boolean; expected_rev: number };

/** Resultado de `apply_saved_op` (`db_introspect::saved::Applied`). */
export type SavedApplied =
  | { status: 'applied'; inverse: SavedOp }
  | { status: 'noop' }
  | { status: 'conflict' };

/** Retorno de `apply_saved_op(state_json, op)`. */
export interface ApplySavedOpResult {
  state: SavedConnections;
  applied: SavedApplied;
}

/** Dados de entrada aceitos por `suggest_connection_name` e `find_duplicate_connection` (sem senha). */
export interface ConnectionCandidate {
  dialect: SavedConnectionDialect;
  host?: string;
  port?: number | null;
  database?: string;
  user?: string;
  path?: string;
  tls?: SavedTlsMode;
  trust_server_certificate?: boolean;
  id?: ConnectionId | null;
  exclude_id?: ConnectionId | null;
}

/** Um grupo com suas conexões em ordem alfabética natural. */
export interface SortedGroup {
  group: ConnectionGroup;
  connections: SavedConnection[];
}

/** Visão ordenada em árvore para renderização da UI (ordem alfabética natural, "Sem grupo" no fim). */
export interface SortedConnectionsView {
  groups: SortedGroup[];
  ungrouped: SavedConnection[];
}

/** Resultado de `migrate_legacy_connection`: metadados sem senha e senha separada para o `SecretStorage`. */
export interface LegacyMigrationResult {
  connection: SavedConnection;
  password: string | null;
}

/** Códigos estáveis de erro da ponte Wasm de conexões salvas. */
export type SavedConnectionsErrorCode =
  | 'malformed_json'
  | 'future_version'
  | 'unsupported_dialect'
  | 'deserialize_error'
  | 'serialize_error'
  | 'invalid_id'
  | 'dialect_mismatch'
  | 'empty'
  | 'unknown_scheme'
  | 'unsupported_engine'
  | 'malformed'
  | 'missing_host'
  | 'invalid_port';

/** Erro estruturado lançado pela ponte Wasm de conexões salvas (nunca contém senha). */
export interface SavedConnectionsError {
  code: SavedConnectionsErrorCode;
  message: string;
}

/** Exports da ponte Wasm de conexões salvas em `crates/dbml-wasm`. */
export interface SavedConnectionsWasmApi {
  parse_saved_connections(json: string): SavedConnections;
  apply_saved_op(state_json: string, op: SavedOp): ApplySavedOpResult;
  suggest_connection_name(conn: ConnectionCandidate): string;
  search_saved_connections(state: SavedConnections, query: string): SavedConnection[];
  sorted_saved_connections_view(state: SavedConnections): SortedConnectionsView;
  find_duplicate_connection(
    state: SavedConnections,
    candidate: ConnectionCandidate
  ): SavedConnection | null;
  has_connection_name_clash(
    state: SavedConnections,
    name: string,
    group_id?: GroupId | null,
    exclude_id?: ConnectionId | null
  ): boolean;
  migrate_legacy_connection(
    dialect: string,
    connection_string: string,
    id: ConnectionId,
    name?: string | null
  ): LegacyMigrationResult;
}
