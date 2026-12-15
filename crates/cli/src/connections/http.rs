//! HTTP handlers for `/api/connections` and `/api/connections/groups`.
//!
//! All mutations run inside a detached `tokio::spawn` + `spawn_blocking` task so dropping an
//! HTTP request mid-flight never leaves the vault and `connections.json` out of sync (Ticket 22).
//! No handler ever returns a password in any response or error payload.

use std::path::PathBuf;

use axum::body::Bytes;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::Json;
use db_introspect::saved::store::{self, StoreError};
use db_introspect::saved::vault_ops::{
    self, VaultOpError, delete_connection_with_secret, save_connection_with_secret,
    update_connection_with_secret,
};
use db_introspect::saved::{
    Applied, ConnectionGroup, ConnectionId, GroupId, Op, SavedConnection, SavedConnections,
    SavedError, SecretStoreError,
};
use db_introspect::{Dialect, Secret, TlsMode};
use serde::{Deserialize, Deserializer, Serialize};

use crate::constants::{
    CONN_ERR_CONFLICT, CONN_ERR_INVALID_IF_MATCH, CONN_ERR_INVALID_INPUT,
    CONN_ERR_KEYCHAIN_UNAVAILABLE, CONN_ERR_MISSING_IF_MATCH, CONN_ERR_NOT_FOUND,
    CONN_ERR_STORE_CORRUPT, CONN_ERR_UNEXPECTED_BODY, CONN_ERR_UNSUPPORTED_DIALECT,
    CONN_MSG_CONFLICT, CONN_MSG_GROUP_NOT_FOUND, CONN_MSG_INVALID_IF_MATCH,
    CONN_MSG_MISSING_IF_MATCH, CONN_MSG_NOT_FOUND, CONN_MSG_UNEXPECTED_BODY,
};
use crate::state::AppState;

use super::generate_uuid_v4;

/// Structured JSON error response returned by `/api/connections*`. Never contains secrets.
#[derive(Serialize)]
struct ApiErrorBody {
    error: String,
    code: &'static str,
}

type ApiError = (StatusCode, Json<ApiErrorBody>);

fn api_err(status: StatusCode, code: &'static str, message: impl Into<String>) -> ApiError {
    (
        status,
        Json(ApiErrorBody {
            error: message.into(),
            code,
        }),
    )
}

fn map_store_error(err: StoreError) -> ApiError {
    match err {
        StoreError::Saved(SavedError::UnsupportedDialect(d)) => api_err(
            StatusCode::BAD_REQUEST,
            CONN_ERR_UNSUPPORTED_DIALECT,
            format!("dialect {d:?} cannot be saved yet"),
        ),
        StoreError::Saved(SavedError::Malformed(msg)) => api_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            CONN_ERR_STORE_CORRUPT,
            format!("malformed connections.json: {msg}"),
        ),
        StoreError::Saved(SavedError::FutureVersion { found, supported }) => api_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            CONN_ERR_STORE_CORRUPT,
            format!("connections.json version {found} is newer than supported {supported}"),
        ),
        other => api_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            CONN_ERR_STORE_CORRUPT,
            other.to_string(),
        ),
    }
}

fn map_secret_error(err: SecretStoreError) -> ApiError {
    match err {
        SecretStoreError::Unavailable(msg) => api_err(
            StatusCode::SERVICE_UNAVAILABLE,
            CONN_ERR_KEYCHAIN_UNAVAILABLE,
            msg,
        ),
        SecretStoreError::SecretTooLarge { max_bytes } => api_err(
            StatusCode::BAD_REQUEST,
            CONN_ERR_INVALID_INPUT,
            format!("password exceeds maximum size of {max_bytes} UTF-16 bytes"),
        ),
        other => api_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            CONN_ERR_KEYCHAIN_UNAVAILABLE,
            other.to_string(),
        ),
    }
}

fn map_vault_op_error(err: VaultOpError) -> ApiError {
    match err {
        VaultOpError::Store(e) => map_store_error(e),
        VaultOpError::Secret(e) => map_secret_error(e),
        other => api_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            CONN_ERR_STORE_CORRUPT,
            other.to_string(),
        ),
    }
}

fn resolve_store_path(state: &AppState) -> Result<PathBuf, ApiError> {
    state.connections.resolve_path().ok_or_else(|| {
        api_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            CONN_ERR_STORE_CORRUPT,
            "could not determine configuration directory for connections.json",
        )
    })
}

fn parse_if_match_rev(headers: &HeaderMap) -> Result<u64, ApiError> {
    let raw = headers
        .get(header::IF_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            api_err(
                StatusCode::PRECONDITION_REQUIRED,
                CONN_ERR_MISSING_IF_MATCH,
                CONN_MSG_MISSING_IF_MATCH,
            )
        })?;
    let stripped = raw.strip_prefix("W/").unwrap_or(raw).trim_matches('"');
    stripped.parse::<u64>().map_err(|_| {
        api_err(
            StatusCode::BAD_REQUEST,
            CONN_ERR_INVALID_IF_MATCH,
            CONN_MSG_INVALID_IF_MATCH,
        )
    })
}

/// Runs a blocking task detached from the HTTP request future so client cancellation cannot abort
/// a vault-and-file transaction halfway through.
async fn spawn_detached_blocking<T, F>(work: F) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, ApiError> + Send + 'static,
{
    let handle = tokio::spawn(async move {
        tokio::task::spawn_blocking(work).await.map_err(|err| {
            api_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                CONN_ERR_STORE_CORRUPT,
                format!("background task failed: {err}"),
            )
        })?
    });
    handle.await.map_err(|err| {
        api_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            CONN_ERR_STORE_CORRUPT,
            format!("detached task failed: {err}"),
        )
    })?
}

/// Tri-state JSON patch field distinguishing omitted (`Absent`), explicit `null` (`Clear`), and
/// explicit value (`Set`).
#[derive(Default)]
pub enum PatchField<T> {
    #[default]
    Absent,
    Clear,
    Set(T),
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for PatchField<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Option::<T>::deserialize(deserializer)? {
            Some(v) => Ok(Self::Set(v)),
            None => Ok(Self::Clear),
        }
    }
}

#[derive(Serialize)]
struct ConnectionsSnapshotResponse {
    version: u32,
    groups: Vec<ConnectionGroup>,
    connections: Vec<SavedConnection>,
    keychain_available: bool,
}

#[derive(Serialize)]
struct ConnectionMutationResponse {
    connection: SavedConnection,
    version: u32,
    groups: Vec<ConnectionGroup>,
    connections: Vec<SavedConnection>,
    keychain_available: bool,
}

#[derive(Serialize)]
struct ConnectionDeleteResponse {
    deleted: ConnectionId,
    version: u32,
    groups: Vec<ConnectionGroup>,
    connections: Vec<SavedConnection>,
    keychain_available: bool,
}

#[derive(Serialize)]
struct GroupMutationResponse {
    group: ConnectionGroup,
    version: u32,
    groups: Vec<ConnectionGroup>,
    connections: Vec<SavedConnection>,
    keychain_available: bool,
}

#[derive(Serialize)]
struct GroupDeleteResponse {
    deleted: GroupId,
    version: u32,
    groups: Vec<ConnectionGroup>,
    connections: Vec<SavedConnection>,
    keychain_available: bool,
}

#[derive(Deserialize)]
pub struct CreateConnectionRequest {
    pub name: String,
    #[serde(default)]
    pub group: Option<GroupId>,
    pub dialect: Dialect,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub database: String,
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub schemas: Vec<String>,
    #[serde(default)]
    pub tls: TlsMode,
    #[serde(default)]
    pub trust_server_certificate: bool,
    #[serde(default)]
    pub password: Option<Secret>,
    #[serde(default)]
    pub save_password: Option<bool>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct UpdateConnectionRequest {
    pub name: Option<String>,
    pub group: PatchField<GroupId>,
    pub dialect: Option<Dialect>,
    pub host: Option<String>,
    pub port: PatchField<u16>,
    pub database: Option<String>,
    pub user: Option<String>,
    pub path: Option<String>,
    pub schemas: Option<Vec<String>>,
    pub tls: Option<TlsMode>,
    pub trust_server_certificate: Option<bool>,
    pub password: Option<Secret>,
    pub clear_password: Option<bool>,
    pub password_saved: Option<bool>,
}

#[derive(Deserialize)]
pub struct CreateGroupRequest {
    pub name: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct UpdateGroupRequest {
    pub name: Option<String>,
    pub collapsed: Option<bool>,
}

/// `GET /api/connections` — lists saved connections, groups, and `keychain_available` (never passwords).
pub async fn list_connections(State(state): State<AppState>) -> Response {
    let path = match resolve_store_path(&state) {
        Ok(p) => p,
        Err(err) => return err.into_response(),
    };
    let secrets = state.connections.secrets();
    let result = tokio::task::spawn_blocking(move || {
        let saved = store::load(&path).map_err(map_store_error)?;
        let keychain_available = secrets.available();
        Ok::<_, ApiError>((saved, keychain_available))
    })
    .await;

    match result {
        Ok(Ok((saved, keychain_available))) => (
            StatusCode::OK,
            Json(ConnectionsSnapshotResponse {
                version: saved.version,
                groups: saved.groups,
                connections: saved.connections,
                keychain_available,
            }),
        )
            .into_response(),
        Ok(Err(err)) => err.into_response(),
        Err(err) => api_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            CONN_ERR_STORE_CORRUPT,
            format!("load task failed: {err}"),
        )
        .into_response(),
    }
}

/// `POST /api/connections` — creates a saved connection (vault-then-commit in detached task).
pub async fn create_connection(
    State(state): State<AppState>,
    Json(req): Json<CreateConnectionRequest>,
) -> Response {
    if req.name.trim().is_empty() {
        return api_err(
            StatusCode::BAD_REQUEST,
            CONN_ERR_INVALID_INPUT,
            "connection name must not be empty",
        )
        .into_response();
    }
    if req.dialect == Dialect::Oracle {
        return api_err(
            StatusCode::BAD_REQUEST,
            CONN_ERR_UNSUPPORTED_DIALECT,
            "dialect Oracle cannot be saved yet",
        )
        .into_response();
    }
    let path = match resolve_store_path(&state) {
        Ok(p) => p,
        Err(err) => return err.into_response(),
    };

    let id = ConnectionId::new(generate_uuid_v4());
    let password_to_save = match (req.save_password, req.password) {
        (Some(false), _) => None,
        (_, Some(secret)) if !secret.is_empty() => Some(secret),
        _ => None,
    };
    let conn = SavedConnection {
        id: id.clone(),
        name: req.name,
        group: req.group,
        dialect: req.dialect,
        host: req.host,
        port: req.port,
        database: req.database,
        user: req.user,
        path: req.path,
        schemas: req.schemas,
        tls: req.tls,
        trust_server_certificate: req.trust_server_certificate,
        password_saved: password_to_save.is_some(),
        rev: 0,
    };

    let connections_rt = state.connections.clone();
    let secrets = connections_rt.secrets();
    let outcome = spawn_detached_blocking(move || {
        let out = save_connection_with_secret(
            &path,
            secrets.as_ref(),
            conn,
            password_to_save.as_ref().map(Secret::expose),
        )
        .map_err(map_vault_op_error)?;
        connections_rt.record_written_hash_from_path(&path);
        let keychain_available = secrets.available();
        let created = out
            .state
            .connections
            .iter()
            .find(|c| c.id == id)
            .cloned()
            .ok_or_else(|| {
                api_err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    CONN_ERR_STORE_CORRUPT,
                    "created connection missing after commit",
                )
            })?;
        Ok((created, out.state, keychain_available))
    })
    .await;

    match outcome {
        Ok((connection, saved, keychain_available)) => (
            StatusCode::CREATED,
            Json(ConnectionMutationResponse {
                connection,
                version: saved.version,
                groups: saved.groups,
                connections: saved.connections,
                keychain_available,
            }),
        )
            .into_response(),
        Err(err) => err.into_response(),
    }
}

fn merge_connection_patch(
    existing: &SavedConnection,
    req: UpdateConnectionRequest,
) -> Result<(SavedConnection, Option<Secret>, bool), ApiError> {
    let mut updated = existing.clone();
    if let Some(name) = req.name {
        updated.name = name;
    }
    match req.group {
        PatchField::Absent => {}
        PatchField::Clear => updated.group = None,
        PatchField::Set(g) => updated.group = Some(g),
    }
    if let Some(dialect) = req.dialect {
        if dialect == Dialect::Oracle {
            return Err(api_err(
                StatusCode::BAD_REQUEST,
                CONN_ERR_UNSUPPORTED_DIALECT,
                "dialect Oracle cannot be saved yet",
            ));
        }
        updated.dialect = dialect;
    }
    if let Some(host) = req.host {
        updated.host = host;
    }
    match req.port {
        PatchField::Absent => {}
        PatchField::Clear => updated.port = None,
        PatchField::Set(p) => updated.port = Some(p),
    }
    if let Some(database) = req.database {
        updated.database = database;
    }
    if let Some(user) = req.user {
        updated.user = user;
    }
    if let Some(p) = req.path {
        updated.path = p;
    }
    if let Some(schemas) = req.schemas {
        updated.schemas = schemas;
    }
    if let Some(tls) = req.tls {
        updated.tls = tls;
    }
    if let Some(trust) = req.trust_server_certificate {
        updated.trust_server_certificate = trust;
    }

    let new_password = req.password.filter(|s| !s.is_empty());
    let plan = Op::update_connection(existing, updated, new_password.is_some());
    let explicit_clear = (req.clear_password == Some(true) || req.password_saved == Some(false))
        && new_password.is_none();
    let clear_secret = plan.clear_saved_secret || explicit_clear;
    let Op::UpdateConnection {
        connection: planned_conn,
        ..
    } = plan.op
    else {
        return Err(api_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            CONN_ERR_STORE_CORRUPT,
            "unexpected operation generated while updating connection",
        ));
    };
    Ok((planned_conn, new_password, clear_secret))
}

/// `PATCH /api/connections/{id}` — updates a connection with optimistic locking (`If-Match`).
///
/// Editing target fields without supplying a new password clears `password_saved` and deletes the
/// bound secret from the vault (Ticket 12).
pub async fn update_connection(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
    Json(req): Json<UpdateConnectionRequest>,
) -> Response {
    let expected_rev = match parse_if_match_rev(&headers) {
        Ok(rev) => rev,
        Err(err) => return err.into_response(),
    };
    if let Some(ref name) = req.name
        && name.trim().is_empty()
    {
        return api_err(
            StatusCode::BAD_REQUEST,
            CONN_ERR_INVALID_INPUT,
            "connection name must not be empty",
        )
        .into_response();
    }
    let path = match resolve_store_path(&state) {
        Ok(p) => p,
        Err(err) => return err.into_response(),
    };

    let conn_id = ConnectionId::new(id);
    let connections_rt = state.connections.clone();
    let secrets = connections_rt.secrets();
    let outcome = spawn_detached_blocking(move || {
        let current = store::load(&path).map_err(map_store_error)?;
        let Some(existing) = current.connections.iter().find(|c| c.id == conn_id) else {
            return Err(api_err(
                StatusCode::NOT_FOUND,
                CONN_ERR_NOT_FOUND,
                CONN_MSG_NOT_FOUND,
            ));
        };
        if existing.rev != expected_rev {
            return Err(api_err(
                StatusCode::CONFLICT,
                CONN_ERR_CONFLICT,
                CONN_MSG_CONFLICT,
            ));
        }
        let (planned_conn, new_password, clear_secret) = merge_connection_patch(existing, req)?;
        let out = update_connection_with_secret(
            &path,
            secrets.as_ref(),
            planned_conn,
            expected_rev,
            new_password.as_ref().map(Secret::expose),
            clear_secret,
        )
        .map_err(map_vault_op_error)?;

        match out.applied {
            Applied::Applied { .. } => {
                connections_rt.record_written_hash_from_path(&path);
                let keychain_available = secrets.available();
                let saved_conn = out
                    .state
                    .connections
                    .iter()
                    .find(|c| c.id == conn_id)
                    .cloned()
                    .ok_or_else(|| {
                        api_err(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            CONN_ERR_STORE_CORRUPT,
                            "updated connection missing after commit",
                        )
                    })?;
                Ok((saved_conn, out.state, keychain_available))
            }
            Applied::Conflict => Err(api_err(
                StatusCode::CONFLICT,
                CONN_ERR_CONFLICT,
                CONN_MSG_CONFLICT,
            )),
            Applied::Noop => Err(api_err(
                StatusCode::NOT_FOUND,
                CONN_ERR_NOT_FOUND,
                CONN_MSG_NOT_FOUND,
            )),
        }
    })
    .await;

    match outcome {
        Ok((connection, saved, keychain_available)) => (
            StatusCode::OK,
            Json(ConnectionMutationResponse {
                connection,
                version: saved.version,
                groups: saved.groups,
                connections: saved.connections,
                keychain_available,
            }),
        )
            .into_response(),
        Err(err) => err.into_response(),
    }
}

/// `DELETE /api/connections/{id}` — commits deletion first, then removes secret from vault and
/// places the deleted connection + password in RAM trash for undo (Tickets 05, 15, 22).
pub async fn delete_connection(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
) -> Response {
    let expected_rev = match parse_if_match_rev(&headers) {
        Ok(rev) => rev,
        Err(err) => return err.into_response(),
    };
    let path = match resolve_store_path(&state) {
        Ok(p) => p,
        Err(err) => return err.into_response(),
    };

    let conn_id = ConnectionId::new(id);
    let connections_rt = state.connections.clone();
    let secrets = connections_rt.secrets();
    let outcome = spawn_detached_blocking(move || {
        let out = delete_connection_with_secret(&path, secrets.as_ref(), &conn_id, expected_rev)
            .map_err(map_vault_op_error)?;
        match out.applied {
            Applied::Applied { .. } => {
                connections_rt.record_written_hash_from_path(&path);
                if let Some(removed) = out.removed {
                    connections_rt.put_trash(removed, out.previous_password);
                }
                let keychain_available = secrets.available();
                Ok((conn_id, out.state, keychain_available))
            }
            Applied::Conflict => Err(api_err(
                StatusCode::CONFLICT,
                CONN_ERR_CONFLICT,
                CONN_MSG_CONFLICT,
            )),
            Applied::Noop => Err(api_err(
                StatusCode::NOT_FOUND,
                CONN_ERR_NOT_FOUND,
                CONN_MSG_NOT_FOUND,
            )),
        }
    })
    .await;

    match outcome {
        Ok((deleted, saved, keychain_available)) => (
            StatusCode::OK,
            Json(ConnectionDeleteResponse {
                deleted,
                version: saved.version,
                groups: saved.groups,
                connections: saved.connections,
                keychain_available,
            }),
        )
            .into_response(),
        Err(err) => err.into_response(),
    }
}

/// `POST /api/connections/{id}/restore` — restores a recently deleted connection strictly from
/// the server-side RAM trash (Tickets 05, 15, 22).
///
/// Rejects any non-empty request body containing fields (such as `host`) with `400 Bad Request`.
pub async fn restore_connection(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    body: Bytes,
) -> Response {
    if !body.is_empty() {
        let trimmed = body.as_ref().trim_ascii();
        if !trimmed.is_empty() {
            let is_empty_object = serde_json::from_slice::<serde_json::Value>(trimmed)
                .ok()
                .and_then(|v| v.as_object().map(serde_json::Map::is_empty))
                .unwrap_or(false);
            if !is_empty_object {
                return api_err(
                    StatusCode::BAD_REQUEST,
                    CONN_ERR_UNEXPECTED_BODY,
                    CONN_MSG_UNEXPECTED_BODY,
                )
                .into_response();
            }
        }
    }

    let path = match resolve_store_path(&state) {
        Ok(p) => p,
        Err(err) => return err.into_response(),
    };

    let Some(trashed) = state.connections.take_trash(&id) else {
        return api_err(
            StatusCode::NOT_FOUND,
            CONN_ERR_NOT_FOUND,
            CONN_MSG_NOT_FOUND,
        )
        .into_response();
    };

    let conn_id = trashed.connection.id.clone();
    let connections_rt = state.connections.clone();
    let secrets = connections_rt.secrets();
    let outcome = spawn_detached_blocking(move || {
        let out = vault_ops::save_connection_with_secret(
            &path,
            secrets.as_ref(),
            trashed.connection,
            trashed.password.as_deref().map(String::as_str),
        )
        .map_err(map_vault_op_error)?;
        connections_rt.record_written_hash_from_path(&path);
        let keychain_available = secrets.available();
        let restored = out
            .state
            .connections
            .iter()
            .find(|c| c.id == conn_id)
            .cloned()
            .ok_or_else(|| {
                api_err(
                    StatusCode::CONFLICT,
                    CONN_ERR_CONFLICT,
                    CONN_MSG_CONFLICT,
                )
            })?;
        Ok((restored, out.state, keychain_available))
    })
    .await;

    match outcome {
        Ok((connection, saved, keychain_available)) => (
            StatusCode::OK,
            Json(ConnectionMutationResponse {
                connection,
                version: saved.version,
                groups: saved.groups,
                connections: saved.connections,
                keychain_available,
            }),
        )
            .into_response(),
        Err(err) => err.into_response(),
    }
}

/// `POST /api/connections/groups` — creates a new connection group.
pub async fn create_group(
    State(state): State<AppState>,
    Json(req): Json<CreateGroupRequest>,
) -> Response {
    if req.name.trim().is_empty() {
        return api_err(
            StatusCode::BAD_REQUEST,
            CONN_ERR_INVALID_INPUT,
            "group name must not be empty",
        )
        .into_response();
    }
    let path = match resolve_store_path(&state) {
        Ok(p) => p,
        Err(err) => return err.into_response(),
    };

    let id = GroupId::new(generate_uuid_v4());
    let group = ConnectionGroup::new(id.clone(), req.name);
    let connections_rt = state.connections.clone();
    let secrets = connections_rt.secrets();
    let outcome = spawn_detached_blocking(move || {
        let (saved, _) =
            store::commit(&path, &Op::add_group(group)).map_err(map_store_error)?;
        connections_rt.record_written_hash_from_path(&path);
        let keychain_available = secrets.available();
        let created = saved
            .groups
            .iter()
            .find(|g| g.id == id)
            .cloned()
            .ok_or_else(|| {
                api_err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    CONN_ERR_STORE_CORRUPT,
                    "created group missing after commit",
                )
            })?;
        Ok((created, saved, keychain_available))
    })
    .await;

    match outcome {
        Ok((group, saved, keychain_available)) => (
            StatusCode::CREATED,
            Json(GroupMutationResponse {
                group,
                version: saved.version,
                groups: saved.groups,
                connections: saved.connections,
                keychain_available,
            }),
        )
            .into_response(),
        Err(err) => err.into_response(),
    }
}

fn commit_group_op(
    path: &std::path::Path,
    group_id: &GroupId,
    op: &Op,
) -> Result<(SavedConnections, u64), ApiError> {
    let (saved, applied) = store::commit(path, op).map_err(map_store_error)?;
    match applied {
        Applied::Conflict => Err(api_err(
            StatusCode::CONFLICT,
            CONN_ERR_CONFLICT,
            CONN_MSG_CONFLICT,
        )),
        Applied::Noop => {
            let group = saved.groups.iter().find(|g| g.id == *group_id).ok_or_else(|| {
                api_err(
                    StatusCode::NOT_FOUND,
                    CONN_ERR_NOT_FOUND,
                    CONN_MSG_GROUP_NOT_FOUND,
                )
            })?;
            let rev = group.rev;
            Ok((saved, rev))
        }
        Applied::Applied { .. } => {
            let rev = saved
                .groups
                .iter()
                .find(|g| g.id == *group_id)
                .map_or(0, |g| g.rev);
            Ok((saved, rev))
        }
    }
}

/// `PATCH /api/connections/groups/{id}` — renames or toggles `collapsed` on a group (`If-Match`).
pub async fn update_group(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
    Json(req): Json<UpdateGroupRequest>,
) -> Response {
    let expected_rev = match parse_if_match_rev(&headers) {
        Ok(rev) => rev,
        Err(err) => return err.into_response(),
    };
    if req.name.is_none() && req.collapsed.is_none() {
        return api_err(
            StatusCode::BAD_REQUEST,
            CONN_ERR_INVALID_INPUT,
            "provide at least one of `name` or `collapsed`",
        )
        .into_response();
    }
    if let Some(ref name) = req.name
        && name.trim().is_empty()
    {
        return api_err(
            StatusCode::BAD_REQUEST,
            CONN_ERR_INVALID_INPUT,
            "group name must not be empty",
        )
        .into_response();
    }
    let path = match resolve_store_path(&state) {
        Ok(p) => p,
        Err(err) => return err.into_response(),
    };

    let group_id = GroupId::new(id);
    let connections_rt = state.connections.clone();
    let secrets = connections_rt.secrets();
    let outcome = spawn_detached_blocking(move || {
        let mut rev = expected_rev;
        let mut latest_state: Option<SavedConnections> = None;

        if let Some(name) = req.name {
            let (saved, next_rev) = commit_group_op(
                &path,
                &group_id,
                &Op::RenameGroup {
                    id: group_id.clone(),
                    name,
                    expected_rev: rev,
                },
            )?;
            rev = next_rev;
            latest_state = Some(saved);
        }

        if let Some(collapsed) = req.collapsed {
            let (saved, _) = commit_group_op(
                &path,
                &group_id,
                &Op::SetCollapsed {
                    id: group_id.clone(),
                    collapsed,
                    expected_rev: rev,
                },
            )?;
            latest_state = Some(saved);
        }

        let saved = match latest_state {
            Some(s) => s,
            None => store::load(&path).map_err(map_store_error)?,
        };
        connections_rt.record_written_hash_from_path(&path);
        let keychain_available = secrets.available();
        let group = saved
            .groups
            .iter()
            .find(|g| g.id == group_id)
            .cloned()
            .ok_or_else(|| {
                api_err(
                    StatusCode::NOT_FOUND,
                    CONN_ERR_NOT_FOUND,
                    CONN_MSG_GROUP_NOT_FOUND,
                )
            })?;
        Ok((group, saved, keychain_available))
    })
    .await;

    match outcome {
        Ok((group, saved, keychain_available)) => (
            StatusCode::OK,
            Json(GroupMutationResponse {
                group,
                version: saved.version,
                groups: saved.groups,
                connections: saved.connections,
                keychain_available,
            }),
        )
            .into_response(),
        Err(err) => err.into_response(),
    }
}

/// `DELETE /api/connections/groups/{id}` — removes a group (`If-Match`), ungrouping its members.
pub async fn delete_group(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
) -> Response {
    let expected_rev = match parse_if_match_rev(&headers) {
        Ok(rev) => rev,
        Err(err) => return err.into_response(),
    };
    let path = match resolve_store_path(&state) {
        Ok(p) => p,
        Err(err) => return err.into_response(),
    };

    let group_id = GroupId::new(id);
    let connections_rt = state.connections.clone();
    let secrets = connections_rt.secrets();
    let outcome = spawn_detached_blocking(move || {
        let (saved, applied) = store::commit(
            &path,
            &Op::RemoveGroup {
                id: group_id.clone(),
                expected_rev,
            },
        )
        .map_err(map_store_error)?;
        match applied {
            Applied::Applied { .. } => {
                connections_rt.record_written_hash_from_path(&path);
                let keychain_available = secrets.available();
                Ok((group_id, saved, keychain_available))
            }
            Applied::Conflict => Err(api_err(
                StatusCode::CONFLICT,
                CONN_ERR_CONFLICT,
                CONN_MSG_CONFLICT,
            )),
            Applied::Noop => Err(api_err(
                StatusCode::NOT_FOUND,
                CONN_ERR_NOT_FOUND,
                CONN_MSG_GROUP_NOT_FOUND,
            )),
        }
    })
    .await;

    match outcome {
        Ok((deleted, saved, keychain_available)) => (
            StatusCode::OK,
            Json(GroupDeleteResponse {
                deleted,
                version: saved.version,
                groups: saved.groups,
                connections: saved.connections,
                keychain_available,
            }),
        )
            .into_response(),
        Err(err) => err.into_response(),
    }
}
