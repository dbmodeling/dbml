use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};

use collab::constants::{
    MAX_WS_PER_IP, WS_CLOSE_ROOM_CLOSED, WS_CLOSE_ROOM_FULL, WS_CLOSE_UNAUTHORIZED,
};
use collab::{CollabDoc, PeerAwareness, PeerInfo, PeerRole, SidecarLayoutSnapshot, TablePos};

use super::client::{SessionEnd, accept_awareness, backoff_delay, close_end, room_ws_url};
use super::host::{IpSlot, IpSlots, RateWindow, bind_and_invite_host};
use super::relay::relay_http_origin;
use super::sync::{apply_local_edit, minimal_patch, rebase_range};
use super::{
    CollabBridge, CollabEvent, CollabHostMode, DisconnectReason, EventSink, RemotePeerView,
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
    };
    let mut peers = HashMap::from([(
        "p1".into(),
        RemotePeerView {
            info: peer,
            awareness: None,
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
    let mut w = RateWindow::new(2);
    let t0 = Instant::now();
    assert!(w.allow_at(t0));
    assert!(w.allow_at(t0));
    assert!(!w.allow_at(t0));
    assert!(w.allow_at(t0 + Duration::from_secs(2)));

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
        writer: tx,
        reply: reply_tx,
    });
    let (info, _) = reply_rx.try_recv().unwrap().unwrap();
    (info.peer_id, rx)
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
    collab::encode_awareness_frame(&aw, ROOM, Some(&room.room_key), &room.nonces).unwrap()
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
        let base = room.doc.dbml_text();
        room.handle_cmd(super::BridgeCommand::PushSource {
            base,
            next: next.into(),
            seq,
        });
    }
    assert!(!room.peers.contains_key(&slow));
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
            collab::decode_frame(inner, ROOM, Some(&room.room_key)).unwrap()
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
    assert!(room.peers.contains_key(&a));
}

#[test]
fn sync_step2_to_full_queue_disconnects_slow_peer_with_peer_left() {
    let (mut room, sink) = host_room();
    let (a, mut rx_a) = join(&mut room, "Ana", 16);
    let (slow, mut rx_slow) = join(&mut room, "Lento", 1);
    drain_frames(&mut rx_a);
    // enche a fila do lento sem drenar
    while rx_slow.try_recv().is_ok() {}
    let _ = room.peers[&slow]
        .writer
        .try_send(super::host::HostOutbound::Binary(vec![0]));
    sink.drain();
    let step1 = collab::encode_data_frame(
        collab::constants::FRAME_SYNC_STEP1,
        ROOM,
        &CollabDoc::with_client_id(3).encode_sync_step1(),
        Some(&room.room_key),
        &room.nonces,
    )
    .unwrap();
    inbound(&mut room, &slow, step1);
    assert!(
        !room.peers.contains_key(&slow),
        "SyncStep2 perdido = peer lento"
    );
    let left = drain_frames(&mut rx_a).into_iter().any(|f| {
        matches!(
            collab::decode_frame(&f, ROOM, None),
            Ok(collab::DecodedFrame::Control(collab::ControlMessage::PeerLeft { peer_id })) if peer_id == slow
        )
    });
    assert!(left);
    assert!(room.peers.contains_key(&a));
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
    assert!(room.peers.is_empty());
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
        let _ = room.peers.values().next().unwrap().writer.try_send(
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
    assert_eq!(room.doc.dbml_text(), "Table a {}\nTable b {}\n");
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
                .doc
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
            collab::decode_frame(&f, ROOM, Some(&room.room_key))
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
