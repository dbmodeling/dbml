//! `POST /api/introspect` and `POST /api/introspect/test`: lets the web UI read the catalog of a
//! database through this local server (browsers cannot open TCP sockets). Read-only; credentials
//! only travel in the request body (or are resolved server-side via `connection_id`) and are never
//! logged or echoed back.

use crate::constants::{
    CONN_ERR_CONFLICTING_FIELDS, CONN_ERR_KEYCHAIN_UNAVAILABLE, CONN_ERR_NOT_FOUND,
    CONN_ERR_PASSWORD_MISSING, CONN_ERR_RATE_LIMITED, CONN_ERR_STORE_CORRUPT,
    CONN_ERR_TARGET_CHANGED, CONN_ERR_TOCTOU_CHANGED, CONN_MSG_CONFLICTING_FIELDS,
    CONN_MSG_NOT_FOUND, CONN_MSG_PASSWORD_MISSING, CONN_MSG_RATE_LIMITED, CONN_MSG_TARGET_CHANGED,
    CONN_MSG_TOCTOU_CHANGED, INTROSPECT_TOCTOU_MAX_RETRIES, TLS_MODE_AUTO, TLS_MODE_DISABLE,
    TLS_MODE_REQUIRE, TLS_MODE_VERIFY,
};
use crate::state::AppState;
use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use db_introspect::saved::store;
use db_introspect::saved::{Op, SecretStoreError, get_bound, target_bind_hash};
use db_introspect::{ConnectionParams, Dialect, Options, Secret, TlsMode};
use serde::{Deserialize, Serialize};

/// JSON field names forbidden whenever `connection_id` is supplied (prevents credential redirection
/// such as `{"connection_id": "...", "host": "evil.example"}`).
const CONNECTION_FIELD_KEYS: [&str; 9] = [
    "dialect",
    "host",
    "port",
    "database",
    "user",
    "password",
    "path",
    "tls",
    "trust_server_certificate",
];

/// Form fields sent by the "Connect to Database" modal.
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct IntrospectRequest {
    /// Optional saved connection identifier (mutually exclusive with explicit connection fields).
    pub connection_id: Option<String>,
    /// `postgres`, `mysql`, `sqlserver` or `sqlite`.
    pub dialect: String,
    pub host: String,
    pub port: Option<u16>,
    pub database: String,
    pub user: String,
    pub password: Secret,
    /// SQLite file path on the machine running `dbml run`.
    pub path: String,
    pub trust_server_certificate: bool,
    /// Optional TLS mode (`auto`, `verify`, `require`, `disable`).
    pub tls: Option<String>,
    /// Only these schemas; empty means all user schemas.
    pub schemas: Vec<String>,
    /// Keep the real constraint names in the DBML, to compare it with a model.
    pub constraint_names: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ConnectionIdIntrospectRequest {
    connection_id: String,
    schemas: Vec<String>,
    constraint_names: bool,
}

#[derive(Serialize)]
pub struct IntrospectResponse {
    pub dbml: String,
    pub warnings: Vec<String>,
    pub tables: usize,
    /// Every user schema on the server (ignores the `schemas` filter); empty for SQLite.
    #[serde(rename = "availableSchemas")]
    pub available_schemas: Vec<String>,
}

#[derive(Serialize)]
pub struct TestResponse {
    pub server: String,
    pub schemas: Vec<String>,
}

struct IntrospectError {
    status: StatusCode,
    message: String,
    code: Option<&'static str>,
    connection_id: Option<String>,
}

impl IntrospectError {
    fn plain(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
            code: None,
            connection_id: None,
        }
    }

    fn coded(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
            code: Some(code),
            connection_id: None,
        }
    }

    fn uniform_not_found() -> Self {
        Self::coded(
            StatusCode::NOT_FOUND,
            CONN_ERR_NOT_FOUND,
            CONN_MSG_NOT_FOUND,
        )
    }

    fn into_response(self) -> Response {
        let mut body = serde_json::Map::new();
        body.insert("error".to_owned(), serde_json::Value::String(self.message));
        if let Some(code) = self.code {
            body.insert(
                "code".to_owned(),
                serde_json::Value::String(code.to_owned()),
            );
        }
        if let Some(conn_id) = self.connection_id {
            body.insert(
                "connection_id".to_owned(),
                serde_json::Value::String(conn_id),
            );
        }
        (self.status, Json(serde_json::Value::Object(body))).into_response()
    }
}

fn parse_dialect(s: &str) -> Option<Dialect> {
    match s.to_ascii_lowercase().as_str() {
        "postgres" | "postgresql" => Some(Dialect::Postgres),
        "mysql" | "mariadb" => Some(Dialect::Mysql),
        "sqlserver" | "mssql" => Some(Dialect::SqlServer),
        "sqlite" => Some(Dialect::Sqlite),
        _ => None,
    }
}

fn parse_tls(s: Option<&str>) -> Result<TlsMode, (StatusCode, String)> {
    match s.map(str::to_ascii_lowercase).as_deref() {
        None | Some("" | TLS_MODE_AUTO) => Ok(TlsMode::Auto),
        Some(TLS_MODE_VERIFY) => Ok(TlsMode::Verify),
        Some(TLS_MODE_REQUIRE) => Ok(TlsMode::Require),
        Some(TLS_MODE_DISABLE) => Ok(TlsMode::Disable),
        Some(other) => Err((
            StatusCode::BAD_REQUEST,
            format!("invalid tls mode `{other}`"),
        )),
    }
}

fn target(req: IntrospectRequest) -> Result<(String, Options), (StatusCode, String)> {
    let dialect = parse_dialect(&req.dialect).ok_or((
        StatusCode::BAD_REQUEST,
        format!("unsupported database `{}`", req.dialect),
    ))?;
    let tls = parse_tls(req.tls.as_deref())?;
    let mut params = ConnectionParams::new(dialect);
    params.host = req.host;
    params.port = req.port;
    params.database = req.database;
    params.user = req.user;
    params.password = req.password;
    params.path = req.path;
    params.trust_server_certificate = req.trust_server_certificate;
    params.tls = tls;
    let url = params
        .to_url()
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let options = Options {
        schemas: req.schemas,
        constraint_names: req.constraint_names,
        ..Options::default()
    };
    Ok((url, options))
}

/// Checks that the credentials work and lists the schemas, without reading any table.
///
/// # Errors
///
/// Returns an HTTP status and a message that never contains the password.
pub async fn run_test(req: IntrospectRequest) -> Result<TestResponse, (StatusCode, String)> {
    let (url, options) = target(req)?;
    run_test_url(&url, &options).await
}

async fn run_test_url(url: &str, options: &Options) -> Result<TestResponse, (StatusCode, String)> {
    let out = db_introspect::test_connection(url, options)
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    Ok(TestResponse {
        server: out.server,
        schemas: out.schemas,
    })
}

/// Pure request handler (no HTTP types) so it can be tested without a server.
///
/// # Errors
///
/// Returns an HTTP status and a message that never contains the password.
pub async fn run(req: IntrospectRequest) -> Result<IntrospectResponse, (StatusCode, String)> {
    let (url, options) = target(req)?;
    run_url(&url, &options).await
}

async fn run_url(url: &str, options: &Options) -> Result<IntrospectResponse, (StatusCode, String)> {
    let outcome = Box::pin(db_introspect::introspect_with(url, options))
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    let tables = dbml_analysis::analyze(&outcome.dbml).tables.len();
    Ok(IntrospectResponse {
        dbml: outcome.dbml,
        warnings: outcome.warnings,
        tables,
        available_schemas: outcome.available_schemas,
    })
}

fn resolve_saved_connection_blocking(
    connections_rt: &crate::connections::ConnectionsRuntime,
    path: &std::path::Path,
    conn_id: &str,
    req_schemas: Vec<String>,
    constraint_names: bool,
) -> Result<(String, Options), IntrospectError> {
    let secrets = connections_rt.secrets();
    for attempt in 0..=INTROSPECT_TOCTOU_MAX_RETRIES {
        let saved = store::load(path).map_err(|e| {
            IntrospectError::coded(
                StatusCode::UNPROCESSABLE_ENTITY,
                CONN_ERR_STORE_CORRUPT,
                e.to_string(),
            )
        })?;
        let Some(conn) = saved
            .connections
            .iter()
            .find(|c| c.id.as_str() == conn_id)
            .cloned()
        else {
            return Err(IntrospectError::uniform_not_found());
        };

        // Uniform 404 for missing connection AND network connection with no saved password
        // (Ticket 15: no oracle distinguishing "not found" vs "no password").
        if conn.dialect != Dialect::Sqlite && !conn.password_saved {
            return Err(IntrospectError::uniform_not_found());
        }

        let expected_rev = conn.rev;
        let expected_bind = target_bind_hash(&conn);

        let password = if conn.password_saved {
            match get_bound(secrets.as_ref(), conn.id.as_str(), &expected_bind) {
                Ok(Some(pw)) => {
                    // C7 / Ticket 12 TOCTOU re-check: verify `rev` and `bind` did not change
                    // while reading from the vault.
                    let latest = store::load(path).map_err(|e| {
                        IntrospectError::coded(
                            StatusCode::UNPROCESSABLE_ENTITY,
                            CONN_ERR_STORE_CORRUPT,
                            e.to_string(),
                        )
                    })?;
                    let still_valid = latest
                        .connections
                        .iter()
                        .find(|c| c.id.as_str() == conn_id)
                        .is_some_and(|c| {
                            c.rev == expected_rev && target_bind_hash(c) == expected_bind
                        });
                    if !still_valid {
                        drop(pw);
                        if attempt < INTROSPECT_TOCTOU_MAX_RETRIES {
                            continue;
                        }
                        return Err(IntrospectError::coded(
                            StatusCode::CONFLICT,
                            CONN_ERR_TOCTOU_CHANGED,
                            CONN_MSG_TOCTOU_CHANGED,
                        ));
                    }
                    Secret::from(pw.as_str())
                }
                Ok(None) => {
                    // D5: password_saved was true, but secret is absent from vault.
                    // Clear password_saved in connections.json and instruct front to open dialog.
                    let mut cleared = conn.clone();
                    cleared.password_saved = false;
                    if store::commit(
                        path,
                        &Op::UpdateConnection {
                            connection: cleared,
                            expected_rev,
                        },
                    )
                    .is_ok()
                    {
                        connections_rt.record_written_hash_from_path(path);
                    }
                    let mut err = IntrospectError::coded(
                        StatusCode::UNPROCESSABLE_ENTITY,
                        CONN_ERR_PASSWORD_MISSING,
                        CONN_MSG_PASSWORD_MISSING,
                    );
                    err.connection_id = Some(conn_id.to_owned());
                    return Err(err);
                }
                Err(SecretStoreError::TargetChanged) => {
                    return Err(IntrospectError::coded(
                        StatusCode::CONFLICT,
                        CONN_ERR_TARGET_CHANGED,
                        CONN_MSG_TARGET_CHANGED,
                    ));
                }
                Err(SecretStoreError::Unavailable(msg)) => {
                    return Err(IntrospectError::coded(
                        StatusCode::SERVICE_UNAVAILABLE,
                        CONN_ERR_KEYCHAIN_UNAVAILABLE,
                        msg,
                    ));
                }
                Err(err) => {
                    return Err(IntrospectError::coded(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        CONN_ERR_KEYCHAIN_UNAVAILABLE,
                        err.to_string(),
                    ));
                }
            }
        } else {
            Secret::default()
        };

        let params = conn.to_params(password);
        let url = params
            .to_url()
            .map_err(|e| IntrospectError::plain(StatusCode::BAD_REQUEST, e.to_string()))?;
        let schemas = if req_schemas.is_empty() {
            conn.schemas
        } else {
            req_schemas
        };
        let options = Options {
            schemas,
            constraint_names,
            ..Options::default()
        };
        return Ok((url, options));
    }

    Err(IntrospectError::coded(
        StatusCode::CONFLICT,
        CONN_ERR_TOCTOU_CHANGED,
        CONN_MSG_TOCTOU_CHANGED,
    ))
}

/// Resolves a raw JSON request body into `(url, options)` either from explicit form fields or
/// from a saved `connection_id` (enforcing mutual exclusion, rate limit, target-bound secret
/// verification, missing-password D5 handling, and C7 TOCTOU re-check).
async fn resolve_request_target(
    state: &AppState,
    raw: serde_json::Value,
) -> Result<(String, Options), IntrospectError> {
    let Some(obj) = raw.as_object() else {
        return Err(IntrospectError::plain(
            StatusCode::BAD_REQUEST,
            "request body must be a JSON object",
        ));
    };

    let has_connection_id = obj.get("connection_id").is_some_and(|v| !v.is_null());

    if !has_connection_id {
        let req: IntrospectRequest = serde_json::from_value(raw)
            .map_err(|e| IntrospectError::plain(StatusCode::BAD_REQUEST, e.to_string()))?;
        return target(req).map_err(|(status, msg)| IntrospectError::plain(status, msg));
    }

    // 1. Reject ANY explicit connection field alongside `connection_id` BEFORE touching the vault.
    if CONNECTION_FIELD_KEYS.iter().any(|k| obj.contains_key(*k)) {
        return Err(IntrospectError::coded(
            StatusCode::BAD_REQUEST,
            CONN_ERR_CONFLICTING_FIELDS,
            CONN_MSG_CONFLICTING_FIELDS,
        ));
    }

    // 2. Saved connections cannot be used when the connections API is disabled (demo / non-loopback).
    if !state.connections.api_enabled() || state.public_demo {
        return Err(IntrospectError::uniform_not_found());
    }

    // 3. Rate limit on `connection_id` requests.
    if !state.connections.allow_introspect_by_id() {
        return Err(IntrospectError::coded(
            StatusCode::TOO_MANY_REQUESTS,
            CONN_ERR_RATE_LIMITED,
            CONN_MSG_RATE_LIMITED,
        ));
    }

    let req: ConnectionIdIntrospectRequest = serde_json::from_value(raw)
        .map_err(|e| IntrospectError::plain(StatusCode::BAD_REQUEST, e.to_string()))?;
    if req.connection_id.trim().is_empty() {
        return Err(IntrospectError::uniform_not_found());
    }

    let path = state.connections.resolve_path().ok_or_else(|| {
        IntrospectError::coded(
            StatusCode::INTERNAL_SERVER_ERROR,
            CONN_ERR_STORE_CORRUPT,
            "could not determine configuration directory for connections.json",
        )
    })?;
    let connections_rt = state.connections.clone();

    tokio::task::spawn_blocking(move || {
        resolve_saved_connection_blocking(
            &connections_rt,
            &path,
            &req.connection_id,
            req.schemas,
            req.constraint_names,
        )
    })
    .await
    .map_err(|err| {
        IntrospectError::plain(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("credential resolution task failed: {err}"),
        )
    })?
}

pub async fn test_handler(
    State(state): State<AppState>,
    Json(raw): Json<serde_json::Value>,
) -> Response {
    let (url, options) = match resolve_request_target(&state, raw).await {
        Ok(pair) => pair,
        Err(err) => return err.into_response(),
    };
    match run_test_url(&url, &options).await {
        Ok(ok) => Json(ok).into_response(),
        Err((status, error)) => {
            (status, Json(serde_json::json!({ "error": error }))).into_response()
        }
    }
}

pub async fn handler(
    State(state): State<AppState>,
    Json(raw): Json<serde_json::Value>,
) -> Response {
    let (url, options) = match resolve_request_target(&state, raw).await {
        Ok(pair) => pair,
        Err(err) => return err.into_response(),
    };
    match run_url(&url, &options).await {
        Ok(ok) => Json(ok).into_response(),
        Err((status, error)) => {
            (status, Json(serde_json::json!({ "error": error }))).into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_endpoint_validates_and_hides_the_password() {
        let (status, msg) = run_test(IntrospectRequest {
            dialect: "db2".into(),
            ..Default::default()
        })
        .await
        .err()
        .unwrap();
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(msg.contains("unsupported"), "{msg}");
        let (status, msg) = run_test(IntrospectRequest {
            dialect: "mysql".into(),
            host: "127.0.0.1".into(),
            port: Some(1),
            user: "u".into(),
            password: "pw-secret-xyz".into(),
            ..Default::default()
        })
        .await
        .err()
        .unwrap();
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert!(!msg.contains("pw-secret-xyz"), "{msg}");
    }

    #[test]
    fn introspect_response_lists_available_schemas_in_camel_case() {
        let json = serde_json::to_value(IntrospectResponse {
            dbml: String::new(),
            warnings: Vec::new(),
            tables: 0,
            available_schemas: vec!["public".into(), "sales".into()],
        })
        .unwrap();
        assert_eq!(
            json["availableSchemas"],
            serde_json::json!(["public", "sales"])
        );
        assert!(json.get("available_schemas").is_none(), "{json}");
    }

    #[tokio::test]
    async fn rejects_unknown_engine_and_missing_fields() {
        let bad = IntrospectRequest {
            dialect: "db2".into(),
            ..Default::default()
        };
        assert_eq!(run(bad).await.err().unwrap().0, StatusCode::BAD_REQUEST);
        let no_user = IntrospectRequest {
            dialect: "postgres".into(),
            ..Default::default()
        };
        let (status, msg) = run(no_user).await.err().unwrap();
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(msg.contains("user is required"), "{msg}");
    }

    #[tokio::test]
    async fn unreachable_server_is_a_bad_gateway_without_the_password() {
        let req = IntrospectRequest {
            dialect: "postgres".into(),
            host: "127.0.0.1".into(),
            port: Some(1),
            user: "u".into(),
            password: "pw-secret-xyz".into(),
            ..Default::default()
        };
        let (status, msg) = run(req).await.err().unwrap();
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert!(!msg.contains("pw-secret-xyz"), "{msg}");
    }
}
