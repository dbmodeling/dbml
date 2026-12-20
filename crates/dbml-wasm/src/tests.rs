//! Testes unitários do crate `dbml-wasm` (extraídos de `lib.rs`).

use super::*;
use crate::scene::ensure_positions;
use crate::types::{MigrationRequest, SceneGeometry};
use schema::Schema;
use std::fmt::Write as _;

const DIFF_BASE: &str = "Table users {\n  id int [pk]\n}\n";

#[test]
fn parse_connection_url_impl_matches_the_introspect_request_shape() {
    let url = "postgres://app:p%40ss@db.example.com:6543/shop?sslmode=require";
    let parsed = parse_connection_url_impl(url).expect("ok");
    let json = serde_json::to_value(&parsed).expect("json");
    assert_eq!(
        json,
        serde_json::json!({
            "dialect": "postgres",
            "host": "db.example.com",
            "port": 6543,
            "database": "shop",
            "user": "app",
            "password": "p@ss",
            "path": "",
            "trust_server_certificate": false,
            "tls": "require",
            "schemas": [],
            "password_masked": false,
        })
    );
}

#[test]
fn parse_connection_url_impl_names_every_dialect_and_tls_mode() {
    for (url, dialect, tls) in [
        (
            "mariadb://u@h/d?ssl-mode=VERIFY_IDENTITY",
            "mysql",
            "verify",
        ),
        ("mssql://u@h/d?encrypt=false", "sqlserver", "disable"),
        ("sqlite:/data/app.db", "sqlite", "auto"),
    ] {
        let json = serde_json::to_value(parse_connection_url_impl(url).expect("ok")).expect("json");
        assert_eq!(
            (json["dialect"].as_str(), json["tls"].as_str()),
            (Some(dialect), Some(tls))
        );
    }
    let json = serde_json::to_value(parse_connection_url_impl("sqlite:app.db").expect("ok"))
        .expect("json");
    assert_eq!(json["path"], "app.db");
    assert_eq!(json["port"], serde_json::Value::Null);
}

#[test]
fn parse_connection_url_impl_flags_masked_password() {
    let parsed = parse_connection_url_impl("mysql://app:***@h:3306/shop").expect("ok");
    assert!(parsed.password_masked);
    assert_eq!(parsed.password.expose(), "");
}

#[test]
fn parse_connection_url_impl_reports_a_stable_code_and_message() {
    let err = parse_connection_url_impl("ftp://x").expect_err("unknown scheme");
    let json = serde_json::to_value(&err).expect("json");
    assert_eq!(
        json,
        serde_json::json!({ "code": "unknown_scheme", "message": "unknown scheme `ftp`" })
    );
    let err = parse_connection_url_impl("postgres://u@h:99999/d").expect_err("port");
    assert_eq!(err.code, "invalid_port");
    let err = parse_connection_url_impl("oracle://u@h/d").expect_err("oracle");
    assert_eq!(err.code, "unsupported_engine");
}

#[test]
fn diff_dbml_impl_reports_added_column_and_summary() {
    let head = "Table users {\n  id int [pk]\n  name varchar\n}\n";
    let result = diff_dbml_impl(DIFF_BASE, head).expect("ok");
    assert_eq!(result.summary.added, 1);
    assert_eq!(result.summary.removed, 0);
    assert_eq!(result.summary.modified, 0);
    let json = serde_json::to_value(&result).expect("json");
    assert_eq!(json["diff"]["tables"][0]["kind"], "modified");
    assert_eq!(json["summary"]["added"], 1);
}

#[test]
fn migration_sql_impl_returns_both_scripts_and_marks_destructive_warnings() {
    let mut req = MigrationRequest {
        base: "Table users {\n  id int [pk]\n  nick text\n}\n".into(),
        head: "Table users {\n  id int [pk]\n  name text\n}\n".into(),
        dialect: "postgres".into(),
        ..MigrationRequest::default()
    };
    let out = migration_sql_impl(&req).expect("ok");
    assert!(out.up.contains("DROP COLUMN"), "{}", out.up);
    assert!(out.warnings.iter().any(|w| w.destructive));
    let json = serde_json::to_value(&out).expect("json");
    let rename = json["warnings"]
        .as_array()
        .and_then(|w| w.iter().find(|w| w["code"] == "possible_rename"))
        .expect("sugestão");
    req.renames = vec![rename["target"].as_str().expect("dica").to_owned()];
    let out = migration_sql_impl(&req).expect("ok");
    assert!(out.up.contains("RENAME COLUMN"), "{}", out.up);
    assert_eq!(out.warnings, []);
    req.dialect = "db2".into();
    assert!(migration_sql_impl(&req).is_err());
}

#[test]
fn drift_report_impl_reads_from_database_to_model_and_brings_changes_back() {
    let model = "// meu modelo\nTable users {\n  id int [pk]\n}\n";
    let database = "Table users {\n  id integer [not null]\n  last_login timestamp\n  indexes {\n    id [pk, name: 'users_pkey']\n  }\n}\nTable schema_migrations {\n  v int\n}\n";
    let report = drift_report_impl(model, database, "postgres", &[]).expect("ok");
    assert_eq!(report.summary.removed, 1);
    assert_eq!(report.summary.total(), 1);
    let json = serde_json::to_string(&report.diff).expect("json");
    let updated = bring_to_model_impl(model, serde_json::from_str(&json).expect("volta"))
        .expect("modelo válido");
    assert_eq!(
        updated,
        "// meu modelo\nTable users {\n  id int [pk]\n  last_login timestamp\n}\n"
    );
    let after = drift_report_impl(&updated, database, "postgres", &[]).expect("ok");
    assert_eq!(after.summary.total(), 0);
}

#[test]
fn diff_dbml_impl_identical_sources_is_empty() {
    let result = diff_dbml_impl(DIFF_BASE, DIFF_BASE).expect("ok");
    assert!(result.diff.is_empty());
    assert_eq!(result.summary.total(), 0);
}

#[test]
fn diff_dbml_impl_names_failing_side() {
    let bad = "Table users {\n  id int [pk\n";
    let err = diff_dbml_impl(bad, DIFF_BASE).expect_err("base invalid");
    assert!(err.to_string().starts_with("base has DBML errors"), "{err}");
    let err = diff_dbml_impl(DIFF_BASE, bad).expect_err("head invalid");
    assert!(err.to_string().starts_with("head has DBML errors"), "{err}");
}

#[test]
fn test_compute_minimal_patch_add_column() {
    let orig = "Table users {\n  id int\n}\n";
    let updated = "Table users {\n  id int\n  name varchar\n}\n";
    let line_index = LineIndex::new(orig);

    let patch = compute_minimal_patch(orig, updated, &line_index);
    assert_eq!(patch.new_text, "  name varchar\n");
    assert_eq!(patch.byte_start, 23);
    assert_eq!(patch.byte_end, 23);

    let mut reconstructed = orig.to_string();
    reconstructed.replace_range(patch.byte_start..patch.byte_end, &patch.new_text);
    assert_eq!(reconstructed, updated);
}

#[test]
fn test_compute_minimal_patch_with_accents() {
    let orig = "Table usuário {\n  id int\n}\n";
    let updated = "Table usuário {\n  id int\n  descrição text\n}\n";
    let line_index = LineIndex::new(orig);

    let patch = compute_minimal_patch(orig, updated, &line_index);
    assert_eq!(patch.new_text, "  descrição text\n");

    let mut reconstructed = orig.to_string();
    reconstructed.replace_range(patch.byte_start..patch.byte_end, &patch.new_text);
    assert_eq!(reconstructed, updated);
}

#[test]
fn ensure_positions_fills_missing_tables_with_origin() {
    let schema = dbml_analysis::analyze("Table a {\n  id int\n}\nTable b {\n  id int\n}\n");
    let mut pos = HashMap::from([("a".to_string(), NodeCoordinate { x: 5.0, y: 6.0 })]);
    ensure_positions(&mut pos, &schema);
    assert_eq!(pos["a"], NodeCoordinate { x: 5.0, y: 6.0 });
    assert_eq!(pos["b"], NodeCoordinate { x: 0.0, y: 0.0 });
}

#[test]
fn scene_survives_a_ref_whose_table_has_no_position() {
    let src = "Table a {\n  id int\n}\nTable b {\n  a_id int [ref: > a.id]\n}\n";
    let schema = dbml_analysis::analyze(src);
    // Posições informadas só para `a`: `b` parte do slot do auto-layout.
    let provided = HashMap::from([("a".to_string(), NodeCoordinate { x: 1.0, y: 2.0 })]);
    let scene = compute_scene_internal(&schema, Some(&provided));
    assert_eq!(scene.edges.len(), 1);
    assert_eq!(scene.tables.len(), 2);
}

#[test]
fn test_auto_layout_and_scene_with_groups_and_routes() {
    let sample = include_str!("../../app/assets/sample.dbml");
    let schema = dbml_analysis::analyze(sample);
    let scene = compute_scene_internal(&schema, None);

    assert!(!scene.tables.is_empty());
    assert!(!scene.groups.is_empty());
    assert!(!scene.edges.is_empty());

    let orders = scene.positions["orders"];
    let order_items = scene.positions["order_items"];
    assert!(orders.x < order_items.x);

    for edge in &scene.edges {
        assert!(edge.svg_path.starts_with("M "));
        assert!(edge.svg_path.contains(" L "));
    }
}

#[test]
fn test_extract_enums() {
    let src = "Enum order_status {\n  pending\n  paid\n}\nTable orders {\n  id int\n}\n";
    let enums = extract_enums_from_dbml(src);
    assert_eq!(enums, vec!["order_status".to_string()]);
}

#[test]
fn export_sql_ddl_generates_all_five_dialects() {
    let src = "Table users {\n  id int [pk]\n}\n";
    for dialect in ["postgres", "mysql", "sqlite", "sqlserver", "oracle"] {
        let ddl = export_sql_ddl_str(src, dialect).unwrap();
        assert!(ddl.contains("CREATE TABLE"));
    }
}

#[test]
fn export_sql_ddl_rejects_unknown_dialect() {
    let err = export_sql_ddl_str("Table u { id int }", "nosql").unwrap_err();
    assert!(err.to_string().contains("unknown SQL dialect"));
}

#[test]
fn scene_includes_enum_cards_and_references() {
    let src = "Enum role {\n  admin\n  member\n}\nTable users {\n  id int [pk]\n  role role\n}\n";
    let schema = dbml_analysis::analyze(src);
    let scene = compute_scene_internal(&schema, None);
    assert_eq!(scene.enums.len(), 1);
    assert_eq!(scene.enums[0].name, "role");
    assert_eq!(scene.enums[0].values, vec!["admin", "member"]);
    assert_eq!(scene.enums[0].referenced_by, vec!["users"]);
    assert!(scene.positions.contains_key("enum:role"));
}

#[test]
fn apply_command_handles_defaults_checks_and_indexes() {
    let src = "Table items {\n  id int [pk]\n  qty int\n}\n";
    let p1 = apply_command_internal(
        src,
        Command::SetColumnDefault {
            table: "items".into(),
            column: "qty".into(),
            default_value: Some("1".into()),
        },
    )
    .unwrap();
    let s1 = p1.updated_source.unwrap();
    assert!(s1.contains("qty int [default: 1]"), "{s1}");

    let p2 = apply_command_internal(
        &s1,
        Command::SetColumnCheck {
            table: "items".into(),
            column: "qty".into(),
            check: Some("qty > 0".into()),
        },
    )
    .unwrap();
    let s2 = p2.updated_source.unwrap();
    assert!(
        s2.contains("qty int [default: 1, check: `qty > 0`]"),
        "{s2}"
    );

    let idx = schema::IndexDef {
        columns: vec![
            schema::IndexColumn::Column("id".into()),
            schema::IndexColumn::Column("qty".into()),
        ],
        unique: true,
        pk: false,
        name: Some("idx_items_id_qty".into()),
        index_type: Some(schema::IndexType::BTree),
    };
    let p3 = apply_command_internal(
        &s2,
        Command::AddIndex {
            table: "items".into(),
            index: idx.clone(),
        },
    )
    .unwrap();
    let s3 = p3.updated_source.unwrap();
    assert!(
        s3.contains("(id, qty) [unique, type: btree, name: 'idx_items_id_qty']"),
        "{s3}"
    );

    let p4 = apply_command_internal(
        &s3,
        Command::DeleteIndex {
            table: "items".into(),
            index_idx: 0,
        },
    )
    .unwrap();
    let s4 = p4.updated_source.unwrap();
    assert!(!s4.contains("indexes"), "{s4}");
}

#[test]
fn import_sql_ddl_inner_should_return_dbml_for_each_dialect() {
    for dialect in ["postgres", "mysql", "sqlite", "sqlserver", "oracle"] {
        let out =
            import_sql_ddl_inner("CREATE TABLE users (id int PRIMARY KEY);", dialect).unwrap();
        assert!(
            out.dbml.starts_with("Table users {"),
            "{dialect}: {}",
            out.dbml
        );
    }
}

#[test]
fn import_sql_ddl_into_inner_should_keep_fk_to_table_of_the_document() {
    let existing = "Table orders {\n  id int [pk]\n}\n";
    let sql =
        "CREATE TABLE pagamentos (id SERIAL PRIMARY KEY, order_id INT REFERENCES orders(id));";
    let out = import_sql_ddl_into_inner(sql, "postgres", existing).unwrap();
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert!(out.dbml.contains("orders.id"), "{}", out.dbml);
    assert!(!out.dbml.contains("Table orders"), "{}", out.dbml);
}

#[test]
fn import_sql_ddl_into_inner_should_warn_for_table_missing_from_the_document() {
    let sql = "CREATE TABLE pagamentos (id INT PRIMARY KEY, c INT REFERENCES clientes(id));";
    let out =
        import_sql_ddl_into_inner(sql, "postgres", "Table orders {\n  id int [pk]\n}\n").unwrap();
    assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
    assert!(out.warnings[0].message.contains("unknown table `clientes`"));
}

#[test]
fn import_sql_ddl_into_inner_with_empty_document_should_match_plain_import() {
    let sql = "CREATE TABLE pagamentos (id INT PRIMARY KEY, o INT REFERENCES orders(id));";
    let plain = import_sql_ddl_inner(sql, "postgres").unwrap();
    let into = import_sql_ddl_into_inner(sql, "postgres", "").unwrap();
    assert_eq!(plain.dbml, into.dbml);
    assert_eq!(plain.warnings.len(), into.warnings.len());
}

#[test]
fn import_sql_ddl_inner_should_reject_unknown_dialect() {
    let err = import_sql_ddl_inner("CREATE TABLE a (id int);", "nosql").unwrap_err();
    assert!(err.to_string().contains("unknown SQL dialect"));
}

const ROUND_TRIP_DBML: &str = "\
Enum status {
  active
  gone
}

Table users {
  id int [pk, increment]
  email varchar(120) [unique, not null]
  st status [default: 'active']
  price decimal(10,2)
  ok boolean
  uid uuid
  bio text
  created timestamp
}

Table posts {
  id int [pk, increment]
  user_id int [not null, ref: > users.id]
  title varchar(200)
}
";

/// `import(export(dbml, d), d)` keeps tables, columns, refs and enums for every dialect the
/// exporter supports, so the two directions can never drift apart.
#[test]
fn sql_round_trip_preserves_schema_for_every_export_dialect() {
    let original = dbml_analysis::analyze(ROUND_TRIP_DBML);
    assert_eq!(
        (
            original.tables.len(),
            original.refs.len(),
            original.enums.len()
        ),
        (2, 1, 1)
    );
    for dialect in ["postgres", "mysql", "sqlite", "sqlserver", "oracle"] {
        let sql = export_sql_ddl_str(ROUND_TRIP_DBML, dialect).unwrap();
        let out = import_sql_ddl_inner(&sql, dialect).unwrap_or_else(|e| panic!("{dialect}: {e}"));
        let back = dbml_analysis::analyze(&out.dbml);
        let ctx = format!(
            "{dialect}\n{sql}\n{}\n{:?}",
            out.dbml,
            out.warnings.iter().map(|w| &w.message).collect::<Vec<_>>()
        );
        assert_eq!(back.tables.len(), original.tables.len(), "{ctx}");
        assert_eq!(back.refs.len(), 1, "{ctx}");
        assert_eq!(back.enums.len(), 1, "{ctx}");
        assert_eq!(back.enums[0].values.len(), 2, "{ctx}");
        for t in &original.tables {
            let b = back.table(&t.name).unwrap_or_else(|| panic!("{ctx}"));
            let names =
                |t: &schema::Table| t.columns.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
            assert_eq!(names(b), names(t), "{ctx}");
            for (cb, co) in b.columns.iter().zip(&t.columns) {
                assert_eq!(cb.pk, co.pk, "{} {ctx}", co.name);
                assert_eq!(cb.not_null, co.not_null, "{} {ctx}", co.name);
                assert_eq!(cb.increment, co.increment, "{} {ctx}", co.name);
                assert_eq!(cb.unique, co.unique, "{} {ctx}", co.name);
            }
        }
        // a coluna `st` voltou a usar o enum
        let st = back
            .table("users")
            .unwrap()
            .columns
            .iter()
            .find(|c| c.name == "st")
            .unwrap();
        // fora do Postgres o nome do enum vai no nome do CHECK e volta na importação (#244)
        assert_eq!(st.ty, "status", "{ctx}");
    }
}

/// Import accepts exactly the dialect names that export accepts.
#[test]
fn import_accepts_every_dialect_name_export_accepts() {
    for name in [
        "postgres",
        "mysql",
        "sqlite",
        "sqlserver",
        "mssql",
        "tsql",
        "oracle",
    ] {
        export_sql_ddl_str("Table t { id int }", name).unwrap();
        import_sql_ddl_inner("CREATE TABLE t (id int);", name).unwrap();
    }
}

#[test]
fn sqlserver_import_handles_ssms_script_with_go_and_set_noise() {
    let sql = "SET ANSI_NULLS ON\nGO\nCREATE TABLE [dbo].[users] (\n  [id] INT IDENTITY(1,1) NOT NULL PRIMARY KEY CLUSTERED,\n  [name] NVARCHAR(MAX) NULL\n)\nGO\nCREATE TABLE [dbo].[posts] ([id] INT NOT NULL, [uid] INT NOT NULL)\nGO\nALTER TABLE [dbo].[posts] WITH CHECK ADD CONSTRAINT [fk] FOREIGN KEY ([uid]) REFERENCES [dbo].[users] ([id])\nGO\nCREATE VIEW v AS SELECT 1\nGO\n";
    let out = import_sql_ddl_inner(sql, "sqlserver").unwrap();
    let s = dbml_analysis::analyze(&out.dbml);
    assert_eq!(s.tables.len(), 2, "{}", out.dbml);
    assert_eq!(s.refs.len(), 1, "{}", out.dbml);
    assert!(out.dbml.contains("Table users {"), "{}", out.dbml);
    assert!(out.dbml.contains("increment"), "{}", out.dbml);
    assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings); // só o CREATE VIEW; SET é ignorado em silêncio
}

#[test]
fn oracle_import_handles_sqlplus_slash_and_identity() {
    let sql = "CREATE TABLE \"USERS\" (\n  \"ID\" NUMBER(10) GENERATED BY DEFAULT ON NULL AS IDENTITY PRIMARY KEY,\n  \"NAME\" VARCHAR2(50) NOT NULL\n) TABLESPACE users\n/\nCREATE TABLE \"P\" (\"ID\" NUMBER(10), \"U\" NUMBER(10) REFERENCES \"USERS\"(\"ID\"))\n/\n";
    let out = import_sql_ddl_inner(sql, "oracle").unwrap();
    let s = dbml_analysis::analyze(&out.dbml);
    assert_eq!(s.tables.len(), 2, "{}", out.dbml);
    assert_eq!(s.refs.len(), 1, "{}", out.dbml);
    assert!(out.dbml.contains("integer"), "{}", out.dbml);
    assert!(out.dbml.contains("increment"), "{}", out.dbml);
}

#[test]
fn import_sql_ddl_inner_should_surface_warnings_for_unsupported_statements() {
    let out = import_sql_ddl_inner("CREATE VIEW v AS SELECT 1;", "postgres").unwrap();
    assert_eq!(out.warnings.len(), 1);
}

#[test]
fn import_sql_ddl_inner_output_should_be_analyzable() {
    let out = import_sql_ddl_inner(
        "CREATE TABLE a (id int PRIMARY KEY); CREATE TABLE b (a_id int REFERENCES a(id));",
        "postgres",
    )
    .unwrap();
    assert_eq!(dbml_analysis::analyze(&out.dbml).refs.len(), 1);
}

#[test]
fn compute_scene_distinguishes_same_name_tables_across_schemas_and_routes_cross_schema_refs() {
    let src = "\
Table auth.users {
  id int [pk]
}

Table billing.users {
  id int [pk]
}

Table billing.invoices {
  id int [pk]
  user_id int [ref: > auth.users.id]
}

TableGroup ident {
  auth.users
  billing.users
}
";
    let schema = dbml_analysis::analyze(src);
    let scene = compute_scene_internal(&schema, None);
    assert_eq!(scene.tables.len(), 3);
    let auth_u = scene
        .tables
        .iter()
        .find(|t| t.name == "auth.users")
        .expect("auth.users");
    let bill_u = scene
        .tables
        .iter()
        .find(|t| t.name == "billing.users")
        .expect("billing.users");
    assert_eq!(auth_u.schema.as_deref(), Some("auth"));
    assert_eq!(bill_u.schema.as_deref(), Some("billing"));
    assert!(
        (auth_u.x - bill_u.x).abs() > 1.0 || (auth_u.y - bill_u.y).abs() > 1.0,
        "tables in different schemas must not share identical layout coordinates"
    );
    assert_eq!(scene.groups.len(), 1);
    assert_eq!(scene.edges.len(), 1);
    assert_eq!(scene.edges[0].from_table, "billing.invoices");
    assert_eq!(scene.edges[0].to_table, "auth.users");
}
fn scene_rects(schema: &Schema, scene: &SceneGeometry) -> Vec<(String, layout::Rect)> {
    let mut rects = Vec::new();
    for t in &schema.tables {
        let p = scene.positions.get(&t.qualified_name()).copied().unwrap();
        rects.push((
            t.qualified_name(),
            layout::Rect {
                x: p.x,
                y: p.y,
                w: CARD_W,
                h: card_h(t.columns.len()),
            },
        ));
    }
    for e in &scene.enums {
        rects.push((
            format!("enum:{}", e.name),
            layout::Rect {
                x: e.x,
                y: e.y,
                w: e.w,
                h: e.h,
            },
        ));
    }
    rects
}

fn assert_no_overlap(rects: &[(String, layout::Rect)]) {
    for (i, (an, a)) in rects.iter().enumerate() {
        for (bn, b) in &rects[i + 1..] {
            assert!(!a.intersects(b), "{an} {a:?} sobrepõe {bn} {b:?}");
        }
    }
}

#[test]
fn scene_places_appended_import_without_overlapping_moved_tables() {
    // diagrama existente: 3 tabelas que o usuário arrastou para cima dos slots do auto-layout
    let mut src =
        String::from("Table a { id int [pk] }\nTable b { id int [pk] }\nTable c { id int [pk] }\n");
    let mut known = HashMap::new();
    for (i, n) in ["a", "b", "c"].iter().enumerate() {
        known.insert(
            (*n).to_string(),
            NodeCoordinate {
                x: i as f32 * 300.0,
                y: 0.0,
            },
        );
    }
    // importação em modo append: 12 tabelas novas com relações + enums grandes
    let mut sql = String::new();
    for i in 0..12 {
        let _ = write!(sql, "CREATE TABLE n{i} (id int PRIMARY KEY, x int, y int");
        if i > 0 {
            let _ = write!(sql, ", p int REFERENCES n{}(id)", i / 2);
        }
        sql.push_str(");\n");
    }
    for i in 0..6 {
        let _ = writeln!(
            sql,
            "CREATE TYPE kind{i} AS ENUM ('a','b','c','d','e','f','g','h');"
        );
    }
    src.push_str(&import_sql_ddl_inner(&sql, "postgres").unwrap().dbml);
    let schema = dbml_analysis::analyze(&src);
    assert_eq!((schema.tables.len(), schema.enums.len()), (15, 6));
    let scene = compute_scene_internal(&schema, Some(&known));
    assert_no_overlap(&scene_rects(&schema, &scene));
    // as tabelas que já existiam não se movem
    for (n, p) in &known {
        assert_eq!(scene.positions[n], *p);
    }
}

#[test]
fn scene_default_enum_grid_has_no_overlap() {
    let mut src = String::from("Table t { id int [pk] }\n");
    for i in 0..9 {
        let _ = writeln!(src, "Enum e{i} {{");
        for v in 0..(4 + i * 3) {
            let _ = writeln!(src, "  v{v}");
        }
        src.push_str("}\n");
    }
    let schema = dbml_analysis::analyze(&src);
    let scene = compute_scene_internal(&schema, None);
    assert_no_overlap(&scene_rects(&schema, &scene));
}

#[test]
fn apply_command_sets_table_and_column_notes() {
    let src = "Table users {\n  id int [pk]\n  email varchar\n}\n";
    let p1 = apply_command_internal(
        src,
        Command::SetTableNote {
            table: "users".into(),
            note: Some("Customer accounts".into()),
        },
    )
    .unwrap();
    let s1 = p1.updated_source.unwrap();
    assert!(s1.contains("Note: 'Customer accounts'"), "{s1}");

    let p2 = apply_command_internal(
        &s1,
        Command::SetColumnNote {
            table: "users".into(),
            column: "email".into(),
            note: Some("Verified login email".into()),
        },
    )
    .unwrap();
    let s2 = p2.updated_source.unwrap();
    assert!(
        s2.contains("email varchar [note: 'Verified login email']"),
        "{s2}"
    );

    let md = export_docs_markdown(&s2, "Users");
    assert!(md.contains("Customer accounts"));
    assert!(md.contains("Verified login email"));

    let html = export_docs_html(&s2, "Users", "");
    assert!(html.contains("Customer accounts"));
    assert!(html.contains("<svg"));
}

#[test]
fn clipboard_commands_report_the_created_tables() {
    let src = "Table a {\n  id int\n  n int\n}\n\nTable b {\n  a_id int [ref: > a.id]\n}\n";
    let names = vec!["a".to_string(), "b".to_string()];
    let clip = crate::copy_tables(src, names.clone()).unwrap();
    for command in [
        Command::PasteTables { dbml: clip },
        Command::DuplicateTables { names },
    ] {
        let patch = apply_command_internal(src, command).unwrap();
        assert_eq!(patch.byte_start, src.len(), "patch só acrescenta");
        assert_eq!(
            patch.created_tables,
            [
                ("a".to_string(), "a_copy".to_string()),
                ("b".to_string(), "b_copy".to_string())
            ]
        );
    }
    assert!(apply_command_internal(src, Command::PasteTables { dbml: "x".into() }).is_err());
}

#[test]
fn move_column_command_swaps_rows() {
    let src = "Table a {\n  id int\n  n int\n}\n";
    let patch = apply_command_internal(
        src,
        Command::MoveColumn {
            table: "a".into(),
            column: "n".into(),
            delta: -1,
        },
    )
    .unwrap();
    assert_eq!(
        patch.updated_source.as_deref(),
        Some("Table a {\n  n int\n  id int\n}\n")
    );
}

#[test]
fn parse_saved_connections_impl_parses_valid_tolerates_unknown_and_rejects_errors() {
    let raw = r#"{
        "version": 1,
        "extra_root": "ignored",
        "groups": [{ "id": "grp_1", "name": "Prod", "collapsed": false, "rev": 1 }],
        "connections": [{
            "id": "conn_1",
            "name": "Primary",
            "group": "grp_1",
            "dialect": "postgres",
            "host": "db.internal",
            "port": 5432,
            "database": "app",
            "user": "admin",
            "path": "",
            "schemas": ["public"],
            "tls": "require",
            "trust_server_certificate": false,
            "password_saved": true,
            "rev": 2,
            "extra_conn": 42
        }]
    }"#;
    let parsed = parse_saved_connections_impl(raw).unwrap();
    assert_eq!(parsed.version, 1);
    assert_eq!(parsed.groups.len(), 1);
    assert_eq!(parsed.connections.len(), 1);
    assert_eq!(parsed.connections[0].name, "Primary");
    assert!(parsed.connections[0].password_saved);

    let malformed = parse_saved_connections_impl("{invalid").unwrap_err();
    assert_eq!(malformed.code, constants::SAVED_ERR_MALFORMED_JSON);

    let future =
        parse_saved_connections_impl(r#"{"version": 99, "groups": [], "connections": []}"#)
            .unwrap_err();
    assert_eq!(future.code, constants::SAVED_ERR_FUTURE_VERSION);
}

#[test]
fn apply_saved_op_impl_applies_undoes_reports_noop_conflict_and_rejects_oracle() {
    use db_introspect::Dialect;
    use db_introspect::saved::{
        Applied, ConnectionGroup, ConnectionId, GroupId, Op, SavedConnection, SavedConnections,
    };

    let empty_json = SavedConnections::default().to_json().unwrap();
    let grp = ConnectionGroup::new(GroupId::new("g1"), "Dev");
    let res1 = apply_saved_op_impl(&empty_json, &Op::add_group(grp)).unwrap();
    assert!(matches!(res1.applied, Applied::Applied { .. }));
    assert_eq!(res1.state.groups.len(), 1);
    assert_eq!(res1.state.groups[0].rev, 1);

    let conn = SavedConnection {
        id: ConnectionId::new("c1"),
        name: "Local".to_owned(),
        group: Some(GroupId::new("g1")),
        dialect: Dialect::Postgres,
        host: "localhost".to_owned(),
        port: Some(5432),
        database: "app".to_owned(),
        user: "postgres".to_owned(),
        path: String::new(),
        schemas: Vec::new(),
        tls: db_introspect::TlsMode::Auto,
        trust_server_certificate: false,
        password_saved: false,
        rev: 0,
    };

    let state1_json = res1.state.to_json().unwrap();
    let res2 = apply_saved_op_impl(
        &state1_json,
        &Op::AddConnection {
            connection: conn.clone(),
        },
    )
    .unwrap();
    let inverse = res2.applied.inverse().expect("inverse op").clone();
    assert_eq!(res2.state.connections.len(), 1);
    assert_eq!(res2.state.connections[0].rev, 1);

    // Undo restores prior state.
    let state2_json = res2.state.to_json().unwrap();
    let undone = apply_saved_op_impl(&state2_json, &inverse).unwrap();
    assert_eq!(undone.state.connections.len(), 0);
    assert!(matches!(undone.applied, Applied::Applied { .. }));

    // Rename + conflict with stale rev.
    let renamed = apply_saved_op_impl(
        &state2_json,
        &Op::Rename {
            id: ConnectionId::new("c1"),
            name: "Local 2".to_owned(),
            expected_rev: 1,
        },
    )
    .unwrap();
    assert_eq!(renamed.state.connections[0].rev, 2);

    let renamed_json = renamed.state.to_json().unwrap();
    let conflict = apply_saved_op_impl(
        &renamed_json,
        &Op::Rename {
            id: ConnectionId::new("c1"),
            name: "Stale".to_owned(),
            expected_rev: 1,
        },
    )
    .unwrap();
    assert_eq!(conflict.applied, Applied::Conflict);
    assert_eq!(conflict.state.connections[0].name, "Local 2");

    // Noop on missing id.
    let noop = apply_saved_op_impl(
        &renamed_json,
        &Op::RemoveConnection {
            id: ConnectionId::new("missing"),
            expected_rev: 1,
        },
    )
    .unwrap();
    assert_eq!(noop.applied, Applied::Noop);
    assert_eq!(noop.state, renamed.state);

    // JSON wire shape of { state, applied }.
    let serialized = serde_json::to_value(&renamed).unwrap();
    assert_eq!(serialized["applied"]["status"], "applied");
    assert_eq!(serialized["applied"]["inverse"]["op"], "rename");

    // Oracle rejected.
    let mut oracle_conn = conn;
    oracle_conn.id = ConnectionId::new("oracle_1");
    oracle_conn.dialect = Dialect::Oracle;
    let err = apply_saved_op_impl(
        &empty_json,
        &Op::AddConnection {
            connection: oracle_conn,
        },
    )
    .unwrap_err();
    assert_eq!(err.code, constants::SAVED_ERR_UNSUPPORTED_DIALECT);

    // Malformed / future state rejected.
    assert_eq!(
        apply_saved_op_impl(
            "{bad",
            &Op::Duplicate {
                id: ConnectionId::new("c1"),
                new_id: ConnectionId::new("c2"),
                new_name: None,
            }
        )
        .unwrap_err()
        .code,
        constants::SAVED_ERR_MALFORMED_JSON
    );
    assert_eq!(
        apply_saved_op_impl(
            r#"{"version": 99, "groups": [], "connections": []}"#,
            &Op::Duplicate {
                id: ConnectionId::new("c1"),
                new_id: ConnectionId::new("c2"),
                new_name: None,
            }
        )
        .unwrap_err()
        .code,
        constants::SAVED_ERR_FUTURE_VERSION
    );
}

#[test]
fn suggest_connection_name_impl_formats_network_and_sqlite_and_ignores_password() {
    use crate::types::ConnectionCandidate;

    let raw_with_password = serde_json::json!({
        "dialect": "postgres",
        "host": "db.prod.internal",
        "port": 5432,
        "database": "billing",
        "user": "svc",
        "password": "DoNotLeakThisPassword!"
    });
    let candidate: ConnectionCandidate = serde_json::from_value(raw_with_password).unwrap();
    assert!(!format!("{candidate:?}").contains("DoNotLeakThisPassword!"));
    assert_eq!(
        suggest_connection_name_impl(&candidate),
        "svc@db.prod.internal/billing"
    );

    let sqlite_candidate: ConnectionCandidate = serde_json::from_value(serde_json::json!({
        "dialect": "sqlite",
        "path": "/var/lib/db/inventory.sqlite"
    }))
    .unwrap();
    assert_eq!(
        suggest_connection_name_impl(&sqlite_candidate),
        "inventory.sqlite"
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Comprehensive saved-connections query integration test."
)]
fn search_sorted_view_duplicate_and_name_clash_impl_match_core_rules() {
    use crate::types::ConnectionCandidate;
    use db_introspect::Dialect;
    use db_introspect::saved::{
        ConnectionGroup, ConnectionId, GroupId, SavedConnection, SavedConnections,
    };

    let state = SavedConnections {
        version: 1,
        groups: vec![
            ConnectionGroup::new(GroupId::new("g10"), "Shard 10"),
            ConnectionGroup::new(GroupId::new("g2"), "shard 2"),
        ],
        connections: vec![
            SavedConnection {
                id: ConnectionId::new("c_none"),
                name: "Standalone".to_owned(),
                group: None,
                dialect: Dialect::Sqlite,
                host: String::new(),
                port: None,
                database: String::new(),
                user: String::new(),
                path: "/srv/data/local.db".to_owned(),
                schemas: Vec::new(),
                tls: db_introspect::TlsMode::Auto,
                trust_server_certificate: false,
                password_saved: false,
                rev: 1,
            },
            SavedConnection {
                id: ConnectionId::new("c10"),
                name: "db-10".to_owned(),
                group: Some(GroupId::new("g2")),
                dialect: Dialect::Postgres,
                host: String::new(),
                port: None,
                database: "analytics".to_owned(),
                user: "reader".to_owned(),
                path: String::new(),
                schemas: Vec::new(),
                tls: db_introspect::TlsMode::Verify,
                trust_server_certificate: false,
                password_saved: true,
                rev: 1,
            },
            SavedConnection {
                id: ConnectionId::new("c2"),
                name: "db-2".to_owned(),
                group: Some(GroupId::new("g2")),
                dialect: Dialect::Mysql,
                host: "mysql.internal".to_owned(),
                port: Some(3306),
                database: "shop".to_owned(),
                user: "app".to_owned(),
                path: String::new(),
                schemas: Vec::new(),
                tls: db_introspect::TlsMode::Require,
                trust_server_certificate: false,
                password_saved: false,
                rev: 1,
            },
        ],
    };

    // Search
    assert_eq!(search_saved_connections_impl(&state, "SHARD 2").len(), 2);
    assert_eq!(
        search_saved_connections_impl(&state, "local.db")[0]
            .id
            .as_str(),
        "c_none"
    );
    assert_eq!(
        search_saved_connections_impl(&state, "mysql.internal")[0]
            .id
            .as_str(),
        "c2"
    );
    assert_eq!(search_saved_connections_impl(&state, "missing").len(), 0);

    // Sorted view
    let view = sorted_saved_connections_view_impl(&state);
    let group_names: Vec<&str> = view.groups.iter().map(|g| g.group.name.as_str()).collect();
    assert_eq!(group_names, ["shard 2", "Shard 10"]);
    let shard2_names: Vec<&str> = view.groups[0]
        .connections
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(shard2_names, ["db-2", "db-10"]);
    assert_eq!(view.ungrouped.len(), 1);
    assert_eq!(view.ungrouped[0].name, "Standalone");

    // Duplicate detection (localhost + default port equivalence + exclude_id/id fallback)
    let dup_query: ConnectionCandidate = serde_json::from_value(serde_json::json!({
        "dialect": "postgres",
        "host": "LOCALHOST",
        "port": 5432,
        "database": "analytics",
        "user": "reader"
    }))
    .unwrap();
    assert_eq!(
        find_duplicate_connection_impl(&state, &dup_query).map(|c| c.id.as_str().to_owned()),
        Some("c10".to_owned())
    );

    let dup_excluded: ConnectionCandidate = serde_json::from_value(serde_json::json!({
        "dialect": "postgres",
        "host": "LOCALHOST",
        "port": 5432,
        "database": "analytics",
        "user": "reader",
        "exclude_id": "c10"
    }))
    .unwrap();
    assert!(find_duplicate_connection_impl(&state, &dup_excluded).is_none());

    let dup_self_id: ConnectionCandidate = serde_json::from_value(serde_json::json!({
        "id": "c10",
        "dialect": "postgres",
        "host": "LOCALHOST",
        "port": 5432,
        "database": "analytics",
        "user": "reader"
    }))
    .unwrap();
    assert!(find_duplicate_connection_impl(&state, &dup_self_id).is_none());

    // Name clash
    assert!(has_connection_name_clash_impl(
        &state,
        " DB-2 ",
        Some("g2"),
        None
    ));
    assert!(!has_connection_name_clash_impl(
        &state,
        "DB-2",
        Some("g2"),
        Some("c2")
    ));
    assert!(!has_connection_name_clash_impl(&state, "DB-2", None, None));
}

#[test]
fn migrate_legacy_connection_impl_separates_password_and_never_leaks_secrets() {
    use db_introspect::{Dialect, TlsMode};

    let secret = "L3gacy_S3cret/P@ss!";
    let url = "postgres://app:L3gacy_S3cret%2FP%40ss%21@db.example.com:6543/shop?sslmode=require";
    let res = migrate_legacy_connection_impl("postgres", url, "legacy-postgres", None).unwrap();

    assert_eq!(res.connection.id.as_str(), "legacy-postgres");
    assert_eq!(res.connection.name, "app@db.example.com/shop");
    assert_eq!(res.connection.dialect, Dialect::Postgres);
    assert_eq!(res.connection.host, "db.example.com");
    assert_eq!(res.connection.port, Some(6543));
    assert_eq!(res.connection.database, "shop");
    assert_eq!(res.connection.user, "app");
    assert_eq!(res.connection.tls, TlsMode::Require);
    assert!(res.connection.password_saved);
    assert_eq!(
        res.password.as_ref().map(db_introspect::Secret::expose),
        Some(secret)
    );

    // Debug formatting and serialized `connection` NEVER contain the password.
    assert!(!format!("{res:?}").contains(secret));
    let conn_json = serde_json::to_value(&res.connection).unwrap();
    assert!(conn_json.get("password").is_none());
    assert!(!conn_json.to_string().contains(secret));

    let full_json = serde_json::to_value(&res).unwrap();
    assert_eq!(full_json["password"], secret);
    assert!(full_json["connection"].get("password").is_none());

    // SQL Server with trustServerCertificate and explicit name.
    let mssql = migrate_legacy_connection_impl(
        "sqlserver",
        "sqlserver://sa:MssqlSecret99@sql.corp:1433/core?encrypt=true&trustServerCertificate=true",
        "legacy-sqlserver",
        Some("Corp SQL"),
    )
    .unwrap();
    assert_eq!(mssql.connection.name, "Corp SQL");
    assert_eq!(mssql.connection.dialect, Dialect::SqlServer);
    assert_eq!(mssql.connection.tls, TlsMode::Require);
    assert!(mssql.connection.trust_server_certificate);
    assert!(mssql.connection.password_saved);
    assert_eq!(
        mssql.password.as_ref().map(db_introspect::Secret::expose),
        Some("MssqlSecret99")
    );

    // Masked or missing password -> password = None, password_saved = false.
    let masked = migrate_legacy_connection_impl(
        "mysql",
        "mysql://reader:***@mysql.corp:3306/orders?ssl-mode=VERIFY_IDENTITY",
        "legacy-mysql",
        None,
    )
    .unwrap();
    assert_eq!(masked.connection.dialect, Dialect::Mysql);
    assert_eq!(masked.connection.tls, TlsMode::Verify);
    assert!(!masked.connection.password_saved);
    assert!(masked.password.is_none());

    // Error cases NEVER leak passwords.
    let leak_secret = "TopSecretShouldNeverLeak99";
    for (dialect, bad_url, expected_code) in [
        (
            "postgres",
            format!("mysql://user:{leak_secret}@host:3306/db"),
            constants::SAVED_ERR_DIALECT_MISMATCH,
        ),
        (
            "postgres",
            format!("postgres://user:{leak_secret}@host:99999/db"),
            "invalid_port",
        ),
        (
            "postgres",
            format!("ftp://user:{leak_secret}@host/db"),
            "unknown_scheme",
        ),
        (
            "postgres",
            format!("postgres://user:{leak_secret}@:5432/db"),
            "missing_host",
        ),
        (
            "oracle",
            format!("oracle://user:{leak_secret}@host:1521/xe"),
            constants::SAVED_ERR_UNSUPPORTED_DIALECT,
        ),
        ("postgres", String::new(), "empty"),
    ] {
        let err = migrate_legacy_connection_impl(dialect, &bad_url, "legacy-id", None).unwrap_err();
        assert_eq!(err.code, expected_code, "url={bad_url}");
        assert!(
            !err.message.contains(leak_secret),
            "leaked secret in {err:?}"
        );
        assert!(
            !err.to_string().contains(leak_secret),
            "leaked secret in {err}"
        );
    }

    let empty_id_err = migrate_legacy_connection_impl(
        "postgres",
        &format!("postgres://user:{leak_secret}@host/db"),
        "   ",
        None,
    )
    .unwrap_err();
    assert_eq!(empty_id_err.code, constants::SAVED_ERR_INVALID_ID);
    assert!(!empty_id_err.to_string().contains(leak_secret));
}

const FK_SHOP: &str = "Table products {\n  id int [pk]\n}\n\nTable users {\n  id int [pk]\n}\n\nTable orders {\n  id int [pk]\n  buyer_id int\n  user_id int\n}\n";

#[test]
fn fk_target_dto_reports_inferred_ambiguous_and_unavailable() {
    use crate::types::FkTargetDto;
    assert_eq!(
        fk_target_dto(FK_SHOP, "orders", "user_id"),
        FkTargetDto::Inferred {
            table: "users".into(),
            column: "id".into()
        }
    );
    assert_eq!(
        fk_target_dto(FK_SHOP, "orders", "buyer_id"),
        FkTargetDto::Ambiguous {
            candidates: vec!["products".into(), "users".into()]
        }
    );
    assert_eq!(
        fk_target_dto(FK_SHOP, "orders", "id"),
        FkTargetDto::Unavailable
    );
    let json = serde_json::to_string(&fk_target_dto(FK_SHOP, "orders", "buyer_id")).unwrap();
    assert!(json.contains("\"kind\":\"ambiguous\""), "{json}");
}

#[test]
fn add_fk_ref_command_links_column_to_chosen_table() {
    let patch = apply_command_internal(
        FK_SHOP,
        Command::AddFkRef {
            table: "orders".into(),
            column: "buyer_id".into(),
            to_table: "users".into(),
        },
    )
    .unwrap();
    let out = patch.updated_source.unwrap();
    assert!(out.contains("Ref: orders.buyer_id > users.id"), "{out}");
    let ambiguous = apply_command_internal(
        FK_SHOP,
        Command::SetColumnFlag {
            table: "orders".into(),
            column: "buyer_id".into(),
            flag: "fk".into(),
            value: true,
        },
    );
    assert!(
        ambiguous.is_err(),
        "não pode chutar products: {ambiguous:?}"
    );
}

/// Arraste de coluna (#307): `to_col` vazio usa a PK única; sem ela o erro sai legível.
#[test]
fn add_ref_with_columns_links_to_the_dropped_column() {
    const SRC: &str = "Table pedidos {\n  id int [pk]\n  cliente_ref int\n}\nTable clientes {\n  cliente_id int [pk]\n}\nTable notas {\n  texto text\n}\n";
    let add = |to_table: &str, to_col: &str| {
        apply_command_internal(
            SRC,
            Command::AddRef {
                from_table: "pedidos".into(),
                from_col: "cliente_ref".into(),
                to_table: to_table.into(),
                to_col: to_col.into(),
            },
        )
    };
    let on_col = add("clientes", "cliente_id")
        .unwrap()
        .updated_source
        .unwrap();
    assert!(
        on_col.contains("Ref: pedidos.cliente_ref > clientes.cliente_id"),
        "{on_col}"
    );
    assert!(!on_col.contains("id_pedidos"), "não cria coluna: {on_col}");
    let on_header = add("clientes", "").unwrap().updated_source.unwrap();
    assert_eq!(on_header, on_col);
    let refused = add("notas", "").unwrap_err();
    assert!(refused.contains("notas"), "{refused}");
}
