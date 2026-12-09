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
        capabilities: Vec::new(),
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
            capabilities: Vec::new(),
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

// ---- Phase 3 (R1–R6): capabilities, Host-routed sync, FRAME_FORWARDED, TransportSwitched, SIGNAL ----

mod p2p_relay_r1_r6 {
    use std::net::SocketAddr;
    use std::time::Duration;

    use collab::constants::{
        CAP_P2P_V1, FRAME_ROUTED, FRAME_SIGNAL, FRAME_SYNC_UPDATE, MAX_CAPABILITIES, ORIGIN_LOCAL,
        PROTOCOL_VERSION,
    };
    use collab::{
        CollabDoc, ControlMessage, DecodedFrame, NonceGenerator, PeerAwareness, PeerRole, RoomKey,
        SignalMessage, TransportVia, decode_frame, decode_routed_frame, encode_awareness_frame,
        encode_control_frame, encode_data_frame, encode_forwarded_frame, encode_routed_frame,
        encode_signal_frame, sha256_hex,
    };
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message as WsMsg;

    use super::{ROOM, TestWs, drain_data, send, spawn_relay_server};
    use crate::room::{RoomHub, RoomTokenHashes};

    async fn connect_with_caps(
        addr: SocketAddr,
        token: &str,
        name: &str,
        capabilities: Vec<String>,
    ) -> (TestWs, ControlMessage) {
        let url = format!("ws://{addr}/ws/room/{ROOM}");
        let (mut ws, _) = tokio_tungstenite::connect_async(&url)
            .await
            .expect("ws connect");
        let hello = encode_control_frame(&ControlMessage::ClientHello {
            protocol_version: PROTOCOL_VERSION,
            token: token.to_string(),
            display_name: name.to_string(),
            capabilities,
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
        let DecodedFrame::Control(welcome @ ControlMessage::Welcome { .. }) =
            decode_frame(&bytes, ROOM, None).expect("welcome")
        else {
            panic!("expected Welcome");
        };
        (ws, welcome)
    }

    async fn spawn_p2p_relay() -> SocketAddr {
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
        spawn_relay_server(hub).await
    }

    #[tokio::test]
    async fn relay_ws_r1_capabilities_and_r2_host_origin() {
        let addr = spawn_p2p_relay().await;

        // R1: Host advertises p2p-v1 (plus duplicates/overflow to test sanitization).
        let mut host_caps = vec![CAP_P2P_V1.to_string(), CAP_P2P_V1.to_string()];
        for i in 0..MAX_CAPABILITIES {
            host_caps.push(format!("extra-{i}"));
        }
        let (mut host_ws, _) = connect_with_caps(addr, "h1", "Host", host_caps).await;

        // Guest A connects with p2p-v1 and sees Host's sanitized capabilities in Welcome.
        let (mut a_ws, a_welcome) =
            connect_with_caps(addr, "e1", "Alice", vec![CAP_P2P_V1.to_string()]).await;
        let ControlMessage::Welcome {
            peer_id: a_id,
            peers: a_seen,
            ..
        } = a_welcome
        else {
            unreachable!();
        };
        assert_eq!(a_seen.len(), 1);
        assert_eq!(a_seen[0].capabilities.len(), MAX_CAPABILITIES);
        assert!(a_seen[0].has_capability(CAP_P2P_V1));

        // Guest B (WS-only Viewer) connects with no capabilities.
        let (mut b_ws, b_welcome) = connect_with_caps(addr, "v1", "Bob", Vec::new()).await;
        let ControlMessage::Welcome { peers: b_seen, .. } = b_welcome else {
            unreachable!();
        };
        assert!(
            b_seen
                .iter()
                .any(|p| p.peer_id == a_id && p.has_capability(CAP_P2P_V1))
        );

        drain_data(&mut host_ws).await;
        drain_data(&mut a_ws).await;
        drain_data(&mut b_ws).await;

        let key = RoomKey::generate().expect("key");
        let a_nonces = NonceGenerator::new().expect("nonces");

        // R2: Editor A sends SyncUpdate -> Host gets FRAME_ROUTED(A, upd), Viewer B gets raw upd.
        let doc = CollabDoc::with_client_id(31);
        let upd = encode_data_frame(
            FRAME_SYNC_UPDATE,
            ROOM,
            &doc.apply_text_patch(0, 0, "Table orders { id int }", ORIGIN_LOCAL),
            Some(&key),
            &a_nonces,
        )
        .expect("upd");
        send(&mut a_ws, upd.clone()).await;

        let host_got = drain_data(&mut host_ws).await;
        assert_eq!(host_got.len(), 1);
        let (origin, inner) = decode_routed_frame(&host_got[0]).expect("routed to host");
        assert_eq!(origin, a_id);
        assert_eq!(inner, upd.as_slice());

        let b_got = drain_data(&mut b_ws).await;
        assert_eq!(b_got, vec![upd]);
    }

    #[tokio::test]
    async fn relay_ws_r3_forwarded_r5_transport_switched_and_r6_signal() {
        let addr = spawn_p2p_relay().await;
        let (mut host_ws, host_welcome) =
            connect_with_caps(addr, "h1", "Host", vec![CAP_P2P_V1.to_string()]).await;
        let ControlMessage::Welcome {
            peer_id: host_id, ..
        } = host_welcome
        else {
            unreachable!();
        };
        let (mut a_ws, a_welcome) =
            connect_with_caps(addr, "e1", "Alice", vec![CAP_P2P_V1.to_string()]).await;
        let ControlMessage::Welcome { peer_id: a_id, .. } = a_welcome else {
            unreachable!();
        };
        let (mut b_ws, _) = connect_with_caps(addr, "v1", "Bob", Vec::new()).await;

        drain_data(&mut host_ws).await;
        drain_data(&mut a_ws).await;
        drain_data(&mut b_ws).await;

        let key = RoomKey::generate().expect("key");
        let a_nonces = NonceGenerator::new().expect("nonces");
        let host_nonces = NonceGenerator::new().expect("nonces");
        let b_nonces = NonceGenerator::new().expect("nonces");

        let doc = CollabDoc::with_client_id(32);
        let upd = encode_data_frame(
            FRAME_SYNC_UPDATE,
            ROOM,
            &doc.apply_text_patch(0, 0, "Table items { id int }", ORIGIN_LOCAL),
            Some(&key),
            &host_nonces,
        )
        .expect("upd");

        // R5: Guest A switches to RTC -> relay suppresses data broadcasts to A, but delivers 0x85.
        let to_rtc = encode_control_frame(&ControlMessage::TransportSwitched {
            via: TransportVia::Rtc,
        })
        .expect("ctrl");
        send(&mut a_ws, to_rtc).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        send(&mut host_ws, upd.clone()).await;
        assert_eq!(
            drain_data(&mut a_ws).await,
            Vec::<Vec<u8>>::new(),
            "RTC peer must not receive relay data broadcasts"
        );
        assert_eq!(drain_data(&mut b_ws).await, vec![upd.clone()]);

        // Unicast encrypted signaling (0x85) DOES reach A even while via == rtc.
        let sig = encode_signal_frame(
            &SignalMessage::IceEnd {
                upgrade_id: "dXBncmFkZS0x".into(),
            },
            ROOM,
            &key,
            &host_nonces,
        )
        .expect("sig");
        send(
            &mut host_ws,
            encode_routed_frame(&a_id, &sig).expect("routed sig"),
        )
        .await;
        let a_sig = drain_data(&mut a_ws).await;
        assert_eq!(a_sig.len(), 1);
        let (sig_origin, sig_inner) = decode_routed_frame(&a_sig[0]).expect("routed sig");
        assert_eq!(sig_origin, host_id);
        assert_eq!(sig_inner, sig.as_slice());

        // R6: Plaintext 0x05 signaling from Viewer B is rejected by relay; encrypted 0x85 succeeds.
        let id_len = u8::try_from(host_id.len()).expect("len");
        let mut fake_routed = vec![FRAME_ROUTED, id_len];
        fake_routed.extend_from_slice(host_id.as_bytes());
        fake_routed.extend_from_slice(&[FRAME_SIGNAL, b'{', b'}']);
        send(&mut b_ws, fake_routed).await;
        assert_eq!(drain_data(&mut host_ws).await, Vec::<Vec<u8>>::new());

        let viewer_sig = encode_signal_frame(
            &SignalMessage::IceEnd {
                upgrade_id: "dXBncmFkZS0y".into(),
            },
            ROOM,
            &key,
            &b_nonces,
        )
        .expect("viewer sig");
        send(
            &mut b_ws,
            encode_routed_frame(&host_id, &viewer_sig).expect("routed viewer sig"),
        )
        .await;
        assert_eq!(drain_data(&mut host_ws).await.len(), 1);

        // R3: Host sends FRAME_FORWARDED(origin = A, awareness) -> B receives FRAME_ROUTED(A, aw).
        let aw = PeerAwareness {
            peer_id: a_id.clone(),
            display_name: "Alice".into(),
            color: "#589aed".into(),
            role: PeerRole::Editor,
            seq: 1,
            cursor: None,
            selected_table: None,
            dragging_table: None,
            viewport: None,
        };
        let aw_frame = encode_awareness_frame(&aw, ROOM, Some(&key), &a_nonces).expect("aw");
        let fwd_aw = encode_forwarded_frame(&a_id, &aw_frame).expect("fwd aw");
        send(&mut host_ws, fwd_aw.clone()).await;

        let b_aw = drain_data(&mut b_ws).await;
        assert_eq!(b_aw.len(), 1);
        let (aw_origin, aw_inner) = decode_routed_frame(&b_aw[0]).expect("routed aw");
        assert_eq!(aw_origin, a_id, "C1 anti-spoof origin preserved");
        assert_eq!(aw_inner, aw_frame.as_slice());
        assert_eq!(drain_data(&mut a_ws).await, Vec::<Vec<u8>>::new());

        // Non-Host sending FRAME_FORWARDED is dropped.
        send(&mut a_ws, fwd_aw).await;
        assert_eq!(drain_data(&mut b_ws).await, Vec::<Vec<u8>>::new());

        // R5: Guest A switches back to WS -> resumes receiving broadcasts.
        let to_ws = encode_control_frame(&ControlMessage::TransportSwitched {
            via: TransportVia::Ws,
        })
        .expect("ctrl");
        send(&mut a_ws, to_ws).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        send(&mut host_ws, upd.clone()).await;
        assert_eq!(drain_data(&mut a_ws).await, vec![upd]);
    }
}
