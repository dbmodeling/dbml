#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Integration tests for saved connections HTTP API, security hardening, vault ordering,
//! `connection_id` introspection (target binding, rate limit, uniform 404, TOCTOU), and
//! `connections.json` filesystem watcher WebSocket notifications (Tickets 05, 12, 15, 22).

use std::fmt::Write as _;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use db_introspect::saved::store::{self, CONNECTIONS_FILE_NAME};
use db_introspect::saved::{
    ConnectionId, MemoryStore, Op, SavedConnection, SecretStore, SecretStoreError, get_bound,
    target_bind_hash,
};
use db_introspect::{ConnectionParams, Dialect};
use dbml_cli::constants::{
    CONN_ERR_CONFLICT, CONN_ERR_CONFLICTING_FIELDS, CONN_ERR_NOT_FOUND, CONN_ERR_PASSWORD_MISSING,
    CONN_ERR_RATE_LIMITED, CONN_ERR_TARGET_CHANGED, CONN_ERR_TOCTOU_CHANGED,
    CONN_ERR_UNEXPECTED_BODY, WS_MSG_AUTH, WS_MSG_CONNECTIONS_CHANGED,
};
use dbml_cli::server::{
    allowed_hosts, allowed_hosts_with_extra, connections_api_allowed, create_router,
};
use dbml_cli::state::AppState;
use dbml_cli::watcher::start_connections_watcher;
use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::Message;
use zeroize::Zeroizing;

/// Counting wrapper around [`MemoryStore`] so tests can assert zero vault reads on rejected requests.
struct CountingSecretStore {
    inner: MemoryStore,
    get_calls: AtomicUsize,
}

impl CountingSecretStore {
    fn new() -> Self {
        Self {
            inner: MemoryStore::new(),
            get_calls: AtomicUsize::new(0),
        }
    }

    fn get_count(&self) -> usize {
        self.get_calls.load(Ordering::Acquire)
    }
}

impl SecretStore for CountingSecretStore {
    fn available(&self) -> bool {
        self.inner.available()
    }

    fn get(&self, id: &str) -> Result<Option<Zeroizing<String>>, SecretStoreError> {
        self.get_calls.fetch_add(1, Ordering::AcqRel);
        self.inner.get(id)
    }

    fn set(&self, id: &str, secret: &str) -> Result<(), SecretStoreError> {
        self.inner.set(id, secret)
    }

    fn delete(&self, id: &str) -> Result<(), SecretStoreError> {
        self.inner.delete(id)
    }
}

struct TestServer {
    addr: SocketAddr,
    state: AppState,
    secrets: Arc<CountingSecretStore>,
    connections_path: PathBuf,
    tmp: tempfile::TempDir,
}

async fn spawn_server_with(
    customize_state: impl FnOnce(AppState) -> AppState,
    make_allowed: impl FnOnce(u16) -> Vec<String>,
) -> TestServer {
    let tmp = tempfile::tempdir().unwrap();
    let dbml_path = tmp.path().join("schema.dbml");
    std::fs::write(&dbml_path, "Table t { id int [pk] }\n").unwrap();
    let connections_path = tmp.path().join("config").join(CONNECTIONS_FILE_NAME);
    let secrets = Arc::new(CountingSecretStore::new());

    let state = AppState::new(dbml_path)
        .await
        .unwrap()
        .with_connections_path(connections_path.clone())
        .with_secret_store(Arc::clone(&secrets) as Arc<dyn SecretStore>);
    let state = customize_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = create_router(state.clone(), make_allowed(addr.port()));
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    TestServer {
        addr,
        state,
        secrets,
        connections_path,
        tmp,
    }
}

async fn spawn_server() -> TestServer {
    spawn_server_with(|s| s, |port| allowed_hosts("127.0.0.1", port)).await
}

async fn http_req(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> (u16, String) {
    let mut raw = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    if !body.is_empty()
        && !headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
    {
        raw.push_str("Content-Type: application/json\r\n");
    }
    for (k, v) in headers {
        let _ = write!(raw, "{k}: {v}\r\n");
    }
    raw.push_str("\r\n");
    raw.push_str(body);

    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    stream.write_all(raw.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf).into_owned();
    let status = text
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap();
    let resp_body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_owned();
    (status, resp_body)
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn crud_connections_and_groups_with_if_match_and_target_bound_password() {
    let srv = spawn_server().await;
    let tok = srv.state.token().to_owned();
    let auth = [("X-DBML-Token", tok.as_str())];

    // 1. Initial GET returns empty lists and keychain_available = true.
    let (status, body) = http_req(srv.addr, "GET", "/api/connections", &auth, "").await;
    assert_eq!(status, 200, "{body}");
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["keychain_available"], true);
    assert_eq!(json["connections"].as_array().unwrap().len(), 0);
    assert_eq!(json["groups"].as_array().unwrap().len(), 0);

    // 2. Create group.
    let (status, body) = http_req(
        srv.addr,
        "POST",
        "/api/connections/groups",
        &auth,
        r#"{"name":"Production"}"#,
    )
    .await;
    assert_eq!(status, 201, "{body}");
    let gjson: serde_json::Value = serde_json::from_str(&body).unwrap();
    let group_id = gjson["group"]["id"].as_str().unwrap().to_owned();
    let group_rev = gjson["group"]["rev"].as_u64().unwrap();
    assert_eq!(group_id.len(), 36); // UUID v4

    // 3. Patch group with stale If-Match -> 409; valid If-Match -> 200.
    let (status, body) = http_req(
        srv.addr,
        "PATCH",
        &format!("/api/connections/groups/{group_id}"),
        &[("X-DBML-Token", tok.as_str()), ("If-Match", "999")],
        r#"{"name":"Prod","collapsed":true}"#,
    )
    .await;
    assert_eq!(status, 409, "{body}");

    let rev_str = group_rev.to_string();
    let (status, body) = http_req(
        srv.addr,
        "PATCH",
        &format!("/api/connections/groups/{group_id}"),
        &[
            ("X-DBML-Token", tok.as_str()),
            ("If-Match", rev_str.as_str()),
        ],
        r#"{"name":"Prod","collapsed":true}"#,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let gjson2: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(gjson2["group"]["name"], "Prod");
    assert_eq!(gjson2["group"]["collapsed"], true);
    let group_rev2 = gjson2["group"]["rev"].as_u64().unwrap();

    // 4. Create connection with password: response and disk file must NEVER contain the password.
    let secret_pw = "SuperSecret_Pw_998877!";
    let create_body = serde_json::json!({
        "name": "Primary PG",
        "group": group_id,
        "dialect": "postgres",
        "host": "db.internal",
        "port": 5432,
        "database": "shop",
        "user": "app",
        "password": secret_pw
    })
    .to_string();
    let (status, body) = http_req(srv.addr, "POST", "/api/connections", &auth, &create_body).await;
    assert_eq!(status, 201, "{body}");
    assert!(
        !body.contains(secret_pw),
        "password leaked in POST response"
    );
    let on_disk = std::fs::read_to_string(&srv.connections_path).unwrap();
    assert!(
        !on_disk.contains(secret_pw),
        "password leaked in connections.json"
    );

    let cjson: serde_json::Value = serde_json::from_str(&body).unwrap();
    let conn_id = cjson["connection"]["id"].as_str().unwrap().to_owned();
    let conn_rev = cjson["connection"]["rev"].as_u64().unwrap();
    assert_eq!(conn_id.len(), 36); // UUID v4
    assert_eq!(cjson["connection"]["password_saved"], true);

    // Verify GET also never contains password.
    let (status, get_body) = http_req(srv.addr, "GET", "/api/connections", &auth, "").await;
    assert_eq!(status, 200);
    assert!(!get_body.contains(secret_pw));

    // Verify secret is stored bound in MemoryStore.
    let saved_conn: SavedConnection = serde_json::from_value(cjson["connection"].clone()).unwrap();
    let fetched = get_bound(
        srv.secrets.as_ref(),
        &conn_id,
        &target_bind_hash(&saved_conn),
    )
    .unwrap();
    assert_eq!(fetched.as_deref().map(String::as_str), Some(secret_pw));

    // 5. PATCH with stale If-Match -> 409.
    let (status, body) = http_req(
        srv.addr,
        "PATCH",
        &format!("/api/connections/{conn_id}"),
        &[("X-DBML-Token", tok.as_str()), ("If-Match", "999")],
        r#"{"name":"Renamed"}"#,
    )
    .await;
    assert_eq!(status, 409, "{body}");
    let err_json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(err_json["code"], CONN_ERR_CONFLICT);

    // 6. PATCH editing target (host) WITHOUT new password clears password_saved and deletes secret (Ticket 12).
    let rev_str = conn_rev.to_string();
    let (status, body) = http_req(
        srv.addr,
        "PATCH",
        &format!("/api/connections/{conn_id}"),
        &[
            ("X-DBML-Token", tok.as_str()),
            ("If-Match", rev_str.as_str()),
        ],
        r#"{"host":"db2.internal"}"#,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let patched: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(patched["connection"]["host"], "db2.internal");
    assert_eq!(patched["connection"]["password_saved"], false);
    assert_eq!(srv.secrets.inner.get(&conn_id).unwrap(), None);
    let conn_rev2 = patched["connection"]["rev"].as_u64().unwrap();

    // 7. PATCH editing target WITH new password binds secret to the new target (Ticket 12).
    let new_pw = "NewBoundSecret_42!";
    let rev_str2 = conn_rev2.to_string();
    let (status, body) = http_req(
        srv.addr,
        "PATCH",
        &format!("/api/connections/{conn_id}"),
        &[
            ("X-DBML-Token", tok.as_str()),
            ("If-Match", rev_str2.as_str()),
        ],
        &serde_json::json!({ "host": "db3.internal", "password": new_pw }).to_string(),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert!(!body.contains(new_pw));
    let patched2: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(patched2["connection"]["password_saved"], true);
    let saved_conn2: SavedConnection =
        serde_json::from_value(patched2["connection"].clone()).unwrap();
    assert_eq!(
        get_bound(
            srv.secrets.as_ref(),
            &conn_id,
            &target_bind_hash(&saved_conn2)
        )
        .unwrap()
        .as_deref()
        .map(String::as_str),
        Some(new_pw)
    );

    // 8. Delete group with valid If-Match.
    let g_rev_str = group_rev2.to_string();
    let (status, body) = http_req(
        srv.addr,
        "DELETE",
        &format!("/api/connections/groups/{group_id}"),
        &[
            ("X-DBML-Token", tok.as_str()),
            ("If-Match", g_rev_str.as_str()),
        ],
        "",
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let del_g: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(del_g["groups"].as_array().unwrap().len(), 0);
    assert!(del_g["connections"][0]["group"].is_null());
}

#[tokio::test]
async fn foreign_origin_returns_403_and_missing_token_returns_401() {
    let srv = spawn_server().await;
    let tok = srv.state.token().to_owned();

    let (status, _) = http_req(
        srv.addr,
        "GET",
        "/api/connections",
        &[
            ("X-DBML-Token", tok.as_str()),
            ("Origin", "https://evil.example"),
        ],
        "",
    )
    .await;
    assert_eq!(status, 403);

    let (status, _) = http_req(srv.addr, "GET", "/api/connections", &[], "").await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn demo_mode_external_bind_and_extra_allowed_hosts_return_404() {
    // 1. Public demo -> 404.
    let demo = spawn_server_with(
        |s| s.with_public_demo(true),
        |port| allowed_hosts("127.0.0.1", port),
    )
    .await;
    let (status, _) = http_req(demo.addr, "GET", "/api/connections", &[], "").await;
    assert_eq!(status, 404);

    // 2. Non-loopback bind (e.g. 0.0.0.0) -> connections_api_allowed is false -> 404.
    assert!(!connections_api_allowed(
        std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED),
        &[],
        false
    ));
    let ext = spawn_server_with(
        |s| s.with_connections_api_enabled(false),
        |port| allowed_hosts("0.0.0.0", port),
    )
    .await;
    let tok = ext.state.token().to_owned();
    let (status, _) = http_req(
        ext.addr,
        "GET",
        "/api/connections",
        &[("X-DBML-Token", tok.as_str())],
        "",
    )
    .await;
    assert_eq!(status, 404);

    // 3. Extra DBML_ALLOWED_HOSTS -> 404 even when bound to loopback.
    assert!(!connections_api_allowed(
        std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        &["demo.example.com".to_owned()],
        false
    ));
    let extra = spawn_server_with(
        |s| s,
        |port| allowed_hosts_with_extra("127.0.0.1", port, &["demo.example.com".to_owned()]),
    )
    .await;
    let tok2 = extra.state.token().to_owned();
    let (status, _) = http_req(
        extra.addr,
        "GET",
        "/api/connections",
        &[("X-DBML-Token", tok2.as_str())],
        "",
    )
    .await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn delete_and_restore_roundtrip_rejects_body_fields_unknown_id_and_expired_ttl() {
    let srv = spawn_server_with(
        |s| s.with_connections_trash_ttl(Duration::from_millis(120)),
        |port| allowed_hosts("127.0.0.1", port),
    )
    .await;
    let tok = srv.state.token().to_owned();
    let auth = [("X-DBML-Token", tok.as_str())];

    let pw = "RestoreMe_Pw_123!";
    let (status, body) = http_req(
        srv.addr,
        "POST",
        "/api/connections",
        &auth,
        &serde_json::json!({
            "name": "Temp PG",
            "dialect": "postgres",
            "host": "pg.local",
            "port": 5432,
            "database": "app",
            "user": "alice",
            "password": pw
        })
        .to_string(),
    )
    .await;
    assert_eq!(status, 201, "{body}");
    let created: serde_json::Value = serde_json::from_str(&body).unwrap();
    let conn_id = created["connection"]["id"].as_str().unwrap().to_owned();
    let rev = created["connection"]["rev"].as_u64().unwrap().to_string();

    // Delete connection -> secret immediately removed from vault.
    let (status, body) = http_req(
        srv.addr,
        "DELETE",
        &format!("/api/connections/{conn_id}"),
        &[("X-DBML-Token", tok.as_str()), ("If-Match", rev.as_str())],
        "",
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert!(!body.contains(pw));
    assert_eq!(srv.secrets.inner.get(&conn_id).unwrap(), None);

    // Restore with forged host in body -> 400.
    let (status, body) = http_req(
        srv.addr,
        "POST",
        &format!("/api/connections/{conn_id}/restore"),
        &auth,
        r#"{"host":"evil.example"}"#,
    )
    .await;
    assert_eq!(status, 400, "{body}");
    let err_json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(err_json["code"], CONN_ERR_UNEXPECTED_BODY);

    // Restore with empty body -> 200 and password is back in vault!
    let (status, body) = http_req(
        srv.addr,
        "POST",
        &format!("/api/connections/{conn_id}/restore"),
        &auth,
        "",
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert!(!body.contains(pw));
    let restored: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(restored["connection"]["password_saved"], true);
    let restored_conn: SavedConnection =
        serde_json::from_value(restored["connection"].clone()).unwrap();
    assert_eq!(
        get_bound(
            srv.secrets.as_ref(),
            &conn_id,
            &target_bind_hash(&restored_conn)
        )
        .unwrap()
        .as_deref()
        .map(String::as_str),
        Some(pw)
    );

    // Restore unknown id -> 404.
    let (status, _) = http_req(
        srv.addr,
        "POST",
        "/api/connections/00000000-0000-4000-8000-000000000000/restore",
        &auth,
        "",
    )
    .await;
    assert_eq!(status, 404);

    // Delete again and let TTL expire -> restore returns 404.
    let rev2 = restored["connection"]["rev"].as_u64().unwrap().to_string();
    let (status, _) = http_req(
        srv.addr,
        "DELETE",
        &format!("/api/connections/{conn_id}"),
        &[("X-DBML-Token", tok.as_str()), ("If-Match", rev2.as_str())],
        "",
    )
    .await;
    assert_eq!(status, 200);

    tokio::time::sleep(Duration::from_millis(180)).await;
    let (status, _) = http_req(
        srv.addr,
        "POST",
        &format!("/api/connections/{conn_id}/restore"),
        &auth,
        "",
    )
    .await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn introspect_with_connection_id_rejects_extra_fields_rate_limits_and_has_uniform_404() {
    let srv = spawn_server_with(
        |s| s.with_introspect_rate_limit(3, Duration::from_secs(60)),
        |port| allowed_hosts("127.0.0.1", port),
    )
    .await;
    let tok = srv.state.token().to_owned();
    let auth = [("X-DBML-Token", tok.as_str())];

    // Create a Postgres connection WITHOUT password.
    let (status, body) = http_req(
        srv.addr,
        "POST",
        "/api/connections",
        &auth,
        r#"{"name":"NoPw","dialect":"postgres","host":"db.local","port":5432,"database":"app","user":"u"}"#,
    )
    .await;
    assert_eq!(status, 201, "{body}");
    let created: serde_json::Value = serde_json::from_str(&body).unwrap();
    let no_pw_id = created["connection"]["id"].as_str().unwrap().to_owned();

    // 1. connection_id + host -> 400 WITHOUT reading vault (both /introspect and /introspect/test).
    let before_gets = srv.secrets.get_count();
    for route in ["/api/introspect", "/api/introspect/test"] {
        let (status, body) = http_req(
            srv.addr,
            "POST",
            route,
            &auth,
            &serde_json::json!({ "connection_id": no_pw_id, "host": "evil.example" }).to_string(),
        )
        .await;
        assert_eq!(status, 400, "{route}: {body}");
        let err: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(err["code"], CONN_ERR_CONFLICTING_FIELDS);
    }
    assert_eq!(
        srv.secrets.get_count(),
        before_gets,
        "vault must NOT be read when extra connection fields are present"
    );

    // 2. Uniform 404: nonexistent id and existing id without password give the exact same response.
    let (status_missing, body_missing) = http_req(
        srv.addr,
        "POST",
        "/api/introspect",
        &auth,
        r#"{"connection_id":"00000000-0000-4000-8000-000000000001"}"#,
    )
    .await;
    let (status_nopw, body_nopw) = http_req(
        srv.addr,
        "POST",
        "/api/introspect",
        &auth,
        &serde_json::json!({ "connection_id": no_pw_id }).to_string(),
    )
    .await;
    assert_eq!(status_missing, 404);
    assert_eq!(status_nopw, 404);
    assert_eq!(body_missing, body_nopw);
    let err: serde_json::Value = serde_json::from_str(&body_missing).unwrap();
    assert_eq!(err["code"], CONN_ERR_NOT_FOUND);

    // 3. Rate limit: 3rd request passes rate limit (returns 404), 4th returns 429 Too Many Requests.
    let (status_3rd, _) = http_req(
        srv.addr,
        "POST",
        "/api/introspect/test",
        &auth,
        r#"{"connection_id":"00000000-0000-4000-8000-000000000002"}"#,
    )
    .await;
    assert_eq!(status_3rd, 404);

    let (status_4th, body_4th) = http_req(
        srv.addr,
        "POST",
        "/api/introspect",
        &auth,
        r#"{"connection_id":"00000000-0000-4000-8000-000000000003"}"#,
    )
    .await;
    assert_eq!(status_4th, 429, "{body_4th}");
    let err_4th: serde_json::Value = serde_json::from_str(&body_4th).unwrap();
    assert_eq!(err_4th["code"], CONN_ERR_RATE_LIMITED);
}

#[tokio::test]
async fn introspect_by_connection_id_handles_sqlite_tampered_target_and_missing_vault_secret() {
    let srv = spawn_server().await;
    let tok = srv.state.token().to_owned();
    let auth = [("X-DBML-Token", tok.as_str())];

    // 1. Real SQLite connection via connection_id succeeds end-to-end.
    let sqlite_file = srv.tmp.path().join("sample.db");
    {
        let conn = rusqlite::Connection::open(&sqlite_file).unwrap();
        conn.execute("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT)", [])
            .unwrap();
    }
    let (status, body) = http_req(
        srv.addr,
        "POST",
        "/api/connections",
        &auth,
        &serde_json::json!({
            "name": "Local SQLite",
            "dialect": "sqlite",
            "path": sqlite_file.to_string_lossy()
        })
        .to_string(),
    )
    .await;
    assert_eq!(status, 201, "{body}");
    let sqlite_id = serde_json::from_str::<serde_json::Value>(&body).unwrap()["connection"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let (status, body) = http_req(
        srv.addr,
        "POST",
        "/api/introspect",
        &auth,
        &serde_json::json!({ "connection_id": sqlite_id }).to_string(),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let intro: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(intro["tables"], 1);
    assert!(intro["dbml"].as_str().unwrap().contains("items"));

    // 2. Tampered host on disk -> 409 target_changed without connecting (Ticket 12).
    let (status, body) = http_req(
        srv.addr,
        "POST",
        "/api/connections",
        &auth,
        &serde_json::json!({
            "name": "Tamper Target",
            "dialect": "postgres",
            "host": "good.internal",
            "port": 5432,
            "database": "app",
            "user": "alice",
            "password": "bound-password"
        })
        .to_string(),
    )
    .await;
    assert_eq!(status, 201, "{body}");
    let pg_id = serde_json::from_str::<serde_json::Value>(&body).unwrap()["connection"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Tamper host directly in connections.json (simulating dotfile sync / external attacker).
    let raw_json = std::fs::read_to_string(&srv.connections_path).unwrap();
    let tampered = raw_json.replace("good.internal", "evil.attacker");
    atomic_write::atomic_write_strict(&srv.connections_path, tampered.as_bytes()).unwrap();

    let (status, body) = http_req(
        srv.addr,
        "POST",
        "/api/introspect",
        &auth,
        &serde_json::json!({ "connection_id": pg_id }).to_string(),
    )
    .await;
    assert_eq!(status, 409, "{body}");
    let err: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(err["code"], CONN_ERR_TARGET_CHANGED);

    // 3. Missing password in vault when password_saved == true (D5): returns 422 password_missing
    // and commits password_saved = false to connections.json.
    srv.secrets.inner.delete(&pg_id).unwrap();
    let (status, body) = http_req(
        srv.addr,
        "POST",
        "/api/introspect",
        &auth,
        &serde_json::json!({ "connection_id": pg_id }).to_string(),
    )
    .await;
    assert_eq!(status, 422, "{body}");
    let err: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(err["code"], CONN_ERR_PASSWORD_MISSING);
    let reloaded = store::load(&srv.connections_path).unwrap();
    let entry = reloaded
        .connections
        .iter()
        .find(|c| c.id.as_str() == pg_id)
        .unwrap();
    assert!(!entry.password_saved);
}

#[tokio::test]
async fn introspect_toctou_recheck_aborts_when_connection_changes_during_vault_read() {
    /// Secret store that mutates `connections.json` (bumping `rev`) every time `get()` is called,
    /// simulating a concurrent edit between metadata load and secret retrieval (C7 / Ticket 12).
    struct ToctouTamperStore {
        inner: MemoryStore,
        path: PathBuf,
        conn_id: String,
    }

    impl SecretStore for ToctouTamperStore {
        fn available(&self) -> bool {
            self.inner.available()
        }

        fn get(&self, id: &str) -> Result<Option<Zeroizing<String>>, SecretStoreError> {
            let val = self.inner.get(id)?;
            if id == self.conn_id
                && let Ok(state) = store::load(&self.path)
                && let Some(conn) = state.connections.iter().find(|c| c.id.as_str() == id)
            {
                let _ = store::commit(
                    &self.path,
                    &Op::Rename {
                        id: conn.id.clone(),
                        name: format!("Changed-{}", conn.rev + 1),
                        expected_rev: conn.rev,
                    },
                );
            }
            Ok(val)
        }

        fn set(&self, id: &str, secret: &str) -> Result<(), SecretStoreError> {
            self.inner.set(id, secret)
        }

        fn delete(&self, id: &str) -> Result<(), SecretStoreError> {
            self.inner.delete(id)
        }
    }

    let tmp = tempfile::tempdir().unwrap();
    let dbml_path = tmp.path().join("schema.dbml");
    std::fs::write(&dbml_path, "Table t { id int [pk] }\n").unwrap();
    let connections_path = tmp.path().join("config").join(CONNECTIONS_FILE_NAME);
    let conn_id = "11111111-1111-4111-8111-111111111111".to_owned();

    let mut params = ConnectionParams::new(Dialect::Postgres);
    params.host = "127.0.0.1".to_owned();
    params.port = Some(1);
    params.database = "app".to_owned();
    params.user = "alice".to_owned();
    let mut conn =
        SavedConnection::from_params(&params, ConnectionId::new(&conn_id), "Initial", None)
            .unwrap();
    conn.password_saved = true;

    let tamper_store = Arc::new(ToctouTamperStore {
        inner: MemoryStore::new(),
        path: connections_path.clone(),
        conn_id: conn_id.clone(),
    });
    db_introspect::saved::set_bound(
        tamper_store.as_ref(),
        &conn_id,
        "toctou-secret",
        &target_bind_hash(&conn),
    )
    .unwrap();
    store::commit(&connections_path, &Op::AddConnection { connection: conn }).unwrap();

    let state = AppState::new(dbml_path)
        .await
        .unwrap()
        .with_connections_path(connections_path)
        .with_secret_store(tamper_store as Arc<dyn SecretStore>);
    let tok = state.token().to_owned();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = create_router(state, allowed_hosts("127.0.0.1", addr.port()));
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let (status, body) = http_req(
        addr,
        "POST",
        "/api/introspect",
        &[("X-DBML-Token", tok.as_str())],
        &serde_json::json!({ "connection_id": conn_id }).to_string(),
    )
    .await;
    assert_eq!(status, 409, "{body}");
    let err: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(err["code"], CONN_ERR_TOCTOU_CHANGED);
}

#[tokio::test]
async fn corrupted_connections_file_is_preserved_byte_for_byte() {
    let srv = spawn_server().await;
    let tok = srv.state.token().to_owned();
    let auth = [("X-DBML-Token", tok.as_str())];

    std::fs::create_dir_all(srv.connections_path.parent().unwrap()).unwrap();
    let corrupt_bytes = b"{not valid json!!!\n";
    atomic_write::atomic_write_strict(&srv.connections_path, corrupt_bytes).unwrap();

    let (status, _) = http_req(srv.addr, "GET", "/api/connections", &auth, "").await;
    assert_eq!(status, 422);

    let (status, _) = http_req(
        srv.addr,
        "POST",
        "/api/connections",
        &auth,
        r#"{"name":"X","dialect":"sqlite","path":"/tmp/x.db"}"#,
    )
    .await;
    assert_eq!(status, 422);

    assert_eq!(std::fs::read(&srv.connections_path).unwrap(), corrupt_bytes);
}

#[tokio::test]
async fn external_connections_file_change_emits_ws_event() {
    let srv = spawn_server().await;
    start_connections_watcher(srv.state.clone()).unwrap();

    let url = format!("ws://{}/ws", srv.addr);
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let auth_msg = serde_json::json!({
        "type": WS_MSG_AUTH,
        "payload": { "token": srv.state.token() }
    });
    ws.send(Message::Text(auth_msg.to_string().into()))
        .await
        .unwrap();

    // Consume initial `init` message.
    let first = tokio::time::timeout(Duration::from_secs(2), ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(matches!(first, Message::Text(t) if t.contains("\"type\":\"init\"")));

    // Mutate connections.json externally (simulating Desktop app writing).
    let mut p = ConnectionParams::new(Dialect::Sqlite);
    p.path = "/tmp/external.db".to_owned();
    let conn =
        SavedConnection::from_params(&p, ConnectionId::new("ext-1"), "External", None).unwrap();
    store::commit(
        &srv.connections_path,
        &Op::AddConnection { connection: conn },
    )
    .unwrap();

    // Expect `connections_changed` over WebSocket.
    let notified = tokio::time::timeout(Duration::from_secs(3), async {
        while let Some(Ok(Message::Text(text))) = ws.next().await {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
                && v["type"] == WS_MSG_CONNECTIONS_CHANGED
            {
                return true;
            }
        }
        false
    })
    .await;
    assert_eq!(
        notified,
        Ok(true),
        "external connections.json write must emit WS connections_changed event"
    );
}
