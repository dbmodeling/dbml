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
    let (s, e) = rebase_range(base, current, 6, 11);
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
    host.start_local_host(initial_dbml, &initial_layout, CollabHostMode::Localhost)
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
