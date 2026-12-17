use std::net::SocketAddr;
use std::time::Duration;

use collab::constants::{
    CAP_P2P_V1, FRAME_AWARENESS, FRAME_SYNC_UPDATE, HOST_PEER_ID, ORIGIN_LOCAL, PROTOCOL_VERSION,
};
use collab::hub::{DeliveryChannel, FrameReliability, OutboundFrame as HubOutbound, PeerSink};
use collab::signal::{HostPublicKey, decode_signal_frame, encode_signal_frame};
use collab::upgrade::GuestUpgradeConfig;
use collab::{
    ControlMessage, DecodedFrame, InviteLink, NonceGenerator, PeerAwareness, PeerCursor, PeerRole,
    RoomKey, SidecarLayoutSnapshot, decode_frame, decode_routed_frame, encode_awareness_frame,
    encode_control_frame, encode_data_frame, encode_routed_frame,
};
use collab_rtc::{GuestRtcConfig, GuestRtcEvent, RtcGuestConnector, RtcWriter};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message as WsMsg;

use crate::room::tests::{TestWs, hydrate_peer, spawn_relay_server};
use crate::room::{HostRoomOptions, RoomHub};

const RTC_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const RTC_EVENT_TIMEOUT: Duration = Duration::from_secs(5);
const DISK_FLUSH_WAIT: Duration = Duration::from_millis(700);

async fn connect_and_hello_with_caps(
    addr: SocketAddr,
    room_id: &str,
    token: &str,
    name: &str,
    capabilities: Vec<String>,
) -> (TestWs, ControlMessage) {
    let url = format!("ws://{addr}/ws/room/{room_id}");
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

struct ConnectedGuestRtc {
    handle: collab_rtc::GuestRtcHandle,
    events_rx: mpsc::Receiver<GuestRtcEvent>,
    task: tokio::task::JoinHandle<()>,
    writer: RtcWriter,
}

impl ConnectedGuestRtc {
    async fn shutdown(self) {
        self.handle.trigger_shutdown();
        drop(self.writer);
        let _ = tokio::time::timeout(Duration::from_secs(2), self.task).await;
    }
}

/// Runs the full loopback WS + UDP WebRTC upgrade handshake for a guest until both
/// `"sync"` and `"presence"` `DataChannel`s are open.
async fn upgrade_guest_over_ws(
    ws: &mut TestWs,
    room_id: &str,
    room_key: &RoomKey,
    nonces: &NonceGenerator,
    guest_peer_id: &str,
    host_pk: HostPublicKey,
) -> ConnectedGuestRtc {
    let upgrade_cfg = GuestUpgradeConfig {
        room_id: room_id.to_string(),
        has_room_key: true,
        host_public_key: Some(host_pk),
        allow_p2p: true,
    };
    let rtc_cfg = GuestRtcConfig::new(upgrade_cfg)
        .with_stun_servers(Vec::new())
        .with_loopback_candidates(true);
    let connector = RtcGuestConnector::start(rtc_cfg);
    let (handle, mut events_rx, task) = connector.split();
    handle
        .welcome(
            guest_peer_id.to_string(),
            Some(HOST_PEER_ID.to_string()),
            true,
        )
        .await
        .expect("welcome rtc");

    let deadline = tokio::time::Instant::now() + RTC_HANDSHAKE_TIMEOUT;
    let writer = loop {
        tokio::select! {
            () = tokio::time::sleep_until(deadline) => {
                panic!("timed out waiting for guest {guest_peer_id} RTC DataChannel upgrade");
            }
            ev = events_rx.recv() => {
                let ev = ev.expect("guest rtc event stream closed before Connected");
                match ev {
                    GuestRtcEvent::SendSignal { target_peer_id, message } => {
                        let sig = encode_signal_frame(&message, room_id, room_key, nonces)
                            .expect("encode signal");
                        let routed = encode_routed_frame(&target_peer_id, &sig)
                            .expect("route signal");
                        ws.send(WsMsg::Binary(routed.into())).await.expect("send signal ws");
                    }
                    GuestRtcEvent::SendControl(ctrl) => {
                        let frame = encode_control_frame(&ctrl).expect("encode ctrl");
                        ws.send(WsMsg::Binary(frame.into())).await.expect("send ctrl ws");
                    }
                    GuestRtcEvent::Connected { writer, .. } => {
                        break writer;
                    }
                    GuestRtcEvent::StateChanged(_)
                    | GuestRtcEvent::SendRtcSyncStep1
                    | GuestRtcEvent::SendWsSyncStep1
                    | GuestRtcEvent::InboundFrame { .. }
                    | GuestRtcEvent::Disconnected { .. } => {}
                }
            }
            ws_msg = ws.next() => {
                let Some(Ok(WsMsg::Binary(bytes))) = ws_msg else {
                    continue;
                };
                if let Ok((from_peer, inner)) = decode_routed_frame(&bytes)
                    && let Ok(sig) = decode_signal_frame(inner, room_id, room_key)
                {
                    handle.send_signal(from_peer, sig).await.expect("deliver signal");
                }
            }
        }
    };

    ConnectedGuestRtc {
        handle,
        events_rx,
        task,
        writer,
    }
}

#[tokio::test]
async fn host_room_without_p2p_omits_host_key_and_p2p_capability() {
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
            dbml_path,
            layout_path,
            None,
        )
        .expect("start host room");

    // D15 regression check: no p2p flag, no host_key, no #h= in invite URLs.
    assert!(!info.p2p);
    assert!(info.host_key.is_none());
    assert!(!info.editor_url.contains("&h="));
    assert!(!info.viewer_url.contains("&h="));

    let editor_link = InviteLink::parse(&info.editor_url).expect("editor link");
    let viewer_link = InviteLink::parse(&info.viewer_url).expect("viewer link");
    assert!(editor_link.host_key.is_none());
    assert!(viewer_link.host_key.is_none());

    let addr = spawn_relay_server(hub.clone()).await;
    let (_ws, welcome) = connect_and_hello_with_caps(
        addr,
        &info.room_id,
        &editor_link.token,
        "Alice",
        vec![CAP_P2P_V1.to_string()],
    )
    .await;

    let ControlMessage::Welcome { peers, .. } = welcome else {
        panic!("expected Welcome");
    };
    assert!(
        !peers
            .iter()
            .any(|p| p.role == PeerRole::Host && p.capabilities.iter().any(|c| c == CAP_P2P_V1)),
        "non-P2P Host MUST NOT advertise {CAP_P2P_V1}, got peers={peers:?}"
    );

    hub.stop_room(&info.room_id, "test done");
}

async fn recv_rtc_sync_update(
    events_rx: &mut mpsc::Receiver<GuestRtcEvent>,
    room_id: &str,
    room_key: &RoomKey,
) -> Vec<u8> {
    let deadline = tokio::time::Instant::now() + RTC_EVENT_TIMEOUT;
    loop {
        let ev = tokio::time::timeout_at(deadline, events_rx.recv())
            .await
            .expect("rtc sync timeout")
            .expect("rtc event stream");
        if let GuestRtcEvent::InboundFrame { bytes } = ev
            && let Ok(DecodedFrame::SyncUpdate(update)) =
                decode_frame(&bytes, room_id, Some(room_key))
        {
            return update;
        }
    }
}

async fn recv_rtc_awareness(
    events_rx: &mut mpsc::Receiver<GuestRtcEvent>,
    expected_origin: &str,
    room_id: &str,
    room_key: &RoomKey,
) -> PeerAwareness {
    let deadline = tokio::time::Instant::now() + RTC_EVENT_TIMEOUT;
    loop {
        let ev = tokio::time::timeout_at(deadline, events_rx.recv())
            .await
            .expect("rtc awareness timeout")
            .expect("rtc event stream");
        if let GuestRtcEvent::InboundFrame { bytes } = ev
            && let Ok((origin, inner)) = decode_routed_frame(&bytes)
            && origin == expected_origin
            && let Ok(DecodedFrame::Awareness(got)) = decode_frame(inner, room_id, Some(room_key))
        {
            return got;
        }
    }
}

async fn recv_ws_fallback_step1(ws: &mut TestWs, room_id: &str, room_key: &RoomKey) -> Vec<u8> {
    let deadline = tokio::time::Instant::now() + RTC_EVENT_TIMEOUT;
    loop {
        let msg = tokio::time::timeout_at(deadline, ws.next())
            .await
            .expect("fallback SyncStep1 timeout on WS")
            .expect("ws item")
            .expect("ws ok");
        if let WsMsg::Binary(bytes) = msg
            && let Ok(DecodedFrame::SyncStep1(host_sv)) =
                decode_frame(&bytes, room_id, Some(room_key))
        {
            return host_sv;
        }
    }
}

fn send_rtc_binary(writer: &mut RtcWriter, bytes: Vec<u8>, reliability: FrameReliability) {
    writer
        .try_send(HubOutbound::Binary {
            bytes,
            reliability,
            channel: DeliveryChannel::Data,
        })
        .expect("send over rtc");
}

struct P2pTestFixture {
    _dir: tempfile::TempDir,
    dbml_path: std::path::PathBuf,
    hub: RoomHub,
    room_id: String,
    room_key: RoomKey,
    host_pk: HostPublicKey,
    addr: SocketAddr,
    editor_token: String,
    viewer_token: String,
}

async fn setup_p2p_host_room(initial: &str) -> P2pTestFixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let dbml_path = dir.path().join("schema.dbml");
    let layout_path = dir.path().join("schema.dbml.layout.json");
    tokio::fs::write(&dbml_path, initial).await.expect("write");

    let hub = RoomHub::default();
    let info = hub
        .start_host_room_with_options(
            "http://127.0.0.1:0",
            initial,
            &SidecarLayoutSnapshot::default(),
            dbml_path.clone(),
            layout_path,
            HostRoomOptions {
                relay: None,
                p2p: true,
                stun_servers: Vec::new(),
                host_display_name: Some("CLI Host".to_string()),
                ..HostRoomOptions::default()
            },
        )
        .expect("start p2p host room");

    assert!(info.p2p);
    let host_key_b64 = info.host_key.as_ref().expect("host_key in info");
    let host_pk = HostPublicKey::from_base64url(host_key_b64).expect("valid P-256 #h=");
    let editor_link = InviteLink::parse(&info.editor_url).expect("editor link");
    let viewer_link = InviteLink::parse(&info.viewer_url).expect("viewer link");
    assert_eq!(editor_link.host_key.as_deref(), Some(host_key_b64.as_str()));
    assert_eq!(viewer_link.host_key.as_deref(), Some(host_key_b64.as_str()));

    let room_key = RoomKey::from_base64url(&info.key).expect("room key");
    let addr = spawn_relay_server(hub.clone()).await;
    P2pTestFixture {
        _dir: dir,
        dbml_path,
        hub,
        room_id: info.room_id,
        room_key,
        host_pk,
        addr,
        editor_token: editor_link.token,
        viewer_token: viewer_link.token,
    }
}

struct UpgradedGuest {
    ws: TestWs,
    peer_id: String,
    nonces: NonceGenerator,
    doc: collab::CollabDoc,
    rtc: ConnectedGuestRtc,
}

async fn connect_and_upgrade_guest(
    fx: &P2pTestFixture,
    token: &str,
    name: &str,
    expected_role: PeerRole,
) -> UpgradedGuest {
    let (mut ws, welcome) = connect_and_hello_with_caps(
        fx.addr,
        &fx.room_id,
        token,
        name,
        vec![CAP_P2P_V1.to_string()],
    )
    .await;
    let ControlMessage::Welcome {
        peer_id,
        role,
        peers,
        ..
    } = welcome
    else {
        panic!("expected Welcome for {name}");
    };
    assert_eq!(role, expected_role);
    assert!(
        peers.iter().any(|p| p.peer_id == HOST_PEER_ID
            && p.role == PeerRole::Host
            && p.capabilities.iter().any(|c| c == CAP_P2P_V1)),
        "P2P Host MUST advertise {CAP_P2P_V1} in Welcome"
    );
    let nonces = NonceGenerator::new().expect("nonces");
    let doc = hydrate_peer(&mut ws, &fx.room_id, &fx.room_key, &nonces).await;
    let rtc = upgrade_guest_over_ws(
        &mut ws,
        &fx.room_id,
        &fx.room_key,
        &nonces,
        &peer_id,
        fx.host_pk.clone(),
    )
    .await;
    UpgradedGuest {
        ws,
        peer_id,
        nonces,
        doc,
        rtc,
    }
}

#[tokio::test]
async fn host_room_with_p2p_upgrades_syncs_over_dc_blocks_viewer_and_falls_back_to_ws() {
    let initial = "Table users {\n  id int [pk]\n}\n";
    let fx = setup_p2p_host_room(initial).await;

    let mut editor =
        connect_and_upgrade_guest(&fx, &fx.editor_token, "Alice", PeerRole::Editor).await;
    let mut viewer =
        connect_and_upgrade_guest(&fx, &fx.viewer_token, "Bob", PeerRole::Viewer).await;
    tokio::time::sleep(Duration::from_millis(100)).await;

    // 1. Editor sends a SyncUpdate over DataChannel -> Viewer receives it over DataChannel.
    let rtc_edit = editor
        .doc
        .apply_text_patch(0, 0, "// Via RTC\n", ORIGIN_LOCAL);
    let rtc_edit_frame = encode_data_frame(
        FRAME_SYNC_UPDATE,
        &fx.room_id,
        &rtc_edit,
        Some(&fx.room_key),
        &editor.nonces,
    )
    .expect("encode rtc edit");
    send_rtc_binary(
        &mut editor.rtc.writer,
        rtc_edit_frame,
        FrameReliability::Reliable,
    );
    let update = recv_rtc_sync_update(&mut viewer.rtc.events_rx, &fx.room_id, &fx.room_key).await;
    viewer.doc.apply_sync_update(&update).expect("apply update");
    assert_eq!(viewer.doc.dbml_text(), format!("// Via RTC\n{initial}"));

    // 2. Editor sends Awareness over "presence" DataChannel -> Viewer receives it over DataChannel.
    let awareness = PeerAwareness {
        peer_id: editor.peer_id.clone(),
        display_name: "Alice".to_string(),
        color: "#589aed".to_string(),
        role: PeerRole::Editor,
        seq: 1,
        cursor: Some(PeerCursor { x: 42.0, y: 84.0 }),
        selected_table: None,
        dragging_table: None,
        viewport: None,
    };
    let aw_frame =
        encode_awareness_frame(&awareness, &fx.room_id, Some(&fx.room_key), &editor.nonces)
            .expect("encode awareness");
    assert_eq!(aw_frame[0] & 0x7f, FRAME_AWARENESS);
    send_rtc_binary(
        &mut editor.rtc.writer,
        aw_frame,
        FrameReliability::Unreliable,
    );
    let got_aw = recv_rtc_awareness(
        &mut viewer.rtc.events_rx,
        &editor.peer_id,
        &fx.room_id,
        &fx.room_key,
    )
    .await;
    assert_eq!(got_aw.cursor, Some(PeerCursor { x: 42.0, y: 84.0 }));

    // 3. Viewer attempts to send 0x83 SyncUpdate over RTC -> MUST be rejected by Host.
    let bad_edit = viewer
        .doc
        .apply_text_patch(0, 0, "// VIEWER HACK\n", ORIGIN_LOCAL);
    let bad_frame = encode_data_frame(
        FRAME_SYNC_UPDATE,
        &fx.room_id,
        &bad_edit,
        Some(&fx.room_key),
        &viewer.nonces,
    )
    .expect("encode viewer bad edit");
    let _ = viewer.rtc.writer.try_send(HubOutbound::Binary {
        bytes: bad_frame,
        reliability: FrameReliability::Reliable,
        channel: DeliveryChannel::Data,
    });
    tokio::time::sleep(DISK_FLUSH_WAIT).await;
    let on_disk = tokio::fs::read_to_string(&fx.dbml_path)
        .await
        .expect("read");
    assert_eq!(on_disk, format!("// Via RTC\n{initial}"));
    assert!(!on_disk.contains("VIEWER HACK"));

    // 4. Abruptly drop Editor's DataChannel -> Host detaches RTC & sends convergent SyncStep1 over WS.
    editor.rtc.shutdown().await;
    let host_sv = recv_ws_fallback_step1(&mut editor.ws, &fx.room_id, &fx.room_key).await;
    let _ = editor
        .doc
        .apply_text_patch(0, 0, "// After WS Fallback\n", ORIGIN_LOCAL);
    let step2 = editor.doc.handle_sync_step1(&host_sv).expect("step2");
    let step2_frame = encode_data_frame(
        FRAME_SYNC_UPDATE,
        &fx.room_id,
        &step2,
        Some(&fx.room_key),
        &editor.nonces,
    )
    .expect("encode step2");
    editor
        .ws
        .send(WsMsg::Binary(step2_frame.into()))
        .await
        .expect("send step2 over ws");

    tokio::time::sleep(DISK_FLUSH_WAIT).await;
    let final_on_disk = tokio::fs::read_to_string(&fx.dbml_path)
        .await
        .expect("read");
    assert_eq!(
        final_on_disk,
        format!("// After WS Fallback\n// Via RTC\n{initial}")
    );

    viewer.rtc.shutdown().await;
    fx.hub.stop_room(&fx.room_id, "test done");
}
