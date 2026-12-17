//! Testes de robustez da sala: arquivo fixado, `stop_room`, liberação de slots, encerramento no
//! relay e resolução do IP do cliente.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::http::{HeaderMap, HeaderValue};
use collab::constants::{FRAME_SYNC_UPDATE, ORIGIN_LOCAL, WS_CLOSE_ROOM_CLOSED};
use collab::{
    ControlMessage, DecodedFrame, InviteLink, NonceGenerator, RoomKey, SidecarLayoutSnapshot,
    decode_frame, encode_data_frame,
};
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio::sync::{RwLock, broadcast, mpsc};
use tokio_tungstenite::tungstenite::Message as WsMsg;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

use super::tests::{
    POLL_INTERVAL, RECV_TIMEOUT, TestWs, WATCHER_QUIET, WATCHER_REACT_TIMEOUT, connect_and_hello,
    hydrate_peer, json_type, spawn_relay_server,
};
use crate::constants::{HEADER_X_FORWARDED_FOR, ROUTE_API_RELAY_ROOMS};
use crate::room::{
    HostRoomInfo, RecentFlushRing, RoomCommand, RoomHandle, RoomHub, RoomTokenHashes,
    forwarded_client_ip, http,
};
use crate::state::{AppState, DocState, INITIAL_VERSION, atomic_write, compute_hash};

/// Prazo para o servidor liberar recursos depois que o escritor do peer encerra.
const RELEASE_TIMEOUT: Duration = Duration::from_secs(3);
/// Prazo para o watcher reentregar a edição à sala depois que o mailbox é liberado.
const RETRY_DELIVERY_TIMEOUT: Duration = Duration::from_secs(5);
/// Capacidade mínima do mailbox para simular a fila cheia.
const TINY_MAILBOX: usize = 1;

fn headers_with_forwarded(value: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        HEADER_X_FORWARDED_FOR,
        HeaderValue::from_str(value).expect("header"),
    );
    headers
}

fn watcher_state(dir: &std::path::Path, active: &std::path::Path, hub: &RoomHub) -> AppState {
    let content = std::fs::read_to_string(active).expect("read active");
    let (changes_tx, _) = broadcast::channel(16);
    AppState {
        token: "t".into(),
        public_demo: false,
        max_ws_connections: 8,
        target_path: active.to_path_buf(),
        project_dir: Some(dir.to_path_buf()),
        doc: Arc::new(RwLock::new(DocState {
            file_path: active.to_path_buf(),
            layout_path: dir.join("layout.json"),
            last_saved_hash: compute_hash(&content),
            content,
            layout: None,
            dirty: false,
            flush_scheduled: false,
            version: INITIAL_VERSION,
        })),
        tx: changes_tx,
        lifecycle: Arc::default(),
        rooms: hub.clone(),
        connections: crate::connections::ConnectionsRuntime::new(),
    }
}

// ---- item 1: sala presa ao arquivo em que começou ----

#[tokio::test]
async fn watcher_does_not_leak_edits_of_another_active_file_into_the_room() {
    let dir = tempfile::tempdir().expect("tempdir");
    let room_file = dir.path().join("a.dbml");
    let other_file = dir.path().join("b.dbml");
    let room_text = "Table a {\n  id int [pk]\n}\n";
    tokio::fs::write(&room_file, room_text).await.expect("a");
    tokio::fs::write(&other_file, "Table b {\n  id int\n}\n")
        .await
        .expect("b");

    let hub = RoomHub::default();
    // Ativo = b.dbml, mas a sala foi iniciada em a.dbml (Host navegou depois de abrir a sala).
    let state = watcher_state(dir.path(), &other_file, &hub);
    let mut changes = state.tx.subscribe();
    crate::watcher::start_file_watcher(state.clone()).expect("watcher");

    let info = hub
        .start_host_room(
            "http://127.0.0.1:0",
            room_text,
            &SidecarLayoutSnapshot::default(),
            room_file.clone(),
            dir.path().join("a.layout.json"),
            None,
        )
        .expect("start room");
    let link = InviteLink::parse(&info.editor_url).expect("link");
    let key = RoomKey::from_base64url(&info.key).expect("key");
    let addr = spawn_relay_server(hub.clone()).await;
    let (mut ws, _) = connect_and_hello(addr, &info.room_id, &link.token, "Alice").await;
    let nonces = NonceGenerator::new().expect("nonces");
    let peer_doc = hydrate_peer(&mut ws, &info.room_id, &key, &nonces).await;

    // Edição externa no arquivo ATIVO (b): o clássico é avisado, a sala e a.dbml não.
    atomic_write(&other_file, "Table b {\n  id int\n  extra int\n}\n")
        .await
        .expect("write b");
    let raw = tokio::time::timeout(WATCHER_REACT_TIMEOUT, changes.recv())
        .await
        .expect("external_change timeout")
        .expect("broadcast");
    assert_eq!(json_type(&raw), "external_change");
    let leaked = tokio::time::timeout(WATCHER_QUIET, ws.next()).await;
    assert!(leaked.is_err(), "sala recebeu edição de outro arquivo");
    tokio::time::sleep(WATCHER_QUIET).await;
    assert_eq!(
        tokio::fs::read_to_string(&room_file).await.expect("a"),
        room_text,
        "a.dbml não pode ser sobrescrito"
    );

    // Edição externa no arquivo DA SALA (não ativo): chega ao peer.
    let edited = format!("{room_text}// externo\n");
    atomic_write(&room_file, &edited).await.expect("write a");
    let deadline = tokio::time::Instant::now() + WATCHER_REACT_TIMEOUT;
    while !peer_doc.dbml_text().contains("// externo") {
        assert!(tokio::time::Instant::now() < deadline, "peer sem a edição");
        if let Ok(Some(Ok(WsMsg::Binary(bytes)))) =
            tokio::time::timeout(RECV_TIMEOUT, ws.next()).await
            && let Ok(DecodedFrame::SyncUpdate(update)) =
                decode_frame(&bytes, &info.room_id, Some(&key))
        {
            peer_doc.apply_sync_update(&update).expect("apply");
        }
    }
    hub.stop_room(&info.room_id, "fim");
}

#[tokio::test]
async fn switch_file_closes_room_bound_to_another_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dir_path = tokio::fs::canonicalize(dir.path()).await.expect("canon");
    let room_file = dir_path.join("a.dbml");
    let other_file = dir_path.join("b.dbml");
    tokio::fs::write(&room_file, "Table a {}\n")
        .await
        .expect("a");
    tokio::fs::write(&other_file, "Table b {}\n")
        .await
        .expect("b");

    let state = AppState::new(dir_path.clone()).await.expect("state");
    state
        .rooms
        .start_host_room(
            "http://127.0.0.1:0",
            "Table a {}\n",
            &SidecarLayoutSnapshot::default(),
            room_file.clone(),
            dir_path.join("a.layout.json"),
            None,
        )
        .expect("start room");

    // Reabrir o próprio arquivo da sala mantém a sala.
    state.switch_file(room_file).await.expect("switch a");
    assert!(state.rooms.active_host_info().is_some());
    state.switch_file(other_file).await.expect("switch b");
    assert!(state.rooms.active_host_info().is_none());
    assert_eq!(state.rooms.room_count(), 0);
}

/// Sala aberta com caminho não canônico (`dir/./a.dbml`) não é fechada ao reabrir o mesmo arquivo.
#[tokio::test]
async fn switch_file_keeps_room_opened_with_non_canonical_path() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dir_path = tokio::fs::canonicalize(dir.path()).await.expect("canon");
    let room_file = dir_path.join("a.dbml");
    tokio::fs::write(&room_file, "Table a {}\n")
        .await
        .expect("a");

    let state = AppState::new(dir_path.clone()).await.expect("state");
    tokio::fs::create_dir(dir_path.join("sub"))
        .await
        .expect("sub");
    // A partir do caminho NÃO canônico do tempdir: no Windows o canônico tem prefixo `\\?\`, e
    // `PathBuf::join` normaliza `..` em caminhos verbatim (sairia igual a `room_file`).
    let non_canonical = dir.path().join("sub").join("..").join("a.dbml");
    assert_ne!(non_canonical, room_file);
    state
        .rooms
        .start_host_room(
            "http://127.0.0.1:0",
            "Table a {}\n",
            &SidecarLayoutSnapshot::default(),
            non_canonical,
            dir_path.join("a.layout.json"),
            None,
        )
        .expect("start room");

    state.switch_file(room_file).await.expect("switch a");
    assert!(state.rooms.active_host_info().is_some());
    state.rooms.stop_room(
        &state.rooms.active_host_info().expect("info").room_id,
        "fim",
    );
}

#[tokio::test]
async fn same_file_compares_canonical_paths_on_both_sides() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dir_path = tokio::fs::canonicalize(dir.path()).await.expect("canon");
    let file = dir_path.join("a.dbml");
    let other = dir_path.join("b.dbml");
    tokio::fs::write(&file, "").await.expect("a");
    tokio::fs::write(&other, "").await.expect("b");
    tokio::fs::create_dir(dir_path.join("sub"))
        .await
        .expect("sub");
    let detour = dir_path.join("sub").join("..").join("a.dbml");
    assert!(crate::room::same_file(&file, &detour).await);
    assert!(!crate::room::same_file(&file, &other).await);
}

// ---- item 2: CloseRoom não se perde com o mailbox cheio ----

#[tokio::test]
async fn stop_room_delivers_close_even_when_the_mailbox_is_full() {
    let hub = RoomHub::default();
    let (tx, mut rx) = mpsc::channel(TINY_MAILBOX);
    let room_id = "room-full".to_string();
    hub.insert_room(RoomHandle {
        room_id: room_id.clone(),
        tokens: Arc::new(RoomTokenHashes::from_plaintext("h", "e", "v")),
        tx: tx.clone(),
        is_relay: false,
        recent_hashes: Some(Arc::new(RecentFlushRing::default())),
        dbml_path: None,
    })
    .expect("insert");
    // Enche o mailbox: o actor "parado" ainda não consumiu nada.
    let (reply, _reply_rx) = tokio::sync::oneshot::channel();
    tx.try_send(RoomCommand::Snapshot { reply }).expect("fill");

    assert!(hub.stop_room(&room_id, "encerrando"));
    assert!(hub.get_room(&room_id).is_none());

    assert!(matches!(
        rx.recv().await,
        Some(RoomCommand::Snapshot { .. })
    ));
    let close = tokio::time::timeout(RELEASE_TIMEOUT, rx.recv())
        .await
        .expect("CloseRoom não chegou")
        .expect("canal aberto");
    assert!(matches!(close, RoomCommand::CloseRoom { .. }));
}

// ---- item 3: o escritor encerra => leitor, LeavePeer e slot do IP são liberados ----

#[tokio::test]
async fn writer_exit_releases_peer_and_ip_slot_even_if_client_stays_silent() {
    let hub = RoomHub::default();
    hub.register_relay_room(
        "room-writer".into(),
        RoomTokenHashes::from_plaintext("h", "e", "v"),
    )
    .expect("register");
    let addr = spawn_relay_server(hub.clone()).await;
    let (_ws, _) = connect_and_hello(addr, "room-writer", "e", "Silent").await;
    assert!(!hub.ip_counts.lock().expect("lock").is_empty());

    // O actor fecha a sala: o escritor envia Close e termina. O cliente NÃO lê nem responde.
    let room = hub.get_room("room-writer").expect("room");
    room.tx
        .send(RoomCommand::CloseRoom {
            reason: "teste".into(),
        })
        .await
        .expect("close");

    let deadline = tokio::time::Instant::now() + RELEASE_TIMEOUT;
    while !hub.ip_counts.lock().expect("lock").is_empty() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "slot do IP preso após o escritor encerrar"
        );
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

/// Peer removido pelo actor (como no consumidor lento) sem que o `Close(4008)` seja entregue:
/// o escritor precisa terminar porque a sessão não guarda nenhum `Sender` próprio.
#[tokio::test]
async fn peer_removed_by_actor_without_close_frame_releases_socket_and_ip_slot() {
    let hub = RoomHub::default();
    hub.register_relay_room(
        "room-zombie".into(),
        RoomTokenHashes::from_plaintext("h", "e", "v"),
    )
    .expect("register");
    let addr = spawn_relay_server(hub.clone()).await;
    let (mut ws, welcome) = connect_and_hello(addr, "room-zombie", "e", "Zombie").await;
    let ControlMessage::Welcome { peer_id, .. } = welcome else {
        panic!("esperava Welcome");
    };
    assert!(!hub.ip_counts.lock().expect("lock").is_empty());

    let room = hub.get_room("room-zombie").expect("room");
    room.tx
        .send(RoomCommand::LeavePeer { peer_id })
        .await
        .expect("leave");

    let deadline = tokio::time::Instant::now() + RELEASE_TIMEOUT;
    while !hub.ip_counts.lock().expect("lock").is_empty() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "slot do IP preso: peer zumbi após remoção pelo actor"
        );
        tokio::time::sleep(POLL_INTERVAL).await;
    }
    // O socket do servidor fecha: o cliente enxerga o fim do fluxo (Close, erro ou EOF).
    let end = tokio::time::timeout(RELEASE_TIMEOUT, async {
        loop {
            match ws.next().await {
                None | Some(Err(_) | Ok(WsMsg::Close(_))) => break,
                Some(Ok(_)) => {}
            }
        }
    })
    .await;
    assert!(end.is_ok(), "socket do servidor continuou aberto");
}

// ---- itens 4 e 8: IP real do cliente e --trust-proxy ----

#[test]
fn forwarded_client_ip_uses_last_entry_added_by_trusted_proxy() {
    let last = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));
    // Entradas anteriores são do cliente (falsificáveis): só a última vale.
    assert_eq!(
        forwarded_client_ip(&headers_with_forwarded("203.0.113.7, 10.0.0.1, 10.0.0.2")),
        Some(last)
    );
    assert_eq!(
        forwarded_client_ip(&headers_with_forwarded("6.6.6.6, 203.0.113.7")),
        Some(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7)))
    );
    assert_eq!(
        forwarded_client_ip(&headers_with_forwarded("  203.0.113.7  ")),
        Some(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7)))
    );
    assert_eq!(
        forwarded_client_ip(&headers_with_forwarded("2001:db8::1")),
        Some("2001:db8::1".parse().expect("ipv6"))
    );
    assert_eq!(
        forwarded_client_ip(&headers_with_forwarded("1.2.3.4, lixo")),
        None
    );
    assert_eq!(forwarded_client_ip(&HeaderMap::new()), None);
}

#[test]
fn resolve_client_ip_ignores_forwarded_header_unless_trusted() {
    let peer = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
    let forwarded = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7));
    let headers = headers_with_forwarded("203.0.113.7");

    let untrusted = RoomHub::default();
    assert_eq!(untrusted.resolve_client_ip(&headers, peer), peer);

    let trusted = RoomHub::default().with_trust_proxy(true);
    assert_eq!(trusted.resolve_client_ip(&headers, peer), forwarded);
    // Sem o cabeçalho (ou inválido) volta ao IP do par TCP.
    assert_eq!(trusted.resolve_client_ip(&HeaderMap::new(), peer), peer);
    assert_eq!(
        trusted.resolve_client_ip(&headers_with_forwarded("x"), peer),
        peer
    );
}

#[tokio::test]
async fn relay_with_trust_proxy_counts_ws_slots_by_forwarded_ip() {
    let hub = RoomHub::default().with_trust_proxy(true);
    hub.register_relay_room(
        "room-proxy".into(),
        RoomTokenHashes::from_plaintext("h", "e", "v"),
    )
    .expect("register");
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let app = http::create_relay_router(hub.clone(), true);
    tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });

    let mut request = format!("ws://{addr}/ws/room/room-proxy")
        .into_client_request()
        .expect("request");
    request.headers_mut().insert(
        HEADER_X_FORWARDED_FOR,
        HeaderValue::from_static("203.0.113.9"),
    );
    let (_ws, _) = tokio_tungstenite::connect_async(request)
        .await
        .expect("connect");
    let forwarded = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9));
    let counts = hub.ip_counts.lock().expect("lock");
    assert_eq!(counts.get(&forwarded), Some(&1));
    assert!(!counts.contains_key(&IpAddr::V4(Ipv4Addr::LOCALHOST)));
}

// ---- item 7: DELETE /api/relay/rooms/{room_id} ----

/// `DELETE` HTTP/1.1 cru; devolve o código de status.
async fn delete_raw(addr: SocketAddr, room_id: &str, bearer: Option<&str>) -> u16 {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let auth = bearer.map_or_else(String::new, |t| format!("Authorization: Bearer {t}\r\n"));
    let path = format!("{ROUTE_API_RELAY_ROOMS}/{room_id}");
    let request =
        format!("DELETE {path} HTTP/1.1\r\nHost: {addr}\r\n{auth}Connection: close\r\n\r\n");
    let mut stream = tokio::net::TcpStream::connect(addr).await.expect("connect");
    stream.write_all(request.as_bytes()).await.expect("write");
    let mut raw = String::new();
    stream.read_to_string(&mut raw).await.expect("read");
    raw.split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("status code")
}

/// Lê até o `Close`, devolvendo se viu `RoomClosed` e o código de fechamento.
async fn read_until_close(ws: &mut TestWs, room_id: &str) -> (bool, u16) {
    let mut saw_room_closed = false;
    loop {
        let msg = tokio::time::timeout(RECV_TIMEOUT, ws.next())
            .await
            .expect("timeout")
            .expect("item")
            .expect("ok");
        match msg {
            WsMsg::Binary(bytes) => {
                if let Ok(DecodedFrame::Control(ControlMessage::RoomClosed { .. })) =
                    decode_frame(&bytes, room_id, None)
                {
                    saw_room_closed = true;
                }
            }
            WsMsg::Close(Some(frame)) => return (saw_room_closed, u16::from(frame.code)),
            _ => {}
        }
    }
}

#[tokio::test]
async fn relay_delete_closes_room_for_host_token_only() {
    let hub = RoomHub::default();
    hub.register_relay_room(
        "room-del".into(),
        RoomTokenHashes::from_plaintext("host-tok", "e", "v"),
    )
    .expect("register");
    let addr = spawn_relay_server(hub.clone()).await;
    let (mut peer, _) = connect_and_hello(addr, "room-del", "e", "Peer").await;

    // 404 sala inexistente; 401 token errado / ausente / de editor (a sala segue viva).
    assert_eq!(delete_raw(addr, "nao-existe", Some("host-tok")).await, 404);
    assert_eq!(delete_raw(addr, "room-del", Some("errado")).await, 401);
    assert_eq!(delete_raw(addr, "room-del", Some("e")).await, 401);
    assert_eq!(delete_raw(addr, "room-del", None).await, 401);
    assert!(hub.get_room("room-del").is_some());

    // 204 com o token do Host: peers recebem RoomClosed + close 4410 e a sala sai do hub.
    assert_eq!(delete_raw(addr, "room-del", Some("host-tok")).await, 204);
    let (saw_room_closed, code) = read_until_close(&mut peer, "room-del").await;
    assert!(saw_room_closed, "peer não recebeu RoomClosed");
    assert_eq!(code, WS_CLOSE_ROOM_CLOSED);
    assert!(hub.get_room("room-del").is_none());
    assert_eq!(delete_raw(addr, "room-del", Some("host-tok")).await, 404);
}

// ---- item 9: relay não serve o /ws clássico ----

#[tokio::test]
async fn relay_answers_404_on_classic_ws_route() {
    let addr = spawn_relay_server(RoomHub::default()).await;
    let (status, _) = super::tests::get_raw(addr, "/ws").await;
    assert_eq!(status, 404);
}

// ---- item 6: gravação do próprio Host avisa o `/ws` clássico ----

#[tokio::test]
async fn host_self_write_bumps_version_and_notifies_classic_clients() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("schema.dbml");
    let initial = "Table users {\n  id int [pk]\n}\n";
    tokio::fs::write(&file, initial).await.expect("write");

    let hub = RoomHub::default();
    let state = watcher_state(dir.path(), &file, &hub);
    let mut changes = state.tx.subscribe();
    crate::watcher::start_file_watcher(state.clone()).expect("watcher");
    let info = hub
        .start_host_room(
            "http://127.0.0.1:0",
            initial,
            &SidecarLayoutSnapshot::default(),
            file.clone(),
            dir.path().join("layout.json"),
            None,
        )
        .expect("start room");
    let link = InviteLink::parse(&info.editor_url).expect("link");
    let key = RoomKey::from_base64url(&info.key).expect("key");
    let addr = spawn_relay_server(hub.clone()).await;
    let (mut ws, _) = connect_and_hello(addr, &info.room_id, &link.token, "Alice").await;
    let nonces = NonceGenerator::new().expect("nonces");
    let peer_doc = hydrate_peer(&mut ws, &info.room_id, &key, &nonces).await;

    let edit = peer_doc.apply_text_patch(0, 0, "// pelo peer\n", ORIGIN_LOCAL);
    let frame = encode_data_frame(FRAME_SYNC_UPDATE, &info.room_id, &edit, Some(&key), &nonces)
        .expect("frame");
    ws.send(WsMsg::Binary(frame.into())).await.expect("send");

    let raw = tokio::time::timeout(WATCHER_REACT_TIMEOUT, changes.recv())
        .await
        .expect("aviso ao /ws clássico")
        .expect("broadcast");
    let value: serde_json::Value = serde_json::from_str(&raw).expect("json");
    assert_eq!(value["type"], "external_change");
    assert_eq!(value["version"], INITIAL_VERSION + 1);
    assert!(
        value["source"]
            .as_str()
            .is_some_and(|s| s.contains("// pelo peer"))
    );
    assert_eq!(state.doc.read().await.version, INITIAL_VERSION + 1);
    hub.stop_room(&info.room_id, "fim");
}

// ---- watcher: entrega à sala com mailbox cheio é reagendada sem novo evento de FS ----

#[tokio::test]
async fn watcher_retries_room_delivery_after_mailbox_stays_full() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dir_path = tokio::fs::canonicalize(dir.path()).await.expect("canon");
    let room_file = dir_path.join("a.dbml");
    let text = "Table a {\n  id int\n}\n";
    tokio::fs::write(&room_file, text).await.expect("a");

    let hub = RoomHub::default();
    let state = watcher_state(&dir_path, &room_file, &hub);
    crate::watcher::start_file_watcher(state).expect("watcher");

    // Actor "parado": mailbox de 1 vaga já ocupada, então o envio do watcher estoura o prazo.
    let (tx, mut rx) = mpsc::channel(TINY_MAILBOX);
    let room_id = "room-retry".to_string();
    hub.insert_room(RoomHandle {
        room_id: room_id.clone(),
        tokens: Arc::new(RoomTokenHashes::from_plaintext("h", "e", "v")),
        tx: tx.clone(),
        is_relay: false,
        recent_hashes: Some(Arc::new(RecentFlushRing::default())),
        dbml_path: Some(room_file.clone()),
    })
    .expect("insert");
    *hub.active_host_room.lock().expect("lock") = Some(HostRoomInfo {
        room_id,
        editor_url: String::new(),
        viewer_url: String::new(),
        host_token: String::new(),
        key: String::new(),
        relay: None,
        p2p: false,
        host_key: None,
        origin: crate::room::RoomOrigin::default(),
    });
    let (reply, _reply_rx) = tokio::sync::oneshot::channel();
    tx.try_send(RoomCommand::Snapshot { reply }).expect("fill");

    let edited = format!("{text}// externo\n");
    atomic_write(&room_file, &edited).await.expect("write");

    // Só libera o mailbox depois do prazo do watcher: não há mais nenhum evento de FS.
    tokio::time::sleep(
        Duration::from_millis(crate::constants::WATCHER_ROOM_SEND_TIMEOUT_MS) + WATCHER_QUIET,
    )
    .await;
    assert!(matches!(
        rx.recv().await,
        Some(RoomCommand::Snapshot { .. })
    ));
    let delivered = tokio::time::timeout(RETRY_DELIVERY_TIMEOUT, async {
        loop {
            if let Some(RoomCommand::ExternalSourceUpdate { source }) = rx.recv().await {
                break source;
            }
        }
    })
    .await
    .expect("edição externa nunca foi reentregue à sala");
    assert_eq!(delivered, edited);
}
