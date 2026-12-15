//! Pure saved-connections model (`connections.json`), operations, and query helpers.
//!
//! This module contains zero I/O, networking, keychain access, or randomness and compiles for
//! `wasm32-unknown-unknown`. Passwords are never stored in [`SavedConnection`] or [`SavedError`];
//! secrets live exclusively in the OS keychain (or VS Code `SecretStorage`) keyed by
//! [`ConnectionId`].

mod ops;
mod query;
#[cfg(feature = "store")]
pub mod store;
#[cfg(feature = "store")]
pub mod vault_ops;
mod weak_tls;
#[cfg(test)]
mod tests;

use std::fmt::{self, Write as _};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::constants::{
    CONNECTION_ID_PREFIX, GROUP_ID_PREFIX, SAVED_CONNECTIONS_VERSION, SAVED_INITIAL_REV,
};
use crate::{ConnectionParams, Dialect, Secret, TlsMode};

#[cfg(feature = "keychain")]
pub use crate::secret_store::KeyringStore;
pub use crate::secret_store::{
    MemoryStore, SecretStore, SecretStoreError, get_bound, set_bound, validate_secret_size,
};
pub use ops::{Applied, ConnectionUpdatePlan, GroupMemberRef, Op, apply};
pub use query::{
    SortedGroup, SortedView, find_duplicate, has_name_clash, search, sorted_view, suggest_name,
};
pub use weak_tls::{
    WeakTlsAckTracker, is_remote_connection, is_weak_tls, needs_weak_tls_warning,
};

/// Field separator used when building the canonical target binding preimage for [`target_bind_hash`].
const BIND_FIELD_SEPARATOR: &str = "|";
/// Lowercase hex length of a SHA-256 digest (32 bytes = 64 hex chars).
const SHA256_HEX_LEN: usize = 64;

const fn default_version() -> u32 {
    SAVED_CONNECTIONS_VERSION
}

const fn default_rev() -> u64 {
    SAVED_INITIAL_REV
}

/// Stable identifier of a [`SavedConnection`]. Generated externally by the host environment.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ConnectionId(String);

impl ConnectionId {
    /// Wraps a raw identifier string.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Builds a prefixed identifier (`conn_<suffix>`) using [`CONNECTION_ID_PREFIX`].
    #[must_use]
    pub fn with_prefix(suffix: &str) -> Self {
        Self(format!("{CONNECTION_ID_PREFIX}{suffix}"))
    }

    /// Returns the underlying identifier slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ConnectionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for ConnectionId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl From<String> for ConnectionId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for ConnectionId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

/// Stable identifier of a [`ConnectionGroup`]. Generated externally by the host environment.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GroupId(String);

impl GroupId {
    /// Wraps a raw identifier string.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Builds a prefixed identifier (`grp_<suffix>`) using [`GROUP_ID_PREFIX`].
    #[must_use]
    pub fn with_prefix(suffix: &str) -> Self {
        Self(format!("{GROUP_ID_PREFIX}{suffix}"))
    }

    /// Returns the underlying identifier slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for GroupId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for GroupId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl From<String> for GroupId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for GroupId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

/// Error produced when parsing, serializing, converting, or updating saved connections.
///
/// No variant ever carries a password.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SavedError {
    /// The JSON document could not be parsed or serialized.
    #[error("malformed saved connections JSON: {0}")]
    Malformed(String),
    /// The document declares a schema version newer than this build supports.
    #[error("saved connections version {found} is newer than supported version {supported}")]
    FutureVersion {
        /// Version number found in the payload.
        found: u32,
        /// Highest version understood by this build.
        supported: u32,
    },
    /// The database dialect cannot be persisted yet (for example Oracle).
    #[error("dialect {0:?} cannot be saved yet")]
    UnsupportedDialect(Dialect),
}

/// Root document stored in `connections.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedConnections {
    /// Schema version of the document.
    #[serde(default = "default_version")]
    pub version: u32,
    /// User-defined connection groups.
    #[serde(default)]
    pub groups: Vec<ConnectionGroup>,
    /// Saved database connections (without passwords).
    #[serde(default)]
    pub connections: Vec<SavedConnection>,
}

impl Default for SavedConnections {
    fn default() -> Self {
        Self {
            version: SAVED_CONNECTIONS_VERSION,
            groups: Vec::new(),
            connections: Vec::new(),
        }
    }
}

impl SavedConnections {
    /// Current schema version supported by this crate.
    pub const CURRENT_VERSION: u32 = SAVED_CONNECTIONS_VERSION;

    /// Parses a `connections.json` payload, tolerating unknown additive fields.
    ///
    /// # Errors
    ///
    /// Returns [`SavedError::Malformed`] for invalid JSON or [`SavedError::FutureVersion`] when
    /// `version > Self::CURRENT_VERSION`.
    pub fn parse(json: &str) -> Result<Self, SavedError> {
        parse(json)
    }

    /// Serializes this document to pretty JSON without any secret values.
    ///
    /// # Errors
    ///
    /// Returns [`SavedError::FutureVersion`] when `version > Self::CURRENT_VERSION`, or
    /// [`SavedError::Malformed`] if JSON encoding fails.
    pub fn to_json(&self) -> Result<String, SavedError> {
        to_json(self)
    }

    /// Applies an [`Op`] to a copy of this state, returning the next state and [`Applied`] outcome.
    ///
    /// # Errors
    ///
    /// Returns [`SavedError::FutureVersion`] if this state's version exceeds
    /// [`Self::CURRENT_VERSION`], or [`SavedError::UnsupportedDialect`] when attempting to save
    /// an unsupported engine such as Oracle.
    pub fn apply(&self, op: &Op) -> Result<(Self, Applied), SavedError> {
        apply(self, op)
    }
}

/// Folder/group organizing saved connections in the Connections panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionGroup {
    /// Stable group identifier.
    pub id: GroupId,
    /// Display name.
    pub name: String,
    /// Whether the group is collapsed in the UI.
    #[serde(default)]
    pub collapsed: bool,
    /// Monotonic per-entry revision for optimistic concurrency control.
    #[serde(default = "default_rev")]
    pub rev: u64,
}

impl ConnectionGroup {
    /// Creates an expanded group with `rev = 0` (incremented to `1` when added via [`apply`]).
    #[must_use]
    pub fn new(id: GroupId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            collapsed: false,
            rev: 0,
        }
    }
}

/// Saved connection entry without its secret password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedConnection {
    /// Stable connection identifier (also used as the keychain account key).
    pub id: ConnectionId,
    /// User-visible connection name.
    pub name: String,
    /// Owning group, or `None` for "Sem grupo" / Ungrouped.
    #[serde(default)]
    pub group: Option<GroupId>,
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
    /// Selected schemas to introspect (empty means all user schemas).
    #[serde(default)]
    pub schemas: Vec<String>,
    /// Transport security mode.
    #[serde(default)]
    pub tls: TlsMode,
    /// SQL Server: accept a self-signed server certificate.
    #[serde(default)]
    pub trust_server_certificate: bool,
    /// Whether a password was stored in the system keychain for this connection.
    #[serde(default)]
    pub password_saved: bool,
    /// Monotonic per-entry revision for optimistic concurrency control.
    #[serde(default = "default_rev")]
    pub rev: u64,
}

impl SavedConnection {
    /// Builds a [`SavedConnection`] from [`ConnectionParams`], discarding `params.password`.
    ///
    /// The returned connection has `password_saved = false` and `rev = 0` (incremented when
    /// committed via [`Op::AddConnection`]).
    ///
    /// # Errors
    ///
    /// Returns [`SavedError::UnsupportedDialect`] when `params.dialect` is [`Dialect::Oracle`].
    pub fn from_params(
        params: &ConnectionParams,
        id: ConnectionId,
        name: impl Into<String>,
        group: Option<GroupId>,
    ) -> Result<Self, SavedError> {
        if params.dialect == Dialect::Oracle {
            return Err(SavedError::UnsupportedDialect(Dialect::Oracle));
        }
        Ok(Self {
            id,
            name: name.into(),
            group,
            dialect: params.dialect,
            host: params.host.clone(),
            port: params.port,
            database: params.database.clone(),
            user: params.user.clone(),
            path: params.path.clone(),
            schemas: Vec::new(),
            tls: params.tls,
            trust_server_certificate: params.trust_server_certificate,
            password_saved: false,
            rev: 0,
        })
    }

    /// Reconstructs [`ConnectionParams`] by combining this saved metadata with `password`.
    #[must_use]
    pub fn to_params(&self, password: Secret) -> ConnectionParams {
        ConnectionParams {
            dialect: self.dialect,
            host: self.host.clone(),
            port: self.port,
            database: self.database.clone(),
            user: self.user.clone(),
            password,
            path: self.path.clone(),
            trust_server_certificate: self.trust_server_certificate,
            tls: self.tls,
        }
    }
}

/// Parses a `connections.json` payload, tolerating unknown additive fields.
///
/// # Errors
///
/// Returns [`SavedError::Malformed`] for invalid JSON or [`SavedError::FutureVersion`] when
/// `version > SAVED_CONNECTIONS_VERSION`.
pub fn parse(json: &str) -> Result<SavedConnections, SavedError> {
    let parsed: SavedConnections =
        serde_json::from_str(json).map_err(|err| SavedError::Malformed(err.to_string()))?;
    if parsed.version > SAVED_CONNECTIONS_VERSION {
        return Err(SavedError::FutureVersion {
            found: parsed.version,
            supported: SAVED_CONNECTIONS_VERSION,
        });
    }
    Ok(parsed)
}

/// Serializes [`SavedConnections`] to pretty JSON.
///
/// # Errors
///
/// Returns [`SavedError::FutureVersion`] when `state.version > SAVED_CONNECTIONS_VERSION`, or
/// [`SavedError::Malformed`] if JSON encoding fails.
pub fn to_json(state: &SavedConnections) -> Result<String, SavedError> {
    if state.version > SAVED_CONNECTIONS_VERSION {
        return Err(SavedError::FutureVersion {
            found: state.version,
            supported: SAVED_CONNECTIONS_VERSION,
        });
    }
    serde_json::to_string_pretty(state).map_err(|err| SavedError::Malformed(err.to_string()))
}

const fn dialect_bind_key(dialect: Dialect) -> &'static str {
    match dialect {
        Dialect::Postgres => "postgres",
        Dialect::Mysql => "mysql",
        Dialect::Sqlite => "sqlite",
        Dialect::SqlServer => "sqlserver",
        Dialect::Oracle => "oracle",
    }
}

const fn tls_bind_key(tls: TlsMode) -> &'static str {
    match tls {
        TlsMode::Auto => "auto",
        TlsMode::Verify => "verify",
        TlsMode::Require => "require",
        TlsMode::Disable => "disable",
    }
}

/// Computes the deterministic lowercase hex SHA-256 binding hash of a connection's network target.
///
/// Preimage format: `dialect|host|port|user|database|tls|trust_server_certificate` (with empty
/// string when `port` is `None`). Stored alongside the password in the secret store (`{pw, bind}`)
/// so tampering with `connections.json` (for example swapping `host`) prevents the saved password
/// from being sent to a different server.
#[must_use]
pub fn target_bind_hash(conn: &SavedConnection) -> String {
    let port = conn.port.map_or_else(String::new, |p| p.to_string());
    let trust = if conn.trust_server_certificate {
        "true"
    } else {
        "false"
    };
    let mut hasher = Sha256::new();
    hasher.update(dialect_bind_key(conn.dialect).as_bytes());
    hasher.update(BIND_FIELD_SEPARATOR.as_bytes());
    hasher.update(conn.host.as_bytes());
    hasher.update(BIND_FIELD_SEPARATOR.as_bytes());
    hasher.update(port.as_bytes());
    hasher.update(BIND_FIELD_SEPARATOR.as_bytes());
    hasher.update(conn.user.as_bytes());
    hasher.update(BIND_FIELD_SEPARATOR.as_bytes());
    hasher.update(conn.database.as_bytes());
    hasher.update(BIND_FIELD_SEPARATOR.as_bytes());
    hasher.update(tls_bind_key(conn.tls).as_bytes());
    hasher.update(BIND_FIELD_SEPARATOR.as_bytes());
    hasher.update(trust.as_bytes());

    let digest = hasher.finalize();
    let mut hex = String::with_capacity(SHA256_HEX_LEN);
    for byte in digest {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

/// Returns `true` when any connection target field differs between `a` and `b`.
///
/// Target fields are `dialect`, `host`, `port`, `user`, `database`, `tls`,
/// `trust_server_certificate`, and `path`. Changing any of these invalidates a previously bound
/// password unless a new password is supplied.
#[must_use]
pub fn target_changed(a: &SavedConnection, b: &SavedConnection) -> bool {
    a.dialect != b.dialect
        || a.host != b.host
        || a.port != b.port
        || a.user != b.user
        || a.database != b.database
        || a.tls != b.tls
        || a.trust_server_certificate != b.trust_server_certificate
        || a.path != b.path
}
