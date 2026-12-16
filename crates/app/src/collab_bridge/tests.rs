use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};

use collab::constants::{
    MAX_WS_PER_IP, WS_CLOSE_ROOM_CLOSED, WS_CLOSE_ROOM_FULL, WS_CLOSE_UNAUTHORIZED,
};
use collab::hub::RateWindow;
use collab::{CollabDoc, PeerAwareness, PeerInfo, PeerRole, SidecarLayoutSnapshot, TablePos};

use super::client::{SessionEnd, accept_awareness, backoff_delay, close_end, room_ws_url};
use super::host::{IpSlot, IpSlots, bind_and_invite_host};
use super::relay::relay_http_origin;
use super::sync::{apply_local_edit, minimal_patch, rebase_range};
use super::{
    CollabBridge, CollabEvent, CollabHostMode, DisconnectReason, EventSink, GuestP2pOptions,
    HostP2pOptions, RemotePeerView, TransportStatus,
};
use crate::constants::{
    COLLAB_BIND_ANY, COLLAB_BIND_LOOPBACK, COLLAB_EVENT_QUEUE_CAP, COLLAB_LOOPBACK_HOST,
    COLLAB_RECONNECT_BASE_MS, COLLAB_RECONNECT_MAX_MS,
};

#[test]
fn minimal_patch_handles_utf8_and_noop() {
    assert_eq!(minimal_patch("Table a {}", "Table a {}"), None);
    assert_eq!(
        minimal_patch("Table café {}", "Table café_v2 {}"),
        Some((11, 11, "_v2"))
    );
    assert_eq!(
        minimal_patch("Table usuários {}", "Table users {}"),
        Some((8, 14, "er"))
    );
}

#[test]
fn rebase_range_preserves_remote_prefix_insertion() {
    let base = "Table users {\n  id int\n}";
    let current = "// remoto\nTable users {\n  id int\n}";
    let (s, e) = rebase_range(base, current, 6, 11).unwrap();
    assert_eq!(&current[s..e], "users");
}

#[test]
fn apply_local_edit_rebases_over_concurrent_remote_edit() {
    let base = "Table a {}\nTable b {}";
    let doc = CollabDoc::from_initial(base, &SidecarLayoutSnapshot::default()).unwrap();
    // Edição remota no início do arquivo antes da edição local chegar
    let _ = doc.apply_text_patch(0, 0, "// remoto\n", collab::constants::ORIGIN_REMOTE);
    // Edição local baseada em `base`: renomeia `b` para `orders`
    let next = "Table a {}\nTable orders {}";
    let update = apply_local_edit(&doc, base, next);
    assert!(update.is_some());
    assert_eq!(doc.dbml_text(), "// remoto\nTable a {}\nTable orders {}");
}

#[test]
fn relay_http_origin_converts_ws_schemes_and_strips_suffix() {
    assert_eq!(
        relay_http_origin("wss://relay.example.com/ws/room/"),
        "https://relay.example.com"
    );
    assert_eq!(
        relay_http_origin("ws://127.0.0.1:4000/ws/room"),
        "http://127.0.0.1:4000"
    );
    assert_eq!(
        relay_http_origin("https://relay.example.com/"),
        "https://relay.example.com"
    );
}

#[test]
fn room_ws_url_handles_relay_suffix_and_base_url() {
    assert_eq!(
        room_ws_url("r1", Some("wss://relay.example.com/ws/room"), ""),
        "wss://relay.example.com/ws/room/r1"
    );
    assert_eq!(
        room_ws_url("r1", Some("https://relay.example.com/"), ""),
        "wss://relay.example.com/ws/room/r1"
    );
    assert_eq!(
        room_ws_url("r1", None, "http://192.168.0.2:3000/"),
        "ws://192.168.0.2:3000/ws/room/r1"
    );
}

#[test]
fn close_end_and_backoff_classify_terminal_codes() {
    assert_eq!(
        close_end(Some(WS_CLOSE_ROOM_CLOSED)),
        SessionEnd::RoomClosed
    );
    assert_eq!(
        close_end(Some(WS_CLOSE_UNAUTHORIZED)),
        SessionEnd::Terminal(DisconnectReason::Unauthorized)
    );
    assert_eq!(
        close_end(Some(WS_CLOSE_ROOM_FULL)),
        SessionEnd::Terminal(DisconnectReason::RoomFull)
    );
    assert_eq!(close_end(Some(1006)), SessionEnd::Lost);
    assert_eq!(close_end(None), SessionEnd::Lost);

    assert_eq!(
        backoff_delay(0),
        Duration::from_millis(COLLAB_RECONNECT_BASE_MS)
    );
    assert_eq!(
        backoff_delay(1),
        Duration::from_millis(COLLAB_RECONNECT_BASE_MS * 2)
    );
    assert_eq!(
        backoff_delay(30),
        Duration::from_millis(COLLAB_RECONNECT_MAX_MS)
    );
}

#[test]
fn accept_awareness_requires_matching_origin_known_peer_and_increasing_seq() {
    let peer = PeerInfo {
        peer_id: "p1".into(),
        display_name: "Ana".into(),
        role: PeerRole::Editor,
        color: "#60a5fa".into(),
        capabilities: Vec::new(),
    };
    let mut peers = HashMap::from([(
        "p1".into(),
        RemotePeerView {
            info: peer,
            awareness: None,
            direct_link: false,
        },
    )]);
    let aw = |peer_id: &str, seq: u64| PeerAwareness {
        peer_id: peer_id.into(),
        display_name: "Ana".into(),
        color: "#60a5fa".into(),
        role: PeerRole::Editor,
        seq,
        cursor: None,
        selected_table: None,
        dragging_table: None,
        viewport: None,
    };

    assert!(!accept_awareness(&mut peers, None, aw("p1", 1)));
    assert!(!accept_awareness(&mut peers, Some("p2"), aw("p1", 1)));
    assert!(!accept_awareness(&mut peers, Some("p2"), aw("p2", 1)));
    assert!(accept_awareness(&mut peers, Some("p1"), aw("p1", 1)));
    assert!(!accept_awareness(&mut peers, Some("p1"), aw("p1", 1)));
    assert!(accept_awareness(&mut peers, Some("p1"), aw("p1", 2)));
}

#[test]
fn bind_and_invite_host_respects_mode_and_lan_fallback() {
    let lan = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10));
    assert_eq!(
        bind_and_invite_host(CollabHostMode::LocalLan, Some(lan)),
        (COLLAB_BIND_ANY, "192.168.1.10".to_string())
    );
    assert_eq!(
        bind_and_invite_host(CollabHostMode::Localhost, Some(lan)),
        (COLLAB_BIND_LOOPBACK, COLLAB_LOOPBACK_HOST.to_string())
    );
    assert_eq!(
        bind_and_invite_host(CollabHostMode::LocalLan, None),
        (COLLAB_BIND_LOOPBACK, COLLAB_LOOPBACK_HOST.to_string())
    );
}

#[test]
fn rate_window_and_ip_slots_enforce_limits() {
    let t0 = Instant::now();
    let mut w = RateWindow::new(2, t0);
    assert!(w.allow(t0));
    assert!(w.allow(t0));
    assert!(!w.allow(t0));
    assert!(w.allow(t0 + Duration::from_secs(2)));

    let slots = IpSlots::default();
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let mut guards = Vec::new();
    for _ in 0..MAX_WS_PER_IP {
        guards.push(IpSlot::acquire(&slots, ip).expect("slot disponível"));
    }
    assert!(IpSlot::acquire(&slots, ip).is_none());
    drop(guards.pop());
    assert!(IpSlot::acquire(&slots, ip).is_some());
}

#[test]
fn event_sink_coalesces_state_and_caps_discrete_events() {
    let sink = EventSink::default();
    for _ in 0..(COLLAB_EVENT_QUEUE_CAP + 20) {
        sink.emit(CollabEvent::HostDisconnected);
    }
    sink.emit(CollabEvent::RemoteDbml {
        text: "v1".into(),
        acked_seq: 1,
    });
    sink.emit(CollabEvent::RemoteDbml {
        text: "v2".into(),
        acked_seq: 2,
    });
    let events = sink.drain();
    assert_eq!(events.len(), COLLAB_EVENT_QUEUE_CAP + 1);
    match events.last() {
        Some(CollabEvent::RemoteDbml { text, acked_seq }) => {
            assert_eq!(text, "v2");
            assert_eq!(*acked_seq, 2);
        }
        other => panic!("esperava último RemoteDbml coalescido, veio {other:?}"),
    }
}

fn wait_until<T>(timeout_ms: u64, mut poll: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        if let Some(val) = poll() {
            return val;
        }
        assert!(Instant::now() < deadline, "timeout esperando evento collab");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn local_host_and_guests_sync_e2ee_enforce_viewer_and_close_cleanly() {
    let initial_dbml = "Table users {\n  id int [pk]\n}";
    let mut initial_layout = SidecarLayoutSnapshot::default();
    initial_layout
        .tables
        .insert("users".into(), TablePos { x: 40.0, y: 80.0 });

    let mut host = CollabBridge::new();
    host.start_local_host(
        initial_dbml,
        &initial_layout,
        CollabHostMode::Localhost,
        "Host",
    )
    .expect("iniciar host local");

    let (editor_url, viewer_url) = wait_until(3000, || {
        for ev in host.poll_events() {
            if let CollabEvent::Connected {
                editor_url: Some(e),
                viewer_url: Some(v),
                ..
            } = ev
            {
                return Some((e, v));
            }
        }
        None
    });

    // Convidado Editor hidrata com o documento do Host
    let mut editor = CollabBridge::new();
    editor
        .join_link(&editor_url, "Ana")
        .expect("entrar como Editor");
    let hydrated_text = wait_until(3000, || {
        editor.poll_events().into_iter().find_map(|ev| match ev {
            CollabEvent::RemoteDbml { text, .. } => Some(text),
            _ => None,
        })
    });
    assert_eq!(hydrated_text, initial_dbml);
    assert!(editor.can_publish());

    // Convidado Viewer hidrata mas permanece somente leitura
    let mut viewer = CollabBridge::new();
    viewer
        .join_link(&viewer_url, "Bia")
        .expect("entrar como Viewer");
    let viewer_text = wait_until(3000, || {
        viewer.poll_events().into_iter().find_map(|ev| match ev {
            CollabEvent::RemoteDbml { text, .. } => Some(text),
            _ => None,
        })
    });
    assert_eq!(viewer_text, initial_dbml);
    assert!(viewer.is_viewer());
    assert!(!viewer.can_publish());

    // Edição do Editor chega ao Host e ao Viewer
    let edited = "Table users {\n  id int [pk]\n  name text\n}";
    editor.push_local_source(edited);
    let host_text = wait_until(3000, || {
        host.poll_events().into_iter().find_map(|ev| match ev {
            CollabEvent::RemoteDbml { text, .. } if text == edited => Some(text),
            _ => None,
        })
    });
    assert_eq!(host_text, edited);

    // Host encerra a sala → convidados recebem RoomClosed e ficam inativos
    host.stop_or_leave();
    wait_until(3000, || {
        editor
            .poll_events()
            .into_iter()
            .any(|ev| matches!(ev, CollabEvent::RoomClosed))
            .then_some(())
    });
    assert!(!editor.is_active());
    viewer.stop_or_leave();
}

// ---- Host embutido: presença envelopada e peer lento ----

fn host_room() -> (super::host::HostRoom, std::sync::Arc<EventSink>) {
    let sink = std::sync::Arc::new(EventSink::default());
    let doc = CollabDoc::from_initial("Table a {}", &SidecarLayoutSnapshot::default()).unwrap();
    let room = super::host::HostRoom::new(
        ROOM.into(),
        doc,
        collab::RoomKey::from_bytes([7; 32]),
        collab::NonceGenerator::new().unwrap(),
        "Host",
        sink.clone(),
    );
    (room, sink)
}

const ROOM: &str = "room-host-test";

fn join(
    room: &mut super::host::HostRoom,
    name: &str,
    cap: usize,
) -> (
    String,
    tokio::sync::mpsc::Receiver<super::host::HostOutbound>,
) {
    let (tx, rx) = tokio::sync::mpsc::channel(cap);
    let (reply_tx, mut reply_rx) = tokio::sync::oneshot::channel();
    room.handle_actor(super::host::HostActorMsg::Join {
        role: PeerRole::Editor,
        display_name: name.into(),
        capabilities: Vec::new(),
        writer: tx,
        reply: reply_tx,
    });
    let joined = reply_rx.try_recv().unwrap().unwrap();
    (joined.peer_info.peer_id, rx)
}

fn drain_frames(rx: &mut tokio::sync::mpsc::Receiver<super::host::HostOutbound>) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    while let Ok(msg) = rx.try_recv() {
        if let super::host::HostOutbound::Binary(b) = msg {
            out.push(b);
        }
    }
    out
}

fn aw_frame(room: &super::host::HostRoom, peer_id: &str, seq: u64) -> Vec<u8> {
    let aw = PeerAwareness {
        peer_id: peer_id.into(),
        display_name: "Ana".into(),
        color: "#589aed".into(),
        role: PeerRole::Editor,
        seq,
        cursor: None,
        selected_table: None,
        dragging_table: None,
        viewport: None,
    };
    collab::encode_awareness_frame(
        &aw,
        ROOM,
        Some(room.room_key().unwrap()),
        room.nonces().unwrap(),
    )
    .unwrap()
}

#[test]
fn embedded_host_relays_awareness_routed_with_origin_and_drops_spoofed() {
    let (mut room, _sink) = host_room();
    let (a, _rx_a) = join(&mut room, "Ana", 16);
    let (b, mut rx_b) = join(&mut room, "Bia", 16);
    drain_frames(&mut rx_b);

    // presença legítima de `a` chega a `b` dentro do envelope 0x04 com a ORIGEM
    let frame = aw_frame(&room, &a, 1);
    room.handle_actor(super::host::HostActorMsg::Inbound {
        peer_id: a.clone(),
        bytes: frame,
    });
    let got = drain_frames(&mut rx_b);
    assert_eq!(got.len(), 1);
    let (from, _) = collab::decode_routed_frame(&got[0]).expect("envelope roteado");
    assert_eq!(from, a);

    // `a` tentando se passar por `b`: descartado
    let spoof = aw_frame(&room, &b, 2);
    room.handle_actor(super::host::HostActorMsg::Inbound {
        peer_id: a,
        bytes: spoof,
    });
    assert_eq!(drain_frames(&mut rx_b).len(), 0);
}

#[test]
fn slow_peer_is_dropped_and_others_get_peer_left() {
    let (mut room, sink) = host_room();
    let (_a, mut rx_a) = join(&mut room, "Ana", 16);
    let (slow, _rx_slow) = join(&mut room, "Lento", 1);
    drain_frames(&mut rx_a);
    sink.drain();

    for (seq, next) in [(1, "Table a {}\n// 1"), (2, "Table a {}\n// 12")] {
        let base = room.doc().unwrap().dbml_text();
        room.handle_cmd(super::BridgeCommand::PushSource {
            base,
            next: next.into(),
            seq,
        });
    }
    assert!(!room.peers().contains_key(&slow));
    let left = drain_frames(&mut rx_a).into_iter().any(|f| {
        matches!(
            collab::decode_frame(&f, ROOM, None),
            Ok(collab::DecodedFrame::Control(collab::ControlMessage::PeerLeft { peer_id })) if peer_id == slow
        )
    });
    assert!(left, "os demais devem receber PeerLeft do peer lento");
    let views = sink.drain().into_iter().find_map(|ev| match ev {
        CollabEvent::PeersUpdated(v) => Some(v),
        _ => None,
    });
    assert_eq!(views.map(|v| v.len()), Some(1));
}

// ---- cliente: hidratação e estado completo na reconexão ----

fn client_state(role: PeerRole, hydrated: bool) -> super::client::ClientState {
    super::client::ClientState::new(super::client::ClientConfig {
        ws_url: String::new(),
        room_id: ROOM.into(),
        token: String::new(),
        display_name: "Ana".into(),
        room_key: collab::RoomKey::from_bytes([7; 32]),
        nonces: collab::NonceGenerator::new().unwrap(),
        doc: CollabDoc::with_client_id(9),
        role,
        hydrated,
        invite: None,
        relay_admin: None,
        host_public_key: None,
        allow_p2p: false,
        stun_servers: Vec::new(),
        host_identity: None,
    })
}

fn welcome(role: PeerRole) -> collab::DecodedFrame {
    collab::DecodedFrame::Control(collab::ControlMessage::Welcome {
        peer_id: "peer-1".into(),
        role,
        color: "#589aed".into(),
        room_id: ROOM.into(),
        peers: Vec::new(),
        host_connected: true,
    })
}

#[test]
fn guest_publishes_nothing_before_hydration_and_pushes_full_state_after_reconnect() {
    let sink = EventSink::default();
    let mut st = client_state(PeerRole::Viewer, false);
    // primeiro Welcome: só pede o estado (SyncStep1), não empurra nada
    let out = st.handle_decoded(welcome(PeerRole::Editor), None, &sink);
    assert_eq!(out.frames.len(), 1);
    let pushed = st.apply_cmd(
        super::BridgeCommand::PushSource {
            base: String::new(),
            next: "Table meu_arquivo {}".into(),
            seq: 1,
        },
        &sink,
    );
    assert!(pushed.frames.is_empty(), "não publica antes de hidratar");
    assert_eq!(st.cfg.doc.dbml_text(), "");

    // hidrata com o estado da sala
    let host = CollabDoc::from_initial("Table sala {}", &SidecarLayoutSnapshot::default()).unwrap();
    let step2 = host
        .handle_sync_step1(&st.cfg.doc.encode_sync_step1())
        .unwrap();
    st.handle_decoded(collab::DecodedFrame::SyncUpdate(step2), None, &sink);
    assert_eq!(st.cfg.doc.dbml_text(), "Table sala {}");

    // edição offline + reconexão: Welcome envia SyncStep1 e o estado completo
    st.apply_cmd(
        super::BridgeCommand::PushSource {
            base: "Table sala {}".into(),
            next: "Table sala {}\nTable offline {}".into(),
            seq: 2,
        },
        &sink,
    );
    let out = st.handle_decoded(welcome(PeerRole::Editor), None, &sink);
    assert_eq!(out.frames.len(), 2, "SyncStep1 + estado completo");
    let collab::DecodedFrame::SyncUpdate(full) =
        collab::decode_frame(&out.frames[1], ROOM, Some(&st.cfg.room_key)).unwrap()
    else {
        panic!("esperava SyncUpdate");
    };
    host.apply_sync_update(&full).unwrap();
    assert_eq!(host.dbml_text(), "Table sala {}\nTable offline {}");
}

#[test]
fn stale_remote_text_is_dropped_until_it_includes_local_push() {
    let mut bridge = CollabBridge::new();
    let (_rx, sink) = bridge.begin(Some(PeerRole::Host), Some("A\nB\nC\n"));
    bridge.push_local_source("A1\nB\nC\n");
    // texto remoto antigo (sem a edição local seq 1) chega na mesma janela do poll
    sink.emit(CollabEvent::RemoteDbml {
        text: "A\nB\nC2\n".into(),
        acked_seq: 0,
    });
    assert!(
        bridge
            .poll_events()
            .iter()
            .all(|ev| !matches!(ev, CollabEvent::RemoteDbml { .. }))
    );
    sink.emit(CollabEvent::RemoteDbml {
        text: "A1\nB\nC2\n".into(),
        acked_seq: 1,
    });
    assert!(
        bridge
            .poll_events()
            .iter()
            .any(|ev| matches!(ev, CollabEvent::RemoteDbml { text, .. } if text == "A1\nB\nC2\n"))
    );
}

#[test]
fn concurrent_edits_on_different_lines_within_poll_window_converge() {
    let base = "Table a {\n  id int\n}\nTable b {\n  id int\n}\n";
    let mut host = CollabBridge::new();
    host.start_local_host(
        base,
        &SidecarLayoutSnapshot::default(),
        CollabHostMode::Localhost,
        "Host",
    )
    .unwrap();
    let editor_url = wait_until(3000, || {
        host.poll_events().into_iter().find_map(|ev| match ev {
            CollabEvent::Connected {
                editor_url: Some(e),
                ..
            } => Some(e),
            _ => None,
        })
    });
    let mut guest = CollabBridge::new();
    guest.join_link(&editor_url, "Ana").unwrap();
    wait_until(3000, || {
        guest
            .poll_events()
            .into_iter()
            .any(|ev| matches!(ev, CollabEvent::RemoteDbml { .. }))
            .then_some(())
    });

    // as duas pontas editam sem drenar eventos entre si (mesma janela do poll)
    let host_edit = "Table a {\n  id int\n  nome text\n}\nTable b {\n  id int\n}\n";
    let guest_edit = "Table a {\n  id int\n}\nTable b {\n  id int\n  total int\n}\n";
    host.push_local_source(host_edit);
    guest.push_local_source(guest_edit);
    let merged = "Table a {\n  id int\n  nome text\n}\nTable b {\n  id int\n  total int\n}\n";

    for bridge in [&mut host, &mut guest] {
        wait_until(3000, || {
            bridge
                .poll_events()
                .into_iter()
                .any(|ev| matches!(ev, CollabEvent::RemoteDbml { ref text, .. } if text == merged))
                .then_some(())
        });
    }
    guest.stop_or_leave();
    host.stop_or_leave();
}

// ---- presença local ----

#[test]
fn awareness_draft_from_canvas_drops_non_finite_values() {
    let ok = super::AwarenessDraft::from_canvas(
        Some((10.0, -5.5)),
        Some("users".into()),
        None,
        (100.0, 20.0),
        1.5,
    );
    assert_eq!(ok.cursor.map(|c| (c.x, c.y)), Some((10.0, -5.5)));
    assert_eq!(
        ok.viewport.map(|v| (v.pan_x, v.pan_y, v.zoom)),
        Some((100.0, 20.0, 1.5))
    );
    let bad = super::AwarenessDraft::from_canvas(
        Some((f32::NAN, 0.0)),
        None,
        None,
        (f32::INFINITY, 0.0),
        1.0,
    );
    assert!(bad.cursor.is_none() && bad.viewport.is_none());
    let zero_zoom = super::AwarenessDraft::from_canvas(None, None, None, (0.0, 0.0), 0.0);
    assert!(zero_zoom.viewport.is_none());
}

#[test]
fn awareness_push_is_deduplicated_and_throttled() {
    let mut bridge = CollabBridge::new();
    let (mut rx, _sink) = bridge.begin(Some(PeerRole::Host), Some(""));
    let draft =
        |x: f32| super::AwarenessDraft::from_canvas(Some((x, 0.0)), None, None, (0.0, 0.0), 1.0);
    let t0 = Instant::now();
    let throttle = Duration::from_millis(collab::constants::AWARENESS_THROTTLE_MS);
    assert!(bridge.push_local_awareness_at(draft(1.0), t0));
    assert!(!bridge.push_local_awareness_at(draft(2.0), t0 + throttle / 2));
    assert!(bridge.push_local_awareness_at(draft(2.0), t0 + throttle));
    assert!(!bridge.push_local_awareness_at(draft(2.0), t0 + throttle * 3));
    let mut sent = 0;
    while let Ok(cmd) = rx.try_recv() {
        if matches!(cmd, super::BridgeCommand::PushAwareness(_)) {
            sent += 1;
        }
    }
    assert_eq!(sent, 2);
}

#[test]
fn embedded_host_announces_itself_and_publishes_routed_awareness() {
    let (mut room, _sink) = host_room();
    let (_a, mut rx_a) = join(&mut room, "Ana", 16);
    drain_frames(&mut rx_a);
    let draft = super::AwarenessDraft::from_canvas(
        Some((3.0, 4.0)),
        Some("a".into()),
        None,
        (0.0, 0.0),
        1.0,
    );
    for _ in 0..2 {
        room.handle_cmd(super::BridgeCommand::PushAwareness(draft.clone()));
    }
    let frames = drain_frames(&mut rx_a);
    assert_eq!(frames.len(), 2);
    let mut seqs = Vec::new();
    for f in &frames {
        let (from, inner) = collab::decode_routed_frame(f).unwrap();
        assert_eq!(from, crate::constants::COLLAB_HOST_PEER_ID);
        let collab::DecodedFrame::Awareness(aw) =
            collab::decode_frame(inner, ROOM, Some(room.room_key().unwrap())).unwrap()
        else {
            panic!("esperava awareness");
        };
        assert_eq!(aw.peer_id, crate::constants::COLLAB_HOST_PEER_ID);
        assert_eq!(aw.cursor.map(|c| (c.x, c.y)), Some((3.0, 4.0)));
        seqs.push(aw.seq);
    }
    assert!(seqs[0] < seqs[1], "seq monotônico");
}

#[test]
fn guest_awareness_is_signed_after_welcome_with_monotonic_seq() {
    let sink = EventSink::default();
    let mut st = client_state(PeerRole::Viewer, false);
    let draft = super::AwarenessDraft::from_canvas(None, None, None, (1.0, 2.0), 1.0);
    // antes do Welcome não há identidade: nada sai
    let out = st.apply_cmd(super::BridgeCommand::PushAwareness(draft.clone()), &sink);
    assert_eq!(out.frames.len(), 0);
    // Welcome: SyncStep1 + presença pendente
    let out = st.handle_decoded(welcome(PeerRole::Viewer), None, &sink);
    assert_eq!(out.frames.len(), 2);
    let out2 = st.apply_cmd(super::BridgeCommand::PushAwareness(draft), &sink);
    let seq_of = |f: &[u8]| match collab::decode_frame(f, ROOM, Some(&st.cfg.room_key)).unwrap() {
        collab::DecodedFrame::Awareness(aw) => {
            assert_eq!(aw.peer_id, "peer-1");
            aw.seq
        }
        other => panic!("esperava awareness, veio {other:?}"),
    };
    assert!(seq_of(&out.frames[1]) < seq_of(&out2.frames[0]));
}

#[test]
fn desktop_host_presence_reaches_guest() {
    let mut host = CollabBridge::new();
    host.start_local_host(
        "Table a {}",
        &SidecarLayoutSnapshot::default(),
        CollabHostMode::Localhost,
        "Samuel",
    )
    .unwrap();
    let editor_url = wait_until(3000, || {
        host.poll_events().into_iter().find_map(|ev| match ev {
            CollabEvent::Connected {
                editor_url: Some(e),
                ..
            } => Some(e),
            _ => None,
        })
    });
    let mut guest = CollabBridge::new();
    guest.join_link(&editor_url, "Ana").unwrap();
    wait_until(3000, || {
        guest
            .poll_events()
            .into_iter()
            .any(|ev| matches!(ev, CollabEvent::RemoteDbml { .. }))
            .then_some(())
    });
    let draft = super::AwarenessDraft::from_canvas(Some((7.0, 8.0)), None, None, (0.0, 0.0), 1.0);
    assert!(host.push_local_awareness_at(draft, Instant::now()));
    let cursor = wait_until(3000, || {
        guest.poll_events().into_iter().find_map(|ev| match ev {
            CollabEvent::PeersUpdated(peers) => peers
                .into_iter()
                .find(|p| p.info.display_name == "Samuel")
                .and_then(|p| p.awareness)
                .and_then(|a| a.cursor),
            _ => None,
        })
    });
    assert_eq!((cursor.x, cursor.y), (7.0, 8.0));
    guest.stop_or_leave();
    host.stop_or_leave();
}

// ---- re-review: hidratação, política de frames, peer lento, presença, Stop ----

#[test]
fn update_before_step2_does_not_hydrate_nor_reach_the_ui() {
    let sink = EventSink::default();
    let mut st = client_state(PeerRole::Viewer, false);
    st.handle_decoded(welcome(PeerRole::Editor), None, &sink);
    sink.drain();
    let host = CollabDoc::from_initial("Table sala {}", &SidecarLayoutSnapshot::default()).unwrap();
    // update incremental chega antes do SyncStep2
    let early = host.apply_text_patch(0, 0, "// x\n", collab::constants::ORIGIN_LOCAL);
    st.handle_decoded(collab::DecodedFrame::SyncUpdate(early), None, &sink);
    assert!(
        sink.drain()
            .iter()
            .all(|ev| !matches!(ev, CollabEvent::RemoteDbml { .. }))
    );
    let pushed = st.apply_cmd(
        super::BridgeCommand::PushSource {
            base: String::new(),
            next: "Table local {}".into(),
            seq: 1,
        },
        &sink,
    );
    assert!(pushed.frames.is_empty(), "ainda não hidratou");
    let step2 = host
        .handle_sync_step1(&st.cfg.doc.encode_sync_step1())
        .unwrap();
    st.handle_decoded(collab::DecodedFrame::SyncUpdate(step2), None, &sink);
    let text = sink.drain().into_iter().find_map(|ev| match ev {
        CollabEvent::RemoteDbml { text, .. } => Some(text),
        _ => None,
    });
    assert_eq!(text.as_deref(), Some("// x\nTable sala {}"));
}

fn inbound(room: &mut super::host::HostRoom, peer: &str, bytes: Vec<u8>) {
    room.handle_actor(super::host::HostActorMsg::Inbound {
        peer_id: peer.into(),
        bytes,
    });
}

#[test]
fn embedded_host_drops_control_unknown_and_oversized_frames() {
    let (mut room, _sink) = host_room();
    let (a, _rx_a) = join(&mut room, "Ana", 16);
    let (_b, mut rx_b) = join(&mut room, "Bia", 16);
    drain_frames(&mut rx_b);
    // controle depois do hello: descartado sem efeito
    let hello = collab::encode_control_frame(&collab::ControlMessage::HostDisconnected).unwrap();
    inbound(&mut room, &a, hello);
    // tag desconhecida
    inbound(&mut room, &a, vec![0x7f, 1, 2, 3]);
    // awareness acima do limite da tag
    let mut big = vec![collab::constants::FRAME_AWARENESS];
    big.resize(collab::constants::MAX_AWARENESS_FRAME_BYTES + 1, 0);
    inbound(&mut room, &a, big);
    assert_eq!(drain_frames(&mut rx_b), Vec::<Vec<u8>>::new());
    assert!(room.peers().contains_key(&a));
}

#[test]
fn sync_step2_to_full_queue_disconnects_slow_peer_with_peer_left() {
    let (mut room, sink) = host_room();
    let (a, mut rx_a) = join(&mut room, "Ana", 16);
    let (slow, mut rx_slow) = join(&mut room, "Lento", 1);
    drain_frames(&mut rx_a);
    // enche a fila do lento sem drenar
    while rx_slow.try_recv().is_ok() {}
    let _ = room.peers()[&slow]
        .ws_writer
        .0
        .try_send(super::host::HostOutbound::Binary(vec![0]));
    sink.drain();
    let step1 = collab::encode_data_frame(
        collab::constants::FRAME_SYNC_STEP1,
        ROOM,
        &CollabDoc::with_client_id(3).encode_sync_step1(),
        Some(room.room_key().unwrap()),
        room.nonces().unwrap(),
    )
    .unwrap();
    inbound(&mut room, &slow, step1);
    assert!(
        !room.peers().contains_key(&slow),
        "SyncStep2 perdido = peer lento"
    );
    let left = drain_frames(&mut rx_a).into_iter().any(|f| {
        matches!(
            collab::decode_frame(&f, ROOM, None),
            Ok(collab::DecodedFrame::Control(collab::ControlMessage::PeerLeft { peer_id })) if peer_id == slow
        )
    });
    assert!(left);
    assert!(room.peers().contains_key(&a));
}

#[test]
fn new_peer_receives_last_host_and_peer_presence() {
    let (mut room, _sink) = host_room();
    let (a, _rx_a) = join(&mut room, "Ana", 16);
    room.handle_cmd(super::BridgeCommand::PushAwareness(
        super::AwarenessDraft::from_canvas(Some((1.0, 2.0)), None, None, (0.0, 0.0), 1.0),
    ));
    let aw = aw_frame(&room, &a, 1);
    inbound(&mut room, &a, aw);
    let (_b, mut rx_b) = join(&mut room, "Bia", 16);
    let origins: Vec<String> = drain_frames(&mut rx_b)
        .iter()
        .filter_map(|f| collab::decode_routed_frame(f).ok().map(|(from, _)| from))
        .collect();
    assert!(origins.contains(&crate::constants::COLLAB_HOST_PEER_ID.to_string()));
    assert!(origins.contains(&a));
}

#[test]
fn stop_announces_room_closed_and_close_to_every_peer() {
    let (mut room, _sink) = host_room();
    let (_a, mut rx_a) = join(&mut room, "Ana", 16);
    drain_frames(&mut rx_a);
    assert!(room.handle_cmd(super::BridgeCommand::Stop {
        reason: "bye".into()
    }));
    let mut got_closed = false;
    let mut got_close = false;
    while let Ok(msg) = rx_a.try_recv() {
        match msg {
            super::host::HostOutbound::Binary(f) => {
                got_closed |= matches!(
                    collab::decode_frame(&f, ROOM, None),
                    Ok(collab::DecodedFrame::Control(
                        collab::ControlMessage::RoomClosed { .. }
                    ))
                );
            }
            super::host::HostOutbound::Close { code, .. } => {
                got_close = code == WS_CLOSE_ROOM_CLOSED;
            }
        }
    }
    assert!(got_closed && got_close);
    assert!(room.peers().is_empty());
}

#[test]
fn stop_with_full_queue_still_delivers_room_closed() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let (mut room, _sink) = host_room();
        let (_a, mut rx_a) = join(&mut room, "Ana", 1);
        drain_frames(&mut rx_a);
        let _ = room.peers().values().next().unwrap().ws_writer.0.try_send(
            super::host::HostOutbound::Binary(vec![0]),
        );
        room.handle_cmd(super::BridgeCommand::Stop {
            reason: "bye".into(),
        });
        let mut seen = Vec::new();
        while let Ok(Some(msg)) =
            tokio::time::timeout(Duration::from_millis(500), rx_a.recv()).await
        {
            seen.push(msg);
        }
        assert!(
            seen.iter()
                .any(|m| matches!(m, super::host::HostOutbound::Close { code, .. } if *code == WS_CLOSE_ROOM_CLOSED))
        );
    });
}

// ---- re-review: disco externo, estilo, CRLF, rebase com timeout, segredo do relay ----

#[test]
fn host_external_disk_change_enters_room_as_line_diff() {
    let (mut room, _sink) = host_room();
    let (_a, mut rx_a) = join(&mut room, "Ana", 16);
    drain_frames(&mut rx_a);
    room.handle_cmd(super::BridgeCommand::PushExternalSource {
        text: "Table a {}\r\nTable b {}\r\n".into(),
        seq: 1,
    });
    assert_eq!(room.doc().unwrap().dbml_text(), "Table a {}\nTable b {}\n");
    assert_eq!(drain_frames(&mut rx_a).len(), 1);
}

#[test]
fn style_changes_flow_from_host_to_guest() {
    let (mut room, _sink) = host_room();
    let (_a, mut rx_a) = join(&mut room, "Ana", 16);
    drain_frames(&mut rx_a);
    // convidado já hidratado com o estado da sala
    let guest = CollabDoc::with_client_id(5);
    guest
        .apply_sync_update(
            &room
                .doc()
                .unwrap()
                .handle_sync_step1(&guest.encode_sync_step1())
                .unwrap(),
        )
        .unwrap();
    room.handle_cmd(super::BridgeCommand::PushStyle(
        super::StyleChange::TableColor {
            key: "a".into(),
            color: Some("#ff0000".into()),
        },
    ));
    room.handle_cmd(super::BridgeCommand::PushStyle(
        super::StyleChange::GroupCollapsed {
            key: "g".into(),
            collapsed: true,
        },
    ));
    for f in drain_frames(&mut rx_a) {
        if let Ok(collab::DecodedFrame::SyncUpdate(u)) =
            collab::decode_frame(&f, ROOM, Some(room.room_key().unwrap()))
        {
            guest.apply_sync_update(&u).unwrap();
        }
    }
    let layout = guest.export_layout();
    assert_eq!(layout.colors.get("a").map(String::as_str), Some("#ff0000"));
    assert!(layout.groups.get("g").is_some_and(|g| g.collapsed));
}

#[test]
fn style_diff_reports_table_color_and_group_changes() {
    let prev = SidecarLayoutSnapshot::default();
    let mut next = SidecarLayoutSnapshot::default();
    next.colors.insert("a".into(), "#111111".into());
    next.groups.insert(
        "g".into(),
        collab::GroupLayout {
            color: Some("#222222".into()),
            collapsed: true,
        },
    );
    let changes = super::StyleChange::diff(&prev, &next);
    assert_eq!(changes.len(), 3);
    let back = super::StyleChange::diff(&next, &prev);
    assert!(back.contains(&super::StyleChange::TableColor {
        key: "a".into(),
        color: None
    }));
    assert_eq!(super::StyleChange::diff(&next, &next), Vec::new());
}

#[test]
fn local_edit_with_crlf_is_normalized_to_lf() {
    let doc = CollabDoc::from_initial("A\r\nB\r\n", &SidecarLayoutSnapshot::default()).unwrap();
    assert_eq!(doc.dbml_text(), "A\nB\n");
    assert!(apply_local_edit(&doc, "A\r\nB\r\n", "A\r\nB2\r\n").is_some());
    assert_eq!(doc.dbml_text(), "A\nB2\n");
}

#[test]
fn rebase_past_deadline_is_refused_and_edit_falls_back_to_line_sync() {
    let base = "Table a {}\nTable b {}\n";
    let current = "// remoto\nTable a {}\nTable b {}\n";
    assert!(
        super::sync::rebase_range_until(
            base,
            current,
            0,
            1,
            Instant::now().checked_sub(Duration::from_secs(1)).unwrap()
        )
        .is_none()
    );
    assert!(rebase_range(base, current, 0, 1).is_some());
}

#[test]
fn relay_registration_sends_bearer_only_with_secret() {
    use super::relay::registration_auth_header;
    assert_eq!(registration_auth_header(None), None);
    assert_eq!(registration_auth_header(Some("  ")), None);
    assert_eq!(
        registration_auth_header(Some(" s3 ")).as_deref(),
        Some("Bearer s3")
    );
}

#[test]
fn host_start_with_crlf_seed_announces_lf_text() {
    let mut host = CollabBridge::new();
    host.start_local_host(
        "Table a {}\r\n",
        &SidecarLayoutSnapshot::default(),
        CollabHostMode::Localhost,
        "Host",
    )
    .unwrap();
    let text = wait_until(3000, || {
        host.poll_events().into_iter().find_map(|ev| match ev {
            CollabEvent::RemoteDbml { text, .. } => Some(text),
            _ => None,
        })
    });
    assert_eq!(text, "Table a {}\n");
    host.stop_or_leave();
}

#[test]
fn embedded_host_keeps_session_on_text_and_ping_frames() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message as WsMsg;

    let mut host = CollabBridge::new();
    host.start_local_host(
        "Table a {}",
        &SidecarLayoutSnapshot::default(),
        CollabHostMode::Localhost,
        "Host",
    )
    .unwrap();
    let editor_url = wait_until(3000, || {
        host.poll_events().into_iter().find_map(|ev| match ev {
            CollabEvent::Connected {
                editor_url: Some(e),
                ..
            } => Some(e),
            _ => None,
        })
    });
    let link = collab::InviteLink::parse(&editor_url).unwrap();
    let key = collab::RoomKey::from_base64url(link.key.as_deref().unwrap()).unwrap();
    let ws_url = super::client::room_ws_url(&link.room_id, None, &link.base_url);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let (mut ws, _) = tokio_tungstenite::connect_async(ws_url.as_str())
            .await
            .unwrap();
        let hello = collab::encode_control_frame(&collab::ControlMessage::ClientHello {
            protocol_version: collab::constants::PROTOCOL_VERSION,
            token: link.token.clone(),
            display_name: "Ana".into(),
            capabilities: Vec::new(),
        })
        .unwrap();
        ws.send(WsMsg::Binary(hello.into())).await.unwrap();
        // ruído legítimo do WebSocket não derruba a sessão
        ws.send(WsMsg::Text("oi".into())).await.unwrap();
        ws.send(WsMsg::Ping(Vec::new().into())).await.unwrap();
        ws.send(WsMsg::Pong(Vec::new().into())).await.unwrap();
        let nonces = collab::NonceGenerator::new().unwrap();
        let step1 = collab::encode_data_frame(
            collab::constants::FRAME_SYNC_STEP1,
            &link.room_id,
            &CollabDoc::with_client_id(4).encode_sync_step1(),
            Some(&key),
            &nonces,
        )
        .unwrap();
        ws.send(WsMsg::Binary(step1.into())).await.unwrap();
        let got_step2 = tokio::time::timeout(Duration::from_secs(3), async {
            while let Some(Ok(msg)) = ws.next().await {
                if let WsMsg::Binary(b) = msg
                    && matches!(
                        collab::decode_frame(&b, &link.room_id, Some(&key)),
                        Ok(collab::DecodedFrame::SyncUpdate(_))
                    )
                {
                    return true;
                }
            }
            false
        })
        .await
        .unwrap_or(false);
        assert!(got_step2, "sessão deve seguir viva após Text/Ping/Pong");
    });
    host.stop_or_leave();
}

// ---- Task 6.2: P2P WebRTC opt-in, upgrade progressivo, fallback convergente e relay bridge ----

fn wait_connected_urls(bridge: &mut CollabBridge) -> (String, String) {
    wait_until(3000, || {
        bridge.poll_events().into_iter().find_map(|ev| match ev {
            CollabEvent::Connected {
                editor_url: Some(e),
                viewer_url: Some(v),
                ..
            } => Some((e, v)),
            _ => None,
        })
    })
}

fn wait_for_dbml(bridge: &mut CollabBridge, expected: &str) {
    wait_until(4000, || {
        bridge
            .poll_events()
            .into_iter()
            .any(|ev| matches!(ev, CollabEvent::RemoteDbml { ref text, .. } if text == expected))
            .then_some(())
    });
}

fn wait_for_rtc_status(host: &mut CollabBridge, guest: &mut CollabBridge, status: TransportStatus) {
    wait_until(8000, || {
        let _ = host.poll_events();
        let _ = guest.poll_events();
        (host.transport_status() == status && guest.transport_status() == status).then_some(())
    });
}

fn wait_for_peer_cursor(
    receiver: &mut CollabBridge,
    other: &mut CollabBridge,
    matcher: impl Fn(&RemotePeerView) -> bool,
) -> collab::PeerCursor {
    wait_until(4000, || {
        let _ = other.poll_events();
        receiver.poll_events().into_iter().find_map(|ev| match ev {
            CollabEvent::PeersUpdated(peers) => peers
                .into_iter()
                .find(|p| matcher(p))
                .and_then(|p| p.awareness)
                .and_then(|a| a.cursor),
            _ => None,
        })
    })
}

#[test]
fn desktop_host_with_p2p_disabled_has_no_host_key_and_no_p2p_capability() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message as WsMsg;

    let mut host = CollabBridge::new();
    host.start_local_host(
        "Table users {\n  id int [pk]\n}",
        &SidecarLayoutSnapshot::default(),
        CollabHostMode::Localhost,
        "Host",
    )
    .unwrap();
    assert!(!host.p2p_enabled());
    assert_eq!(host.transport_status(), TransportStatus::Ws);

    let (editor_url, viewer_url) = wait_connected_urls(&mut host);
    let editor_link = collab::InviteLink::parse(&editor_url).unwrap();
    let viewer_link = collab::InviteLink::parse(&viewer_url).unwrap();
    assert!(
        editor_link.host_key.is_none(),
        "D15: sem #h= quando P2P desligado"
    );
    assert!(
        viewer_link.host_key.is_none(),
        "D15: sem #h= quando P2P desligado"
    );

    let ws_url = room_ws_url(&editor_link.room_id, None, &editor_link.base_url);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let (mut ws, _) = tokio_tungstenite::connect_async(ws_url.as_str())
            .await
            .unwrap();
        let hello = collab::encode_control_frame(&collab::ControlMessage::ClientHello {
            protocol_version: collab::constants::PROTOCOL_VERSION,
            token: editor_link.token.clone(),
            display_name: "Ana".into(),
            capabilities: vec![collab::constants::CAP_P2P_V1.to_string()],
        })
        .unwrap();
        ws.send(WsMsg::Binary(hello.into())).await.unwrap();
        let welcome_bytes = tokio::time::timeout(Duration::from_secs(3), async {
            while let Some(Ok(msg)) = ws.next().await {
                if let WsMsg::Binary(b) = msg {
                    return Some(b);
                }
            }
            None
        })
        .await
        .unwrap()
        .expect("welcome");
        let collab::DecodedFrame::Control(collab::ControlMessage::Welcome { peers, .. }) =
            collab::decode_frame(&welcome_bytes, &editor_link.room_id, None).unwrap()
        else {
            panic!("esperava Welcome");
        };
        let host_peer = peers
            .iter()
            .find(|p| p.role == PeerRole::Host)
            .expect("host peer");
        assert!(
            !host_peer.has_capability(collab::constants::CAP_P2P_V1),
            "D15: Host não pode anunciar p2p-v1 quando enable_p2p == false"
        );
    });

    let mut guest = CollabBridge::new();
    guest.join_link(&editor_url, "Ana").unwrap();
    wait_until(3000, || {
        guest
            .poll_events()
            .into_iter()
            .any(|ev| matches!(ev, CollabEvent::RemoteDbml { .. }))
            .then_some(())
    });
    assert_eq!(guest.transport_status(), TransportStatus::Ws);
    assert!(!guest.p2p_enabled());

    guest.stop_or_leave();
    host.stop_or_leave();
}

#[test]
fn desktop_p2p_upgrade_edits_awareness_and_convergent_force_relay_recovery() {
    let initial = "Table users {\n  id int [pk]\n}\nTable posts {\n  id int [pk]\n}\n";
    let mut host = CollabBridge::new();
    host.start_local_host_with_p2p(
        initial,
        &SidecarLayoutSnapshot::default(),
        CollabHostMode::Localhost,
        "Host",
        HostP2pOptions {
            enable_p2p: true,
            stun_servers: Vec::new(),
        },
    )
    .unwrap();
    assert!(host.p2p_enabled());

    let (editor_url, viewer_url) = wait_connected_urls(&mut host);
    let editor_link = collab::InviteLink::parse(&editor_url).unwrap();
    let viewer_link = collab::InviteLink::parse(&viewer_url).unwrap();
    assert!(editor_link.host_key.is_some(), "P2P deve incluir #h=");
    assert_eq!(editor_link.host_key, viewer_link.host_key);

    let mut guest = CollabBridge::new();
    guest
        .join_link_with_p2p(
            &editor_url,
            "Ana",
            GuestP2pOptions {
                allow_p2p: true,
                stun_servers: Vec::new(),
            },
        )
        .unwrap();
    assert!(guest.p2p_enabled());

    wait_until(8000, || {
        let _ = host.poll_events();
        let _ = guest.poll_events();
        (guest.can_publish()
            && guest.transport_status() == TransportStatus::Rtc
            && host.transport_status() == TransportStatus::Rtc)
            .then_some(())
    });

    let guest_edit =
        "Table users {\n  id int [pk]\n  name text\n}\nTable posts {\n  id int [pk]\n}\n";
    guest.push_local_source(guest_edit);
    wait_for_dbml(&mut host, guest_edit);

    let both_edit = "Table users {\n  id int [pk]\n  name text\n}\nTable posts {\n  id int [pk]\n  title text\n}\n";
    host.push_local_source(both_edit);
    wait_for_dbml(&mut guest, both_edit);

    let guest_aw = super::AwarenessDraft::from_canvas(
        Some((11.0, 22.0)),
        Some("users".into()),
        None,
        (0.0, 0.0),
        1.0,
    );
    assert!(guest.push_local_awareness_at(guest_aw, Instant::now()));
    let got_guest_cursor =
        wait_for_peer_cursor(&mut host, &mut guest, |p| p.info.display_name == "Ana");
    assert_eq!((got_guest_cursor.x, got_guest_cursor.y), (11.0, 22.0));

    let host_aw =
        super::AwarenessDraft::from_canvas(Some((33.0, 44.0)), None, None, (0.0, 0.0), 1.0);
    assert!(host.push_local_awareness_at(host_aw, Instant::now()));
    let got_host_cursor =
        wait_for_peer_cursor(&mut guest, &mut host, |p| p.info.role == PeerRole::Host);
    assert_eq!((got_host_cursor.x, got_host_cursor.y), (33.0, 44.0));

    // Manual `force_relay()` derruba o DataChannel, volta para Ws e converge via WS
    guest.force_relay();
    assert!(!guest.p2p_enabled());
    wait_for_rtc_status(&mut host, &mut guest, TransportStatus::Ws);

    let post_relay_host = "Table users {\n  id int [pk]\n  name text\n  active bool\n}\nTable posts {\n  id int [pk]\n  title text\n}\n";
    host.push_local_source(post_relay_host);
    wait_for_dbml(&mut guest, post_relay_host);

    let post_relay_guest = "Table users {\n  id int [pk]\n  name text\n  active bool\n}\nTable posts {\n  id int [pk]\n  title text\n  body text\n}\n";
    guest.push_local_source(post_relay_guest);
    wait_for_dbml(&mut host, post_relay_guest);

    // Reabilitar P2P via `set_p2p_enabled(true)` refaz upgrade e volta a `Rtc`
    guest.set_p2p_enabled(true);
    assert!(guest.p2p_enabled());
    wait_for_rtc_status(&mut host, &mut guest, TransportStatus::Rtc);

    // Host desliga P2P -> queda RTC com recuperação convergente para `Ws`
    host.force_relay();
    wait_for_rtc_status(&mut host, &mut guest, TransportStatus::Ws);

    let final_edit = "Table users {\n  id int [pk]\n  name text\n  active bool\n}\nTable posts {\n  id int [pk]\n  title text\n  body text\n  published bool\n}\n";
    guest.push_local_source(final_edit);
    wait_for_dbml(&mut host, final_edit);

    guest.stop_or_leave();
    host.stop_or_leave();
}

#[test]
fn desktop_guest_aborts_on_bad_host_key_and_discards_stale_awareness_seq() {
    let mut host = CollabBridge::new();
    host.start_local_host_with_p2p(
        "Table t {}",
        &SidecarLayoutSnapshot::default(),
        CollabHostMode::Localhost,
        "Host",
        HostP2pOptions {
            enable_p2p: true,
            stun_servers: Vec::new(),
        },
    )
    .unwrap();
    let (editor_url, _) = wait_connected_urls(&mut host);

    let mut tampered = collab::InviteLink::parse(&editor_url).unwrap();
    let rogue_id = collab::HostIdentity::generate().unwrap();
    tampered.host_key = Some(rogue_id.public_key().to_base64url());

    let mut guest = CollabBridge::new();
    guest
        .join_link_with_p2p(
            &tampered.to_url(),
            "Ana",
            GuestP2pOptions {
                allow_p2p: true,
                stun_servers: Vec::new(),
            },
        )
        .unwrap();

    wait_until(4000, || {
        let _ = host.poll_events();
        guest
            .poll_events()
            .into_iter()
            .any(|ev| matches!(ev, CollabEvent::RemoteDbml { .. }))
            .then_some(())
    });

    let deadline = Instant::now() + Duration::from_millis(600);
    while Instant::now() < deadline {
        let _ = host.poll_events();
        let _ = guest.poll_events();
        assert_ne!(guest.transport_status(), TransportStatus::Rtc);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(guest.transport_status(), TransportStatus::Ws);

    guest.push_local_source("Table t {\n  id int\n}");
    wait_for_dbml(&mut host, "Table t {\n  id int\n}");

    // Presença com seq <= last_seq recebida depois da troca de transporte é descartada
    let sink = EventSink::default();
    let mut st = client_state(PeerRole::Editor, true);
    let host_info = PeerInfo {
        peer_id: "host".into(),
        display_name: "Host".into(),
        color: "#589aed".into(),
        role: PeerRole::Host,
        capabilities: vec![collab::constants::CAP_P2P_V1.into()],
    };
    st.handle_decoded(
        collab::DecodedFrame::Control(collab::ControlMessage::Welcome {
            peer_id: "peer-1".into(),
            role: PeerRole::Editor,
            color: "#00b1ba".into(),
            room_id: ROOM.into(),
            peers: vec![host_info],
            host_connected: true,
        }),
        None,
        &sink,
    );
    let make_aw = |seq: u64, x: f64| {
        collab::DecodedFrame::Awareness(PeerAwareness {
            peer_id: "host".into(),
            display_name: "Host".into(),
            color: "#589aed".into(),
            role: PeerRole::Host,
            seq,
            cursor: Some(collab::PeerCursor { x, y: 0.0 }),
            selected_table: None,
            dragging_table: None,
            viewport: None,
        })
    };
    st.handle_decoded(make_aw(5, 50.0), Some("host"), &sink);
    assert_eq!(st.peers["host"].awareness.as_ref().unwrap().seq, 5);
    st.handle_decoded(make_aw(4, 40.0), Some("host"), &sink);
    st.handle_decoded(make_aw(5, 99.0), Some("host"), &sink);
    assert_eq!(st.peers["host"].awareness.as_ref().unwrap().seq, 5);
    assert_eq!(
        st.peers["host"]
            .awareness
            .as_ref()
            .unwrap()
            .cursor
            .unwrap()
            .x,
        50.0
    );

    guest.stop_or_leave();
    host.stop_or_leave();
}

mod test_relay {
    use std::collections::HashMap;
    use std::net::SocketAddr;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
    use axum::extract::{Path, State};
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use axum::routing::{delete, get};
    use axum::{Json, Router};
    use collab::PeerRole;
    use collab::hub::{
        CollabHub, HubEvent, JoinRequest, OutboundFrame as HubOutbound, PeerSink, RoomTokenHashes,
        SinkError, authenticate_client_hello,
    };
    use futures_util::{SinkExt, StreamExt};
    use serde::Deserialize;
    use tokio::sync::{mpsc, oneshot};

    struct RelaySink(mpsc::Sender<HubOutbound>);
    impl PeerSink for RelaySink {
        fn try_send(&mut self, frame: HubOutbound) -> Result<(), SinkError> {
            self.0.try_send(frame).map_err(|e| match e {
                mpsc::error::TrySendError::Full(_) => SinkError::Full,
                mpsc::error::TrySendError::Closed(_) => SinkError::Closed,
            })
        }
    }

    enum RelayCmd {
        Join {
            role: PeerRole,
            display_name: String,
            capabilities: Vec<String>,
            writer: mpsc::Sender<HubOutbound>,
            reply: oneshot::Sender<Result<collab::hub::JoinReply, u16>>,
        },
        Leave {
            peer_id: String,
        },
        Inbound {
            peer_id: String,
            bytes: Vec<u8>,
        },
    }

    type RoomRegistry = Arc<Mutex<HashMap<String, (RoomTokenHashes, mpsc::Sender<RelayCmd>)>>>;

    #[derive(Clone, Default)]
    struct TestRelayState {
        rooms: RoomRegistry,
    }

    #[derive(Deserialize)]
    struct RegBody {
        room_id: String,
        host_token_hash: String,
        editor_token_hash: String,
        viewer_token_hash: String,
    }

    async fn register_handler(
        State(state): State<TestRelayState>,
        Json(body): Json<RegBody>,
    ) -> impl IntoResponse {
        let hashes = RoomTokenHashes {
            host_hash: body.host_token_hash,
            editor_hash: body.editor_token_hash,
            viewer_hash: body.viewer_token_hash,
        };
        let (tx, mut rx) = mpsc::channel::<RelayCmd>(256);
        let room_id = body.room_id.clone();
        state
            .rooms
            .lock()
            .unwrap()
            .insert(room_id.clone(), (hashes, tx));
        tokio::spawn(async move {
            let mut hub: CollabHub<RelaySink> = CollabHub::new_relay(room_id, Instant::now());
            while let Some(cmd) = rx.recv().await {
                let now = Instant::now();
                let events = match cmd {
                    RelayCmd::Join {
                        role,
                        display_name,
                        capabilities,
                        writer,
                        reply,
                    } => {
                        let req =
                            JoinRequest::new(role, display_name).with_capabilities(capabilities);
                        match hub.join_peer(&req, RelaySink(writer), now) {
                            Ok(outcome) => {
                                let _ = reply.send(Ok(outcome.reply));
                                outcome.events
                            }
                            Err(code) => {
                                let _ = reply.send(Err(code));
                                Vec::new()
                            }
                        }
                    }
                    RelayCmd::Leave { peer_id } => hub.leave_peer(&peer_id, now),
                    RelayCmd::Inbound { peer_id, bytes } => {
                        hub.inbound_frame(&peer_id, &bytes, now)
                    }
                };
                for ev in events {
                    if let HubEvent::CloseSlowPeer { ws_writer, .. } = ev {
                        let _ = ws_writer.0.try_send(HubOutbound::Close {
                            code: collab::constants::WS_CLOSE_SLOW_CONSUMER,
                            reason: collab::constants::REASON_SLOW_CONSUMER,
                        });
                    }
                }
            }
        });
        StatusCode::CREATED
    }

    async fn delete_handler(
        Path(room_id): Path<String>,
        State(state): State<TestRelayState>,
    ) -> impl IntoResponse {
        state.rooms.lock().unwrap().remove(&room_id);
        StatusCode::NO_CONTENT
    }

    async fn ws_handler(
        ws: WebSocketUpgrade,
        Path(room_id): Path<String>,
        State(state): State<TestRelayState>,
    ) -> impl IntoResponse {
        let entry = state.rooms.lock().unwrap().get(&room_id).cloned();
        let Some((hashes, tx)) = entry else {
            return StatusCode::NOT_FOUND.into_response();
        };
        ws.on_upgrade(move |socket| serve_ws(socket, room_id, hashes, tx))
    }

    async fn serve_ws(
        mut socket: WebSocket,
        room_id: String,
        hashes: RoomTokenHashes,
        tx: mpsc::Sender<RelayCmd>,
    ) {
        let Some(Ok(Message::Binary(hello))) = socket.recv().await else {
            return;
        };
        let Some(auth) = authenticate_client_hello(&hello, &room_id, &hashes) else {
            return;
        };
        let (writer_tx, mut writer_rx) = mpsc::channel(128);
        let (reply_tx, reply_rx) = oneshot::channel();
        if tx
            .send(RelayCmd::Join {
                role: auth.role,
                display_name: auth.display_name,
                capabilities: auth.capabilities,
                writer: writer_tx,
                reply: reply_tx,
            })
            .await
            .is_err()
        {
            return;
        }
        let Ok(Ok(joined)) = reply_rx.await else {
            return;
        };
        let peer_id = joined.peer_info.peer_id.clone();
        let welcome = collab::encode_control_frame(&joined.to_welcome(&room_id)).unwrap();
        if socket.send(Message::Binary(welcome.into())).await.is_err() {
            let _ = tx.send(RelayCmd::Leave { peer_id }).await;
            return;
        }
        let (mut ws_tx, mut ws_rx) = socket.split();
        let writer_task = tokio::spawn(async move {
            while let Some(out) = writer_rx.recv().await {
                match out {
                    HubOutbound::Binary { bytes, .. } => {
                        if ws_tx.send(Message::Binary(bytes.into())).await.is_err() {
                            break;
                        }
                    }
                    HubOutbound::Close { .. } => break,
                }
            }
        });
        while let Some(Ok(msg)) = ws_rx.next().await {
            if let Message::Binary(bytes) = msg
                && tx
                    .send(RelayCmd::Inbound {
                        peer_id: peer_id.clone(),
                        bytes: bytes.to_vec(),
                    })
                    .await
                    .is_err()
            {
                break;
            }
        }
        writer_task.abort();
        let _ = tx.send(RelayCmd::Leave { peer_id }).await;
    }

    pub(super) fn spawn() -> (tokio::runtime::Runtime, SocketAddr) {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let addr = rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let app = Router::new()
                .route("/api/relay/rooms", axum::routing::post(register_handler))
                .route("/api/relay/rooms/{room_id}", delete(delete_handler))
                .route("/ws/room/{room_id}", get(ws_handler))
                .with_state(TestRelayState::default());
            tokio::spawn(async move {
                let _ = axum::serve(listener, app).await;
            });
            addr
        });
        (rt, addr)
    }
}

#[test]
fn desktop_relay_host_bridges_p2p_guest_and_ws_only_guest_via_forwarded_frames() {
    let (_relay_rt, relay_addr) = test_relay::spawn();
    let relay_url = format!("ws://{relay_addr}");

    // Regressão: `start_relay_host` padrão (enable_p2p: false) sem #h=
    let mut legacy_host = CollabBridge::new();
    legacy_host
        .start_relay_host(
            &relay_url,
            None,
            "Table a {}",
            &SidecarLayoutSnapshot::default(),
            "H",
        )
        .unwrap();
    let (legacy_url, _) = wait_connected_urls(&mut legacy_host);
    assert!(
        collab::InviteLink::parse(&legacy_url)
            .unwrap()
            .host_key
            .is_none()
    );
    legacy_host.stop_or_leave();

    // Host via relay com `enable_p2p: true` + convidado P2P + convidado só-WS
    let mut host = CollabBridge::new();
    host.start_relay_host_with_p2p(
        &relay_url,
        None,
        "Table users {\n  id int [pk]\n}",
        &SidecarLayoutSnapshot::default(),
        "Host",
        HostP2pOptions {
            enable_p2p: true,
            stun_servers: Vec::new(),
        },
    )
    .unwrap();
    let (editor_url, viewer_url) = wait_connected_urls(&mut host);
    let editor_parsed = collab::InviteLink::parse(&editor_url).unwrap();
    assert!(editor_parsed.host_key.is_some());
    assert!(editor_parsed.relay.is_some());

    let mut p2p_guest = CollabBridge::new();
    p2p_guest
        .join_link_with_p2p(
            &editor_url,
            "Ana",
            GuestP2pOptions {
                allow_p2p: true,
                stun_servers: Vec::new(),
            },
        )
        .unwrap();

    let mut ws_viewer = CollabBridge::new();
    ws_viewer
        .join_link_with_p2p(
            &viewer_url,
            "Bia",
            GuestP2pOptions {
                allow_p2p: false,
                stun_servers: Vec::new(),
            },
        )
        .unwrap();

    wait_until(8000, || {
        let _ = host.poll_events();
        let _ = p2p_guest.poll_events();
        let _ = ws_viewer.poll_events();
        (p2p_guest.can_publish()
            && p2p_guest.transport_status() == TransportStatus::Rtc
            && host.transport_status() == TransportStatus::Rtc
            && ws_viewer.is_viewer())
        .then_some(())
    });
    assert_eq!(ws_viewer.transport_status(), TransportStatus::Ws);

    // Edição + presença do convidado P2P via DataChannel -> Host + Viewer só-WS (FRAME_FORWARDED 0x07)
    let p2p_edit = "Table users {\n  id int [pk]\n  email text\n}";
    p2p_guest.push_local_source(p2p_edit);
    wait_for_dbml(&mut host, p2p_edit);
    wait_for_dbml(&mut ws_viewer, p2p_edit);

    let p2p_aw = super::AwarenessDraft::from_canvas(
        Some((77.0, 88.0)),
        Some("users".into()),
        None,
        (0.0, 0.0),
        1.0,
    );
    assert!(p2p_guest.push_local_awareness_at(p2p_aw, Instant::now()));
    let viewer_saw_ana =
        wait_for_peer_cursor(&mut ws_viewer, &mut host, |p| p.info.display_name == "Ana");
    assert_eq!((viewer_saw_ana.x, viewer_saw_ana.y), (77.0, 88.0));

    // Edição do Host chega ao convidado P2P (RTC) e ao Viewer só-WS (WS)
    let host_edit = "Table users {\n  id int [pk]\n  email text\n  role text\n}";
    host.push_local_source(host_edit);
    wait_for_dbml(&mut p2p_guest, host_edit);
    wait_for_dbml(&mut ws_viewer, host_edit);

    // Fallback convergente no relay host via `force_relay()`
    p2p_guest.force_relay();
    wait_for_rtc_status(&mut host, &mut p2p_guest, TransportStatus::Ws);
    let after_fallback = "Table users {\n  id int [pk]\n  email text\n  role text\n  org text\n}";
    p2p_guest.push_local_source(after_fallback);
    wait_for_dbml(&mut host, after_fallback);
    wait_for_dbml(&mut ws_viewer, after_fallback);

    p2p_guest.stop_or_leave();
    ws_viewer.stop_or_leave();
    host.stop_or_leave();
}

#[test]
fn style_change_diff_and_local_style_sync_detail_config() {
    use super::{StyleChange, local_style};
    let prev = SidecarLayoutSnapshot::default();
    let mut next = SidecarLayoutSnapshot::default();
    next.detail.default = schema::DetailLevel::Keys;
    next.detail
        .tables
        .insert("users".to_string(), schema::DetailLevel::Header);

    let changes = StyleChange::diff(&prev, &next);
    assert_eq!(
        changes,
        vec![
            StyleChange::DetailDefault {
                level: Some(schema::DetailLevel::Keys),
            },
            StyleChange::TableDetail {
                key: "users".to_string(),
                level: Some(schema::DetailLevel::Header),
            },
        ]
    );

    let doc = CollabDoc::from_initial("Table users { id int }\n", &prev).unwrap();
    for ch in &changes {
        let _ = local_style(&doc, ch);
    }
    let exported = doc.export_layout();
    assert_eq!(exported.detail, next.detail);

    // Resetting back to default clears detail_default and detail:users
    let back = StyleChange::diff(&next, &prev);
    for ch in &back {
        let _ = local_style(&doc, ch);
    }
    assert!(doc.export_layout().detail.is_empty());
}
