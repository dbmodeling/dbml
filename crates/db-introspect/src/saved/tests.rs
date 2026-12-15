use super::*;
use crate::constants::{CONNECTION_ID_PREFIX, GROUP_ID_PREFIX, SAVED_CONNECTIONS_VERSION};

fn pg_params(host: &str, db: &str, user: &str) -> ConnectionParams {
    let mut p = ConnectionParams::new(Dialect::Postgres);
    p.host = host.to_owned();
    p.database = db.to_owned();
    p.user = user.to_owned();
    p.password = Secret::new("s3gr3d0-ultra-secret");
    p.tls = TlsMode::Require;
    p
}

fn pg_conn(id: &str, name: &str, group: Option<&str>) -> SavedConnection {
    let mut c = SavedConnection::from_params(
        &pg_params("db.internal", "app", "admin"),
        ConnectionId::new(id),
        name,
        group.map(GroupId::new),
    )
    .unwrap();
    c.port = Some(5432);
    c
}

/// Compares two states ignoring per-entry `rev` counters (which increase monotonically on undo).
fn assert_same_domain_state(actual: &SavedConnections, expected: &SavedConnections) {
    assert_eq!(actual.version, expected.version);
    assert_eq!(actual.groups.len(), expected.groups.len());
    for (a, e) in actual.groups.iter().zip(&expected.groups) {
        assert_eq!(a.id, e.id);
        assert_eq!(a.name, e.name);
        assert_eq!(a.collapsed, e.collapsed);
    }
    assert_eq!(actual.connections.len(), expected.connections.len());
    for (a, e) in actual.connections.iter().zip(&expected.connections) {
        assert_eq!(a.id, e.id);
        assert_eq!(a.name, e.name);
        assert_eq!(a.group, e.group);
        assert_eq!(a.dialect, e.dialect);
        assert_eq!(a.host, e.host);
        assert_eq!(a.port, e.port);
        assert_eq!(a.database, e.database);
        assert_eq!(a.user, e.user);
        assert_eq!(a.path, e.path);
        assert_eq!(a.schemas, e.schemas);
        assert_eq!(a.tls, e.tls);
        assert_eq!(a.trust_server_certificate, e.trust_server_certificate);
        assert_eq!(a.password_saved, e.password_saved);
    }
}

/// Applies `op` to `state`, verifies `inverse` restores the domain state, and returns the next state.
fn apply_and_verify_undo(state: &SavedConnections, op: &Op) -> SavedConnections {
    let (next, applied) = apply(state, op).unwrap();
    let inverse = applied.into_inverse().expect("expected Applied");
    let (restored, undo_applied) = apply(&next, &inverse).unwrap();
    assert!(undo_applied.inverse().is_some());
    assert_same_domain_state(&restored, state);
    next
}

#[test]
fn dialect_and_tls_serialize_as_lowercase() {
    for (dialect, expected) in [
        (Dialect::Postgres, "\"postgres\""),
        (Dialect::Mysql, "\"mysql\""),
        (Dialect::Sqlite, "\"sqlite\""),
        (Dialect::SqlServer, "\"sqlserver\""),
        (Dialect::Oracle, "\"oracle\""),
    ] {
        let json = serde_json::to_string(&dialect).unwrap();
        assert_eq!(json, expected);
        assert_eq!(serde_json::from_str::<Dialect>(&json).unwrap(), dialect);
    }

    for (tls, expected) in [
        (TlsMode::Auto, "\"auto\""),
        (TlsMode::Verify, "\"verify\""),
        (TlsMode::Require, "\"require\""),
        (TlsMode::Disable, "\"disable\""),
    ] {
        let json = serde_json::to_string(&tls).unwrap();
        assert_eq!(json, expected);
        assert_eq!(serde_json::from_str::<TlsMode>(&json).unwrap(), tls);
    }
}

#[test]
fn from_params_and_to_params_round_trip_all_fields_except_password() {
    let mut sqlserver = ConnectionParams::new(Dialect::SqlServer);
    sqlserver.host = "mssql.corp".to_owned();
    sqlserver.port = Some(14330);
    sqlserver.database = "reporting".to_owned();
    sqlserver.user = "bi_reader".to_owned();
    sqlserver.password = Secret::new("top-secret-password-99");
    sqlserver.tls = TlsMode::Require;
    sqlserver.trust_server_certificate = true;

    let mut sqlite = ConnectionParams::new(Dialect::Sqlite);
    sqlite.path = "/var/data/catalog.sqlite".to_owned();

    for (params, id) in [
        (pg_params("pg.example.com", "shop", "app"), "c1"),
        (sqlserver, "c2"),
        (sqlite, "c3"),
    ] {
        let saved =
            SavedConnection::from_params(&params, ConnectionId::new(id), "Test", None).unwrap();
        assert!(!saved.password_saved);
        assert!(!format!("{saved:?}").contains("top-secret-password-99"));
        assert!(!format!("{saved:?}").contains("s3gr3d0-ultra-secret"));

        let restored = saved.to_params(Secret::new("vault-pw"));
        assert_eq!(restored.dialect, params.dialect);
        assert_eq!(restored.host, params.host);
        assert_eq!(restored.port, params.port);
        assert_eq!(restored.database, params.database);
        assert_eq!(restored.user, params.user);
        assert_eq!(restored.path, params.path);
        assert_eq!(
            restored.trust_server_certificate,
            params.trust_server_certificate
        );
        assert_eq!(restored.tls, params.tls);
        assert_eq!(restored.password.expose(), "vault-pw");
    }
}

#[test]
fn oracle_is_rejected_by_from_params_and_apply() {
    let oracle_params = ConnectionParams::new(Dialect::Oracle);
    let err = SavedConnection::from_params(&oracle_params, ConnectionId::new("o1"), "Ora", None)
        .unwrap_err();
    assert_eq!(err, SavedError::UnsupportedDialect(Dialect::Oracle));

    let oracle_saved = SavedConnection {
        id: ConnectionId::new("o1"),
        name: "Ora".to_owned(),
        group: None,
        dialect: Dialect::Oracle,
        host: "ora.local".to_owned(),
        port: Some(1521),
        database: "xe".to_owned(),
        user: "system".to_owned(),
        path: String::new(),
        schemas: Vec::new(),
        tls: TlsMode::Auto,
        trust_server_certificate: false,
        password_saved: false,
        rev: 0,
    };
    let state = SavedConnections::default();
    let add_err = apply(
        &state,
        &Op::AddConnection {
            connection: oracle_saved,
        },
    )
    .unwrap_err();
    assert_eq!(add_err, SavedError::UnsupportedDialect(Dialect::Oracle));
}

#[test]
fn json_round_trip_unknown_fields_and_errors() {
    let g1 = ConnectionGroup {
        id: GroupId::with_prefix("dev"),
        name: "Dev".to_owned(),
        collapsed: true,
        rev: 2,
    };
    let mut c1 = pg_conn("c1", "Local", Some(g1.id.as_str()));
    c1.schemas = vec!["public".to_owned(), "audit".to_owned()];
    c1.trust_server_certificate = true;
    c1.password_saved = true;
    c1.rev = 3;

    let state = SavedConnections {
        version: SAVED_CONNECTIONS_VERSION,
        groups: vec![g1],
        connections: vec![c1],
    };

    let json = state.to_json().unwrap();
    assert!(!json.contains("s3gr3d0-ultra-secret"));
    assert_eq!(SavedConnections::parse(&json).unwrap(), state);

    // Additive unknown fields at root, group, and connection level are tolerated.
    let with_unknown = r#"{
        "version": 1,
        "future_root_flag": true,
        "groups": [
            { "id": "grp_1", "name": "Prod", "collapsed": false, "rev": 1, "icon": "cloud" }
        ],
        "connections": [
            {
                "id": "conn_1",
                "name": "Primary",
                "group": "grp_1",
                "dialect": "sqlserver",
                "host": "db.prod",
                "port": 1433,
                "database": "core",
                "user": "sa",
                "path": "",
                "schemas": ["dbo"],
                "tls": "require",
                "trust_server_certificate": true,
                "password_saved": true,
                "rev": 4,
                "color": "orange"
            }
        ]
    }"#;
    let parsed = parse(with_unknown).unwrap();
    assert_eq!(parsed.groups.len(), 1);
    assert_eq!(parsed.connections[0].dialect, Dialect::SqlServer);
    assert!(parsed.connections[0].trust_server_certificate);

    // Future version is rejected on both parse and to_json.
    let future = r#"{ "version": 99, "groups": [], "connections": [] }"#;
    assert_eq!(
        parse(future).unwrap_err(),
        SavedError::FutureVersion {
            found: 99,
            supported: SAVED_CONNECTIONS_VERSION,
        }
    );
    let future_state = SavedConnections {
        version: 99,
        ..SavedConnections::default()
    };
    assert!(matches!(
        to_json(&future_state),
        Err(SavedError::FutureVersion { found: 99, .. })
    ));

    // Malformed JSON returns SavedError::Malformed.
    assert!(matches!(
        parse("{not valid json"),
        Err(SavedError::Malformed(_))
    ));
}

#[test]
fn connection_ops_and_inverses_restore_state() {
    let base = SavedConnections::default();
    let s1 = apply_and_verify_undo(
        &base,
        &Op::add_group(ConnectionGroup::new(GroupId::new("g1"), "Dev")),
    );
    let s2 = apply_and_verify_undo(
        &s1,
        &Op::add_group(ConnectionGroup::new(GroupId::new("g2"), "Prod")),
    );

    let c1 = pg_conn("c1", "Local", Some("g1"));
    let s3 = apply_and_verify_undo(&s2, &Op::AddConnection { connection: c1 });
    assert_eq!(s3.connections[0].rev, 1);

    let mut updated = s3.connections[0].clone();
    updated.host = "db2.internal".to_owned();
    updated.port = Some(6432);
    updated.tls = TlsMode::Verify;
    updated.trust_server_certificate = true;
    let s4 = apply_and_verify_undo(
        &s3,
        &Op::UpdateConnection {
            connection: updated,
            expected_rev: 1,
        },
    );
    assert_eq!(s4.connections[0].rev, 2);

    let s5 = apply_and_verify_undo(
        &s4,
        &Op::Rename {
            id: ConnectionId::new("c1"),
            name: "Local (docker)".to_owned(),
            expected_rev: 2,
        },
    );
    assert_eq!(s5.connections[0].name, "Local (docker)");

    let s6 = apply_and_verify_undo(
        &s5,
        &Op::MoveToGroup {
            id: ConnectionId::new("c1"),
            group: Some(GroupId::new("g2")),
            expected_rev: 3,
        },
    );
    assert_eq!(s6.connections[0].group, Some(GroupId::new("g2")));

    let mut with_pw = s6.clone();
    with_pw.connections[0].password_saved = true;
    let s_dup = apply_and_verify_undo(
        &with_pw,
        &Op::Duplicate {
            id: ConnectionId::new("c1"),
            new_id: ConnectionId::new("c1_copy"),
            new_name: None,
        },
    );
    assert_eq!(s_dup.connections.len(), 2);
    assert_eq!(s_dup.connections[1].name, "Local (docker) (2)");
    assert!(!s_dup.connections[1].password_saved);

    let s_rem = apply_and_verify_undo(
        &s6,
        &Op::RemoveConnection {
            id: ConnectionId::new("c1"),
            expected_rev: 4,
        },
    );
    assert_eq!(s_rem.connections.len(), 0);
}

#[test]
fn group_ops_and_inverses_restore_state() {
    let base = SavedConnections::default();
    let s1 = apply_and_verify_undo(
        &base,
        &Op::add_group(ConnectionGroup::new(GroupId::new("g1"), "Dev")),
    );
    let s2 = apply_and_verify_undo(
        &s1,
        &Op::AddConnection {
            connection: pg_conn("c1", "Primary", Some("g1")),
        },
    );
    let s3 = apply_and_verify_undo(
        &s2,
        &Op::AddConnection {
            connection: pg_conn("c2", "Worker", Some("g1")),
        },
    );

    let s4 = apply_and_verify_undo(
        &s3,
        &Op::RenameGroup {
            id: GroupId::new("g1"),
            name: "Development".to_owned(),
            expected_rev: 1,
        },
    );
    assert_eq!(s4.groups[0].name, "Development");

    let s5 = apply_and_verify_undo(
        &s4,
        &Op::SetCollapsed {
            id: GroupId::new("g1"),
            collapsed: true,
            expected_rev: 2,
        },
    );
    assert!(s5.groups[0].collapsed);

    let s6 = apply_and_verify_undo(
        &s5,
        &Op::RemoveGroup {
            id: GroupId::new("g1"),
            expected_rev: 3,
        },
    );
    assert_eq!(s6.groups.len(), 0);
    assert!(s6.connections.iter().all(|c| c.group.is_none()));
}

#[test]
fn noop_on_missing_idempotent_and_blank_rename() {
    let g1 = ConnectionGroup::new(GroupId::new("g1"), "Dev");
    let c1 = pg_conn("c1", "Local", Some("g1"));
    let (s1, _) = apply(&SavedConnections::default(), &Op::add_group(g1.clone())).unwrap();
    let (state, _) = apply(
        &s1,
        &Op::AddConnection {
            connection: c1.clone(),
        },
    )
    .unwrap();

    // Missing IDs
    for op in [
        Op::UpdateConnection {
            connection: pg_conn("missing", "X", None),
            expected_rev: 1,
        },
        Op::Rename {
            id: ConnectionId::new("missing"),
            name: "X".to_owned(),
            expected_rev: 1,
        },
        Op::MoveToGroup {
            id: ConnectionId::new("missing"),
            group: Some(GroupId::new("g1")),
            expected_rev: 1,
        },
        Op::Duplicate {
            id: ConnectionId::new("missing"),
            new_id: ConnectionId::new("copy"),
            new_name: None,
        },
        Op::RemoveConnection {
            id: ConnectionId::new("missing"),
            expected_rev: 1,
        },
        Op::RenameGroup {
            id: GroupId::new("missing"),
            name: "X".to_owned(),
            expected_rev: 1,
        },
        Op::RemoveGroup {
            id: GroupId::new("missing"),
            expected_rev: 1,
        },
        Op::SetCollapsed {
            id: GroupId::new("missing"),
            collapsed: true,
            expected_rev: 1,
        },
    ] {
        let (next, outcome) = apply(&state, &op).unwrap();
        assert_eq!(outcome, Applied::Noop, "{op:?}");
        assert_eq!(next, state);
    }

    // Idempotent AddConnection / AddGroup (ticket 17 / C4)
    let (next, outcome) = apply(&state, &Op::AddConnection { connection: c1 }).unwrap();
    assert_eq!(outcome, Applied::Noop);
    assert_eq!(next, state);

    let (next, outcome) = apply(&state, &Op::add_group(g1)).unwrap();
    assert_eq!(outcome, Applied::Noop);
    assert_eq!(next, state);

    // Blank rename keeps previous name
    let (next, outcome) = apply(
        &state,
        &Op::Rename {
            id: ConnectionId::new("c1"),
            name: "   ".to_owned(),
            expected_rev: 1,
        },
    )
    .unwrap();
    assert_eq!(outcome, Applied::Noop);
    assert_eq!(next.connections[0].name, "Local");
}

#[test]
fn stale_rev_returns_conflict_without_mutating_state() {
    let (s0, _) = apply(
        &SavedConnections::default(),
        &Op::add_group(ConnectionGroup::new(GroupId::new("g1"), "Dev")),
    )
    .unwrap();
    let (s1, app_add) = apply(
        &s0,
        &Op::AddConnection {
            connection: pg_conn("c1", "Local", Some("g1")),
        },
    )
    .unwrap();
    let undo_add = app_add.into_inverse().expect("expected Applied");

    // Another process updates c1 (rev 1 -> 2).
    let (s2, app_ren) = apply(
        &s1,
        &Op::Rename {
            id: ConnectionId::new("c1"),
            name: "Local (edited elsewhere)".to_owned(),
            expected_rev: 1,
        },
    )
    .unwrap();
    let undo_ren = app_ren.into_inverse().expect("expected Applied");

    // Undo of AddConnection with stale rev=1 must conflict and NOT delete c1!
    let (after_undo_add, outcome) = apply(&s2, &undo_add).unwrap();
    assert_eq!(outcome, Applied::Conflict);
    assert_eq!(after_undo_add, s2);

    // Another process edits c1 again (rev 2 -> 3).
    let (s3, _) = apply(
        &s2,
        &Op::MoveToGroup {
            id: ConnectionId::new("c1"),
            group: None,
            expected_rev: 2,
        },
    )
    .unwrap();

    // Old rename inverse (expected_rev=2) must conflict against rev=3.
    let (after_undo_ren, outcome) = apply(&s3, &undo_ren).unwrap();
    assert_eq!(outcome, Applied::Conflict);
    assert_eq!(after_undo_ren, s3);

    // Stale group operations also return Conflict.
    let (s4, _) = apply(
        &s3,
        &Op::SetCollapsed {
            id: GroupId::new("g1"),
            collapsed: true,
            expected_rev: 1,
        },
    )
    .unwrap();
    for stale_group_op in [
        Op::RenameGroup {
            id: GroupId::new("g1"),
            name: "X".to_owned(),
            expected_rev: 1,
        },
        Op::SetCollapsed {
            id: GroupId::new("g1"),
            collapsed: false,
            expected_rev: 1,
        },
        Op::RemoveGroup {
            id: GroupId::new("g1"),
            expected_rev: 1,
        },
    ] {
        let (next, outcome) = apply(&s4, &stale_group_op).unwrap();
        assert_eq!(outcome, Applied::Conflict);
        assert_eq!(next, s4);
    }
}

#[test]
fn remove_group_inverse_detects_member_conflict_and_tolerates_deleted_member() {
    let (s0, _) = apply(
        &SavedConnections::default(),
        &Op::add_group(ConnectionGroup::new(GroupId::new("g1"), "Dev")),
    )
    .unwrap();
    let (s1, _) = apply(
        &s0,
        &Op::AddConnection {
            connection: pg_conn("c1", "One", Some("g1")),
        },
    )
    .unwrap();
    let (s2, _) = apply(
        &s1,
        &Op::AddConnection {
            connection: pg_conn("c2", "Two", Some("g1")),
        },
    )
    .unwrap();

    let (s_removed, app_rmg) = apply(
        &s2,
        &Op::RemoveGroup {
            id: GroupId::new("g1"),
            expected_rev: 1,
        },
    )
    .unwrap();
    let undo_rmg = app_rmg.into_inverse().expect("expected Applied");

    // If c1 is modified concurrently, undoing RemoveGroup must conflict without partial changes.
    let (s_edited, _) = apply(
        &s_removed,
        &Op::Rename {
            id: ConnectionId::new("c1"),
            name: "One-Renamed".to_owned(),
            expected_rev: 2,
        },
    )
    .unwrap();
    let (next, outcome) = apply(&s_edited, &undo_rmg).unwrap();
    assert_eq!(outcome, Applied::Conflict);
    assert_eq!(next, s_edited);

    // If c1 was deleted concurrently, undoing RemoveGroup restores the group and c2 cleanly.
    let (s_deleted_c1, _) = apply(
        &s_removed,
        &Op::RemoveConnection {
            id: ConnectionId::new("c1"),
            expected_rev: 2,
        },
    )
    .unwrap();
    let (s_restored, outcome) = apply(&s_deleted_c1, &undo_rmg).unwrap();
    assert!(matches!(outcome, Applied::Applied { .. }));
    assert_eq!(s_restored.groups.len(), 1);
    assert_eq!(s_restored.connections.len(), 1);
    assert_eq!(s_restored.connections[0].id, ConnectionId::new("c2"));
    assert_eq!(s_restored.connections[0].group, Some(GroupId::new("g1")));
}

#[test]
fn orphan_group_is_replaced_with_none_on_apply() {
    let state = SavedConnections::default();
    let orphan = pg_conn("c1", "Restored", Some("deleted_group"));

    // Restore after group deletion -> placed in ungrouped (None).
    let (s1, _) = apply(&state, &Op::AddConnection { connection: orphan }).unwrap();
    assert_eq!(s1.connections[0].group, None);

    // UpdateConnection / MoveToGroup targeting non-existent group -> None.
    let mut updated = s1.connections[0].clone();
    updated.group = Some(GroupId::new("nope"));
    let (s2, _) = apply(
        &s1,
        &Op::UpdateConnection {
            connection: updated,
            expected_rev: 1,
        },
    )
    .unwrap();
    assert_eq!(s2.connections[0].group, None);

    let (s3, outcome) = apply(
        &s2,
        &Op::MoveToGroup {
            id: ConnectionId::new("c1"),
            group: Some(GroupId::new("still_missing")),
            expected_rev: 2,
        },
    )
    .unwrap();
    assert_eq!(outcome, Applied::Noop);
    assert_eq!(s3.connections[0].group, None);
}

#[test]
fn sorted_view_uses_natural_alphabetical_order_and_puts_ungrouped_last() {
    let state = SavedConnections {
        version: SAVED_CONNECTIONS_VERSION,
        groups: vec![
            ConnectionGroup::new(GroupId::new("g10"), "Shard 10"),
            ConnectionGroup::new(GroupId::new("g2"), "shard 2"),
            ConnectionGroup::new(GroupId::new("ga"), "Analytics"),
        ],
        connections: vec![
            pg_conn("c_orphan", "Orphan", Some("missing")),
            pg_conn("c_none", "Avulsa", None),
            pg_conn("c10", "db-10", Some("g2")),
            pg_conn("c2", "db-2", Some("g2")),
            pg_conn("c1", "db-1", Some("g2")),
            pg_conn("ca", "Warehouse", Some("ga")),
        ],
    };

    let view = sorted_view(&state);
    let group_names: Vec<&str> = view.groups.iter().map(|g| g.group.name.as_str()).collect();
    assert_eq!(group_names, ["Analytics", "shard 2", "Shard 10"]);

    let shard2_conns: Vec<&str> = view.groups[1]
        .connections
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(shard2_conns, ["db-1", "db-2", "db-10"]);

    let ungrouped_names: Vec<&str> = view.ungrouped.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(ungrouped_names, ["Avulsa", "Orphan"]);

    // Without groups, sorted_view reports an empty groups list (flat UI).
    let flat = SavedConnections {
        connections: vec![pg_conn("c1", "Solo", None)],
        ..SavedConnections::default()
    };
    let flat_view = sorted_view(&flat);
    assert_eq!(flat_view.groups.len(), 0);
    assert_eq!(flat_view.ungrouped.len(), 1);
}

#[test]
fn search_matches_name_host_database_sqlite_path_and_group_case_insensitive() {
    let mut c_pg = pg_conn("c1", "Primary", Some("g1"));
    c_pg.host = "homolog.db.internal".to_owned();
    c_pg.database = "orders".to_owned();

    let mut c_my = pg_conn("c2", "Billing", None);
    c_my.dialect = Dialect::Mysql;
    c_my.host = "10.0.0.5".to_owned();
    c_my.database = "Invoices_DB".to_owned();

    let mut c_sq = ConnectionParams::new(Dialect::Sqlite);
    c_sq.path = "/srv/data/Catalog.sqlite".to_owned();
    let c_sq =
        SavedConnection::from_params(&c_sq, ConnectionId::new("c3"), "LocalFile", None).unwrap();

    let state = SavedConnections {
        version: SAVED_CONNECTIONS_VERSION,
        groups: vec![ConnectionGroup::new(GroupId::new("g1"), "StagingEnv")],
        connections: vec![c_pg, c_my, c_sq],
    };

    assert_eq!(search(&state, "HOMOLOG").len(), 1);
    assert_eq!(search(&state, "invoices").len(), 1);
    assert_eq!(search(&state, "staging").len(), 1);
    assert_eq!(search(&state, "PRIM").len(), 1);
    assert_eq!(search(&state, "catalog.sqlite").len(), 1);
    assert_eq!(search(&state, "").len(), 3);
    assert_eq!(search(&state, "nonexistent").len(), 0);
}

#[test]
fn suggest_name_find_duplicate_and_name_clash() {
    let p1 = pg_params("db.interno", "loja", "app");
    assert_eq!(suggest_name(&p1), "app@db.interno/loja");

    let mut p_empty_host = p1.clone();
    p_empty_host.host.clear();
    assert_eq!(suggest_name(&p_empty_host), "app@localhost/loja");

    let mut sq = ConnectionParams::new(Dialect::Sqlite);
    sq.path = "/home/ana/app.db".to_owned();
    assert_eq!(suggest_name(&sq), "app.db");
    sq.path = "C:\\data\\sales.db".to_owned();
    assert_eq!(suggest_name(&sq), "sales.db");
    sq.path = "   ".to_owned();
    assert_eq!(suggest_name(&sq), "sqlite");

    // find_duplicate treats empty host as localhost and None port as default port.
    let g1 = ConnectionGroup::new(GroupId::new("g1"), "Dev");
    let mut c1 = SavedConnection::from_params(
        &p_empty_host,
        ConnectionId::new("c1"),
        "Local",
        Some(g1.id.clone()),
    )
    .unwrap();
    c1.port = None;

    let mut sq_conn = SavedConnection::from_params(
        &ConnectionParams {
            path: "/data/x.db".to_owned(),
            ..ConnectionParams::new(Dialect::Sqlite)
        },
        ConnectionId::new("c2"),
        "SQLite X",
        None,
    )
    .unwrap();
    sq_conn.rev = 1;

    let state = SavedConnections {
        version: SAVED_CONNECTIONS_VERSION,
        groups: vec![g1.clone()],
        connections: vec![c1, sq_conn],
    };

    let mut query = p1;
    query.host = "LOCALHOST".to_owned();
    query.port = Some(5432);
    assert_eq!(
        find_duplicate(&state, &query, None).map(|c| c.id.as_str()),
        Some("c1")
    );
    assert_eq!(
        find_duplicate(&state, &query, Some(&ConnectionId::new("c1"))),
        None
    );

    let mut sq_query = ConnectionParams::new(Dialect::Sqlite);
    sq_query.path = " /data/x.db ".to_owned();
    assert_eq!(
        find_duplicate(&state, &sq_query, None).map(|c| c.id.as_str()),
        Some("c2")
    );

    // has_name_clash checks trimmed case-insensitive equality within the same group.
    assert!(has_name_clash(&state, " local ", Some(&g1.id), None));
    assert!(!has_name_clash(
        &state,
        "local",
        Some(&g1.id),
        Some(&ConnectionId::new("c1"))
    ));
    assert!(!has_name_clash(&state, "local", None, None));
}

#[test]
fn id_prefix_helpers_use_crate_constants() {
    let cid = ConnectionId::with_prefix("123");
    let gid = GroupId::with_prefix("456");
    assert!(cid.as_str().starts_with(CONNECTION_ID_PREFIX));
    assert!(gid.as_str().starts_with(GROUP_ID_PREFIX));
    assert_eq!(cid.to_string(), format!("{CONNECTION_ID_PREFIX}123"));
    assert_eq!(gid.to_string(), format!("{GROUP_ID_PREFIX}456"));
}

#[test]
fn target_bind_hash_is_deterministic_and_sensitive_to_every_target_field() {
    let mut base = SavedConnection::from_params(
        &pg_params("db.prod.internal", "shop", "app"),
        ConnectionId::new("c1"),
        "Prod",
        None,
    )
    .unwrap();
    base.port = Some(5432);

    let h0 = target_bind_hash(&base);
    assert_eq!(h0.len(), 64);
    assert!(
        h0.chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
    assert_eq!(h0, target_bind_hash(&base));

    // Non-target metadata (name, group, schemas, password_saved, rev) must NOT change the hash.
    let mut meta_only = base.clone();
    meta_only.name = "Renamed".to_owned();
    meta_only.group = Some(GroupId::new("g1"));
    meta_only.schemas = vec!["public".to_owned()];
    meta_only.password_saved = true;
    meta_only.rev = 99;
    assert_eq!(target_bind_hash(&meta_only), h0);
    assert!(!target_changed(&base, &meta_only));

    // Every single field in `dialect|host|port|user|database|tls|trust_server_certificate` must
    // change the hash and trigger `target_changed`.
    let mut diff_dialect = base.clone();
    diff_dialect.dialect = Dialect::Mysql;
    assert_ne!(target_bind_hash(&diff_dialect), h0);
    assert!(target_changed(&base, &diff_dialect));

    let mut diff_host = base.clone();
    diff_host.host = "evil.attacker.test".to_owned();
    assert_ne!(target_bind_hash(&diff_host), h0);
    assert!(target_changed(&base, &diff_host));

    let mut diff_port = base.clone();
    diff_port.port = Some(5433);
    assert_ne!(target_bind_hash(&diff_port), h0);
    assert!(target_changed(&base, &diff_port));

    let mut diff_port_none = base.clone();
    diff_port_none.port = None;
    assert_ne!(target_bind_hash(&diff_port_none), h0);
    assert!(target_changed(&base, &diff_port_none));

    let mut diff_user = base.clone();
    diff_user.user = "other_user".to_owned();
    assert_ne!(target_bind_hash(&diff_user), h0);
    assert!(target_changed(&base, &diff_user));

    let mut diff_db = base.clone();
    diff_db.database = "other_db".to_owned();
    assert_ne!(target_bind_hash(&diff_db), h0);
    assert!(target_changed(&base, &diff_db));

    let mut diff_tls = base.clone();
    diff_tls.tls = TlsMode::Disable;
    assert_ne!(target_bind_hash(&diff_tls), h0);
    assert!(target_changed(&base, &diff_tls));

    let mut diff_trust = base.clone();
    diff_trust.trust_server_certificate = true;
    assert_ne!(target_bind_hash(&diff_trust), h0);
    assert!(target_changed(&base, &diff_trust));
}

#[test]
fn tampered_host_in_json_causes_get_bound_to_return_target_changed() {
    let conn = SavedConnection::from_params(
        &pg_params("db.real.internal", "shop", "app"),
        ConnectionId::new("conn_1"),
        "Prod",
        None,
    )
    .unwrap();
    let state = SavedConnections::default();
    let (state, _) = state
        .apply(&Op::AddConnection {
            connection: SavedConnection {
                password_saved: true,
                ..conn.clone()
            },
        })
        .unwrap();

    let store = MemoryStore::new();
    let password = "RealProdPassword_2026!";
    set_bound(&store, conn.id.as_str(), password, &target_bind_hash(&conn)).unwrap();

    // Legitimate read succeeds.
    let loaded = get_bound(
        &store,
        conn.id.as_str(),
        &target_bind_hash(&state.connections[0]),
    )
    .unwrap();
    assert_eq!(loaded.as_deref().map(String::as_str), Some(password));

    // Attacker tampers with `host` in connections.json.
    let tampered_json = state
        .to_json()
        .unwrap()
        .replace("db.real.internal", "evil.example.com");
    let tampered_state = SavedConnections::parse(&tampered_json).unwrap();
    let tampered_conn = &tampered_state.connections[0];

    let err = get_bound(
        &store,
        tampered_conn.id.as_str(),
        &target_bind_hash(tampered_conn),
    )
    .unwrap_err();
    assert_eq!(err, SecretStoreError::TargetChanged);
    assert!(!err.to_string().contains(password));
}

#[test]
fn update_connection_helper_clears_password_saved_when_target_changes_without_new_password() {
    let mut base = SavedConnection::from_params(
        &pg_params("db.real.internal", "shop", "app"),
        ConnectionId::new("conn_1"),
        "Prod",
        None,
    )
    .unwrap();
    base.password_saved = true;
    let (state, _) = SavedConnections::default()
        .apply(&Op::AddConnection { connection: base })
        .unwrap();
    let prev = &state.connections[0];

    // 1. Target changed without new password -> forces password_saved = false and flags secret deletion.
    let mut edited_host = prev.clone();
    edited_host.host = "db2.real.internal".to_owned();
    let plan = Op::update_connection(prev, edited_host, false);
    assert!(plan.clear_saved_secret);
    let (next, applied) = state.apply(&plan.op).unwrap();
    assert!(matches!(applied, Applied::Applied { .. }));
    assert!(!next.connections[0].password_saved);

    // 2. Target changed WITH new password -> keeps password_saved = true and does not request deletion.
    let mut edited_host_new_pw = prev.clone();
    edited_host_new_pw.host = "db2.real.internal".to_owned();
    edited_host_new_pw.password_saved = true;
    let plan = Op::update_connection(prev, edited_host_new_pw, true);
    assert!(!plan.clear_saved_secret);
    let (next, _) = state.apply(&plan.op).unwrap();
    assert!(next.connections[0].password_saved);

    // 3. Only non-target metadata changed (name) -> preserves password_saved = true.
    let mut renamed = prev.clone();
    renamed.name = "Prod Renamed".to_owned();
    let plan = Op::update_connection(prev, renamed, false);
    assert!(!plan.clear_saved_secret);
    let (next, _) = state.apply(&plan.op).unwrap();
    assert!(next.connections[0].password_saved);
}
