#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use db_introspect::saved::store;
use db_introspect::saved::{
    ConnectionId, MemoryStore, Op, SavedConnection, SavedConnections, SecretStore, get_bound,
    target_bind_hash,
};
use db_introspect::{ConnectionParams, Dialect, TlsMode};
use zeroize::Zeroizing;

use super::*;
use crate::constants::SAVED_CONNECTIONS_UNDO_LIMIT;

const TEST_WAIT_TIMEOUT: Duration = Duration::from_secs(5);

fn make_conn(id: &str, name: &str, host: &str, tls: TlsMode) -> SavedConnection {
    let mut params = ConnectionParams::new(Dialect::Postgres);
    params.host = host.to_owned();
    params.port = Some(5432);
    params.database = "shop".to_owned();
    params.user = "app".to_owned();
    params.tls = tls;
    SavedConnection::from_params(&params, ConnectionId::new(id), name, None).unwrap()
}

#[test]
fn create_and_immediate_rename_executes_in_fifo_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let secrets = Arc::new(MemoryStore::new());
    let mut ctrl = SavedConnectionsController::new(path.clone(), secrets).unwrap();

    let id = ConnectionId::new("conn_x");
    let _g1 = ctrl.add_connection(
        make_conn("conn_x", "Initial", "127.0.0.1", TlsMode::Auto),
        None,
    );
    // Immediately enqueue rename right after create, before waiting for create to finish.
    let g2 = ctrl.rename_connection(id.clone(), "Renamed X", 1);

    let events = ctrl.wait_for_generation(g2, TEST_WAIT_TIMEOUT).unwrap();
    assert_eq!(events.len(), 2);
    assert!(matches!(
        events[0],
        OpEvent::StateUpdated { generation: 1, .. }
    ));
    assert!(matches!(
        events[1],
        OpEvent::StateUpdated { generation: 2, .. }
    ));

    let conn = ctrl.state().connection(&id).unwrap();
    assert_eq!(conn.name, "Renamed X");
    assert_eq!(conn.rev, 2);

    // Verify persisted state on disk matches.
    let on_disk = store::load(&path).unwrap();
    assert_eq!(on_disk.connections.len(), 1);
    assert_eq!(on_disk.connections[0].name, "Renamed X");
}

#[test]
fn delete_with_saved_password_and_immediate_undo_restores_connection_and_bound_secret() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let secrets = Arc::new(MemoryStore::new());
    let mut ctrl =
        SavedConnectionsController::new(path, Arc::clone(&secrets) as Arc<dyn SecretStore>)
            .unwrap();

    let id = ConnectionId::new("conn_secret");
    let g_add = ctrl.add_connection(
        make_conn("conn_secret", "Prod", "db.prod.internal", TlsMode::Verify),
        Some(Zeroizing::new("s3cr3t-pw".to_owned())),
    );
    ctrl.wait_for_generation(g_add, TEST_WAIT_TIMEOUT).unwrap();

    let added = ctrl.state().connection(&id).unwrap().clone();
    assert!(added.password_saved);
    let bind = target_bind_hash(&added);
    assert_eq!(
        get_bound(&*secrets, id.as_str(), &bind)
            .unwrap()
            .as_deref()
            .map(String::as_str),
        Some("s3cr3t-pw")
    );

    // Enqueue delete AND immediate undo back-to-back without waiting between them.
    let _g_del = ctrl.remove_connection(id.clone(), added.rev);
    let g_undo = ctrl.undo();

    let events = ctrl.wait_for_generation(g_undo, TEST_WAIT_TIMEOUT).unwrap();
    assert_eq!(events.len(), 2);
    assert!(matches!(events[0], OpEvent::StateUpdated { .. }));
    assert!(matches!(events[1], OpEvent::StateUpdated { .. }));

    // Connection and its bound password are restored.
    let restored = ctrl.state().connection(&id).unwrap();
    assert_eq!(restored.name, "Prod");
    assert!(restored.password_saved);
    let restored_pw = get_bound(&*secrets, id.as_str(), &target_bind_hash(restored))
        .unwrap()
        .expect("bound password must be restored by undo");
    assert_eq!(restored_pw.as_str(), "s3cr3t-pw");
}

#[test]
fn delete_removes_secret_from_store_after_commit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let secrets = Arc::new(MemoryStore::new());
    let mut ctrl =
        SavedConnectionsController::new(path, Arc::clone(&secrets) as Arc<dyn SecretStore>)
            .unwrap();

    let id = ConnectionId::new("conn_del");
    let g_add = ctrl.add_connection(
        make_conn(
            "conn_del",
            "Staging",
            "db.staging.internal",
            TlsMode::Verify,
        ),
        Some(Zeroizing::new("top-secret".to_owned())),
    );
    ctrl.wait_for_generation(g_add, TEST_WAIT_TIMEOUT).unwrap();

    let rev = ctrl.state().connection(&id).unwrap().rev;
    let g_del = ctrl.remove_connection(id.clone(), rev);
    ctrl.wait_for_generation(g_del, TEST_WAIT_TIMEOUT).unwrap();

    assert!(ctrl.state().connection(&id).is_none());
    assert_eq!(secrets.get(id.as_str()).unwrap(), None);
}

#[test]
fn reload_during_active_inline_rename_preserves_draft_selection_and_search() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let secrets = Arc::new(MemoryStore::new());
    let mut ctrl = SavedConnectionsController::new(path.clone(), secrets).unwrap();

    let id_a = ConnectionId::new("conn_a");
    let g1 = ctrl.add_connection(
        make_conn("conn_a", "Alpha", "127.0.0.1", TlsMode::Auto),
        None,
    );
    ctrl.wait_for_generation(g1, TEST_WAIT_TIMEOUT).unwrap();

    // User selects conn_a, types a search filter, and starts inline renaming conn_a.
    ctrl.state_mut().select(Some(id_a.clone()));
    ctrl.state_mut().set_search_query("alp");
    ctrl.state_mut().begin_rename(id_a.clone(), "Alpha Draft");

    // External process (e.g. CLI) adds conn_b to connections.json.
    store::commit(
        &path,
        &Op::AddConnection {
            connection: make_conn("conn_b", "Beta", "127.0.0.1", TlsMode::Auto),
        },
    )
    .unwrap();

    let g_reload = ctrl.reload();
    let events = ctrl
        .wait_for_generation(g_reload, TEST_WAIT_TIMEOUT)
        .unwrap();
    assert!(matches!(
        events.last(),
        Some(OpEvent::StateUpdated {
            from_reload: true,
            ..
        })
    ));

    // New connection is visible, AND inline rename draft, selection, and search survive intact.
    assert_eq!(ctrl.state().connections.connections.len(), 2);
    assert_eq!(ctrl.state().selected_id.as_ref(), Some(&id_a));
    assert_eq!(
        ctrl.state().renaming,
        Some((id_a, "Alpha Draft".to_owned()))
    );
    assert_eq!(ctrl.state().search_query, "alp");
}

#[test]
fn self_write_echo_is_ignored_by_sha256_hash() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let secrets = Arc::new(MemoryStore::new());
    let mut ctrl = SavedConnectionsController::new(path.clone(), secrets).unwrap();

    let g_add = ctrl.add_connection(make_conn("c1", "Local", "127.0.0.1", TlsMode::Auto), None);
    ctrl.wait_for_generation(g_add, TEST_WAIT_TIMEOUT).unwrap();

    // Watcher fires for our own write -> reload must emit EchoIgnored.
    let g_echo = ctrl.reload();
    let echo_events = ctrl.wait_for_generation(g_echo, TEST_WAIT_TIMEOUT).unwrap();
    assert_eq!(echo_events.len(), 1);
    assert!(matches!(echo_events[0], OpEvent::EchoIgnored { .. }));

    // External process writes a change -> next reload must apply the new state.
    store::commit(
        &path,
        &Op::AddConnection {
            connection: make_conn("c2", "External", "127.0.0.1", TlsMode::Auto),
        },
    )
    .unwrap();

    let g_ext = ctrl.reload();
    let ext_events = ctrl.wait_for_generation(g_ext, TEST_WAIT_TIMEOUT).unwrap();
    assert_eq!(ext_events.len(), 1);
    assert!(matches!(
        ext_events[0],
        OpEvent::StateUpdated {
            from_reload: true,
            ..
        }
    ));
    assert_eq!(ctrl.state().connections.connections.len(), 2);
}

#[test]
fn stale_rev_conflict_surfaces_conflict_without_overwriting_newer_state() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let secrets = Arc::new(MemoryStore::new());
    let mut ctrl = SavedConnectionsController::new(path.clone(), secrets).unwrap();

    let id = ConnectionId::new("c_conflict");
    let g_add = ctrl.add_connection(
        make_conn("c_conflict", "Original", "127.0.0.1", TlsMode::Auto),
        None,
    );
    ctrl.wait_for_generation(g_add, TEST_WAIT_TIMEOUT).unwrap();
    let stale_rev = ctrl.state().connection(&id).unwrap().rev;

    // External process renames the same connection, bumping rev to 2.
    store::commit(
        &path,
        &Op::Rename {
            id: id.clone(),
            name: "Updated Elsewhere".to_owned(),
            expected_rev: stale_rev,
        },
    )
    .unwrap();

    // Local process attempts to rename using the stale rev.
    let g_stale = ctrl.rename_connection(id.clone(), "Stale Local Name", stale_rev);
    let events = ctrl
        .wait_for_generation(g_stale, TEST_WAIT_TIMEOUT)
        .unwrap();
    assert!(matches!(events.last(), Some(OpEvent::Conflict { .. })));

    // Conflict notice is surfaced and the newer external name is adopted (not overwritten).
    assert!(ctrl.state_mut().take_conflict().is_some());
    assert_eq!(
        ctrl.state().connection(&id).unwrap().name,
        "Updated Elsewhere"
    );
    assert_eq!(
        store::load(&path).unwrap().connections[0].name,
        "Updated Elsewhere"
    );
}

#[test]
fn document_origin_detects_current_stale_and_missing_revisions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let secrets = Arc::new(MemoryStore::new());
    let mut ctrl = SavedConnectionsController::new(path, secrets).unwrap();

    let id = ConnectionId::new("c_origin");
    let g_add = ctrl.add_connection(
        make_conn("c_origin", "Analytics", "127.0.0.1", TlsMode::Auto),
        None,
    );
    ctrl.wait_for_generation(g_add, TEST_WAIT_TIMEOUT).unwrap();

    let initial_rev = ctrl.state().connection(&id).unwrap().rev;
    ctrl.state_mut().set_document_origin(Some(DocumentOrigin {
        connection_id: id.clone(),
        rev: initial_rev,
    }));
    assert!(ctrl.state().is_connection_in_use(&id));
    assert_eq!(
        ctrl.state().origin_status(),
        OriginStatus::Current {
            connection_id: id.clone(),
            rev: initial_rev,
        }
    );

    // Editing the connection bumps rev -> origin becomes Stale.
    let g_rename = ctrl.rename_connection(id.clone(), "Analytics Prod", initial_rev);
    ctrl.wait_for_generation(g_rename, TEST_WAIT_TIMEOUT)
        .unwrap();
    let new_rev = ctrl.state().connection(&id).unwrap().rev;
    assert_eq!(
        ctrl.state().origin_status(),
        OriginStatus::Stale {
            connection_id: id.clone(),
            origin_rev: initial_rev,
            current_rev: new_rev,
        }
    );

    // Removing the connection -> origin becomes Missing.
    let g_del = ctrl.remove_connection(id.clone(), new_rev);
    ctrl.wait_for_generation(g_del, TEST_WAIT_TIMEOUT).unwrap();
    assert_eq!(
        ctrl.state().origin_status(),
        OriginStatus::Missing { connection_id: id }
    );
}

#[test]
fn weak_tls_ack_is_remembered_per_id_and_rev_and_invalidated_on_rev_bump() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let secrets = Arc::new(MemoryStore::new());
    let mut ctrl = SavedConnectionsController::new(path.clone(), secrets).unwrap();

    let id = ConnectionId::new("c_remote_weak");
    let g_add = ctrl.add_connection(
        make_conn(
            "c_remote_weak",
            "Remote Weak",
            "db.example.com",
            TlsMode::Require,
        ),
        None,
    );
    ctrl.wait_for_generation(g_add, TEST_WAIT_TIMEOUT).unwrap();

    // Initially needs weak-TLS confirmation.
    let conn_v1 = ctrl.state().connection(&id).unwrap().clone();
    assert!(needs_weak_tls_warning(&conn_v1));
    assert!(ctrl.state().needs_weak_tls_confirmation(&id));

    // User confirms at rev 1.
    ctrl.state_mut()
        .acknowledge_weak_tls(id.clone(), conn_v1.rev);
    assert!(!ctrl.state().needs_weak_tls_confirmation(&id));

    // External addition of another connection does NOT invalidate c_remote_weak's ack (same rev).
    store::commit(
        &path,
        &Op::AddConnection {
            connection: make_conn("c_other", "Other", "127.0.0.1", TlsMode::Auto),
        },
    )
    .unwrap();
    let g_reload = ctrl.reload();
    ctrl.wait_for_generation(g_reload, TEST_WAIT_TIMEOUT)
        .unwrap();
    assert!(!ctrl.state().needs_weak_tls_confirmation(&id));

    // Updating the connection (e.g., changing host or TLS) bumps rev -> ack is invalidated!
    let mut updated = conn_v1.clone();
    updated.host = "db2.example.com".to_owned();
    let g_upd = ctrl.update_connection(&conn_v1, updated, None);
    ctrl.wait_for_generation(g_upd, TEST_WAIT_TIMEOUT).unwrap();
    assert!(ctrl.state().needs_weak_tls_confirmation(&id));
}

#[test]
fn stale_generation_events_are_discarded_by_state() {
    let mut state = SavedConnectionsState::new();
    let newer = OpEvent::StateUpdated {
        generation: 5,
        state: SavedConnections::default(),
        undo_len: 1,
        from_reload: false,
    };
    assert!(state.apply_event(&newer));
    assert_eq!(state.applied_generation, 5);

    let older = OpEvent::Error {
        generation: 3,
        message: "stale error".to_owned(),
        undo_len: 0,
    };
    assert!(!state.apply_event(&older));
    assert_eq!(state.applied_generation, 5);
    assert!(state.last_error.is_none());
}

#[test]
fn undo_stack_is_capped_at_saved_connections_undo_limit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let secrets = Arc::new(MemoryStore::new());
    let mut ctrl = SavedConnectionsController::new(path, secrets).unwrap();

    let mut last_gen = 0;
    for i in 0..(SAVED_CONNECTIONS_UNDO_LIMIT + 5) {
        let conn = make_conn(
            &format!("c_{i}"),
            &format!("Conn {i}"),
            "127.0.0.1",
            TlsMode::Auto,
        );
        last_gen = ctrl.add_connection(conn, None);
    }
    ctrl.wait_for_generation(last_gen, TEST_WAIT_TIMEOUT)
        .unwrap();
    assert_eq!(ctrl.state().undo_len, SAVED_CONNECTIONS_UNDO_LIMIT);
}

#[test]
fn conflict_while_saving_new_password_rolls_back_secret_without_orphan() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let secrets = Arc::new(MemoryStore::new());
    let mut ctrl =
        SavedConnectionsController::new(path.clone(), Arc::clone(&secrets) as Arc<dyn SecretStore>)
            .unwrap();

    let id = ConnectionId::new("c_rollback");
    let g_add = ctrl.add_connection(
        make_conn("c_rollback", "DB", "db.example.com", TlsMode::Verify),
        None,
    );
    ctrl.wait_for_generation(g_add, TEST_WAIT_TIMEOUT).unwrap();
    let stale_prev = ctrl.state().connection(&id).unwrap().clone();

    // External process edits connection, bumping rev to 2.
    store::commit(
        &path,
        &Op::Rename {
            id: id.clone(),
            name: "Renamed Externally".to_owned(),
            expected_rev: stale_prev.rev,
        },
    )
    .unwrap();

    // Local process tries to update + save password against stale_prev -> Conflict -> secret must
    // be rolled back so no orphan secret remains in MemoryStore.
    let mut updated = stale_prev.clone();
    updated.name = "Local Edit".to_owned();
    let g_upd = ctrl.update_connection(
        &stale_prev,
        updated,
        Some(Zeroizing::new("should-not-stick".to_owned())),
    );
    let events = ctrl.wait_for_generation(g_upd, TEST_WAIT_TIMEOUT).unwrap();
    assert!(matches!(events.last(), Some(OpEvent::Conflict { .. })));
    assert_eq!(secrets.get(id.as_str()).unwrap(), None);
}

#[test]
fn panel_listing_is_flat_without_groups_and_expands_groups_on_search() {
    use super::panel_vm::{PanelListing, build_panel_listing, format_secondary_line};
    use db_introspect::saved::ConnectionGroup;

    let mut state = SavedConnections::default();
    state
        .connections
        .push(make_conn("b", "Beta", "db.beta.local", TlsMode::Auto));
    state
        .connections
        .push(make_conn("a", "Alpha", "db.alpha.local", TlsMode::Auto));

    // Sem grupos: lista plana ordenada alfabeticamente
    match build_panel_listing(&state, "") {
        PanelListing::Flat(items) => {
            let names: Vec<&str> = items.iter().map(|c| c.name.as_str()).collect();
            assert_eq!(names, vec!["Alpha", "Beta"]);
            assert_eq!(format_secondary_line(&items[0]), "db.alpha.local:5432/shop");
        }
        PanelListing::Grouped(_) => panic!("expected flat listing when no groups exist"),
    }

    // Com grupo recolhido + busca: busca expande grupo que contém o resultado
    let gid = GroupId::new("g1");
    state.groups.push(ConnectionGroup {
        id: gid.clone(),
        name: "Prod".to_owned(),
        collapsed: true,
        rev: 1,
    });
    state.connections[0].group = Some(gid);

    match build_panel_listing(&state, "beta") {
        PanelListing::Grouped(sections) => {
            assert_eq!(sections.len(), 1);
            assert!(!sections[0].collapsed);
            assert_eq!(sections[0].connections[0].name, "Beta");
        }
        PanelListing::Flat(_) => panic!("expected grouped listing when groups exist"),
    }
}

#[test]
fn focus_decides_undo_routing_and_toasts_pause_on_hover() {
    use super::panel_vm::{
        LastUnsavedConnection, PanelToast, masked_connection_url, reveal_file_command,
        should_route_undo_to_panel,
    };

    assert!(should_route_undo_to_panel(true, true));
    assert!(!should_route_undo_to_panel(false, true));
    assert!(!should_route_undo_to_panel(true, false));

    let mut undo_toast = PanelToast::undo(1, "Conexão A apagada");
    undo_toast.paused = true;
    assert!(!undo_toast.tick(Duration::from_secs(20)));
    undo_toast.paused = false;
    assert!(undo_toast.tick(Duration::from_secs(9)));

    let post_toast = PanelToast::post_connect(
        2,
        LastUnsavedConnection {
            suggested_name: "postgres@localhost/app".to_owned(),
            params: db_introspect::ConnectionParams::new(Dialect::Postgres),
            schemas: vec![],
        },
    );
    assert!(post_toast.message.contains("postgres@localhost/app"));

    let conn = make_conn("c_mask", "Masked", "db.local", TlsMode::Auto);
    let masked = masked_connection_url(&conn);
    assert!(masked.contains("db.local"));

    let (prog, args) =
        reveal_file_command(std::path::Path::new("/tmp/db-modeling/connections.json"));
    assert_ne!(prog, "");
    assert_ne!(args.len(), 0);
}

#[test]
fn resolve_saved_password_detects_missing_and_target_changed() {
    use super::panel_vm::{ResolvedSecret, resolve_saved_password};
    use db_introspect::saved::{set_bound, target_bind_hash};

    let store = MemoryStore::new();
    let mut conn = make_conn("c_sec", "Prod", "db.example.com", TlsMode::Verify);
    conn.password_saved = true;

    // D5: password_saved=true mas ausente no cofre
    assert_eq!(
        resolve_saved_password(&conn, &store),
        ResolvedSecret::MissingInVault
    );

    // Salva vinculado ao destino atual
    let bind = target_bind_hash(&conn);
    set_bound(&store, conn.id.as_str(), "s3cr3t", &bind).unwrap();
    match resolve_saved_password(&conn, &store) {
        ResolvedSecret::Found(sec) => assert_eq!(sec.expose(), "s3cr3t"),
        other => panic!("expected Found, got {other:?}"),
    }

    // Destino mudou -> TargetChanged (ticket 12)
    conn.host = "evil.example.com".to_owned();
    assert_eq!(
        resolve_saved_password(&conn, &store),
        ResolvedSecret::TargetChanged
    );
}
