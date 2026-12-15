//! DTOs for the saved-connections Wasm bridge (`db_introspect::saved`).

use crate::constants::{
    SAVED_ERR_FUTURE_VERSION, SAVED_ERR_MALFORMED_JSON, SAVED_ERR_UNSUPPORTED_DIALECT,
};
use db_introspect::saved::{
    Applied, ConnectionGroup, ConnectionId, SavedConnection, SavedConnections, SavedError,
};
use db_introspect::{ConnectionParams, Dialect, ParseUrlError, Secret, TlsMode};
use serde::{Deserialize, Serialize, Serializer};

/// Structured error returned by the saved-connections Wasm bridge (never carries a password).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{code}: {message}")]
pub struct SavedWasmError {
    /// Stable `snake_case` error code.
    pub code: String,
    /// Stable English message without any secrets.
    pub message: String,
}

impl SavedWasmError {
    /// Builds a structured error from a stable `code` and English `message`.
    #[must_use]
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

impl From<SavedError> for SavedWasmError {
    fn from(err: SavedError) -> Self {
        match &err {
            SavedError::Malformed(message) => Self::new(SAVED_ERR_MALFORMED_JSON, message.as_str()),
            SavedError::FutureVersion { .. } => {
                Self::new(SAVED_ERR_FUTURE_VERSION, err.to_string())
            }
            SavedError::UnsupportedDialect(_) => {
                Self::new(SAVED_ERR_UNSUPPORTED_DIALECT, err.to_string())
            }
            _ => Self::new(SAVED_ERR_MALFORMED_JSON, err.to_string()),
        }
    }
}

impl From<ParseUrlError> for SavedWasmError {
    fn from(err: ParseUrlError) -> Self {
        Self::new(err.code().key(), err.message())
    }
}

/// Result returned by `apply_saved_op`: updated state and operation outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplySavedOpResult {
    /// Resulting saved-connections document (unchanged on `noop` or `conflict`).
    pub state: SavedConnections,
    /// Outcome (`applied` with inverse op, `noop`, or `conflict`).
    pub applied: Applied,
}

/// Connection parameters accepted by `suggest_connection_name` and `find_duplicate_connection`.
///
/// Intentionally omits any password field so secrets passed from UI forms are ignored at deserialization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionCandidate {
    /// Database engine.
    pub dialect: Dialect,
    /// Host name or address (empty for SQLite).
    #[serde(default)]
    pub host: String,
    /// Optional TCP port (`None` uses the dialect default).
    #[serde(default)]
    pub port: Option<u16>,
    /// Database name (empty for SQLite).
    #[serde(default)]
    pub database: String,
    /// User name (empty for SQLite).
    #[serde(default)]
    pub user: String,
    /// SQLite database file path.
    #[serde(default)]
    pub path: String,
    /// Transport security mode.
    #[serde(default)]
    pub tls: TlsMode,
    /// SQL Server: accept a self-signed server certificate.
    #[serde(default)]
    pub trust_server_certificate: bool,
    /// Optional connection identifier (used as exclusion fallback when editing).
    #[serde(default)]
    pub id: Option<ConnectionId>,
    /// Optional connection identifier to exclude when checking for duplicates.
    #[serde(default)]
    pub exclude_id: Option<ConnectionId>,
}

impl ConnectionCandidate {
    /// Converts this candidate into [`ConnectionParams`] with an empty [`Secret`].
    #[must_use]
    pub fn to_params(&self) -> ConnectionParams {
        ConnectionParams {
            dialect: self.dialect,
            host: self.host.clone(),
            port: self.port,
            database: self.database.clone(),
            user: self.user.clone(),
            password: Secret::empty(),
            path: self.path.clone(),
            trust_server_certificate: self.trust_server_certificate,
            tls: self.tls,
        }
    }

    /// Returns the identifier to exclude when checking for duplicate connections, if any.
    #[must_use]
    pub fn exclude_ref(&self) -> Option<&ConnectionId> {
        self.exclude_id.as_ref().or(self.id.as_ref())
    }
}

/// One group and its connections in natural alphabetical order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortedGroupDto {
    /// Group metadata.
    pub group: ConnectionGroup,
    /// Connections in this group, sorted by name in natural alphabetical order.
    pub connections: Vec<SavedConnection>,
}

/// Grouped tree view ordered for UI rendering (natural alphabetical order, ungrouped last).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortedViewDto {
    /// Named groups in natural alphabetical order, each with naturally sorted connections.
    pub groups: Vec<SortedGroupDto>,
    /// Connections without a valid group, in natural alphabetical order.
    pub ungrouped: Vec<SavedConnection>,
}

#[expect(
    clippy::ref_option,
    reason = "serde serialize_with requires &Option<T> signature"
)]
fn serialize_option_secret<S: Serializer>(
    secret: &Option<Secret>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match secret {
        Some(value) => serializer.serialize_some(value.expose()),
        None => serializer.serialize_none(),
    }
}

/// Output of `migrate_legacy_connection`: non-secret connection metadata and extracted password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyMigrationResult {
    /// Migrated connection metadata (never contains the password).
    pub connection: SavedConnection,
    /// Extracted password, if present and non-empty, for VS Code `SecretStorage` migration.
    #[serde(serialize_with = "serialize_option_secret")]
    pub password: Option<Secret>,
}
