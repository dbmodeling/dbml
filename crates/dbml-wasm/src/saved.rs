//! Native and WebAssembly bridge helpers for `db_introspect::saved`.

use crate::constants::{
    DIALECT_NAME_MARIADB, DIALECT_NAME_MSSQL, DIALECT_NAME_MYSQL, DIALECT_NAME_POSTGRES,
    DIALECT_NAME_POSTGRESQL, DIALECT_NAME_SQLITE, DIALECT_NAME_SQLSERVER,
    SAVED_ERR_DIALECT_MISMATCH, SAVED_ERR_INVALID_ID, SAVED_ERR_UNSUPPORTED_DIALECT,
};
use crate::types::{
    ApplySavedOpResult, ConnectionCandidate, LegacyMigrationResult, SavedWasmError, SortedGroupDto,
    SortedViewDto,
};
use db_introspect::saved::{
    ConnectionId, GroupId, Op, SavedConnection, SavedConnections, apply, find_duplicate,
    has_name_clash, parse, search, sorted_view, suggest_name,
};
use db_introspect::{ConnectionParams, Dialect};

/// Parses a `connections.json` payload, tolerating unknown additive fields.
///
/// # Errors
///
/// Returns [`SavedWasmError`] with `malformed_json` for invalid JSON or `future_version` when
/// `version` exceeds the supported schema version.
pub fn parse_saved_connections_impl(json: &str) -> Result<SavedConnections, SavedWasmError> {
    parse(json).map_err(SavedWasmError::from)
}

/// Parses `state_json` and applies `op`, returning the next state and [`db_introspect::saved::Applied`] outcome.
///
/// # Errors
///
/// Returns [`SavedWasmError`] if `state_json` is invalid, declares a future version, or if `op`
/// attempts to persist an unsupported dialect.
pub fn apply_saved_op_impl(
    state_json: &str,
    op: &Op,
) -> Result<ApplySavedOpResult, SavedWasmError> {
    let state = parse(state_json).map_err(SavedWasmError::from)?;
    let (next_state, applied) = apply(&state, op).map_err(SavedWasmError::from)?;
    Ok(ApplySavedOpResult {
        state: next_state,
        applied,
    })
}

/// Suggests a default display name for `candidate` (`user@host/db` or SQLite file name).
#[must_use]
pub fn suggest_connection_name_impl(candidate: &ConnectionCandidate) -> String {
    suggest_name(&candidate.to_params())
}

/// Searches `state` by name, host, database, SQLite path, or group name (case-insensitive).
#[must_use]
pub fn search_saved_connections_impl(
    state: &SavedConnections,
    query: &str,
) -> Vec<SavedConnection> {
    search(state, query).into_iter().cloned().collect()
}

/// Builds the grouped tree view in natural alphabetical order, placing ungrouped connections last.
#[must_use]
pub fn sorted_saved_connections_view_impl(state: &SavedConnections) -> SortedViewDto {
    let view = sorted_view(state);
    SortedViewDto {
        groups: view
            .groups
            .into_iter()
            .map(|entry| SortedGroupDto {
                group: entry.group.clone(),
                connections: entry.connections.into_iter().cloned().collect(),
            })
            .collect(),
        ungrouped: view.ungrouped.into_iter().cloned().collect(),
    }
}

/// Finds an existing saved connection matching `candidate` (excluding `candidate.exclude_id` or `candidate.id`).
#[must_use]
pub fn find_duplicate_connection_impl(
    state: &SavedConnections,
    candidate: &ConnectionCandidate,
) -> Option<SavedConnection> {
    find_duplicate(state, &candidate.to_params(), candidate.exclude_ref()).cloned()
}

/// Returns `true` when another connection in `group_id` already uses `name` (case-insensitive, trimmed).
#[must_use]
pub fn has_connection_name_clash_impl(
    state: &SavedConnections,
    name: &str,
    group_id: Option<&str>,
    exclude_id: Option<&str>,
) -> bool {
    let group = group_id.map(GroupId::from);
    let exclude = exclude_id.map(ConnectionId::from);
    has_name_clash(state, name, group.as_ref(), exclude.as_ref())
}

fn parse_legacy_dialect(dialect: &str) -> Result<Dialect, SavedWasmError> {
    match dialect.trim().to_ascii_lowercase().as_str() {
        DIALECT_NAME_POSTGRES | DIALECT_NAME_POSTGRESQL => Ok(Dialect::Postgres),
        DIALECT_NAME_MYSQL | DIALECT_NAME_MARIADB => Ok(Dialect::Mysql),
        DIALECT_NAME_SQLSERVER | DIALECT_NAME_MSSQL => Ok(Dialect::SqlServer),
        DIALECT_NAME_SQLITE => Ok(Dialect::Sqlite),
        _ => Err(SavedWasmError::new(
            SAVED_ERR_UNSUPPORTED_DIALECT,
            "unsupported database dialect",
        )),
    }
}

/// Migrates a legacy connection string (for VS Code `SecretStorage` migration) into a
/// password-free [`SavedConnection`] plus a separate optional [`db_introspect::Secret`].
///
/// # Errors
///
/// Returns [`SavedWasmError`] if `dialect` is unsupported, `id` is empty, `connection_string` is
/// invalid, or `connection_string` parses to a different dialect than `dialect`. Error messages
/// never contain any password.
pub fn migrate_legacy_connection_impl(
    dialect: &str,
    connection_string: &str,
    id: &str,
    name: Option<&str>,
) -> Result<LegacyMigrationResult, SavedWasmError> {
    let expected_dialect = parse_legacy_dialect(dialect)?;
    if expected_dialect == Dialect::Oracle {
        return Err(SavedWasmError::new(
            SAVED_ERR_UNSUPPORTED_DIALECT,
            "oracle connections cannot be saved",
        ));
    }

    let trimmed_id = id.trim();
    if trimmed_id.is_empty() {
        return Err(SavedWasmError::new(
            SAVED_ERR_INVALID_ID,
            "connection id cannot be empty",
        ));
    }

    let parsed = ConnectionParams::from_url(connection_string).map_err(SavedWasmError::from)?;
    if parsed.params.dialect != expected_dialect {
        return Err(SavedWasmError::new(
            SAVED_ERR_DIALECT_MISMATCH,
            "connection string dialect does not match expected dialect",
        ));
    }

    let resolved_name = match name.map(str::trim).filter(|n| !n.is_empty()) {
        Some(explicit) => explicit.to_owned(),
        None => suggest_name(&parsed.params),
    };

    let mut connection = SavedConnection::from_params(
        &parsed.params,
        ConnectionId::new(trimmed_id),
        resolved_name,
        None,
    )
    .map_err(SavedWasmError::from)?;

    let password = if parsed.password_masked || parsed.params.password.is_empty() {
        None
    } else {
        Some(parsed.params.password.clone())
    };
    connection.password_saved = password.is_some();

    Ok(LegacyMigrationResult {
        connection,
        password,
    })
}
