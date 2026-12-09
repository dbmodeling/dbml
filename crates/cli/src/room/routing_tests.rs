//! Testes de integração do envelope `FRAME_ROUTED` no relay: `SyncStep2` em unicast.

use std::net::SocketAddr;
use std::time::Duration;

use collab::constants::{FRAME_SYNC_STEP1, FRAME_SYNC_UPDATE, ORIGIN_LOCAL, PROTOCOL_VERSION};
use collab::{
    CollabDoc, ControlMessage, DecodedFrame, NonceGenerator, RoomKey, decode_frame,
    decode_routed_frame, encode_control_frame, encode_data_frame, encode_routed_frame, sha256_hex,
};
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message as WsMsg;

use crate::room::{RoomHub, RoomTokenHashes, http};

type TestWs =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

const ROOM: &str = "routing-room";
const QUIET_MS: u64 = 300;

async fn spawn_relay_server(hub: RoomHub) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let app = http::create_relay_router(hub, false);
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    addr
}

/// Conecta, autentica e devolve o socket junto com o `peer_id` recebido no `Welcome`.
async fn connect(addr: SocketAddr, token: &str, name: &str) -> (TestWs, String) {
    let url = format!("ws://{addr}/ws/room/{ROOM}");
    let (mut ws, _) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("ws connect");
    let hello = encode_control_frame(&ControlMessage::ClientHello {
        protocol_version: PROTOCOL_VERSION,
        token: token.to_string(),
        display_name: name.to_string(),
    })
    .expect("hello");
    ws.send(WsMsg::Binary(hello.into())).await.expect("send");
    let msg = tokio::time::timeout(Duration::from_secs(2), ws.next())
        .await
        .expect("welcome timeout")
        .expect("item")
        .expect("ok");
    let WsMsg::Binary(bytes) = msg else {
        panic!("expected binary welcome, got {msg:?}");
    };
    let Ok(DecodedFrame::Control(ControlMessage::Welcome { peer_id, .. })) =
        decode_frame(&bytes, ROOM, None)
    else {
        panic!("expected Welcome");
    };
    (ws, peer_id)
}

/// Lê todos os frames binários até `QUIET_MS` de silêncio, ignorando frames de controle.
async fn drain_data(ws: &mut TestWs) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    while let Ok(Some(Ok(msg))) =
        tokio::time::timeout(Duration::from_millis(QUIET_MS), ws.next()).await
    {
        if let WsMsg::Binary(bytes) = msg
            && !matches!(
                decode_frame(&bytes, ROOM, None),
                Ok(DecodedFrame::Control(_))
            )
        {
            out.push(bytes.to_vec());
        }
    }
    out
}

async fn send(ws: &mut TestWs, bytes: Vec<u8>) {
    ws.send(WsMsg::Binary(bytes.into())).await.expect("send");
}

#[tokio::test]
async fn relay_routes_sync_step2_only_to_requesting_peer_and_drops_viewer_routed_update() {
    let hub = RoomHub::new(16, None);
    hub.register_relay_room(
        ROOM.into(),
        RoomTokenHashes {
            host_hash: sha256_hex("h1"),
            editor_hash: sha256_hex("e1"),
            viewer_hash: sha256_hex("v1"),
        },
    )
    .expect("register");
    let addr = spawn_relay_server(hub).await;

    let (mut host_ws, host_id) = connect(addr, "h1", "Host").await;
    let (mut a_ws, a_id) = connect(addr, "e1", "Alice").await;
    let (mut b_ws, _b_id) = connect(addr, "v1", "Bob").await;
    drain_data(&mut host_ws).await;
    drain_data(&mut a_ws).await;
    drain_data(&mut b_ws).await;

    let key = RoomKey::generate().expect("key");
    let a_nonces = NonceGenerator::new().expect("nonces");
    let host_nonces = NonceGenerator::new().expect("nonces");
    let b_nonces = NonceGenerator::new().expect("nonces");

    // A pede o estado: o relay entrega ao Host envelopado com a ORIGEM = A.
    let a_doc = CollabDoc::with_client_id(21);
    let step1 = encode_data_frame(
        FRAME_SYNC_STEP1,
        ROOM,
        &a_doc.encode_sync_step1(),
        Some(&key),
        &a_nonces,
    )
    .expect("step1");
    send(&mut a_ws, step1.clone()).await;

    let host_got = drain_data(&mut host_ws).await;
    assert_eq!(
        host_got.len(),
        1,
        "Host deve receber exatamente o SyncStep1"
    );
    let (origin, inner) = decode_routed_frame(&host_got[0]).expect("routed step1");
    assert_eq!(origin, a_id);
    assert_eq!(inner, step1.as_slice());
    assert!(
        drain_data(&mut b_ws).await.is_empty(),
        "B não recebe SyncStep1"
    );

    // Host responde o SyncStep2 em unicast para A.
    let host_doc = CollabDoc::with_client_id(20);
    let _ = host_doc.apply_text_patch(0, 0, "Table t { id int }", ORIGIN_LOCAL);
    let DecodedFrame::SyncStep1(payload) = decode_frame(inner, ROOM, Some(&key)).expect("dec")
    else {
        panic!("expected SyncStep1");
    };
    let step2 = host_doc.handle_sync_step1(&payload).expect("step2");
    let step2_frame = encode_data_frame(FRAME_SYNC_UPDATE, ROOM, &step2, Some(&key), &host_nonces)
        .expect("step2 frame");
    send(
        &mut host_ws,
        encode_routed_frame(&a_id, &step2_frame).expect("routed"),
    )
    .await;

    let a_got = drain_data(&mut a_ws).await;
    assert_eq!(a_got.len(), 1, "A deve receber exatamente o SyncStep2");
    let (origin, inner) = decode_routed_frame(&a_got[0]).expect("routed step2");
    assert_eq!(origin, host_id, "servidor troca o destino pela origem");
    assert_eq!(inner, step2_frame.as_slice());
    assert!(
        drain_data(&mut b_ws).await.is_empty(),
        "B não recebe o SyncStep2 destinado a A"
    );

    // Viewer B tenta mutar via envelope roteado: descartado.
    let b_doc = CollabDoc::with_client_id(22);
    let hack = b_doc.apply_text_patch(0, 0, "// HACKED\n", ORIGIN_LOCAL);
    let hack_frame = encode_data_frame(FRAME_SYNC_UPDATE, ROOM, &hack, Some(&key), &b_nonces)
        .expect("hack frame");
    send(
        &mut b_ws,
        encode_routed_frame(&a_id, &hack_frame).expect("routed"),
    )
    .await;
    send(
        &mut b_ws,
        encode_routed_frame(&host_id, &hack_frame).expect("routed"),
    )
    .await;
    assert!(
        drain_data(&mut a_ws).await.is_empty(),
        "A não recebe update de Viewer"
    );
    assert!(
        drain_data(&mut host_ws).await.is_empty(),
        "Host não recebe update de Viewer"
    );

    // Destino inexistente: descartado sem afetar ninguém.
    send(
        &mut host_ws,
        encode_routed_frame("peer-999", &step2_frame).expect("routed"),
    )
    .await;
    assert_eq!(drain_data(&mut a_ws).await, Vec::<Vec<u8>>::new());
    assert_eq!(drain_data(&mut b_ws).await, Vec::<Vec<u8>>::new());
}

// ---- C1: awareness repassada pelo servidor sempre vai envelopada com a ORIGEM ----

mod awareness_origin {
    use std::sync::Arc;

    use collab::constants::FRAME_AWARENESS;
    use collab::{
        CollabDoc, NonceGenerator, PeerAwareness, PeerRole, RoomKey, decode_routed_frame,
        encode_awareness_frame,
    };
    use tokio::sync::{mpsc, oneshot};

    use crate::room::{HostPersistence, OutboundFrame, RecentFlushRing, RoomCommand, actor};

    const MAILBOX: usize = 32;
    const QUEUE: usize = 32;
    const AW_ROOM: &str = "aw-room";

    async fn join(
        tx: &mpsc::Sender<RoomCommand>,
        role: PeerRole,
        name: &str,
    ) -> (String, mpsc::Receiver<OutboundFrame>) {
        let (writer, writer_rx) = mpsc::channel(QUEUE);
        let (reply, reply_rx) = oneshot::channel();
        tx.send(RoomCommand::JoinPeer {
            role,
            display_name: name.to_string(),
            writer,
            reply,
        })
        .await
        .expect("join");
        let joined = reply_rx.await.expect("reply").expect("ok");
        (joined.peer_info.peer_id, writer_rx)
    }

    async fn barrier(tx: &mpsc::Sender<RoomCommand>) {
        let (reply, reply_rx) = oneshot::channel();
        tx.send(RoomCommand::Snapshot { reply })
            .await
            .expect("snapshot");
        let _ = reply_rx.await;
    }

    fn binaries(rx: &mut mpsc::Receiver<OutboundFrame>) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        while let Ok(frame) = rx.try_recv() {
            if let OutboundFrame::Binary(bytes) = frame {
                out.push(bytes);
            }
        }
        out
    }

    fn awareness(key: &RoomKey, nonces: &NonceGenerator, peer_id: &str) -> Vec<u8> {
        let aw = PeerAwareness {
            peer_id: peer_id.to_string(),
            display_name: "Alice".into(),
            color: "#589aed".into(),
            role: PeerRole::Editor,
            seq: 1,
            cursor: None,
            selected_table: None,
            dragging_table: None,
            viewport: None,
        };
        encode_awareness_frame(&aw, AW_ROOM, Some(key), nonces).expect("awareness")
    }

    /// Só envelopes `FRAME_ROUTED` cujo interno é awareness (ignora controle `PeerJoined` etc.).
    fn routed_awareness(frames: &[Vec<u8>]) -> Vec<(String, Vec<u8>)> {
        frames
            .iter()
            .filter_map(|f| decode_routed_frame(f).ok())
            .filter(|(_, inner)| {
                inner[0] & !collab::constants::FRAME_ENCRYPTED_FLAG == FRAME_AWARENESS
            })
            .map(|(id, inner)| (id, inner.to_vec()))
            .collect()
    }

    fn raw_awareness_count(frames: &[Vec<u8>]) -> usize {
        frames
            .iter()
            .filter(|f| f[0] & !collab::constants::FRAME_ENCRYPTED_FLAG == FRAME_AWARENESS)
            .count()
    }

    #[tokio::test]
    async fn relay_wraps_broadcast_awareness_with_sender_origin() {
        let (tx, rx) = mpsc::channel(MAILBOX);
        tokio::spawn(actor::run_relay_room_actor(AW_ROOM.to_string(), rx));
        let (a_id, _a_rx) = join(&tx, PeerRole::Editor, "Alice").await;
        let (_b_id, mut b_rx) = join(&tx, PeerRole::Viewer, "Bob").await;
        barrier(&tx).await;
        binaries(&mut b_rx);

        let key = RoomKey::generate().expect("key");
        let nonces = NonceGenerator::new().expect("nonces");
        // O relay não decifra: mesmo com `peer_id` forjado no payload, a origem é o remetente.
        let frame = awareness(&key, &nonces, "peer-forjado");
        tx.send(RoomCommand::InboundFrame {
            peer_id: a_id.clone(),
            bytes: frame.clone(),
        })
        .await
        .expect("send");
        barrier(&tx).await;

        let got = binaries(&mut b_rx);
        assert_eq!(raw_awareness_count(&got), 0, "nunca awareness crua");
        assert_eq!(routed_awareness(&got), vec![(a_id, frame)]);
    }

    #[tokio::test]
    async fn host_embedded_wraps_awareness_with_origin_and_drops_spoofed_peer_id() {
        let dir = tempfile::tempdir().expect("tempdir");
        let persistence = HostPersistence {
            dbml_path: dir.path().join("s.dbml"),
            layout_path: dir.path().join("s.dbml.layout.json"),
            recent_hashes: Arc::new(RecentFlushRing::default()),
        };
        let key = RoomKey::generate().expect("key");
        let (tx, rx) = mpsc::channel(MAILBOX);
        tokio::spawn(actor::run_host_room_actor(
            AW_ROOM.to_string(),
            CollabDoc::new_empty().expect("doc"),
            key.clone(),
            NonceGenerator::new().expect("nonces"),
            persistence,
            rx,
        ));
        let (a_id, _a_rx) = join(&tx, PeerRole::Editor, "Alice").await;
        let (_b_id, mut b_rx) = join(&tx, PeerRole::Viewer, "Bob").await;
        barrier(&tx).await;
        binaries(&mut b_rx);

        let nonces = NonceGenerator::new().expect("nonces");
        let genuine = awareness(&key, &nonces, &a_id);
        let spoofed = awareness(&key, &nonces, "peer-forjado");
        for bytes in [spoofed, genuine.clone()] {
            tx.send(RoomCommand::InboundFrame {
                peer_id: a_id.clone(),
                bytes,
            })
            .await
            .expect("send");
        }
        barrier(&tx).await;

        let got = binaries(&mut b_rx);
        assert_eq!(raw_awareness_count(&got), 0, "nunca awareness crua");
        assert_eq!(routed_awareness(&got), vec![(a_id, genuine)]);
    }

    /// C3: `DELETE /api/relay/rooms/{id}` entrega `CloseRoom` ao actor do relay, que avisa todos
    /// com `RoomClosed`, fecha com `4410` e encerra (mailbox fechado).
    #[tokio::test]
    async fn relay_close_room_notifies_peers_closes_4410_and_stops_actor() {
        use collab::constants::WS_CLOSE_ROOM_CLOSED;
        use collab::{ControlMessage, DecodedFrame, decode_frame};

        let (tx, rx) = mpsc::channel(MAILBOX);
        let actor = tokio::spawn(actor::run_relay_room_actor(AW_ROOM.to_string(), rx));
        let (_a_id, mut a_rx) = join(&tx, PeerRole::Editor, "Alice").await;
        barrier(&tx).await;
        binaries(&mut a_rx);

        tx.send(RoomCommand::CloseRoom {
            reason: "fim".into(),
        })
        .await
        .expect("close");
        actor.await.expect("actor termina");

        let mut saw_closed_msg = false;
        let mut close_code = None;
        while let Ok(frame) = a_rx.try_recv() {
            match frame {
                OutboundFrame::Binary(bytes) => {
                    saw_closed_msg |= matches!(
                        decode_frame(&bytes, AW_ROOM, None),
                        Ok(DecodedFrame::Control(ControlMessage::RoomClosed { .. }))
                    );
                }
                OutboundFrame::Close { code, .. } => close_code = Some(code),
            }
        }
        assert!(saw_closed_msg, "RoomClosed antes do close");
        assert_eq!(close_code, Some(WS_CLOSE_ROOM_CLOSED));
        assert!(tx.is_closed(), "actor encerrado");
    }
}
