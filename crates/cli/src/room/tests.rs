use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::{HeaderMap, StatusCode, header};
use collab::constants::{
    AUTH_HANDSHAKE_TIMEOUT_MS, FRAME_AWARENESS, FRAME_SYNC_STEP1, FRAME_SYNC_UPDATE,
    HOST_FLUSH_DEBOUNCE_MS, MAX_AWARENESS_PER_SEC, ORIGIN_LOCAL, PROTOCOL_VERSION,
    WS_CLOSE_SLOW_CONSUMER, WS_CLOSE_UNAUTHORIZED,
};
use collab::{
    CollabDoc, ControlMessage, DecodedFrame, InviteLink, NonceGenerator, PeerAwareness, PeerRole,
    RoomKey, SidecarLayoutSnapshot, decode_frame, encode_awareness_frame, encode_control_frame,
    encode_data_frame, sha256_hex,
};
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio::sync::{RwLock, broadcast, mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message as WsMsg;

use crate::constants::{
    RELAY_MAX_ROOM_CREATES_PER_IP_PER_MIN, RELAY_ROOM_CREATE_WINDOW_SECS, ROUTE_API_RELAY_ROOMS,
};
use crate::room::{
    OutboundFrame, RoomActivitySnapshot, RoomCommand, RoomHub, RoomTokenHashes, actor, http,
};
use crate::state::{AppState, DocState, INITIAL_VERSION, atomic_write, compute_hash};

/// Prazo de leitura de uma resposta do servidor nos testes.
pub(super) const RECV_TIMEOUT: Duration = Duration::from_secs(2);
/// Folga somada ao timeout de handshake do servidor ao esperar o `Close(4401)`.
const HANDSHAKE_SLACK: Duration = Duration::from_secs(3);
/// Prazo para o Host gravar a edição no disco (runners Windows são lentos; espera ativa).
const DISK_FLUSH_DEADLINE: Duration = Duration::from_secs(10);
/// Intervalo entre leituras do arquivo enquanto espera a gravação.
const DISK_POLL_INTERVAL: Duration = Duration::from_millis(50);
/// Capacidade (pequena) da fila do consumidor lento simulado.
const SLOW_QUEUE_CAPACITY: usize = 4;
/// Atualizações enviadas além da capacidade da fila lenta (abaixo do limite de 60 sync/s).
const SLOW_QUEUE_OVERFLOW: usize = 3;
/// Awareness enviados em rajada (acima do limite por segundo).
const AWARENESS_BURST: usize = 100;
/// Capacidade do mailbox do actor nos testes diretos.
const ACTOR_MAILBOX: usize = 256;
/// Capacidade da fila de peers "normais" nos testes diretos.
const PEER_QUEUE: usize = 512;
/// Janela de silêncio observada para provar que o watcher não reagiu à escrita própria.
pub(super) const WATCHER_QUIET: Duration = Duration::from_millis(1_000);
/// Prazo para o watcher/host reagirem a uma edição externa.
pub(super) const WATCHER_REACT_TIMEOUT: Duration = Duration::from_secs(5);
/// Intervalo de polling nos testes que esperam o disco.
pub(super) const POLL_INTERVAL: Duration = Duration::from_millis(50);
/// Tamanho do hash SHA-256 em hex.
pub(super) const SHA256_HEX_LEN: usize = 64;

pub(super) async fn spawn_relay_server(hub: RoomHub) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let app = http::create_relay_router(hub, false);
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    addr
}

pub(super) async fn connect_and_hello(
    addr: SocketAddr,
    room_id: &str,
    token: &str,
    name: &str,
) -> (
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    ControlMessage,
) {
    let url = format!("ws://{addr}/ws/room/{room_id}");
    let (mut ws, _) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("ws connect");
    let hello = encode_control_frame(&ControlMessage::ClientHello {
        protocol_version: PROTOCOL_VERSION,
        token: token.to_string(),
        display_name: name.to_string(),
        capabilities: Vec::new(),
    })
    .expect("hello");
    ws.send(WsMsg::Binary(hello.into())).await.expect("send");

    let msg = tokio::time::timeout(Duration::from_secs(2), ws.next())
        .await
        .expect("welcome timeout")
        .expect("stream item")
        .expect("ws ok");
    let WsMsg::Binary(bytes) = msg else {
        panic!("expected binary welcome frame, got {msg:?}");
    };
    let DecodedFrame::Control(ctrl) = decode_frame(&bytes, room_id, None).expect("decode welcome")
    else {
        panic!("expected ControlMessage::Welcome");
    };
    (ws, ctrl)
}

pub(super) type TestWs =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

pub(super) async fn hydrate_peer(
    ws: &mut TestWs,
    room_id: &str,
    room_key: &RoomKey,
    nonces: &NonceGenerator,
) -> CollabDoc {
    let doc = CollabDoc::new_empty().expect("peer doc");
    let step1 = encode_data_frame(
        FRAME_SYNC_STEP1,
        room_id,
        &doc.encode_sync_step1(),
        Some(room_key),
        nonces,
    )
    .expect("step1");
    ws.send(WsMsg::Binary(step1.into())).await.expect("send");
    let msg = tokio::time::timeout(Duration::from_secs(2), ws.next())
        .await
        .expect("step2 timeout")
        .expect("item")
        .expect("ok");
    let WsMsg::Binary(bytes) = msg else {
        panic!("expected binary step2");
    };
    let DecodedFrame::SyncUpdate(step2) =
        decode_frame(&bytes, room_id, Some(room_key)).expect("decrypt step2")
    else {
        panic!("expected SyncUpdate");
    };
    doc.apply_sync_update(&step2).expect("apply step2");
    doc
}

#[tokio::test]
async fn host_room_syncs_two_peers_and_enforces_viewer_read_only() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dbml_path = dir.path().join("schema.dbml");
    let layout_path = dir.path().join("schema.dbml.layout.json");
    let initial = "Table users {\n  id int [pk]\n}\n";
    tokio::fs::write(&dbml_path, initial).await.expect("write");

    let hub = RoomHub::default();
    let info = hub
        .start_host_room(
            "http://127.0.0.1:0",
            initial,
            &SidecarLayoutSnapshot::default(),
            dbml_path.clone(),
            layout_path,
            None,
        )
        .expect("start host room");

    let editor_link = InviteLink::parse(&info.editor_url).expect("editor link");
    let viewer_link = InviteLink::parse(&info.viewer_url).expect("viewer link");
    let room_key = RoomKey::from_base64url(&info.key).expect("room key");
    let addr = spawn_relay_server(hub.clone()).await;

    let (mut editor_ws, welcome_e) =
        connect_and_hello(addr, &info.room_id, &editor_link.token, "Alice").await;
    assert!(matches!(
        welcome_e,
        ControlMessage::Welcome {
            role: PeerRole::Editor,
            ..
        }
    ));
    let editor_nonces = NonceGenerator::new().expect("nonces");
    let editor_doc = hydrate_peer(&mut editor_ws, &info.room_id, &room_key, &editor_nonces).await;
    assert_eq!(editor_doc.dbml_text(), initial);

    let (mut viewer_ws, welcome_v) =
        connect_and_hello(addr, &info.room_id, &viewer_link.token, "Bob").await;
    assert!(matches!(
        welcome_v,
        ControlMessage::Welcome {
            role: PeerRole::Viewer,
            ..
        }
    ));
    let viewer_nonces = NonceGenerator::new().expect("nonces");
    let viewer_doc = hydrate_peer(&mut viewer_ws, &info.room_id, &room_key, &viewer_nonces).await;
    assert_eq!(viewer_doc.dbml_text(), initial);

    // Viewer tries to mutate -> must be dropped by Host
    let bad_edit = viewer_doc.apply_text_patch(0, 0, "// HACKED\n", ORIGIN_LOCAL);
    let bad_frame = encode_data_frame(
        FRAME_SYNC_UPDATE,
        &info.room_id,
        &bad_edit,
        Some(&room_key),
        &viewer_nonces,
    )
    .expect("bad frame");
    viewer_ws
        .send(WsMsg::Binary(bad_frame.into()))
        .await
        .expect("send bad");

    // Editor sends a legitimate edit -> must flush to disk
    let good_edit = editor_doc.apply_text_patch(0, 0, "// Valid\n", ORIGIN_LOCAL);
    let good_frame = encode_data_frame(
        FRAME_SYNC_UPDATE,
        &info.room_id,
        &good_edit,
        Some(&room_key),
        &editor_nonces,
    )
    .expect("good frame");
    editor_ws
        .send(WsMsg::Binary(good_frame.into()))
        .await
        .expect("send good");

    let expected = format!("// Valid\n{initial}");
    let deadline = Instant::now() + DISK_FLUSH_DEADLINE;
    let on_disk = loop {
        let text = tokio::fs::read_to_string(&dbml_path).await.expect("read");
        if text == expected || Instant::now() >= deadline {
            break text;
        }
        tokio::time::sleep(DISK_POLL_INTERVAL).await;
    };
    assert_eq!(on_disk, expected);
    assert!(!on_disk.contains("HACKED"));

    let handle = hub.active_host_handle().expect("handle");
    let ring = handle.recent_hashes.as_ref().expect("ring");
    assert!(ring.contains(crate::state::compute_hash(&on_disk)));

    hub.stop_room(&info.room_id, "test done");
}

#[tokio::test]
async fn invalid_client_hello_closes_with_4401() {
    let hub = RoomHub::default();
    hub.register_relay_room(
        "room-auth-test".into(),
        RoomTokenHashes::from_plaintext("host_tok", "edit_tok", "view_tok"),
    )
    .expect("register");
    let addr = spawn_relay_server(hub).await;

    let url = format!("ws://{addr}/ws/room/room-auth-test");
    let (mut ws, _) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("connect");
    let bad_hello = encode_control_frame(&ControlMessage::ClientHello {
        protocol_version: PROTOCOL_VERSION,
        token: "wrong_token".into(),
        display_name: "Mallory".into(),
        capabilities: Vec::new(),
    })
    .expect("encode");
    ws.send(WsMsg::Binary(bad_hello.into()))
        .await
        .expect("send");

    let reply = tokio::time::timeout(Duration::from_secs(2), ws.next())
        .await
        .expect("close timeout")
        .expect("item")
        .expect("ok");
    let WsMsg::Close(Some(frame)) = reply else {
        panic!("expected Close(4401), got {reply:?}");
    };
    assert_eq!(u16::from(frame.code), WS_CLOSE_UNAUTHORIZED);
}

#[tokio::test]
async fn stateless_relay_routes_e2ee_and_gc_evicts_empty_rooms() {
    let hub = RoomHub::new(16, Some("relay-secret-xyz".into()));
    hub.register_relay_room(
        "relay-room-1".into(),
        RoomTokenHashes {
            host_hash: sha256_hex("h1"),
            editor_hash: sha256_hex("e1"),
            viewer_hash: sha256_hex("v1"),
        },
    )
    .expect("register");
    assert_eq!(hub.room_count(), 1);

    let addr = spawn_relay_server(hub.clone()).await;
    let (mut host_ws, _) = connect_and_hello(addr, "relay-room-1", "h1", "Host").await;
    let (mut peer_ws, _) = connect_and_hello(addr, "relay-room-1", "e1", "Peer").await;

    // Drain PeerJoined on host_ws
    let _ = tokio::time::timeout(Duration::from_secs(1), host_ws.next()).await;

    // Send opaque E2EE SyncUpdate from Host -> Relay routes blindly to Peer
    let key = RoomKey::generate().expect("key");
    let nonces = NonceGenerator::new().expect("nonces");
    let doc = CollabDoc::with_client_id(10);
    let update = doc.apply_text_patch(0, 0, "Table t { id int }", ORIGIN_LOCAL);
    let frame = encode_data_frame(
        FRAME_SYNC_UPDATE,
        "relay-room-1",
        &update,
        Some(&key),
        &nonces,
    )
    .expect("encrypt");
    host_ws
        .send(WsMsg::Binary(frame.clone().into()))
        .await
        .expect("send");

    let recv = tokio::time::timeout(Duration::from_secs(2), peer_ws.next())
        .await
        .expect("recv")
        .expect("item")
        .expect("ok");
    let WsMsg::Binary(bytes) = recv else {
        panic!("expected binary frame");
    };
    assert_eq!(bytes.as_ref(), frame.as_slice());

    // Disconnect both peers and verify GC evicts empty room
    drop(host_ws);
    drop(peer_ws);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let evicted = hub.sweep_idle_relay_rooms(0, 0).await;
    assert_eq!(evicted, 1);
    assert_eq!(hub.room_count(), 0);
}

// ---- helpers para testes diretos no actor (sem WebSocket) ----

fn spawn_relay_actor(room_id: &str) -> mpsc::Sender<RoomCommand> {
    let (tx, rx) = mpsc::channel(ACTOR_MAILBOX);
    tokio::spawn(actor::run_relay_room_actor(room_id.to_string(), rx));
    tx
}

async fn join_direct(
    tx: &mpsc::Sender<RoomCommand>,
    role: PeerRole,
    name: &str,
    queue: usize,
) -> (String, mpsc::Receiver<OutboundFrame>) {
    let (writer, writer_rx) = mpsc::channel(queue);
    let (reply, reply_rx) = oneshot::channel();
    tx.send(RoomCommand::JoinPeer {
        role,
        display_name: name.to_string(),
        capabilities: Vec::new(),
        writer,
        reply,
    })
    .await
    .expect("send join");
    let joined = reply_rx.await.expect("join reply").expect("join ok");
    (joined.peer_info.peer_id, writer_rx)
}

/// Mailbox é FIFO: quando o `Snapshot` responde, tudo enviado antes já foi processado.
async fn barrier(tx: &mpsc::Sender<RoomCommand>) -> RoomActivitySnapshot {
    let (reply, reply_rx) = oneshot::channel();
    tx.send(RoomCommand::Snapshot { reply })
        .await
        .expect("send snapshot");
    reply_rx.await.expect("snapshot reply")
}

fn drain_binary_count(rx: &mut mpsc::Receiver<OutboundFrame>) -> usize {
    let mut count = 0;
    while let Ok(frame) = rx.try_recv() {
        if matches!(frame, OutboundFrame::Binary(_)) {
            count += 1;
        }
    }
    count
}

fn awareness_frame(room_id: &str, key: &RoomKey, nonces: &NonceGenerator, seq: u64) -> Vec<u8> {
    let awareness = PeerAwareness {
        peer_id: "peer-0".into(),
        display_name: "Alice".into(),
        color: "#ffffff".into(),
        role: PeerRole::Editor,
        seq,
        cursor: None,
        selected_table: None,
        dragging_table: None,
        viewport: None,
    };
    encode_awareness_frame(&awareness, room_id, Some(key), nonces).expect("awareness frame")
}

pub(super) async fn expect_close_code(ws: &mut TestWs, wait: Duration) -> u16 {
    let reply = tokio::time::timeout(wait, ws.next())
        .await
        .expect("close timeout")
        .expect("item")
        .expect("ok");
    let WsMsg::Close(Some(frame)) = reply else {
        panic!("expected Close frame, got {reply:?}");
    };
    u16::from(frame.code)
}

// ---- handshake ----

#[tokio::test]
async fn missing_client_hello_closes_with_4401_after_handshake_timeout() {
    let hub = RoomHub::default();
    hub.register_relay_room(
        "room-silent".into(),
        RoomTokenHashes::from_plaintext("h", "e", "v"),
    )
    .expect("register");
    let addr = spawn_relay_server(hub).await;

    let url = format!("ws://{addr}/ws/room/room-silent");
    let (mut ws, _) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("connect");
    // Não envia ClientHello: o servidor fecha por timeout (tempo real, sem relógio injetável).
    let started = Instant::now();
    let wait = Duration::from_millis(AUTH_HANDSHAKE_TIMEOUT_MS) + HANDSHAKE_SLACK;
    let code = expect_close_code(&mut ws, wait).await;
    assert_eq!(code, WS_CLOSE_UNAUTHORIZED);
    assert!(
        started.elapsed() >= Duration::from_millis(AUTH_HANDSHAKE_TIMEOUT_MS) / 2,
        "fechou cedo demais para ser timeout de handshake"
    );
}

#[tokio::test]
async fn client_hello_with_wrong_protocol_version_closes_with_4401() {
    let hub = RoomHub::default();
    hub.register_relay_room(
        "room-proto".into(),
        RoomTokenHashes::from_plaintext("h", "e", "v"),
    )
    .expect("register");
    let addr = spawn_relay_server(hub).await;

    let url = format!("ws://{addr}/ws/room/room-proto");
    let (mut ws, _) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("connect");
    // Token válido, mas versão de protocolo incompatível.
    let hello = encode_control_frame(&ControlMessage::ClientHello {
        protocol_version: PROTOCOL_VERSION + 1,
        token: "e".into(),
        display_name: "Old client".into(),
        capabilities: Vec::new(),
    })
    .expect("encode");
    ws.send(WsMsg::Binary(hello.into())).await.expect("send");

    assert_eq!(
        expect_close_code(&mut ws, RECV_TIMEOUT).await,
        WS_CLOSE_UNAUTHORIZED
    );
}

// ---- backpressure e rate limit (actor direto, determinístico) ----

#[tokio::test]
async fn slow_consumer_is_dropped_with_4008_when_its_queue_overflows() {
    let room_id = "room-slow";
    let tx = spawn_relay_actor(room_id);
    let (_sender_id, _sender_rx) = join_direct(&tx, PeerRole::Editor, "Alice", PEER_QUEUE).await;
    // Peer "lento": fila minúscula que ninguém esvazia durante a rajada.
    let (_slow_id, mut slow_rx) =
        join_direct(&tx, PeerRole::Editor, "Bob", SLOW_QUEUE_CAPACITY).await;

    let key = RoomKey::generate().expect("key");
    let nonces = NonceGenerator::new().expect("nonces");
    let doc = CollabDoc::with_client_id(7);
    for _ in 0..(SLOW_QUEUE_CAPACITY + SLOW_QUEUE_OVERFLOW) {
        let update = doc.apply_text_patch(0, 0, "x", ORIGIN_LOCAL);
        let frame = encode_data_frame(FRAME_SYNC_UPDATE, room_id, &update, Some(&key), &nonces)
            .expect("frame");
        tx.send(RoomCommand::InboundFrame {
            peer_id: "peer-0".into(),
            bytes: frame,
        })
        .await
        .expect("send inbound");
    }
    let snap = barrier(&tx).await;
    assert_eq!(snap.peer_count, 1, "peer lento deve ter sido removido");

    // Ao ler a fila: primeiro os frames já enfileirados, depois o Close(4008) (mesmo com a fila
    // cheia no momento do overflow).
    let mut binaries = 0;
    let close = loop {
        let frame = tokio::time::timeout(RECV_TIMEOUT, slow_rx.recv())
            .await
            .expect("recv timeout")
            .expect("canal fechou sem Close");
        match frame {
            OutboundFrame::Binary(_) => binaries += 1,
            OutboundFrame::Close { code, .. } => break code,
        }
    };
    assert_eq!(binaries, SLOW_QUEUE_CAPACITY);
    assert_eq!(close, WS_CLOSE_SLOW_CONSUMER);
}

#[tokio::test]
async fn awareness_burst_is_rate_limited_per_peer() {
    let room_id = "room-awareness";
    let tx = spawn_relay_actor(room_id);
    let (sender_id, _sender_rx) = join_direct(&tx, PeerRole::Editor, "Alice", PEER_QUEUE).await;
    let (_other_id, mut other_rx) = join_direct(&tx, PeerRole::Viewer, "Bob", PEER_QUEUE).await;

    let key = RoomKey::generate().expect("key");
    let nonces = NonceGenerator::new().expect("nonces");
    for seq in 0..AWARENESS_BURST as u64 {
        let frame = awareness_frame(room_id, &key, &nonces, seq);
        assert_eq!(
            frame[0] & !collab::constants::FRAME_ENCRYPTED_FLAG,
            FRAME_AWARENESS
        );
        tx.send(RoomCommand::InboundFrame {
            peer_id: sender_id.clone(),
            bytes: frame,
        })
        .await
        .expect("send inbound");
    }
    barrier(&tx).await;

    let received = drain_binary_count(&mut other_rx);
    assert!(received > 0, "alguma awareness deve passar");
    assert!(
        received <= MAX_AWARENESS_PER_SEC as usize,
        "recebeu {received} awareness, limite {MAX_AWARENESS_PER_SEC}/s"
    );
}

// ---- relay sem persistência ----

/// Fixa em tempo de compilação que o actor do relay só recebe `(room_id, mailbox)`: não há
/// caminho de persistência (`HostPersistence`) nem documento para gravar em disco.
fn assert_relay_actor_has_no_persistence_input<F: std::future::Future<Output = ()>>(
    _: fn(String, mpsc::Receiver<RoomCommand>) -> F,
) {
}

#[tokio::test]
async fn relay_syncs_peers_without_touching_the_filesystem() {
    assert_relay_actor_has_no_persistence_input(actor::run_relay_room_actor);

    let dir = tempfile::tempdir().expect("tempdir");
    let before: Vec<_> = std::fs::read_dir(dir.path()).expect("ls").collect();
    assert!(before.is_empty());

    let hub = RoomHub::new(4, Some("relay-secret".into()));
    hub.register_relay_room(
        "room-nodisk".into(),
        RoomTokenHashes::from_plaintext("h", "e", "v"),
    )
    .expect("register");
    let addr = spawn_relay_server(hub.clone()).await;
    let (mut host_ws, _) = connect_and_hello(addr, "room-nodisk", "h", "Host").await;
    let (mut peer_ws, _) = connect_and_hello(addr, "room-nodisk", "e", "Peer").await;

    let key = RoomKey::generate().expect("key");
    let nonces = NonceGenerator::new().expect("nonces");
    let doc = CollabDoc::with_client_id(3);
    let update = doc.apply_text_patch(0, 0, "Table t { id int }", ORIGIN_LOCAL);
    let frame = encode_data_frame(
        FRAME_SYNC_UPDATE,
        "room-nodisk",
        &update,
        Some(&key),
        &nonces,
    )
    .expect("frame");
    host_ws
        .send(WsMsg::Binary(frame.clone().into()))
        .await
        .expect("send");
    // O peer pode receber PeerJoined antes; lê até achar o frame de dados opaco.
    loop {
        let msg = tokio::time::timeout(RECV_TIMEOUT, peer_ws.next())
            .await
            .expect("recv")
            .expect("item")
            .expect("ok");
        if let WsMsg::Binary(bytes) = msg
            && bytes.as_ref() == frame.as_slice()
        {
            break;
        }
    }
    // Margem acima do debounce de flush do Host: se o relay gravasse, já teria gravado.
    tokio::time::sleep(Duration::from_millis(HOST_FLUSH_DEBOUNCE_MS * 2)).await;

    let after: Vec<_> = std::fs::read_dir(dir.path()).expect("ls").collect();
    assert!(after.is_empty(), "relay não pode criar arquivos");
}

// ---- watcher vs. escrita própria do Host ----

pub(super) fn json_type(raw: &str) -> String {
    let value: serde_json::Value = serde_json::from_str(raw).expect("json");
    value["type"].as_str().unwrap_or_default().to_string()
}

#[tokio::test]
async fn watcher_syncs_host_self_write_to_classic_clients_and_forwards_external_edit() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dbml_path = dir.path().join("schema.dbml");
    let layout_path = dir.path().join("schema.dbml.layout.json");
    let initial = "Table users {\n  id int [pk]\n}\n";
    tokio::fs::write(&dbml_path, initial).await.expect("write");

    let hub = RoomHub::default();
    let (changes_tx, _) = broadcast::channel(16);
    let state = AppState {
        token: "t".into(),
        public_demo: false,
        max_ws_connections: 8,
        target_path: dbml_path.clone(),
        project_dir: Some(dir.path().to_path_buf()),
        doc: Arc::new(RwLock::new(DocState {
            file_path: dbml_path.clone(),
            layout_path: layout_path.clone(),
            content: initial.into(),
            layout: None,
            last_saved_hash: compute_hash(initial),
            dirty: false,
            flush_scheduled: false,
            version: INITIAL_VERSION,
        })),
        tx: changes_tx,
        lifecycle: Arc::default(),
        rooms: hub.clone(),
        connections: crate::connections::ConnectionsRuntime::new(),
    };
    let mut changes = state.tx.subscribe();
    crate::watcher::start_file_watcher(state.clone()).expect("watcher");

    let info = hub
        .start_host_room(
            "http://127.0.0.1:0",
            initial,
            &SidecarLayoutSnapshot::default(),
            dbml_path.clone(),
            layout_path,
            None,
        )
        .expect("start host room");
    let editor_link = InviteLink::parse(&info.editor_url).expect("editor link");
    let room_key = RoomKey::from_base64url(&info.key).expect("room key");
    let addr = spawn_relay_server(hub.clone()).await;
    let (mut editor_ws, _) =
        connect_and_hello(addr, &info.room_id, &editor_link.token, "Alice").await;
    let nonces = NonceGenerator::new().expect("nonces");
    let editor_doc = hydrate_peer(&mut editor_ws, &info.room_id, &room_key, &nonces).await;

    // 1) Edição do peer -> Host grava (debounce) -> watcher vê o próprio hash e NÃO reage.
    let edit = editor_doc.apply_text_patch(0, 0, "// Valid\n", ORIGIN_LOCAL);
    let frame = encode_data_frame(
        FRAME_SYNC_UPDATE,
        &info.room_id,
        &edit,
        Some(&room_key),
        &nonces,
    )
    .expect("frame");
    editor_ws
        .send(WsMsg::Binary(frame.into()))
        .await
        .expect("send");
    let deadline = Instant::now() + WATCHER_REACT_TIMEOUT;
    let flushed = loop {
        let on_disk = tokio::fs::read_to_string(&dbml_path).await.expect("read");
        if on_disk.contains("// Valid") {
            break on_disk;
        }
        assert!(Instant::now() < deadline, "Host não gravou em disco");
        tokio::time::sleep(POLL_INTERVAL).await;
    };
    // Escrita própria do Host não volta ao CRDT, mas o `/ws` clássico recebe o texto novo
    // com `version` nova (senão os patches do shell partiriam de uma base velha).
    let raw = tokio::time::timeout(WATCHER_REACT_TIMEOUT, changes.recv())
        .await
        .expect("aviso da escrita própria")
        .expect("broadcast");
    assert_eq!(json_type(&raw), "external_change");
    tokio::time::sleep(WATCHER_QUIET).await;
    assert!(
        matches!(
            changes.try_recv(),
            Err(broadcast::error::TryRecvError::Empty)
        ),
        "escrita própria do Host avisa uma única vez"
    );
    assert_eq!(state.doc.read().await.version, INITIAL_VERSION + 1);

    // 2) Edição externa genuína -> external_change + ExternalSourceUpdate chega ao peer.
    let external = format!("{flushed}// external\n");
    atomic_write(&dbml_path, &external)
        .await
        .expect("external write");
    let raw = tokio::time::timeout(WATCHER_REACT_TIMEOUT, changes.recv())
        .await
        .expect("external_change timeout")
        .expect("broadcast");
    assert_eq!(json_type(&raw), "external_change");

    let deadline = Instant::now() + WATCHER_REACT_TIMEOUT;
    while !editor_doc.dbml_text().contains("// external") {
        assert!(
            Instant::now() < deadline,
            "peer não recebeu a edição externa"
        );
        let msg = tokio::time::timeout(RECV_TIMEOUT, editor_ws.next())
            .await
            .expect("peer recv")
            .expect("item")
            .expect("ok");
        if let WsMsg::Binary(bytes) = msg
            && let Ok(DecodedFrame::SyncUpdate(update)) =
                decode_frame(&bytes, &info.room_id, Some(&room_key))
        {
            editor_doc.apply_sync_update(&update).expect("apply");
        }
    }
    assert_eq!(editor_doc.dbml_text(), external);
    hub.stop_room(&info.room_id, "test done");
}

// ---- limite por IP em POST /api/relay/rooms ----

pub(super) fn register_body(room_id: &str) -> serde_json::Value {
    let hash = "a".repeat(SHA256_HEX_LEN);
    serde_json::json!({
        "room_id": room_id,
        "host_token_hash": hash,
        "editor_token_hash": hash,
        "viewer_token_hash": hash,
    })
}

fn register_request(room_id: &str) -> http::RegisterRelayRoomRequest {
    let hash = "b".repeat(SHA256_HEX_LEN);
    http::RegisterRelayRoomRequest {
        room_id: room_id.into(),
        host_token_hash: hash.clone(),
        editor_token_hash: hash.clone(),
        viewer_token_hash: hash,
    }
}

/// POST HTTP/1.1 cru (sem cliente HTTP nas dev-deps); devolve só o código de status.
async fn post_register_raw(addr: SocketAddr, body: &serde_json::Value) -> u16 {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let payload = body.to_string();
    let request = format!(
        "POST {ROUTE_API_RELAY_ROOMS} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    let mut stream = tokio::net::TcpStream::connect(addr).await.expect("connect");
    stream.write_all(request.as_bytes()).await.expect("write");
    let mut raw = String::new();
    stream.read_to_string(&mut raw).await.expect("read");
    raw.split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("status code")
}

#[tokio::test]
async fn relay_register_endpoint_returns_429_after_per_ip_limit() {
    let hub = RoomHub::default();
    let addr = spawn_relay_server(hub.clone()).await;

    for n in 0..RELAY_MAX_ROOM_CREATES_PER_IP_PER_MIN {
        let status = post_register_raw(addr, &register_body(&format!("room-{n}"))).await;
        assert_eq!(status, StatusCode::CREATED.as_u16(), "criação {n}");
    }
    let status = post_register_raw(addr, &register_body("room-over")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS.as_u16());
    assert!(hub.get_room("room-over").is_none());
}

#[test]
fn room_create_limiter_resets_window_and_tracks_ips_separately() {
    let window = Duration::from_secs(RELAY_ROOM_CREATE_WINDOW_SECS);
    let limiter = http::RoomCreateLimiter::new(2, window);
    let ip_a = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
    let ip_b = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));
    let t0 = Instant::now();

    assert!(limiter.check(ip_a, t0).is_ok());
    assert!(limiter.check(ip_a, t0).is_ok());
    let retry = limiter.check(ip_a, t0).expect_err("terceira deve falhar");
    assert!(retry <= window && retry > Duration::ZERO);
    assert!(limiter.check(ip_b, t0).is_ok(), "outro IP não é afetado");
    // Janela fixa reinicia depois de `window`.
    assert!(limiter.check(ip_a, t0 + window).is_ok());
}

#[tokio::test]
async fn relay_with_secret_is_not_rate_limited_by_ip() {
    let hub = RoomHub::new(64, Some("s3cret".into()));
    let limiter =
        http::RoomCreateLimiter::new(1, Duration::from_secs(RELAY_ROOM_CREATE_WINDOW_SECS));
    let mut headers = HeaderMap::new();
    headers.insert(header::AUTHORIZATION, "Bearer s3cret".parse().expect("hdr"));
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);

    for n in 0..3 {
        let res = http::register_relay_room(
            &hub,
            &limiter,
            ip,
            &headers,
            register_request(&format!("room-secret-{n}")),
        );
        assert_eq!(res.status(), StatusCode::CREATED, "criação {n}");
    }
}

/// GET HTTP/1.1 cru; devolve `(status, resposta completa)`.
pub(super) async fn get_raw(addr: SocketAddr, path: &str) -> (u16, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let request = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    let mut stream = tokio::net::TcpStream::connect(addr).await.expect("connect");
    stream.write_all(request.as_bytes()).await.expect("write");
    let mut raw = String::new();
    stream.read_to_string(&mut raw).await.expect("read");
    let status = raw
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("status code");
    (status, raw)
}

/// O relay serve o shell web embutido: convidados de navegador abrem `http://relay/#room=...`.
#[tokio::test]
async fn relay_serves_embedded_web_shell_for_browser_guests() {
    let addr = spawn_relay_server(RoomHub::default()).await;
    let (status, raw) = get_raw(addr, "/").await;
    assert_eq!(status, StatusCode::OK.as_u16());
    assert!(raw.to_ascii_lowercase().contains("text/html"), "{raw}");
    // Rotas da sala continuam respondendo (o fallback não engole a API).
    let (health, _) = get_raw(addr, crate::constants::HEALTH_ROUTE).await;
    assert_eq!(health, StatusCode::OK.as_u16());
}
