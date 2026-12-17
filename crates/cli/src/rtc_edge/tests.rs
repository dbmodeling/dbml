//! Testes do `dbml rtc-edge` dirigidos em processo (stdin/stdout em memória, loopback real para
//! WS e UDP): token, encerramento por EOF, validação da configuração e ponta a ponta dos quatro
//! papéis (convidado, Host, sala direta).

use std::time::Duration;

use collab::constants::{
    CAP_P2P_V1, FRAME_ROUTED, FRAME_SYNC_STEP1, FRAME_SYNC_UPDATE, ORIGIN_LOCAL, PROTOCOL_VERSION,
    RTC_SHUTDOWN_GRACE_MS,
};
use collab::hub::RoomTokenHashes;
use collab::{
    CollabDoc, ControlMessage, DecodedFrame, InviteLink, NonceGenerator, PeerRole, RoomKey,
    SidecarLayoutSnapshot, decode_frame, decode_routed_frame, encode_control_frame,
    encode_data_frame, encode_routed_frame,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message as WsMsg;

use super::control::{EdgeCommand, EdgeConfig, EdgeEvent, EdgeMode, TransportStatus};
use super::run;
use crate::constants::{
    RTC_EDGE_ERR_BAD_CONFIG, RTC_EDGE_TOKEN_QUERY_PARAM, RTC_SHUTDOWN_JOIN_SLACK_MS,
};
use crate::room::{RoomHub, http};

const PIPE_BYTES: usize = 256 * 1024;
const EVENT_TIMEOUT: Duration = Duration::from_secs(20);
const FRAME_TIMEOUT: Duration = Duration::from_secs(10);
const EDGE_TOKEN: &str = "edge-token-0123456789-abcdef";
const WRONG_TOKEN: &str = "edge-token-0123456789-ABCDEF";
const INITIAL_DBML: &str = "Table users {\n  id int [pk]\n}\n";
const ROOM_ID: &str = "edge-test-room";
const HOST_TOKEN: &str = "host-token-secret";
const EDITOR_TOKEN: &str = "editor-token-secret";
const VIEWER_TOKEN: &str = "viewer-token-secret";
const EVENT_LISTENING: &str = "listening";
const EVENT_TRANSPORT: &str = "transport";
const EVENT_RECONCILE: &str = "reconcile";
const EVENT_ERROR: &str = "error";
const VIA_RTC: &str = "rtc";

type TestWs =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Processo `rtc-edge` rodando em memória.
struct Edge {
    stdin: DuplexStream,
    events: mpsc::UnboundedReceiver<Value>,
    backlog: Vec<Value>,
    task: JoinHandle<anyhow::Result<()>>,
    port: u16,
    host_key: Option<String>,
}

impl Edge {
    /// Sobe o edge, envia a configuração e espera o evento `listening`.
    async fn start(config: &Value) -> Self {
        let (mut stdin_w, stdin_r) = tokio::io::duplex(PIPE_BYTES);
        let (stdout_w, stdout_r) = tokio::io::duplex(PIPE_BYTES);
        let task = tokio::spawn(run(BufReader::new(stdin_r), stdout_w));
        let (tx, events) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout_r).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Ok(value) = serde_json::from_str::<Value>(&line) {
                    let _ = tx.send(value);
                }
            }
        });
        stdin_w
            .write_all(format!("{config}\n").as_bytes())
            .await
            .expect("config");
        let mut edge = Self {
            stdin: stdin_w,
            events,
            backlog: Vec::new(),
            task,
            port: 0,
            host_key: None,
        };
        let listening = edge.wait_event(|e| e["event"] == EVENT_LISTENING).await;
        edge.port = u16::try_from(listening["port"].as_u64().expect("port")).expect("u16");
        edge.host_key = listening["host_key"].as_str().map(str::to_string);
        edge
    }

    async fn command(&mut self, cmd: &Value) {
        self.stdin
            .write_all(format!("{cmd}\n").as_bytes())
            .await
            .expect("command");
    }

    async fn wait_event(&mut self, pred: impl Fn(&Value) -> bool) -> Value {
        if let Some(pos) = self.backlog.iter().position(&pred) {
            return self.backlog.remove(pos);
        }
        let deadline = tokio::time::Instant::now() + EVENT_TIMEOUT;
        loop {
            let ev = tokio::time::timeout_at(deadline, self.events.recv())
                .await
                .unwrap_or_else(|_| panic!("evento não chegou; backlog={:?}", self.backlog))
                .expect("stdout fechou");
            if pred(&ev) {
                return ev;
            }
            self.backlog.push(ev);
        }
    }

    async fn wait_transport(&mut self, via: &str) {
        self.wait_event(|e| e["event"] == EVENT_TRANSPORT && e["via"] == via)
            .await;
    }

    fn url(&self, token: &str) -> String {
        format!(
            "ws://127.0.0.1:{}/ws/room/{ROOM_ID}?{RTC_EDGE_TOKEN_QUERY_PARAM}={token}",
            self.port
        )
    }

    async fn connect(&self) -> TestWs {
        tokio_tungstenite::connect_async(self.url(EDGE_TOKEN))
            .await
            .expect("ws local")
            .0
    }

    /// Fecha o stdin e devolve o resultado do processo, medindo o tempo até encerrar.
    async fn eof(self) -> (anyhow::Result<()>, Duration) {
        let Self { stdin, task, .. } = self;
        drop(stdin);
        let started = std::time::Instant::now();
        let outcome = tokio::time::timeout(EVENT_TIMEOUT, task)
            .await
            .expect("edge não encerrou")
            .expect("join");
        (outcome, started.elapsed())
    }
}

fn hello(token: &str) -> Vec<u8> {
    encode_control_frame(&ControlMessage::ClientHello {
        protocol_version: PROTOCOL_VERSION,
        token: token.to_string(),
        display_name: "Ext".to_string(),
        capabilities: Vec::new(),
    })
    .expect("hello")
}

/// "Extensão" de teste: cliente do protocolo de sala com documento próprio.
struct Ext {
    ws: TestWs,
    room_id: String,
    room_key: RoomKey,
    nonces: NonceGenerator,
    doc: CollabDoc,
    peer_id: String,
    peers: Vec<collab::PeerInfo>,
}

impl Ext {
    async fn join(ws: TestWs, token: &str, room_key: &RoomKey, doc: CollabDoc) -> Self {
        Self::join_room(ws, token, ROOM_ID, room_key, doc).await
    }

    async fn join_room(
        mut ws: TestWs,
        token: &str,
        room_id: &str,
        room_key: &RoomKey,
        doc: CollabDoc,
    ) -> Self {
        ws.send(WsMsg::Binary(hello(token).into()))
            .await
            .expect("hello");
        let mut ext = Self {
            ws,
            room_id: room_id.to_string(),
            room_key: room_key.clone(),
            nonces: NonceGenerator::new().expect("nonces"),
            doc,
            peer_id: String::new(),
            peers: Vec::new(),
        };
        let (peer_id, peers) = ext
            .recv_matching(|_, d| match d {
                DecodedFrame::Control(ControlMessage::Welcome { peer_id, peers, .. }) => {
                    Some((peer_id, peers))
                }
                _ => None,
            })
            .await;
        ext.peer_id = peer_id;
        ext.peers = peers;
        ext
    }

    fn decode(&self, bytes: &[u8]) -> Option<(Option<String>, DecodedFrame)> {
        if bytes.first() == Some(&FRAME_ROUTED) {
            let (from, inner) = decode_routed_frame(bytes).ok()?;
            let decoded = decode_frame(inner, &self.room_id, Some(&self.room_key)).ok()?;
            Some((Some(from), decoded))
        } else {
            decode_frame(bytes, &self.room_id, Some(&self.room_key))
                .ok()
                .map(|d| (None, d))
        }
    }

    async fn recv_matching<T>(
        &mut self,
        mut pick: impl FnMut(Option<String>, DecodedFrame) -> Option<T>,
    ) -> T {
        let deadline = tokio::time::Instant::now() + FRAME_TIMEOUT;
        loop {
            let msg = tokio::time::timeout_at(deadline, self.ws.next())
                .await
                .expect("quadro não chegou")
                .expect("fluxo")
                .expect("ws ok");
            let WsMsg::Binary(bytes) = msg else { continue };
            if let Some((from, decoded)) = self.decode(&bytes)
                && let Some(found) = pick(from, decoded)
            {
                return found;
            }
        }
    }

    async fn send(&mut self, bytes: Vec<u8>) {
        self.ws
            .send(WsMsg::Binary(bytes.into()))
            .await
            .expect("send");
    }

    fn data_frame(&self, tag: u8, payload: &[u8]) -> Vec<u8> {
        encode_data_frame(
            tag,
            &self.room_id,
            payload,
            Some(&self.room_key),
            &self.nonces,
        )
        .expect("data frame")
    }

    async fn send_step1(&mut self) {
        let frame = self.data_frame(FRAME_SYNC_STEP1, &self.doc.encode_sync_step1());
        self.send(frame).await;
    }

    /// Espera um `SyncUpdate` e o aplica ao documento local.
    async fn apply_next_update(&mut self) -> Option<String> {
        let (from, payload) = self
            .recv_matching(|from, d| match d {
                DecodedFrame::SyncUpdate(p) => Some((from, p)),
                _ => None,
            })
            .await;
        self.doc.apply_sync_update(&payload).expect("apply");
        from
    }

    async fn wait_text(&mut self, expected: &str) {
        let deadline = tokio::time::Instant::now() + FRAME_TIMEOUT;
        while !self.doc.dbml_text().contains(expected) {
            assert!(
                tokio::time::Instant::now() < deadline,
                "texto esperado não chegou: {expected:?}; atual: {:?}",
                self.doc.dbml_text()
            );
            self.apply_next_update().await;
        }
    }
}

fn tokens() -> Value {
    json!({"host": HOST_TOKEN, "editor": EDITOR_TOKEN, "viewer": VIEWER_TOKEN})
}

/// Servidor relay em loopback com a sala `ROOM_ID` registrada.
async fn spawn_relay() -> (std::net::SocketAddr, RoomHub) {
    let hub = RoomHub::default();
    hub.register_relay_room(
        ROOM_ID.to_string(),
        RoomTokenHashes::from_plaintext(HOST_TOKEN, EDITOR_TOKEN, VIEWER_TOKEN),
    )
    .expect("registrar sala");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let app = http::create_relay_router(hub.clone(), false);
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (addr, hub)
}

// ---- configuração, eventos e comandos --------------------------------------------------------

#[test]
fn events_serialize_as_one_json_object_with_event_discriminant() {
    let line = serde_json::to_string(&EdgeEvent::Listening {
        port: 4242,
        mode: EdgeMode::DirectHost,
        host_key: None,
    })
    .expect("json");
    let value: Value = serde_json::from_str(&line).expect("parse");
    assert_eq!(value["event"], EVENT_LISTENING);
    assert_eq!(value["port"], 4242);
    assert_eq!(value["mode"], "direct-host");
    assert!(value.get("host_key").is_none());
    let line = serde_json::to_string(&EdgeEvent::Transport {
        via: TransportStatus::Connecting,
    })
    .expect("json");
    assert_eq!(
        serde_json::from_str::<Value>(&line).expect("parse")["via"],
        "connecting"
    );
}

/// Evento novo da sala direta: a extensão mostra "Tentando de novo (2/3)…" (versões antigas o
/// ignoram por ser um `event` desconhecido).
#[test]
fn direct_reconnecting_event_carries_attempt_and_max() {
    let line =
        serde_json::to_string(&EdgeEvent::DirectReconnecting { attempt: 2, max: 3 }).expect("json");
    let value: Value = serde_json::from_str(&line).expect("parse");
    assert_eq!(value["event"], "direct_reconnecting");
    assert_eq!(value["attempt"], 2);
    assert_eq!(value["max"], 3);
}

#[test]
fn commands_parse_and_reject_unknown_ones() {
    let invite: EdgeCommand =
        serde_json::from_str(r#"{"cmd":"create_direct_invite","role":"viewer"}"#).expect("invite");
    assert_eq!(
        invite,
        EdgeCommand::CreateDirectInvite {
            role: Some(PeerRole::Viewer)
        }
    );
    let accept: EdgeCommand =
        serde_json::from_str(r#"{"cmd":"accept_answer","code":"dbml-answer:x"}"#).expect("accept");
    assert!(matches!(accept, EdgeCommand::AcceptAnswer { .. }));
    assert!(serde_json::from_str::<EdgeCommand>(r#"{"cmd":"rm_rf"}"#).is_err());
}

#[test]
fn config_rejects_unknown_fields_short_tokens_and_redacts_debug() {
    let unknown = json!({"mode":"guest","edge_token":EDGE_TOKEN,"segredo_extra":1});
    assert!(serde_json::from_value::<EdgeConfig>(unknown).is_err());

    let short = json!({"mode":"direct-guest","edge_token":"curto","invite":"#room=a"});
    let config: EdgeConfig = serde_json::from_value(short).expect("parse");
    assert!(config.resolve().is_err());

    let config: EdgeConfig = serde_json::from_value(json!({
        "mode":"host","edge_token":EDGE_TOKEN,"room_key":"SEGREDO-DA-SALA","host_private_key":"SEGREDO-PRIVADO"
    }))
    .expect("parse");
    let debug = format!("{config:?}");
    assert!(!debug.contains("SEGREDO"));
    assert!(!debug.contains(EDGE_TOKEN));
}

#[tokio::test]
async fn invalid_config_emits_bad_config_error_without_echoing_secrets() {
    let (mut stdin_w, stdin_r) = tokio::io::duplex(PIPE_BYTES);
    let (stdout_w, stdout_r) = tokio::io::duplex(PIPE_BYTES);
    let task = tokio::spawn(run(BufReader::new(stdin_r), stdout_w));
    let secret = "room-key-super-secreta";
    let config = json!({"mode":"host","edge_token":EDGE_TOKEN,"room_key":secret,"room_id":ROOM_ID,"ws_url":"ws://x"});
    stdin_w
        .write_all(format!("{config}\n").as_bytes())
        .await
        .expect("config");
    let outcome = task.await.expect("join");
    assert!(outcome.is_err());
    let mut lines = BufReader::new(stdout_r).lines();
    let line = lines.next_line().await.expect("io").expect("evento");
    assert!(!line.contains(secret));
    let value: Value = serde_json::from_str(&line).expect("json");
    assert_eq!(value["event"], EVENT_ERROR);
    assert_eq!(value["code"], RTC_EDGE_ERR_BAD_CONFIG);
}

#[tokio::test]
async fn eof_before_config_fails_without_listening() {
    let (stdin_w, stdin_r) = tokio::io::duplex(PIPE_BYTES);
    let (stdout_w, _stdout_r) = tokio::io::duplex(PIPE_BYTES);
    drop(stdin_w);
    let outcome = run(BufReader::new(stdin_r), stdout_w).await;
    assert!(outcome.is_err());
}

// ---- token, loopback e encerramento -----------------------------------------------------------

fn guest_config(ws_url: &str, invite: &str) -> Value {
    json!({
        "mode": "guest",
        "edge_token": EDGE_TOKEN,
        "ws_url": ws_url,
        "invite": invite,
        "stun_servers": [],
    })
}

fn sample_invite(key: &RoomKey, host_key: Option<String>) -> String {
    InviteLink {
        base_url: "http://127.0.0.1:1".to_string(),
        room_id: ROOM_ID.to_string(),
        token: EDITOR_TOKEN.to_string(),
        key: Some(key.to_base64url()),
        relay: None,
        host_key,
        offer: None,
        offer_sig: None,
    }
    .to_url()
}

#[tokio::test]
async fn local_ws_requires_the_ephemeral_token_and_binds_only_loopback() {
    let key = RoomKey::from_bytes([7; 32]);
    let edge = Edge::start(&guest_config(
        "ws://127.0.0.1:1/x",
        &sample_invite(&key, None),
    ))
    .await;

    for url in [
        edge.url(WRONG_TOKEN),
        format!("ws://127.0.0.1:{}/", edge.port),
        format!(
            "ws://127.0.0.1:{}/?{RTC_EDGE_TOKEN_QUERY_PARAM}=",
            edge.port
        ),
    ] {
        let err = tokio_tungstenite::connect_async(url)
            .await
            .expect_err("token errado precisa ser recusado");
        assert!(
            matches!(&err, tokio_tungstenite::tungstenite::Error::Http(r) if r.status() == 401),
            "esperava HTTP 401, veio {err:?}"
        );
    }
    assert!(
        tokio_tungstenite::connect_async(edge.url(EDGE_TOKEN))
            .await
            .is_ok()
    );

    // Só loopback: o socket não atende em endereço não loopback da máquina.
    for addr in non_loopback_addrs() {
        let probe = tokio::time::timeout(
            Duration::from_millis(500),
            tokio::net::TcpStream::connect((addr, edge.port)),
        )
        .await;
        assert!(
            !matches!(probe, Ok(Ok(_))),
            "o edge não pode escutar em {addr}"
        );
    }
    let _ = edge.eof().await;
}

/// Endereços IPv4 não loopback da máquina (via socket UDP "conectado", sem tráfego).
fn non_loopback_addrs() -> Vec<std::net::IpAddr> {
    let Ok(socket) = std::net::UdpSocket::bind("0.0.0.0:0") else {
        return Vec::new();
    };
    if socket.connect("192.0.2.1:9").is_err() {
        return Vec::new();
    }
    socket
        .local_addr()
        .map(|a| a.ip())
        .into_iter()
        .filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
        .collect()
}

#[tokio::test]
async fn stdin_eof_shuts_the_edge_down_within_the_grace_period() {
    let key = RoomKey::from_bytes([8; 32]);
    let edge = Edge::start(&guest_config(
        "ws://127.0.0.1:1/x",
        &sample_invite(&key, None),
    ))
    .await;
    // Uma sessão local aberta não pode segurar o encerramento.
    let _ws = edge.connect().await;
    let (outcome, elapsed) = edge.eof().await;
    assert!(outcome.is_ok());
    assert!(
        elapsed < Duration::from_millis(RTC_SHUTDOWN_GRACE_MS + RTC_SHUTDOWN_JOIN_SLACK_MS * 2),
        "encerrou em {elapsed:?}"
    );
}

// ---- ponta a ponta -------------------------------------------------------------------------

#[tokio::test]
async fn guest_edge_upgrades_to_rtc_and_syncs_with_a_p2p_host_end_to_end() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dbml_path = dir.path().join("schema.dbml");
    let layout_path = dir.path().join("schema.dbml.layout.json");
    tokio::fs::write(&dbml_path, INITIAL_DBML).await.expect("w");
    let hub = RoomHub::default();
    let info = hub
        .start_host_room_with_options(
            "http://127.0.0.1:0",
            INITIAL_DBML,
            &SidecarLayoutSnapshot::default(),
            dbml_path.clone(),
            layout_path,
            crate::room::HostRoomOptions {
                relay: None,
                p2p: true,
                stun_servers: Vec::new(),
                host_display_name: Some("CLI Host".to_string()),
                ..crate::room::HostRoomOptions::default()
            },
        )
        .expect("host room");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let app = http::create_relay_router(hub.clone(), false);
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let invite = InviteLink::parse(&info.editor_url).expect("invite");
    let room_key = RoomKey::from_base64url(&info.key).expect("key");

    let mut edge = Edge::start(&json!({
        "mode": "guest",
        "edge_token": EDGE_TOKEN,
        "ws_url": format!("ws://{addr}/ws/room/{}", info.room_id),
        "invite": info.editor_url,
        "stun_servers": [],
    }))
    .await;
    let mut ext = Ext::join_room(
        edge.connect().await,
        &invite.token,
        &info.room_id,
        &room_key,
        CollabDoc::new_empty().expect("doc"),
    )
    .await;
    assert!(
        ext.peers
            .iter()
            .any(|p| p.role == PeerRole::Host && p.has_capability(CAP_P2P_V1)),
        "o Host P2P anuncia p2p-v1 no Welcome repassado pelo edge"
    );

    // Upgrade completo: status `rtc` e pedido de reconciliação à extensão.
    edge.wait_transport(VIA_RTC).await;
    edge.wait_event(|e| e["event"] == EVENT_RECONCILE).await;

    // A extensão reconcilia (SyncStep1) e o SyncStep2 volta pelo DataChannel.
    ext.send_step1().await;
    ext.wait_text("Table users").await;
    assert_eq!(ext.doc.dbml_text(), INITIAL_DBML);

    // Edição local atravessa edge -> RTC -> Host e chega ao disco.
    let update = ext
        .doc
        .apply_text_patch(0, 0, "// via edge\n", ORIGIN_LOCAL);
    let frame = ext.data_frame(FRAME_SYNC_UPDATE, &update);
    ext.send(frame).await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let on_disk = tokio::fs::read_to_string(&dbml_path).await.expect("read");
        if on_disk.contains("// via edge") {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "edição não chegou ao Host"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let (outcome, _) = edge.eof().await;
    assert!(outcome.is_ok());
}

#[tokio::test]
async fn host_and_guest_edges_sync_in_both_directions_over_rtc_through_a_relay() {
    let room_key = RoomKey::from_bytes([11; 32]);
    let (addr, _hub) = spawn_relay().await;
    let ws_url = format!("ws://{addr}/ws/room/{ROOM_ID}");

    let mut host_edge = Edge::start(&json!({
        "mode": "host",
        "edge_token": EDGE_TOKEN,
        "ws_url": ws_url,
        "room_id": ROOM_ID,
        "room_key": room_key.to_base64url(),
        "stun_servers": [],
    }))
    .await;
    let host_key = host_edge.host_key.clone().expect("o edge Host anuncia #h=");
    let host_doc =
        CollabDoc::from_initial(INITIAL_DBML, &SidecarLayoutSnapshot::default()).expect("doc");
    let mut host = Ext::join(host_edge.connect().await, HOST_TOKEN, &room_key, host_doc).await;

    let mut guest_edge = Edge::start(&guest_config(
        &ws_url,
        &sample_invite(&room_key, Some(host_key)),
    ))
    .await;
    let mut guest = Ext::join(
        guest_edge.connect().await,
        EDITOR_TOKEN,
        &room_key,
        CollabDoc::new_empty().expect("doc"),
    )
    .await;

    guest_edge.wait_transport(VIA_RTC).await;
    host_edge.wait_transport(VIA_RTC).await;

    // Convidado reconcilia: o SyncStep1 chega ao Host como `ROUTED(convidado)`; a resposta volta.
    guest.send_step1().await;
    let (from, step1) = host
        .recv_matching(|from, d| match d {
            DecodedFrame::SyncStep1(p) => Some((from, p)),
            _ => None,
        })
        .await;
    assert_eq!(from.as_deref(), Some(guest.peer_id.as_str()));
    let step2 = host.doc.handle_sync_step1(&step1).expect("step2");
    let reply = encode_routed_frame(&guest.peer_id, &host.data_frame(FRAME_SYNC_UPDATE, &step2))
        .expect("routed");
    host.send(reply).await;
    guest.wait_text("Table users").await;

    // Convidado -> Host.
    let update = guest
        .doc
        .apply_text_patch(0, 0, "// do convidado\n", ORIGIN_LOCAL);
    let frame = guest.data_frame(FRAME_SYNC_UPDATE, &update);
    guest.send(frame).await;
    let origin = host.apply_next_update().await;
    assert_eq!(origin.as_deref(), Some(guest.peer_id.as_str()));
    assert!(host.doc.dbml_text().contains("// do convidado"));

    // Host -> convidado (difusão do Host segue pelo DataChannel).
    let update = host
        .doc
        .apply_text_patch(0, 0, "// do host\n", ORIGIN_LOCAL);
    let frame = host.data_frame(FRAME_SYNC_UPDATE, &update);
    host.send(frame).await;
    guest.wait_text("// do host").await;

    let (a, _) = guest_edge.eof().await;
    let (b, _) = host_edge.eof().await;
    assert!(a.is_ok() && b.is_ok());
}

#[tokio::test]
async fn direct_edges_exchange_invite_and_answer_then_sync_without_any_server() {
    let room_key = RoomKey::from_bytes([13; 32]);
    let mut host_edge = Edge::start(&json!({
        "mode": "direct-host",
        "edge_token": EDGE_TOKEN,
        "room_id": ROOM_ID,
        "room_key": room_key.to_base64url(),
        "tokens": tokens(),
        "stun_servers": [],
    }))
    .await;
    assert!(host_edge.host_key.is_some());
    let host_doc =
        CollabDoc::from_initial(INITIAL_DBML, &SidecarLayoutSnapshot::default()).expect("doc");
    let mut host = Ext::join(host_edge.connect().await, HOST_TOKEN, &room_key, host_doc).await;

    host_edge
        .command(&json!({"cmd": "create_direct_invite", "role": "editor"}))
        .await;
    let invite = host_edge
        .wait_event(|e| e["event"] == "direct_invite")
        .await;
    let link = invite["link"].as_str().expect("link").to_string();
    let parsed = InviteLink::parse(&link).expect("link válido");
    assert!(parsed.offer.is_some() && parsed.offer_sig.is_some());
    assert_eq!(parsed.token, EDITOR_TOKEN);
    assert_eq!(invite["role"], "editor");

    let mut guest_edge = Edge::start(&json!({
        "mode": "direct-guest",
        "edge_token": EDGE_TOKEN,
        "invite": link,
        "stun_servers": [],
    }))
    .await;
    let answer = guest_edge
        .wait_event(|e| e["event"] == "direct_answer")
        .await;
    let code = answer["code"].as_str().expect("code").to_string();

    // A extensão do convidado conecta já: o `ClientHello` espera o link abrir.
    let guest_ws = guest_edge.connect().await;
    host_edge
        .command(&json!({"cmd": "accept_answer", "code": code}))
        .await;
    host_edge
        .wait_event(|e| e["event"] == "direct_accepted")
        .await;

    let mut guest = Ext::join(
        guest_ws,
        EDITOR_TOKEN,
        &room_key,
        CollabDoc::new_empty().expect("doc"),
    )
    .await;
    guest_edge.wait_transport(VIA_RTC).await;
    assert!(guest.peers.iter().any(|p| p.role == PeerRole::Host));

    guest.send_step1().await;
    let (_, step1) = host
        .recv_matching(|from, d| match d {
            DecodedFrame::SyncStep1(p) => Some((from, p)),
            _ => None,
        })
        .await;
    let step2 = host.doc.handle_sync_step1(&step1).expect("step2");
    let reply = encode_routed_frame(&guest.peer_id, &host.data_frame(FRAME_SYNC_UPDATE, &step2))
        .expect("routed");
    host.send(reply).await;
    guest.wait_text("Table users").await;

    let update = guest
        .doc
        .apply_text_patch(0, 0, "// direto\n", ORIGIN_LOCAL);
    let frame = guest.data_frame(FRAME_SYNC_UPDATE, &update);
    guest.send(frame).await;
    host.wait_text("// direto").await;

    // Convite de uso único: reaproveitar a mesma resposta é recusado.
    host_edge
        .command(&json!({"cmd": "accept_answer", "code": code}))
        .await;
    let err = host_edge.wait_event(|e| e["event"] == EVENT_ERROR).await;
    assert_eq!(err["code"], crate::constants::RTC_EDGE_ERR_DIRECT_FAILED);

    let (a, _) = guest_edge.eof().await;
    let (b, _) = host_edge.eof().await;
    assert!(a.is_ok() && b.is_ok());
}

#[tokio::test]
async fn guest_edge_without_p2p_host_stays_on_ws_and_still_syncs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dbml_path = dir.path().join("schema.dbml");
    tokio::fs::write(&dbml_path, INITIAL_DBML).await.expect("w");
    let hub = RoomHub::default();
    let info = hub
        .start_host_room(
            "http://127.0.0.1:0",
            INITIAL_DBML,
            &SidecarLayoutSnapshot::default(),
            dbml_path.clone(),
            dir.path().join("schema.dbml.layout.json"),
            None,
        )
        .expect("host room");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let app = http::create_relay_router(hub.clone(), false);
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let invite = InviteLink::parse(&info.editor_url).expect("invite");
    let room_key = RoomKey::from_base64url(&info.key).expect("key");

    let edge = Edge::start(&json!({
        "mode": "guest",
        "edge_token": EDGE_TOKEN,
        "ws_url": format!("ws://{addr}/ws/room/{}", info.room_id),
        "invite": info.editor_url,
        "stun_servers": [],
    }))
    .await;
    let mut ext = Ext::join_room(
        edge.connect().await,
        &invite.token,
        &info.room_id,
        &room_key,
        CollabDoc::new_empty().expect("doc"),
    )
    .await;
    ext.send_step1().await;
    ext.wait_text("Table users").await;
    let update = ext.doc.apply_text_patch(0, 0, "// via ws\n", ORIGIN_LOCAL);
    let frame = ext.data_frame(FRAME_SYNC_UPDATE, &update);
    ext.send(frame).await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        if tokio::fs::read_to_string(&dbml_path)
            .await
            .expect("read")
            .contains("// via ws")
        {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "edição não chegou");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // Sem `#h=` o edge nunca tenta o upgrade: nenhum evento `rtc`.
    assert!(
        !edge
            .backlog
            .iter()
            .any(|e| e["event"] == EVENT_TRANSPORT && e["via"] != "ws")
    );
    let (outcome, _) = edge.eof().await;
    assert!(outcome.is_ok());
}

#[tokio::test]
async fn host_edge_drops_viewer_edits_arriving_over_the_data_channel() {
    let room_key = RoomKey::from_bytes([17; 32]);
    let (addr, _hub) = spawn_relay().await;
    let ws_url = format!("ws://{addr}/ws/room/{ROOM_ID}");
    let mut host_edge = Edge::start(&json!({
        "mode": "host", "edge_token": EDGE_TOKEN, "ws_url": ws_url,
        "room_id": ROOM_ID, "room_key": room_key.to_base64url(), "stun_servers": [],
    }))
    .await;
    let host_key = host_edge.host_key.clone().expect("#h=");
    let host_doc =
        CollabDoc::from_initial(INITIAL_DBML, &SidecarLayoutSnapshot::default()).expect("doc");
    let mut host = Ext::join(host_edge.connect().await, HOST_TOKEN, &room_key, host_doc).await;

    let viewer_invite = InviteLink {
        token: VIEWER_TOKEN.to_string(),
        ..InviteLink::parse(&sample_invite(&room_key, Some(host_key))).expect("invite")
    }
    .to_url();
    let mut viewer_edge = Edge::start(&guest_config(&ws_url, &viewer_invite)).await;
    let mut viewer = Ext::join(
        viewer_edge.connect().await,
        VIEWER_TOKEN,
        &room_key,
        CollabDoc::new_empty().expect("doc"),
    )
    .await;
    viewer_edge.wait_transport(VIA_RTC).await;
    host_edge.wait_transport(VIA_RTC).await;

    // O Viewer força uma edição (0x83) e depois um SyncStep1: só o SyncStep1 pode chegar ao Host.
    let update = viewer
        .doc
        .apply_text_patch(0, 0, "// proibido\n", ORIGIN_LOCAL);
    let forbidden = viewer.data_frame(FRAME_SYNC_UPDATE, &update);
    viewer.send(forbidden).await;
    viewer.send_step1().await;
    let (from, _) = host
        .recv_matching(|from, d| match d {
            DecodedFrame::SyncUpdate(_) => panic!("edição de Viewer chegou ao Host"),
            DecodedFrame::SyncStep1(p) => Some((from, p)),
            _ => None,
        })
        .await;
    assert_eq!(from.as_deref(), Some(viewer.peer_id.as_str()));
    assert!(!host.doc.dbml_text().contains("proibido"));

    let (a, _) = viewer_edge.eof().await;
    let (b, _) = host_edge.eof().await;
    assert!(a.is_ok() && b.is_ok());
}
