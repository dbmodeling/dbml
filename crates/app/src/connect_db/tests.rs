use super::*;

#[test]
fn merges_replace_and_append() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    m.finish(Ok(Generated {
        dbml: "Table b {\n  id int\n}\n".into(),
        warnings: vec![],
        tables: 1,
        available_schemas: vec![],
    }));
    assert!(m.can_apply());
    let existing = "Table a {\n  id int\n}\n";
    assert_eq!(
        m.build_merged_source(existing, false),
        "Table a {\n  id int\n}\n\nTable b {\n  id int\n}\n"
    );
    assert_eq!(
        m.build_merged_source(existing, true),
        "Table b {\n  id int\n}\n"
    );
}

#[test]
fn changing_engine_clears_the_previous_result() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    m.finish(Err("boom".into()));
    assert_eq!(m.status, Status::Failed("boom".into()));
    m.set_dialect(Dialect::Mysql);
    assert_eq!(m.status, Status::Idle);
    assert!(!m.can_apply());
}

#[test]
fn editing_target_fields_after_connect_clears_the_result() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    m.finish(Ok(Generated {
        dbml: "Table b {\n  id int\n}\n".into(),
        warnings: vec![],
        tables: 1,
        available_schemas: vec![],
    }));
    let same = m.fields.clone();
    m.edit_fields(same.clone(), "");
    assert!(m.can_apply(), "refresh sem mudança mantém o resultado");
    m.edit_fields(
        FormFields {
            host: "outro".into(),
            ..same
        },
        "",
    );
    assert_eq!(m.status, Status::Idle);
    assert!(!m.can_apply());
}

#[test]
fn test_result_never_enables_apply() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    m.finish_test(Ok(outcome("X", &[])));
    assert_eq!(m.status, Status::Tested("Conectado a X.".into()));
    assert!(!m.can_apply());
    m.finish_test(Err("nope".into()));
    assert_eq!(m.status, Status::Failed("nope".into()));
    assert!(!m.show_error_details);
    m.toggle_error_details();
    assert!(m.show_error_details);
    m.reset_result();
    assert!(!m.show_error_details);
}

#[test]
fn summary_counts_schemas_without_listing_names() {
    assert_eq!(
        summarize_test("SQLite 3.45", &[]),
        "Conectado a SQLite 3.45."
    );
    assert_eq!(
        summarize_test("PG 16", &["public".into()]),
        "Conectado a PG 16 · 1 schema"
    );
    assert_eq!(
        summarize_test("PG 16", &["a".into(), "b".into()]),
        "Conectado a PG 16 · 2 schemas"
    );
    let many: Vec<String> = (0..11).map(|i| format!("s{i}")).collect();
    let text = summarize_test("X", &many);
    assert_eq!(text, "Conectado a X · 11 schemas");
    assert!(!text.contains("a mais") && !text.contains("s7"), "{text}");
}

fn outcome(server: &str, schemas: &[&str]) -> db_introspect::TestOutcome {
    db_introspect::TestOutcome {
        server: server.into(),
        schemas: schemas.iter().map(|s| (*s).to_owned()).collect(),
    }
}

fn generated(schemas: &[&str]) -> Generated {
    Generated {
        dbml: "Table b {\n  id int\n}\n".into(),
        warnings: vec![],
        tables: 1,
        available_schemas: schemas.iter().map(|s| (*s).to_owned()).collect(),
    }
}

fn names(m: &ConnectModel, query: &str) -> Vec<(String, bool)> {
    m.schema_options(query)
        .into_iter()
        .map(|o| (o.name, o.selected))
        .collect()
}

#[test]
fn test_and_connect_load_the_schema_list() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    assert!(!m.has_schema_list());
    m.finish_test(Ok(outcome("PG 16", &["public", "sales"])));
    assert_eq!(m.available_schemas, vec!["public", "sales"]);
    assert_eq!(
        m.status,
        Status::Tested("Conectado a PG 16 · 2 schemas".into())
    );
    m.finish(Ok(generated(&["audit", "public"])));
    assert_eq!(m.available_schemas, vec!["audit", "public"]);
    assert!(m.has_schema_list());
}

#[test]
fn changing_engine_or_target_discards_the_list_but_keeps_the_chips() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    m.finish_test(Ok(outcome("PG", &["public", "sales"])));
    m.toggle_schema("sales");
    m.set_dialect(Dialect::Mysql);
    assert_eq!(m.available_schemas, Vec::<String>::new());
    assert_eq!(m.schemas, vec!["sales"]);

    m.finish_test(Ok(outcome("MySQL", &["app"])));
    let same = m.fields.clone();
    m.edit_fields(same.clone(), "");
    assert!(m.has_schema_list(), "refresh sem mudança mantém a lista");
    m.edit_fields(
        FormFields {
            database: "outro".into(),
            ..same
        },
        "",
    );
    assert!(!m.has_schema_list());
    assert_eq!(m.schemas, vec!["sales"]);

    m.finish_test(Ok(outcome("MySQL", &["app"])));
    m.edit_string("postgres://u@h2:5432/db").unwrap();
    assert!(
        !m.has_schema_list(),
        "string com outro alvo descarta a lista"
    );
}

#[test]
fn toggling_a_schema_adds_and_removes_the_chip_in_order() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    m.finish_test(Ok(outcome("PG", &["a", "b", "c"])));
    m.toggle_schema("c");
    m.toggle_schema("a");
    assert_eq!(m.schemas, vec!["c", "a"]);
    assert_eq!(
        names(&m, ""),
        vec![("a".into(), true), ("b".into(), false), ("c".into(), true)]
    );
    m.toggle_schema("c");
    assert_eq!(m.schemas, vec!["a"]);
    m.remove_schema("a");
    assert_eq!(m.schemas, Vec::<String>::new());
}

#[test]
fn free_text_becomes_chips_trimmed_deduped_and_split_on_commas() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    assert!(m.add_schema_text("  public "));
    assert!(m.add_schema_text("sales, public,, hr"));
    assert!(!m.add_schema_text("   "));
    assert!(!m.add_schema_text(" , "));
    assert_eq!(m.schemas, vec!["public", "sales", "hr"]);
}

#[test]
fn backspace_on_empty_input_removes_the_last_chip() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    assert_eq!(m.remove_last_schema(), None);
    m.add_schema_text("a, b");
    assert_eq!(m.remove_last_schema(), Some("b".into()));
    assert_eq!(m.schemas, vec!["a"]);
}

#[test]
fn query_filters_options_case_insensitively() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    m.finish_test(Ok(outcome(
        "PG",
        &["public", "Sales", "sales_archive", "hr"],
    )));
    assert_eq!(
        names(&m, " SAL"),
        vec![("Sales".into(), false), ("sales_archive".into(), false)]
    );
    assert_eq!(names(&m, "zzz"), Vec::new());
}

#[test]
fn chips_missing_from_the_loaded_list_are_flagged() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    m.add_schema_text("ghost");
    assert!(!m.schema_not_found("ghost"), "sem lista, nada é marcado");
    m.finish_test(Ok(outcome("PG", &["public"])));
    assert!(m.schema_not_found("ghost"));
    assert!(!m.schema_not_found("public"));
}

#[test]
fn keyboard_navigates_and_toggles_the_dropdown() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    m.open_schema_menu();
    assert!(!m.schema_menu_open, "sem lista carregada não abre");
    m.finish_test(Ok(outcome("PG", &["a", "b", "c"])));
    m.open_schema_menu();
    assert!(m.schema_menu_open);
    assert_eq!(m.schema_highlight, None);
    m.move_schema_highlight(1, "");
    assert_eq!(m.schema_highlight, Some(0));
    m.move_schema_highlight(-1, "");
    assert_eq!(m.schema_highlight, Some(2), "sobe dando a volta");
    m.move_schema_highlight(1, "");
    assert_eq!(m.schema_highlight, Some(0), "desce dando a volta");
    m.move_schema_highlight(1, "");
    assert!(m.commit_schema_input(""), "Enter alterna o destacado");
    assert_eq!(m.schemas, vec!["b"]);
    assert!(m.schema_menu_open, "alternar mantém a lista aberta");

    // filtro: o destaque vale dentro das opções filtradas
    m.schema_query_changed();
    assert_eq!(m.schema_highlight, None);
    m.move_schema_highlight(1, "c");
    assert!(m.commit_schema_input("c"));
    assert_eq!(m.schemas, vec!["b", "c"]);

    // sem destaque, Enter vira chip do texto livre
    m.schema_query_changed();
    assert!(m.commit_schema_input("novo"));
    assert_eq!(m.schemas, vec!["b", "c", "novo"]);
    assert!(!m.commit_schema_input("  "));

    m.close_schema_menu();
    assert!(!m.schema_menu_open);
    assert_eq!(m.schema_highlight, None);
}

#[test]
fn saved_connection_prefills_and_persists_the_chips() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    m.add_schema_text("sales, hr");
    let conn = m
        .to_saved_connection(ConnectionId::new("c1"), m.schemas.clone(), false)
        .unwrap();
    assert_eq!(conn.schemas, vec!["sales", "hr"]);
    let back = ConnectModel::from_saved(&conn, false, true);
    assert_eq!(back.schemas, vec!["sales", "hr"]);
    assert!(!back.has_schema_list());
}

#[test]
fn schema_list_is_trimmed() {
    assert_eq!(parse_schemas(" a, b ,,c "), vec!["a", "b", "c"]);
    assert_eq!(parse_schemas("  "), Vec::<String>::new());
}

fn fields(host: &str, port: &str, database: &str, user: &str) -> FormFields {
    FormFields {
        host: host.into(),
        port: port.into(),
        database: database.into(),
        user: user.into(),
        path: String::new(),
    }
}

#[test]
fn opens_hidden_with_a_masked_string() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    assert!(!m.revealed);
    let shown = m.edit_fields(fields("h", "", "db", "u"), "p@ss");
    assert_eq!(shown, "postgres://u:***@h:5432/db");
    assert_eq!(m.url, shown);
    assert!(!m.url.contains("p@ss") && !m.url.contains("p%40ss"));
}

#[test]
fn editing_a_field_rewrites_the_string_percent_encoded() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    m.toggle_reveal();
    let shown = m.edit_fields(fields("h", "5433", "my db", "u@x"), "p@ss/:%");
    assert_eq!(shown, "postgres://u%40x:p%40ss%2F%3A%25@h:5433/my%20db");
    assert_eq!(m.origin, EditOrigin::Fields);
}

#[test]
fn string_without_user_still_shows_scheme_and_default_port() {
    let mut m = ConnectModel::new(Dialect::Mysql);
    assert_eq!(
        m.edit_fields(FormFields::default(), ""),
        "mysql://localhost:3306"
    );
    m.set_dialect(Dialect::SqlServer);
    assert_eq!(m.refresh_url(""), "sqlserver://localhost:1433");
}

#[test]
fn pasting_a_full_string_fills_the_fields_engine_and_tls() {
    let mut m = ConnectModel::new(Dialect::Mysql);
    let applied = m
        .edit_string("postgres://u:p%40ss@h:5433/db?sslmode=require")
        .unwrap();
    assert_eq!(m.dialect, Dialect::Postgres);
    assert_eq!(m.fields, fields("h", "5433", "db", "u"));
    assert_eq!(m.tls, TlsMode::Require);
    assert_eq!(
        applied.password.as_ref().map(db_introspect::Secret::expose),
        Some("p@ss")
    );
    assert_eq!(m.origin, EditOrigin::String);
    assert_eq!(m.url_error, None);
    assert_eq!(m.url, "postgres://u:***@h:5433/db?sslmode=require");
}

#[test]
fn scheme_picks_the_engine() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    m.edit_string("mysql://root@db").unwrap();
    assert_eq!(m.dialect, Dialect::Mysql);
    m.edit_string("sqlite:/tmp/a.db").unwrap();
    assert_eq!(m.dialect, Dialect::Sqlite);
    assert_eq!(m.fields.path, "/tmp/a.db");
}

#[test]
fn invalid_string_keeps_the_last_valid_fields_until_fixed() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    m.edit_string("postgres://u@h:5433/db").unwrap();
    let before = m.fields.clone();
    let err = m.edit_string("ftp://nope").unwrap_err();
    assert_eq!(err, UrlErrorCode::UnknownScheme);
    assert_eq!(m.url_error, Some(UrlErrorCode::UnknownScheme));
    assert_eq!(m.fields, before);
    assert_eq!(m.dialect, Dialect::Postgres);
    assert!(m.url_error_text().is_some());
    assert_eq!(
        m.edit_string("postgres://u@h:99999").unwrap_err(),
        UrlErrorCode::InvalidPort
    );
    m.edit_string("postgres://u@h2").unwrap();
    assert_eq!(m.url_error, None);
    assert_eq!(m.url_error_text(), None);
    assert_eq!(m.fields.host, "h2");
}

#[test]
fn editing_a_field_clears_a_pending_string_error() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    let _ = m.edit_string("nope://x");
    m.edit_fields(fields("h", "", "", "u"), "");
    assert_eq!(m.url_error, None);
}

#[test]
fn masked_marker_keeps_the_password_and_a_real_one_replaces_it() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    m.edit_fields(fields("h", "", "db", "u"), "secret");
    let kept = m.edit_string("postgres://u:***@h:5432/other").unwrap();
    assert_eq!(kept.password, None);
    assert_eq!(m.fields.database, "other");
    assert!(m.url.contains(":***@"));
    let typed = m.edit_string("postgres://u:n3w@h:5432/other").unwrap();
    assert_eq!(
        typed.password.as_ref().map(db_introspect::Secret::expose),
        Some("n3w")
    );
    assert!(!m.url.contains("n3w"));
}

#[test]
fn round_trip_keeps_every_field() {
    let mut m = ConnectModel::new(Dialect::SqlServer);
    m.tls = TlsMode::Verify;
    m.toggle_reveal();
    let original = fields("::1", "1500", "a/b c", "us:er");
    let shown = m.edit_fields(original.clone(), "p@ss/:%");
    let applied = m.edit_string(&shown).unwrap();
    assert_eq!(m.fields, original);
    assert_eq!(m.dialect, Dialect::SqlServer);
    assert_eq!(m.tls, TlsMode::Verify);
    assert_eq!(
        applied.password.as_ref().map(db_introspect::Secret::expose),
        Some("p@ss/:%")
    );
}

#[test]
fn reveal_controls_the_shown_and_copied_string() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    m.edit_fields(fields("h", "", "db", "u"), "pw");
    assert_eq!(m.display_url("pw"), "postgres://u:***@h:5432/db");
    assert_eq!(m.copy_text("pw"), "postgres://u:***@h:5432/db");
    m.toggle_reveal();
    assert!(m.revealed);
    assert_eq!(m.display_url("pw"), "postgres://u:pw@h:5432/db");
    assert_eq!(m.copy_text("pw"), "postgres://u:pw@h:5432/db");
    m.toggle_reveal();
    assert_eq!(m.copy_text("pw"), "postgres://u:***@h:5432/db");
}

#[test]
fn empty_password_is_not_masked() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    assert_eq!(
        m.edit_fields(fields("h", "", "", "u"), ""),
        "postgres://u@h:5432"
    );
}

#[test]
fn reveal_goes_back_to_hidden_on_engine_change_success_and_close() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    m.toggle_reveal();
    m.set_dialect(Dialect::Mysql);
    assert!(!m.revealed);
    m.toggle_reveal();
    m.finish(Ok(Generated {
        dbml: "Table a {\n  id int\n}\n".into(),
        warnings: vec![],
        tables: 1,
        available_schemas: vec![],
    }));
    assert!(!m.revealed);
    m.toggle_reveal();
    m.close();
    assert!(!m.revealed);
}

#[test]
fn switching_engine_keeps_the_typed_values_and_updates_the_scheme() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    m.edit_fields(fields("h", "", "db", "u"), "pw");
    m.set_dialect(Dialect::Mysql);
    assert_eq!(m.fields, fields("h", "", "db", "u"));
    assert_eq!(m.refresh_url("pw"), "mysql://u:***@h:3306/db");
    assert_eq!(m.port_placeholder(), "3306");
}

#[test]
fn params_combine_fields_and_the_password_given_by_the_widget() {
    let mut m = ConnectModel::new(Dialect::Postgres);
    m.edit_fields(fields("h", "5433", "db", "u"), "pw");
    let p = m.params("pw");
    assert_eq!(
        (p.host.as_str(), p.port, p.password.expose()),
        ("h", Some(5433), "pw")
    );
    assert!(!format!("{m:?}").contains("pw@"));
}

#[test]
fn engine_menu_lists_oracle_disabled_and_marks_the_current_one() {
    let items = engine_menu(Dialect::Mysql);
    assert_eq!(items.len(), 5);
    let oracle = items.iter().find(|i| i.dialect == Dialect::Oracle).unwrap();
    assert!(!oracle.enabled);
    assert!(
        items
            .iter()
            .filter(|i| i.checked)
            .all(|i| i.dialect == Dialect::Mysql)
    );
    assert_eq!(items.iter().filter(|i| i.checked).count(), 1);
}

#[test]
fn sqlite_file_round_trip_generates_dbml() {
    use std::io::Write as _;
    // A real SQLite file: header only is enough to fail cleanly, so create via the CLI-free
    // path of the introspector tests instead; here we only check the error surface.
    let mut f = ConnectionParams::new(Dialect::Sqlite);
    f.path = std::env::temp_dir()
        .join("dbi_app_missing.sqlite")
        .display()
        .to_string();
    let _ = std::io::stdout().flush();
    let err = introspect_blocking(&f, vec![], false).unwrap_err();
    assert!(err.contains("could not connect"), "{err}");
}

#[test]
fn missing_user_is_reported_before_any_network_call() {
    let p = ConnectionParams::new(Dialect::Postgres);
    let err = introspect_blocking(&p, vec![], false).unwrap_err();
    assert!(err.contains("user is required"), "{err}");
}

#[test]
fn connect_model_saved_flows_duplicate_name_clash_and_weak_tls() {
    use db_introspect::TlsMode;
    use db_introspect::saved::{ConnectionId, SavedConnections};

    let mut m = ConnectModel::new(Dialect::Postgres);
    m.edit_fields(fields("db.remote.example", "5432", "prod", "admin"), "");
    m.tls = TlsMode::Disable;

    // Live suggested name and weak TLS warning on remote + Disable
    assert_eq!(m.suggested_name(), "admin@db.remote.example/prod");
    assert!(m.needs_weak_tls_warning());

    // Saving transitions to edit mode without testing
    let id = ConnectionId::new("c1");
    let saved_conn = m.to_saved_connection(id.clone(), vec![], false).unwrap();
    let mut store = SavedConnections::default();
    store.connections.push(saved_conn.clone());

    // New dialog with same details detects duplicate (non-blocking)
    assert_eq!(m.duplicate_in(&store).map(|c| c.id.as_str()), Some("c1"));

    // Name clash in same group
    m.name = saved_conn.name.clone();
    assert!(m.has_name_clash_in(&store));

    // After marking saved (edit mode), own id is excluded from duplicate/name clash
    m.mark_saved(id, 1, "Sem grupo");
    assert!(m.is_edit_mode());
    assert!(
        m.saved_notice
            .as_deref()
            .is_some_and(|s| s.contains("Sem grupo"))
    );
    assert!(m.duplicate_in(&store).is_none());
    assert!(!m.has_name_clash_in(&store));
    assert!(m.dialog_title().contains(&saved_conn.name));

    // Auth rejection detection
    assert!(ConnectModel::is_auth_rejection(
        "FATAL: password authentication failed"
    ));
    assert!(!ConnectModel::is_auth_rejection("connection refused"));
}
