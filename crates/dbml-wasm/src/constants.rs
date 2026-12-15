//! Constantes internas do módulo WebAssembly (`dbml-wasm`).

/// Prefixo impresso no `console.error` quando ocorre um pânico no módulo Wasm.
pub const PANIC_LOG_PREFIX: &str = "[dbml-wasm panic]";

/// Distância vertical entre o fim do cabeçalho do cartão e o topo da primeira linha de coluna.
pub const ROW_TOP_OFFSET: f32 = 4.0;
/// Folga mínima (px de mundo) entre as arestas e os cartões que elas contornam.
pub const ROUTE_GAP: f32 = 24.0;
/// Raio máximo (px de mundo) dos cantos arredondados do caminho SVG de uma aresta.
pub const EDGE_CORNER_RADIUS: f32 = 8.0;
/// Quantidade de colunas da grade onde os cartões de `Enum` são dispostos.
pub const ENUM_GRID_COLUMNS: usize = 4;
/// Espaço horizontal (px de mundo) entre cartões de `Enum` vizinhos na grade.
pub const ENUM_GAP_X: f32 = 48.0;
/// Espaço vertical (px de mundo) entre a última tabela e a primeira linha de `Enum`s.
pub const ENUM_BASE_GAP: f32 = 72.0;

/// Error code: invalid JSON when parsing `connections.json`.
pub const SAVED_ERR_MALFORMED_JSON: &str = "malformed_json";
/// Error code: document schema version is newer than this build supports.
pub const SAVED_ERR_FUTURE_VERSION: &str = "future_version";
/// Error code: database dialect cannot be saved or is not supported.
pub const SAVED_ERR_UNSUPPORTED_DIALECT: &str = "unsupported_dialect";
/// Error code: failed to deserialize an argument from JavaScript.
pub const SAVED_ERR_DESERIALIZE: &str = "deserialize_error";
/// Error code: failed to serialize a return value to JavaScript.
pub const SAVED_ERR_SERIALIZE: &str = "serialize_error";
/// Error code: connection identifier is empty or blank.
pub const SAVED_ERR_INVALID_ID: &str = "invalid_id";
/// Error code: legacy connection string dialect does not match the declared dialect.
pub const SAVED_ERR_DIALECT_MISMATCH: &str = "dialect_mismatch";

/// Legacy dialect identifier for PostgreSQL.
pub const DIALECT_NAME_POSTGRES: &str = "postgres";
/// Legacy dialect alias for PostgreSQL.
pub const DIALECT_NAME_POSTGRESQL: &str = "postgresql";
/// Legacy dialect identifier for MySQL.
pub const DIALECT_NAME_MYSQL: &str = "mysql";
/// Legacy dialect alias for MariaDB / MySQL.
pub const DIALECT_NAME_MARIADB: &str = "mariadb";
/// Legacy dialect identifier for SQL Server.
pub const DIALECT_NAME_SQLSERVER: &str = "sqlserver";
/// Legacy dialect alias for SQL Server.
pub const DIALECT_NAME_MSSQL: &str = "mssql";
/// Legacy dialect identifier for SQLite.
pub const DIALECT_NAME_SQLITE: &str = "sqlite";
