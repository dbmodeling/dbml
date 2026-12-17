//! Issue #259: a sala hospedada pela CLI web com relay externo precisa ser registrada no relay
//! (`POST /api/relay/rooms`), senão o convidado leva 404 em `/ws/room/<id>`.

use std::net::SocketAddr;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use tokio::net::TcpListener;

use crate::args::ShareArgs;
use crate::room::http::{
    StartRoomRequest, room_status_handler, start_room_handler, stop_room_handler,
};
use crate::room::relay_client::relay_http_origin;
use crate::room::share::start_shared_room;
use crate::room::tests::spawn_relay_server;
use crate::room::{HostRoomInfo, RoomHub, RoomOrigin};
use crate::state::AppState;

/// Segredo do relay nos testes com autenticação.
const RELAY_SECRET: &str = "segredo-do-relay";
/// Tamanho máximo lido do corpo de erro da resposta.
const BODY_LIMIT: usize = 64 * 1024;

async fn host_state() -> (tempfile::TempDir, AppState) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = tokio::fs::canonicalize(dir.path()).await.expect("canon");
    tokio::fs::write(path.join("a.dbml"), "Table a {}\n")
        .await
        .expect("a.dbml");
    let state = AppState::new(path.join("a.dbml")).await.expect("state");
    (dir, state)
}

fn ws_url(addr: SocketAddr) -> String {
    format!("ws://{addr}")
}

async fn start(state: &AppState, relay: &str, secret: Option<&str>) -> Response {
    start_room_handler(
        State(state.clone()),
        HeaderMap::new(),
        Json(StartRoomRequest {
            relay: Some(relay.to_string()),
            relay_secret: secret.map(str::to_string),
            ..StartRoomRequest::default()
        }),
    )
    .await
}

async fn body_text(res: Response) -> String {
    let bytes = axum::body::to_bytes(res.into_body(), BODY_LIMIT)
        .await
        .expect("body");
    String::from_utf8_lossy(&bytes).into_owned()
}

async fn host_info(res: Response) -> HostRoomInfo {
    serde_json::from_str(&body_text(res).await).expect("HostRoomInfo")
}

#[test]
fn origem_http_do_relay_aceita_ws_wss_e_sufixo_de_sala() {
    assert_eq!(
        relay_http_origin("ws://127.0.0.1:3400"),
        "http://127.0.0.1:3400"
    );
    assert_eq!(
        relay_http_origin(" wss://relay.exemplo.com/ws/room/ "),
        "https://relay.exemplo.com"
    );
    assert_eq!(
        relay_http_origin("http://relay.exemplo.com/"),
        "http://relay.exemplo.com"
    );
}

#[tokio::test]
async fn sala_com_relay_e_registrada_no_relay_antes_do_convite() {
    let relay_hub = RoomHub::new(8, None);
    let relay = spawn_relay_server(relay_hub.clone()).await;
    let (_dir, state) = host_state().await;

    let res = start(&state, &ws_url(relay), None).await;
    assert_eq!(res.status(), StatusCode::OK);
    let info = host_info(res).await;

    let registrada = relay_hub
        .get_room(&info.room_id)
        .expect("o relay deve conhecer a sala");
    assert!(registrada.is_relay);
    assert_eq!(
        registrada.tokens.host_hash,
        collab::sha256_hex(&info.host_token),
        "o relay guarda o hash do token do Host da sala"
    );
}

#[tokio::test]
async fn relay_inacessivel_devolve_erro_com_o_endereco_e_nao_deixa_sala() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    drop(listener); // porta fechada: ninguém responde
    let (_dir, state) = host_state().await;

    let res = start(&state, &ws_url(addr), None).await;
    assert_eq!(res.status(), StatusCode::BAD_GATEWAY);
    let msg = body_text(res).await;
    assert!(
        msg.contains(&addr.to_string()),
        "a mensagem cita o relay: {msg}"
    );
    assert!(state.rooms.active_host_info().is_none());
    assert_eq!(state.rooms.room_count(), 0);
}

#[tokio::test]
async fn relay_com_segredo_exige_o_segredo_e_o_erro_chega_ao_painel() {
    let relay_hub = RoomHub::new(8, Some(RELAY_SECRET.into()));
    let relay = spawn_relay_server(relay_hub.clone()).await;
    let (_dir, state) = host_state().await;

    let sem_segredo = start(&state, &ws_url(relay), None).await;
    assert_eq!(sem_segredo.status(), StatusCode::BAD_GATEWAY);
    assert!(body_text(sem_segredo).await.contains("401"));
    assert_eq!(state.rooms.room_count(), 0);

    let com_segredo = start(&state, &ws_url(relay), Some(RELAY_SECRET)).await;
    assert_eq!(com_segredo.status(), StatusCode::OK);
    let info = host_info(com_segredo).await;
    assert!(relay_hub.get_room(&info.room_id).is_some());
}

#[tokio::test]
async fn encerrar_a_sala_remove_o_registro_no_relay() {
    let relay_hub = RoomHub::new(8, None);
    let relay = spawn_relay_server(relay_hub.clone()).await;
    let (_dir, state) = host_state().await;

    let info = host_info(start(&state, &ws_url(relay), None).await).await;
    assert!(relay_hub.get_room(&info.room_id).is_some());

    let res = stop_room_handler(State(state.clone())).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert!(
        relay_hub.get_room(&info.room_id).is_none(),
        "o relay fecha a sala quando o Host encerra"
    );
}

#[tokio::test]
async fn sala_sem_relay_nao_faz_chamada_externa() {
    let (_dir, state) = host_state().await;
    let res = start_room_handler(
        State(state.clone()),
        HeaderMap::new(),
        Json(StartRoomRequest::default()),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(state.rooms.active_host_info().is_some());
}

fn share_args(relay: SocketAddr) -> ShareArgs {
    ShareArgs {
        share: true,
        relay: Some(ws_url(relay)),
        relay_secret: Some(RELAY_SECRET.to_string()),
        ..ShareArgs::default()
    }
}

#[tokio::test]
async fn share_com_relay_e_segredo_registra_a_sala_no_relay() {
    let relay_hub = RoomHub::new(8, Some(RELAY_SECRET.into()));
    let relay = spawn_relay_server(relay_hub.clone()).await;
    let (_dir, state) = host_state().await;

    let info = start_shared_room(&state, "http://127.0.0.1:1", &share_args(relay))
        .await
        .expect("o relay com segredo aceita a sala do --share");
    assert!(relay_hub.get_room(&info.room_id).is_some());

    let sem_segredo = ShareArgs {
        relay_secret: None,
        ..share_args(relay)
    };
    let erro = start_shared_room(&state, "http://127.0.0.1:1", &sem_segredo)
        .await
        .expect_err("sem segredo o relay recusa");
    assert!(erro.contains("401"), "{erro}");
}

async fn status_origin(state: &AppState) -> serde_json::Value {
    let res = room_status_handler(State(state.clone())).await;
    serde_json::from_str(&body_text(res).await).expect("json")
}

#[tokio::test]
async fn status_anuncia_a_origem_da_sala() {
    let (_dir, state) = host_state().await;
    assert!(status_origin(&state).await["room"].is_null());

    let res = start_room_handler(
        State(state.clone()),
        HeaderMap::new(),
        Json(StartRoomRequest::default()),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let status = status_origin(&state).await;
    assert_eq!(status["room"]["origin"], "ui");

    let compartilhada = ShareArgs {
        share: true,
        ..ShareArgs::default()
    };
    let info = start_shared_room(&state, "http://127.0.0.1:1", &compartilhada)
        .await
        .expect("share sem relay");
    assert_eq!(info.origin, RoomOrigin::Share);
    let status = status_origin(&state).await;
    assert_eq!(status["room"]["origin"], "share");
}
