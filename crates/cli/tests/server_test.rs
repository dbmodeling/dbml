#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Testes de ponta a ponta do servidor Axum/WebSocket (sobem um listener real em porta efêmera).

use dbml_cli::constants::{WS_CLOSE_UNAUTHORIZED, WS_MSG_AUTH};
use dbml_cli::server::create_router;
use dbml_cli::state::AppState;
use futures_util::{SinkExt, StreamExt};
use std::net::SocketAddr;
use std::path::PathBuf;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::Message;

struct Harness {
    addr: SocketAddr,
    state: AppState,
    dir: PathBuf,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn spawn(name: &str) -> Harness {
    let dir = std::env::temp_dir().join(format!("dbml_srv_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("schema.dbml");
    std::fs::write(&file, "Table a { id int [pk] }\n").unwrap();
    let state = AppState::new(file).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = create_router(
        state.clone(),
        dbml_cli::server::allowed_hosts("127.0.0.1", addr.port()),
    );
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    Harness { addr, state, dir }
}

/// Requisição HTTP/1.1 crua; devolve a linha de status e o corpo.
async fn http(addr: SocketAddr, request: &str) -> (u16, String) {
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf).into_owned();
    let status = text
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap();
    let body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_owned();
    (status, body)
}

fn post_introspect(addr: SocketAddr, extra_header: &str) -> String {
    let body = r#"{"dialect":"db2"}"#;
    format!(
        "POST /api/introspect/test HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra_header}\r\n{body}",
        body.len()
    )
}

async fn send_ws_auth(ws: &mut Ws, token: &str) {
    let auth = serde_json::json!({
        "type": WS_MSG_AUTH,
        "payload": { "token": token },
    });
    ws.send(Message::Text(auth.to_string().into()))
        .await
        .unwrap();
}

async fn assert_ws_closed_without_data(ws: &mut Ws, timeout: std::time::Duration) {
    let outcome = tokio::time::timeout(timeout, async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Close(frame))) => {
                    if let Some(frame) = frame {
                        assert_eq!(u16::from(frame.code), WS_CLOSE_UNAUTHORIZED);
                    }
                    return true;
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(other)) => {
                    panic!("servidor não devia enviar dados antes da auth: {other:?}")
                }
                None | Some(Err(_)) => return true,
            }
        }
    })
    .await;
    assert_eq!(
        outcome,
        Ok(true),
        "servidor devia fechar o WebSocket sem enviar dados"
    );
}

#[tokio::test]
async fn ws_requires_first_message_auth_and_rejects_query_token() {
    let h = spawn("ws_token").await;
    let url = format!("ws://{}/ws", h.addr);

    // 1) Token errado na primeira mensagem: fecha imediatamente sem enviar `init`.
    let (mut bad_ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    send_ws_auth(&mut bad_ws, "errado").await;
    assert_ws_closed_without_data(&mut bad_ws, std::time::Duration::from_secs(2)).await;

    // 2) Mensagem comum antes da auth: fecha imediatamente sem enviar `init`.
    let (mut unauth_cmd_ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let msg = serde_json::json!({"type": "git_base", "payload": {"expected_file": "a"}, "id": 1});
    unauth_cmd_ws
        .send(Message::Text(msg.to_string().into()))
        .await
        .unwrap();
    assert_ws_closed_without_data(&mut unauth_cmd_ws, std::time::Duration::from_secs(2)).await;

    // 3) `?token=` na query string do `/ws` é ignorado e, sem mensagem `auth`, fecha no timeout.
    let query_url = format!("ws://{}/ws?token={}", h.addr, h.state.token());
    let (mut silent_ws, _) = tokio_tungstenite::connect_async(&query_url).await.unwrap();
    let timeout_wait =
        std::time::Duration::from_millis(dbml_cli::constants::WS_AUTH_TIMEOUT_MS + 2_000);
    assert_ws_closed_without_data(&mut silent_ws, timeout_wait).await;

    // 4) Primeira mensagem `auth` válida autentica e entrega `init`.
    let (mut good_ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    send_ws_auth(&mut good_ws, h.state.token()).await;
    let first = good_ws.next().await.unwrap().unwrap();
    let Message::Text(text) = first else {
        panic!("esperava texto, veio {first:?}")
    };
    assert!(text.contains("\"type\":\"init\""), "{text}");
    good_ws.close(None).await.ok();
}

#[tokio::test]
async fn api_requires_header_token_rejects_query_token_and_allows_static_assets() {
    let h = spawn("api_token").await;
    let (status, _) = http(h.addr, &post_introspect(h.addr, "")).await;
    assert_eq!(status, 401);

    // `?token=` em `/api/*` nunca autentica (nem em introspect nem em room).
    let body = r#"{"dialect":"db2"}"#;
    let query_introspect = format!(
        "POST /api/introspect/test?token={} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        h.state.token(),
        h.addr,
        body.len()
    );
    let (status, _) = http(h.addr, &query_introspect).await;
    assert_eq!(status, 401);

    let query_room = format!(
        "GET /api/room/status?token={} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
        h.state.token(),
        h.addr
    );
    let (status, _) = http(h.addr, &query_room).await;
    assert_eq!(status, 401);

    let header = format!("X-DBML-Token: {}\r\n", h.state.token());
    let (status, body) = http(h.addr, &post_introspect(h.addr, &header)).await;
    assert_eq!(status, 400, "{body}"); // passou na autenticação, falhou no dialeto

    let header = format!("Authorization: Bearer {}\r\n", h.state.token());
    let (status, _) = http(h.addr, &post_introspect(h.addr, &header)).await;
    assert_eq!(status, 400);

    let get = format!(
        "GET / HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
        h.addr
    );
    let (status, body) = http(h.addr, &get).await;
    assert_eq!(status, 200);
    assert!(
        !body.contains(h.state.token()),
        "o token não pode vazar no HTML"
    );
}

#[tokio::test]
async fn cross_origin_csrf_is_rejected_with_403() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    let h = spawn("csrf").await;

    // `/api/*` com token válido mas Origin de outra origem -> 403.
    let headers = format!(
        "Origin: https://evil.example\r\nX-DBML-Token: {}\r\n",
        h.state.token()
    );
    let (status, _) = http(h.addr, &post_introspect(h.addr, &headers)).await;
    assert_eq!(status, 403);

    // `/ws` com Origin de outra origem -> 403 antes mesmo do upgrade.
    let mut ws_req = format!("ws://{}/ws", h.addr).into_client_request().unwrap();
    ws_req
        .headers_mut()
        .insert("Origin", "https://evil.example".parse().unwrap());
    let err = tokio_tungstenite::connect_async(ws_req).await.unwrap_err();
    assert!(
        matches!(&err, tokio_tungstenite::tungstenite::Error::Http(r) if r.status() == 403),
        "{err:?}"
    );
}

#[test]
fn tokens_are_random_per_run() {
    let a = dbml_cli::state::generate_token();
    let b = dbml_cli::state::generate_token();
    assert_eq!(a.len(), 32);
    assert_ne!(a, b);
    assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn warns_only_for_non_loopback_hosts() {
    use dbml_cli::server::non_loopback_warning;
    assert!(non_loopback_warning("127.0.0.1".parse().unwrap()).is_none());
    assert!(non_loopback_warning("::1".parse().unwrap()).is_none());
    let w = non_loopback_warning("0.0.0.0".parse().unwrap()).unwrap();
    assert!(w.contains("0.0.0.0") && w.contains("token"), "{w}");
}

#[tokio::test]
async fn oversized_websocket_message_closes_the_connection() {
    let h = spawn("ws_big").await;
    let mut ws = connect(&h).await;
    ws.next().await.unwrap().unwrap(); // init
    let big = "x".repeat(dbml_cli::server::MAX_WS_PAYLOAD_BYTES + 1024);
    let _ = ws.send(Message::Text(big.into())).await;
    let end = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            match ws.next().await {
                None | Some(Err(_) | Ok(Message::Close(_))) => break,
                Some(Ok(_)) => {}
            }
        }
    })
    .await;
    assert!(end.is_ok(), "o servidor devia encerrar a conexão");
}

#[tokio::test]
async fn shutdown_closes_sockets_and_waits_for_their_tasks() {
    let h = spawn("shutdown").await;
    let mut ws = connect(&h).await;
    ws.next().await.unwrap().unwrap(); // init
    // O upgrade já passou, mas a task da conexão pode ainda estar subindo.
    while h.state.lifecycle.running() == 0 {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }

    h.state.shutdown(std::time::Duration::from_secs(3)).await;
    assert_eq!(h.state.lifecycle.running(), 0);
    let end = tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            match ws.next().await {
                None | Some(Err(_) | Ok(Message::Close(_))) => break,
                Some(Ok(_)) => {}
            }
        }
    })
    .await;
    assert!(end.is_ok(), "o cliente devia ver o fechamento");
}

#[tokio::test]
async fn lagging_client_gets_the_current_state_and_keeps_receiving() {
    let h = spawn("lagged").await;
    let mut ws = connect(&h).await;
    ws.next().await.unwrap().unwrap(); // init
    while h.state.lifecycle.running() == 0 {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }

    // Sem ceder o runtime, estoura a capacidade do canal: o receptor do socket fica atrasado.
    for i in 0..(dbml_cli::state::BROADCAST_CAPACITY * 4) {
        let _ = h
            .state
            .tx
            .send(format!(r#"{{"type":"noise","n":{i}}}"#).into());
    }
    let _ = h.state.tx.send(r#"{"type":"marker"}"#.into());

    let mut saw_update = false;
    let seen_marker = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let Some(Ok(Message::Text(text))) = ws.next().await else {
                return false;
            };
            if text.contains(r#""type":"update""#) {
                saw_update = true;
                assert!(
                    text.contains("Table a"),
                    "o update deve trazer o documento: {text}"
                );
            }
            if text.contains(r#""type":"marker""#) {
                return true;
            }
        }
    })
    .await;
    assert_eq!(seen_marker, Ok(true), "o cliente parou de receber");
    assert!(
        saw_update,
        "ao atrasar, o cliente deve receber o estado atual"
    );

    // Depois do atraso continua recebendo normalmente.
    let _ = h.state.tx.send(r#"{"type":"after"}"#.into());
    let next = tokio::time::timeout(std::time::Duration::from_secs(5), ws.next())
        .await
        .unwrap();
    let Some(Ok(Message::Text(text))) = next else {
        panic!("esperava texto, veio {next:?}")
    };
    assert!(text.contains("after"), "{text}");
}

#[tokio::test]
async fn websocket_connections_are_capped_with_a_clear_refusal() {
    let h = spawn("cap").await;
    let url = format!("ws://{}/ws", h.addr);
    let mut open = Vec::new();
    for _ in 0..dbml_cli::server::MAX_WS_CONNECTIONS {
        let mut ws = connect(&h).await;
        next_of(&mut ws, "init").await;
        open.push(ws);
    }
    let err = tokio_tungstenite::connect_async(&url).await.unwrap_err();
    assert!(
        matches!(&err, tokio_tungstenite::tungstenite::Error::Http(r) if r.status() == 503),
        "{err:?}"
    );

    // Fechar uma conexão libera a vaga.
    let mut first = open.remove(0);
    first.close(None).await.ok();
    drop(first);
    let reconnected = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            if tokio_tungstenite::connect_async(&url).await.is_ok() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(reconnected.is_ok(), "a vaga não foi liberada");
}

#[tokio::test]
async fn shutdown_waits_for_pending_writes() {
    let h = spawn("shutdown_write").await;
    let writer = {
        let state = h.state.clone();
        tokio::spawn(async move {
            // Segura o lock do documento como uma gravação em andamento faria.
            let mut doc = state.doc.write().await;
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            doc.content = "// gravado\n".into();
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    h.state.shutdown(std::time::Duration::from_secs(1)).await;
    assert_eq!(h.state.doc.read().await.content, "// gravado\n");
    writer.await.unwrap();
}

#[tokio::test]
async fn oversized_api_body_is_rejected_with_413() {
    let h = spawn("api_big").await;
    let body = "x".repeat(dbml_cli::server::MAX_API_BODY_BYTES + 1024);
    let request = format!(
        "POST /api/introspect/test HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nX-DBML-Token: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        h.addr,
        h.state.token(),
        body.len()
    );
    let (status, _) = http(h.addr, &request).await;
    assert_eq!(status, 413);
}

// ───────────────────────── versão do documento (#51) ─────────────────────────

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn connect(h: &Harness) -> Ws {
    let url = format!("ws://{}/ws", h.addr);
    let mut ws = tokio_tungstenite::connect_async(&url).await.unwrap().0;
    send_ws_auth(&mut ws, h.state.token()).await;
    ws
}

/// Próxima mensagem JSON do tipo `kind` (ignora as demais), com timeout.
async fn next_of(ws: &mut Ws, kind: &str) -> serde_json::Value {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let Some(Ok(Message::Text(text))) = ws.next().await else {
                panic!("conexão encerrada esperando {kind}");
            };
            let value: serde_json::Value = serde_json::from_str(&text).unwrap();
            if value["type"] == kind {
                return value;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timeout esperando {kind}"))
}

async fn active_file(h: &Harness) -> String {
    h.state
        .doc
        .read()
        .await
        .file_path
        .to_string_lossy()
        .into_owned()
}

async fn send_patch(
    ws: &mut Ws,
    h: &Harness,
    id: u32,
    base_version: Option<u64>,
    expected_source: &str,
    text: &str,
) {
    use futures_util::SinkExt;
    let mut payload = serde_json::json!({
        "byte_start": 0, "byte_end": 0, "new_text": text,
        "expected_source": expected_source, "expected_file": active_file(h).await,
    });
    if let Some(v) = base_version {
        payload["base_version"] = v.into();
    }
    let msg = serde_json::json!({"type": "apply_patch", "payload": payload, "id": id});
    ws.send(Message::Text(msg.to_string().into()))
        .await
        .unwrap();
}

#[tokio::test]
async fn init_carries_the_document_version() {
    let h = spawn("ver_init").await;
    let mut ws = connect(&h).await;
    let init = next_of(&mut ws, "init").await;
    assert_eq!(init["version"], h.state.doc.read().await.version);
    assert!(init["version"].as_u64().unwrap() >= 1);
}

#[tokio::test]
async fn patch_with_current_version_applies_and_bumps_the_version() {
    let h = spawn("ver_ok").await;
    let mut ws = connect(&h).await;
    let init = next_of(&mut ws, "init").await;
    let v = init["version"].as_u64().unwrap();
    let source = init["source"].as_str().unwrap().to_owned();

    send_patch(&mut ws, &h, 1, Some(v), &source, "// ok\n").await;
    let result = next_of(&mut ws, "result").await;
    assert!(result["error"].is_null(), "{result}");
    assert_eq!(result["version"], v + 1);
    let doc = h.state.doc.read().await;
    assert!(doc.content.starts_with("// ok\n"));
    assert_eq!(doc.version, v + 1);
}

#[tokio::test]
async fn patch_without_base_version_is_refused_and_changes_nothing() {
    let h = spawn("ver_missing").await;
    let mut ws = connect(&h).await;
    let init = next_of(&mut ws, "init").await;
    let source = init["source"].as_str().unwrap().to_owned();

    send_patch(&mut ws, &h, 1, None, &source, "// x\n").await;
    let result = next_of(&mut ws, "result").await;
    assert!(result["error"].is_string(), "{result}");
    assert_eq!(h.state.doc.read().await.content, source);
}

#[tokio::test]
async fn stale_patch_is_rejected_with_current_state_and_nothing_changes() {
    let h = spawn("ver_stale").await;
    let mut a = connect(&h).await;
    let mut b = connect(&h).await;
    let init_a = next_of(&mut a, "init").await;
    let init_b = next_of(&mut b, "init").await;
    let v = init_a["version"].as_u64().unwrap();
    assert_eq!(init_b["version"], v);
    let original = init_a["source"].as_str().unwrap().to_owned();

    // A vence; B ainda tem a versão antiga.
    send_patch(&mut a, &h, 1, Some(v), &original, "// de A\n").await;
    assert!(next_of(&mut a, "result").await["error"].is_null());
    let after_a = h.state.doc.read().await.content.clone();

    send_patch(&mut b, &h, 1, Some(v), &original, "// de B\n").await;
    let rejected = next_of(&mut b, "patch_rejected").await;
    assert_eq!(rejected["source"], after_a);
    assert_eq!(rejected["version"], v + 1);
    assert!(rejected.get("layout").is_some());
    assert!(rejected["reason"].is_string());
    let result = next_of(&mut b, "result").await;
    assert!(
        result["error"].as_str().unwrap().contains("version"),
        "{result}"
    );

    // Nada mudou por causa do patch recusado.
    {
        let doc = h.state.doc.read().await;
        assert_eq!(doc.content, after_a);
        assert_eq!(doc.version, v + 1);
    }

    // Com o estado novo, B consegue editar.
    send_patch(&mut b, &h, 2, Some(v + 1), &after_a, "// de B\n").await;
    let ok = next_of(&mut b, "result").await;
    assert!(ok["error"].is_null(), "{ok}");
    assert_eq!(ok["version"], v + 2);
}

#[tokio::test]
async fn same_version_wrong_source_is_still_refused_by_expected_source() {
    let h = spawn("ver_source").await;
    let mut ws = connect(&h).await;
    let init = next_of(&mut ws, "init").await;
    let v = init["version"].as_u64().unwrap();
    send_patch(
        &mut ws,
        &h,
        1,
        Some(v),
        "texto que o cliente inventou",
        "// x\n",
    )
    .await;
    let result = next_of(&mut ws, "result").await;
    assert!(result["error"].is_string(), "{result}");
    assert_eq!(h.state.doc.read().await.version, v);
}

#[tokio::test]
async fn stale_save_document_is_rejected_with_current_state() {
    use futures_util::SinkExt;
    let h = spawn("ver_save").await;
    let mut ws = connect(&h).await;
    let init = next_of(&mut ws, "init").await;
    let v = init["version"].as_u64().unwrap();
    let source = init["source"].as_str().unwrap().to_owned();
    let file = active_file(&h).await;

    // Sem base_version: erro.
    let msg = serde_json::json!({"type": "save_document", "id": 1,
        "payload": {"expected_source": source, "expected_file": file}});
    ws.send(Message::Text(msg.to_string().into()))
        .await
        .unwrap();
    assert!(next_of(&mut ws, "result").await["error"].is_string());

    // Versão velha: rejeitado com estado atual.
    h.state
        .apply_patch(&file, v, &source, 0, 0, "// externo\n")
        .await
        .unwrap();
    let msg = serde_json::json!({"type": "save_document", "id": 2,
        "payload": {"expected_source": source, "expected_file": file, "base_version": v}});
    ws.send(Message::Text(msg.to_string().into()))
        .await
        .unwrap();
    let rejected = next_of(&mut ws, "patch_rejected").await;
    assert_eq!(rejected["version"], v + 1);
    assert!(
        rejected["source"]
            .as_str()
            .unwrap()
            .starts_with("// externo\n")
    );
    assert!(next_of(&mut ws, "result").await["error"].is_string());

    // Versão certa: salva.
    let current = rejected["source"].as_str().unwrap().to_owned();
    let msg = serde_json::json!({"type": "save_document", "id": 3,
        "payload": {"expected_source": current, "expected_file": file, "base_version": v + 1}});
    ws.send(Message::Text(msg.to_string().into()))
        .await
        .unwrap();
    let ok = next_of(&mut ws, "result").await;
    assert!(ok["error"].is_null(), "{ok}");
}

#[tokio::test]
async fn version_grows_on_external_change_and_file_switch() {
    let h = spawn("ver_ext").await;
    dbml_cli::watcher::start_file_watcher(h.state.clone()).unwrap();
    let mut ws = connect(&h).await;
    let init = next_of(&mut ws, "init").await;
    let v = init["version"].as_u64().unwrap();

    let file = h.state.doc.read().await.file_path.clone();
    std::fs::write(&file, "// de fora\n").unwrap();
    let ext = next_of(&mut ws, "external_change").await;
    assert!(ext["version"].as_u64().unwrap() > v, "{ext}");
    assert_eq!(h.state.doc.read().await.version, ext["version"]);

    // Troca de arquivo (mesmo arquivo alvo) também conta como mudança de texto.
    let before = h.state.doc.read().await.version;
    h.state.switch_file(file).await.unwrap();
    let update = next_of(&mut ws, "update").await;
    assert!(update["version"].as_u64().unwrap() > before, "{update}");
}

#[tokio::test]
async fn health_endpoint_is_public_and_returns_ok_json() {
    let h = spawn("health").await;
    let local_req = format!(
        "GET /health HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
        h.addr
    );
    let (status, body) = http(h.addr, &local_req).await;
    assert_eq!(status, 200);
    assert_eq!(body, dbml_cli::constants::HEALTH_BODY_OK);

    // Probes de orquestradores (Docker/K8s) podem enviar Host diferente do loopback.
    let probe_req = "GET /health HTTP/1.1\r\nHost: 10.0.0.12:3000\r\nConnection: close\r\n\r\n";
    let (status, body) = http(h.addr, probe_req).await;
    assert_eq!(status, 200);
    assert_eq!(body, dbml_cli::constants::HEALTH_BODY_OK);
}

// ───────────────────────── modo Comparar: versão base no git HEAD ─────────────────────────

async fn ask_git_base_for(ws: &mut Ws, expected_file: &str, id: u32) -> serde_json::Value {
    use futures_util::SinkExt;
    let msg = serde_json::json!({
        "type": "git_base",
        "payload": { "expected_file": expected_file },
        "id": id,
    });
    ws.send(Message::Text(msg.to_string().into()))
        .await
        .unwrap();
    next_of(ws, "git_base_result").await
}

fn git_in(dir: &std::path::Path, args: &[&str]) {
    let mut cmd = std::process::Command::new(dbml_cli::constants::GIT_PROGRAM);
    for var in dbml_cli::constants::GIT_REPO_ENV_VARS {
        cmd.env_remove(var);
    }
    let status = cmd
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

#[tokio::test]
async fn git_base_returns_head_content_of_the_active_file() {
    let h = spawn("git_ok").await;
    git_in(&h.dir, &["init", "-q"]);
    git_in(&h.dir, &["add", "schema.dbml"]);
    git_in(&h.dir, &["commit", "-q", "-m", "init"]);
    let file = h.dir.join("schema.dbml");
    std::fs::write(&file, "Table a { id int [pk]\n  extra text }\n").unwrap();

    let mut ws = connect(&h).await;
    next_of(&mut ws, "init").await;
    let reply = ask_git_base_for(&mut ws, &active_file(&h).await, 7).await;
    assert_eq!(reply["id"], 7);
    assert_eq!(reply["source"], "Table a { id int [pk] }\n", "{reply}");
    assert!(reply["error"].is_null(), "{reply}");
    // Somente leitura: o documento servido não mudou.
    assert_eq!(h.state.doc.read().await.version, 1);
}

#[tokio::test]
async fn git_base_reports_untracked_file_with_a_code() {
    let h = spawn("git_untracked").await;
    git_in(&h.dir, &["init", "-q"]);
    std::fs::write(h.dir.join("other.dbml"), "Table o { id int }\n").unwrap();
    git_in(&h.dir, &["add", "other.dbml"]);
    git_in(&h.dir, &["commit", "-q", "-m", "init"]);

    let mut ws = connect(&h).await;
    next_of(&mut ws, "init").await;
    let reply = ask_git_base_for(&mut ws, &active_file(&h).await, 1).await;
    assert!(reply["source"].is_null(), "{reply}");
    assert_eq!(reply["error_code"], "untracked", "{reply}");
    assert!(reply["error"].is_string(), "{reply}");
}

#[tokio::test]
async fn git_base_refuses_a_file_that_is_not_the_active_one() {
    let h = spawn("git_other").await;
    let mut ws = connect(&h).await;
    next_of(&mut ws, "init").await;
    let reply = ask_git_base_for(&mut ws, "/etc/passwd", 3).await;
    assert!(reply["source"].is_null(), "{reply}");
    assert_eq!(reply["error_code"], "other", "{reply}");
}

#[tokio::test]
async fn git_base_requires_the_session_token() {
    let h = spawn("git_token").await;
    let url = format!("ws://{}/ws", h.addr);
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let msg = serde_json::json!({
        "type": "git_base",
        "payload": { "expected_file": active_file(&h).await },
        "id": 1,
    });
    ws.send(Message::Text(msg.to_string().into()))
        .await
        .unwrap();
    assert_ws_closed_without_data(&mut ws, std::time::Duration::from_secs(2)).await;
}

fn post_json(addr: SocketAddr, path: &str, token: Option<&str>, body: &str) -> String {
    let auth = token.map_or_else(String::new, |t| format!("Authorization: Bearer {t}\r\n"));
    format!(
        "POST {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Type: application/json\r\n{auth}Content-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

#[tokio::test]
async fn direct_room_endpoints_require_the_session_token() {
    let h = spawn("direct_auth").await;
    for path in [
        "/api/room/direct/start",
        "/api/room/direct/invite",
        "/api/room/direct/accept",
    ] {
        let (status, _) = http(h.addr, &post_json(h.addr, path, None, "{}")).await;
        assert_eq!(status, 401, "{path}");
    }
}

#[tokio::test]
async fn direct_room_http_flow_issues_invite_and_rejects_bad_answers() {
    let h = spawn("direct_flow").await;
    let token = h.state.token().to_string();
    let t = Some(token.as_str());

    // Sem sala direta: 404 com código estável.
    let (status, body) = http(
        h.addr,
        &post_json(h.addr, "/api/room/direct/invite", t, "{}"),
    )
    .await;
    assert_eq!(status, 404, "{body}");
    assert!(body.contains("no_direct_room"), "{body}");

    let (status, body) = http(
        h.addr,
        &post_json(
            h.addr,
            "/api/room/direct/start",
            t,
            r#"{"stun_servers":[]}"#,
        ),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let info: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(info["host_key"].as_str().is_some_and(|k| !k.is_empty()));
    assert!(!info["editor_url"].as_str().unwrap().contains("&o="));

    let (status, body) = http(
        h.addr,
        &post_json(h.addr, "/api/room/direct/invite", t, r#"{"role":"viewer"}"#),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let invite: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(invite["role"], "viewer");
    let link = invite["link"].as_str().unwrap();
    assert!(link.contains("&o=") && link.contains("&os="), "{link}");

    let (status, body) = http(
        h.addr,
        &post_json(h.addr, "/api/room/direct/invite", t, r#"{"role":"host"}"#),
    )
    .await;
    assert_eq!(status, 400, "{body}");

    let (status, body) = http(
        h.addr,
        &post_json(h.addr, "/api/room/direct/accept", t, r#"{"code":"lixo"}"#),
    )
    .await;
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("invite_invalid"), "{body}");

    // Encerrar a sala (rota existente) derruba a sala direta.
    let (status, _) = http(h.addr, &post_json(h.addr, "/api/room/stop", t, "")).await;
    assert!(status == 204 || status == 200, "{status}");
    assert!(h.state.rooms.direct_runtime().is_none());
}

// ───────────────────────── agente ACP: instalação e estado ─────────────────────────

/// Servidor HTTP que aceita a conexão e nunca responde, até `release` ser solto: um download
/// travado. Devolve a URL.
fn stalled_download_server() -> (String, std::sync::mpsc::Sender<()>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (release, hold) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        let Ok((stream, _)) = listener.accept() else {
            return;
        };
        let _ = hold.recv(); // devolve `Err` quando o teste solta o `Sender`
        drop(stream);
    });
    (format!("http://{addr}/agent.bin"), release)
}

fn acp_command(payload: &serde_json::Value) -> Message {
    let msg = serde_json::json!({"type": "acp_command", "payload": payload});
    Message::Text(msg.to_string().into())
}

/// Próximo `acp_event` do tipo `kind` dentro do payload.
async fn next_acp_event(ws: &mut Ws, kind: &str) -> serde_json::Value {
    loop {
        let msg = next_of(ws, "acp_event").await;
        if msg["payload"]["type"] == kind {
            return msg["payload"].clone();
        }
    }
}

#[tokio::test]
async fn install_runs_in_background_and_stop_cancels_it() {
    let h = spawn("acp_install").await;
    let mut ws = connect(&h).await;
    let init = next_of(&mut ws, "init").await;
    let (url, release) = stalled_download_server();

    ws.send(acp_command(&serde_json::json!({
        "type": "installAndConnect",
        "agent": {
            "id": format!("stalled-agent-{}", std::process::id()),
            "label": "Stalled",
            "command": "dbml-stalled-agent-cmd",
            "args": [],
            "installed": false,
            "source": "registry",
            "version": "1.0",
            "downloadUrl": url,
        }
    })))
    .await
    .unwrap();
    // O download travou; a edição no mesmo socket tem de ser respondida mesmo assim.
    let patch = serde_json::json!({
        "type": "apply_patch", "id": 7,
        "payload": {
            "base_version": init["version"], "byte_start": 0, "byte_end": 0,
            "new_text": "// edit\n", "expected_source": init["source"],
            "expected_file": init["documentId"],
        }
    });
    ws.send(Message::Text(patch.to_string().into()))
        .await
        .unwrap();
    let result = next_of(&mut ws, "result").await;
    assert_eq!(result["id"], 7);
    assert!(result["error"].is_null(), "{result}");

    // Stop durante o download: o painel volta a Disconnected, sem esperar o fim do download.
    ws.send(acp_command(&serde_json::json!({"type": "disconnect"})))
        .await
        .unwrap();
    let event = next_acp_event(&mut ws, "stateChanged").await;
    assert_eq!(event["state"], "disconnected");
    drop(release);
}

#[tokio::test]
async fn switching_agent_emits_disconnected_before_the_new_one_starts() {
    let h = spawn("acp_switch").await;
    let mut ws = connect(&h).await;
    next_of(&mut ws, "init").await;

    ws.send(acp_command(&serde_json::json!({
        "type": "connect",
        "profile": {"label": "Missing", "command": "dbml-missing-agent-cmd", "args": []}
    })))
    .await
    .unwrap();
    let first = next_of(&mut ws, "acp_event").await;
    assert_eq!(first["payload"]["type"], "stateChanged", "{first}");
    assert_eq!(first["payload"]["state"], "disconnected", "{first}");
}
