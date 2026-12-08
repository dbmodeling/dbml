//! DTOs de análise: diagnósticos, diff estrutural, import SQL e URL de conexão.

use crate::line_index::Range;
use schema::Schema;
use serde::{Deserialize, Serialize};

/// Severity of a diagnostic emitted to the editor or webview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiagnosticSeverity {
    /// Syntax or semantic error.
    Error,
    /// Non-fatal warning.
    Warning,
    /// Informational hint.
    Info,
}

/// Syntax or semantic diagnostic with LSP-compatible UTF-16 range and 1-based line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WasmDiagnostic {
    /// UTF-16 LSP range.
    pub range: Range,
    /// Diagnostic severity.
    pub severity: DiagnosticSeverity,
    /// Human-readable message.
    pub message: String,
    /// 1-based line number.
    pub line: usize,
    /// 0-based UTF-8 byte offset.
    pub byte_offset: usize,
}

/// Output returned by `parse_and_analyze`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalysisResult {
    /// Parsed semantic schema.
    pub schema: Schema,
    /// Lint diagnostics found in the document.
    pub diagnostics: Vec<WasmDiagnostic>,
    /// Declared `Enum` names extracted from the document.
    pub enums: Vec<String>,
}

/// Output returned by `diff_dbml`: structural diff plus its aggregated counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffResult {
    /// Structural diff between base and head.
    pub diff: schema::SchemaDiff,
    /// Aggregated counts of atomic changes (`added`, `removed`, `modified`).
    pub summary: schema::DiffSummary,
}

/// Construct skipped or dropped while importing SQL DDL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportWarningDto {
    /// 1-based line in the SQL source.
    pub line: u32,
    /// 1-based column in the SQL source.
    pub column: u32,
    /// Human-readable description.
    pub message: String,
}

/// Result of `import_sql_ddl`: generated DBML plus warnings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportResult {
    /// Generated DBML text.
    pub dbml: String,
    /// Skipped or dropped constructs ordered by position.
    pub warnings: Vec<ImportWarningDto>,
}

/// Engine of a connection form (`dialect` of `IntrospectRequest`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnectionDialect {
    /// PostgreSQL.
    Postgres,
    /// MySQL / MariaDB.
    Mysql,
    /// Microsoft SQL Server.
    Sqlserver,
    /// SQLite file.
    Sqlite,
}

/// Transport protection of a connection form (`tls` of `IntrospectRequest`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnectionTls {
    /// Engine default; verified TLS for remote hosts.
    Auto,
    /// TLS with certificate verification.
    Verify,
    /// TLS without certificate verification.
    Require,
    /// No TLS.
    Disable,
}

/// Result of `parse_connection_url`: the fields of `IntrospectRequest` plus `password_masked`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedConnectionUrl {
    /// Engine.
    pub dialect: ConnectionDialect,
    /// Host without IPv6 brackets (empty for SQLite).
    pub host: String,
    /// TCP port; `null` means the engine default.
    pub port: Option<u16>,
    /// Database name.
    pub database: String,
    /// User name.
    pub user: String,
    /// Decoded password; empty when `password_masked` is set.
    pub password: String,
    /// SQLite database file.
    pub path: String,
    /// SQL Server: accept a self-signed certificate.
    pub trust_server_certificate: bool,
    /// Transport protection.
    pub tls: ConnectionTls,
    /// Always empty: a URL does not carry schemas.
    pub schemas: Vec<String>,
    /// The URL carried the `***` placeholder: keep the password already in the form.
    pub password_masked: bool,
}

/// Failure of `parse_connection_url`: stable `code` (translate by key) and English `message`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionUrlError {
    /// `empty`, `unknown_scheme`, `unsupported_engine`, `malformed`, `missing_host` or
    /// `invalid_port`.
    pub code: String,
    /// Stable English message, without secrets.
    pub message: String,
}
