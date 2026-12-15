//! Shared TLS query parameter and mode constants for database introspection.

/// PostgreSQL SSL mode query parameter key.
pub const PARAM_SSLMODE: &str = "sslmode";
/// MySQL SSL mode query parameter key.
pub const PARAM_SSL_MODE: &str = "ssl-mode";
/// SQL Server encrypt query parameter key.
pub const PARAM_ENCRYPT: &str = "encrypt";
/// SQL Server trust-server-certificate query parameter key.
pub const PARAM_TRUST_SERVER_CERT: &str = "trustServerCertificate";
/// Lowercase SQL Server trust-server-certificate key for case-insensitive matching.
pub const PARAM_TRUST_SERVER_CERT_LOWER: &str = "trustservercertificate";

/// PostgreSQL verified TLS value.
pub const PG_TLS_VERIFY: &str = "verify-full";
/// PostgreSQL CA-only verified TLS value (read back as verified TLS).
pub const PG_TLS_VERIFY_CA: &str = "verify-ca";
/// PostgreSQL required (unverified) TLS value.
pub const PG_TLS_REQUIRE: &str = "require";
/// PostgreSQL disabled TLS value.
pub const PG_TLS_DISABLE: &str = "disable";

/// MySQL verified TLS value.
pub const MYSQL_TLS_VERIFY: &str = "VERIFY_IDENTITY";
/// MySQL CA-only verified TLS value (read back as verified TLS).
pub const MYSQL_TLS_VERIFY_CA: &str = "VERIFY_CA";
/// MySQL required (unverified) TLS value.
pub const MYSQL_TLS_REQUIRE: &str = "REQUIRED";
/// MySQL disabled TLS value.
pub const MYSQL_TLS_DISABLE: &str = "DISABLED";

/// SQL Server truthy flag value.
pub const SQLSERVER_TRUE: &str = "true";
/// Every spelling of a true SQL Server flag (`encrypt`, `trustServerCertificate`).
pub const SQLSERVER_TRUTHY: [&str; 3] = [SQLSERVER_TRUE, "yes", "1"];
/// SQL Server falsy flag value.
pub const SQLSERVER_FALSE: &str = "false";

/// Case-insensitive driver substrings indicating an authentication failure rather than a network error.
pub const AUTH_ERROR_MARKERS: [&str; 6] = [
    "28p01",
    "28000",
    "password authentication failed",
    "access denied for user",
    "login failed for user",
    "authentication failed",
];

/// Placeholder shown instead of a password (see `mask_url`); read back by `ConnectionParams::from_url`
/// as "keep the password already typed in the form".
pub const PASSWORD_MASK: &str = "***";

/// Minimum password length (in bytes) replaced verbatim by `sanitize` in driver error messages.
/// Shorter strings risk mangling normal error text.
#[cfg(any(feature = "drivers", test))]
pub const MIN_SANITIZE_PASSWORD_LEN: usize = 4;

/// Query/connection-string parameter keys (lowercase) that carry a secret password.
pub const SECRET_PARAM_KEYS: [&str; 2] = ["password", "pwd"];

/// Stable error keys of `ParseUrlError`, shared with the front ends (translated by key).
pub const URL_ERR_EMPTY: &str = "empty";
/// The scheme is not one of the supported engines.
pub const URL_ERR_UNKNOWN_SCHEME: &str = "unknown_scheme";
/// The engine is recognised but cannot be edited as a form yet (Oracle).
pub const URL_ERR_UNSUPPORTED_ENGINE: &str = "unsupported_engine";
/// The URL is not well formed.
pub const URL_ERR_MALFORMED: &str = "malformed";
/// A network URL without a host.
pub const URL_ERR_MISSING_HOST: &str = "missing_host";
/// The port is not a number in `1..=65535`.
pub const URL_ERR_INVALID_PORT: &str = "invalid_port";

/// Current schema version of the saved connections JSON document (`connections.json`).
pub const SAVED_CONNECTIONS_VERSION: u32 = 1;
/// Initial revision assigned to newly committed saved connections and groups.
pub const SAVED_INITIAL_REV: u64 = 1;
/// Recommended prefix for generated [`crate::saved::ConnectionId`] identifiers.
pub const CONNECTION_ID_PREFIX: &str = "conn_";
/// Recommended prefix for generated [`crate::saved::GroupId`] identifiers.
pub const GROUP_ID_PREFIX: &str = "grp_";
/// Default host used when a network connection has an empty host field.
pub const DEFAULT_HOST: &str = "localhost";
/// Fallback suggested name for an SQLite connection with an empty file path.
pub const SUGGEST_SQLITE_FALLBACK: &str = "sqlite";

/// Tables that migration tools create to track their own state. They are not part of the model.
pub const MIGRATION_CONTROL_TABLES: [&str; 11] = [
    "_prisma_migrations",
    "schema_migrations",
    "ar_internal_metadata",
    "__EFMigrationsHistory",
    "flyway_schema_history",
    "databasechangelog",
    "databasechangeloglock",
    "alembic_version",
    "django_migrations",
    "knex_migrations",
    "knex_migrations_lock",
];
