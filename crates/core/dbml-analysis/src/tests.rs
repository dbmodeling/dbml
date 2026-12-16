use crate::analyze;
use crate::import_conflicts;
use schema::{Endpoint, IndexType, Nullability, RefAction, RefKind};

#[test]
fn import_conflicts_use_qualified_names() {
    assert_eq!(
        import_conflicts(
            "Table sales.users { id int }
Enum sales.kind { a }",
            "Table app.users { id int }
Table sales.users { id int }
Enum sales.kind { b }"
        ),
        ["sales.kind", "sales.users"],
    );
}

const SRC: &str = "\
Table users {
  id int [pk]
  email varchar(255) [unique, not null]
}

Table posts {
  id int [pk]
  author_id int [ref: > users.id]
  // comentário
  title text
}

Ref: posts.author_id > users.id
";

#[test]
fn tables_and_columns() {
    let s = analyze(SRC);
    assert_eq!(s.tables.len(), 2);
    let users = s.table("users").unwrap();
    assert_eq!(users.columns[1].ty, "varchar(255)");
    assert!(users.columns[0].pk);
    assert!(users.columns[1].unique && users.columns[1].not_null);
    assert_eq!(s.table("posts").unwrap().columns.len(), 3);
}

#[test]
fn refs_inline_and_top_level() {
    let s = analyze(SRC);
    assert_eq!(s.refs.len(), 2);
    for r in &s.refs {
        assert_eq!(
            r.from,
            Endpoint {
                schema: None,
                table: "posts".into(),
                column: "author_id".into(),
                columns: vec!["author_id".into()],
            }
        );
        assert_eq!(
            r.to,
            Endpoint {
                schema: None,
                table: "users".into(),
                column: "id".into(),
                columns: vec!["id".into()],
            }
        );
        assert_eq!(r.kind, RefKind::ManyToOne);
    }
}

#[test]
fn groups_and_header_colors() {
    let s = analyze(
        "Table a [headercolor: #3498DB] {\n  id int\n}\nTable b {\n  id int\n}\nTableGroup core [color: #22c55e] {\n  a\n  b\n}\n",
    );
    assert_eq!(s.table("a").unwrap().color.as_deref(), Some("#3498DB"));
    assert_eq!(s.table("b").unwrap().color, None);
    assert_eq!(s.groups.len(), 1);
    assert_eq!(s.groups[0].tables, vec!["a".to_string(), "b".to_string()]);
    assert_eq!(s.groups[0].color.as_deref(), Some("#22c55e"));
    assert_eq!(s.group_of("b").unwrap().name, "core");
}

#[test]
fn coluna_note_e_notas_de_tabela() {
    for nota in ["Note: 'x'", "Note { 'x' }"] {
        let src = format!("Table t {{\n id int [pk]\n note text\n {nota}\n}}\n");
        let schema = analyze(&src);
        let tabela = schema.table("t").unwrap();
        assert_eq!(tabela.columns.len(), 2);
        assert_eq!(tabela.columns[1].name, "note");
        assert_eq!(tabela.columns[1].ty, "text");
        assert_eq!(tabela.note.as_deref(), Some("x"));
    }
}

#[test]
fn broken_input_does_not_panic() {
    let _ = analyze("Table {\n Table x { id\n Ref: a. > \n");
}

#[test]
fn parses_top_level_ref_with_delete_and_update_actions() {
    let src = "Table users {\n  id int [pk]\n}\nTable posts {\n  id int [pk]\n  user_id int\n}\nRef: posts.user_id > users.id [delete: cascade, update: set null]\n";
    let s = analyze(src);
    assert_eq!(s.refs.len(), 1);
    assert_eq!(s.refs[0].on_delete, Some(RefAction::Cascade));
    assert_eq!(s.refs[0].on_update, Some(RefAction::SetNull));
}

#[test]
fn parses_inline_ref_with_delete_and_update_actions() {
    let src = "Table users {\n  id int [pk]\n}\nTable posts {\n  id int [pk]\n  user_id int [ref: > users.id, delete: restrict, update: no action]\n}\n";
    let s = analyze(src);
    assert_eq!(s.refs.len(), 1);
    assert_eq!(s.refs[0].on_delete, Some(RefAction::Restrict));
    assert_eq!(s.refs[0].on_update, Some(RefAction::NoAction));
}

#[test]
fn parses_qualified_tables_aliases_composite_refs_enums_and_notes() {
    let src = "\
Project app {
  Note: 'Core database'
}
Enum auth.role {
  admin [note: 'Full access']
  user
}
Table auth.users as u {
  id int [pk, increment]
  org_id int [not null]
  bio text [null, note: 'User biography']
  Note: 'Accounts'
}
Table public.orders {
  id int [pk]
  org_id int
  user_id int
  indexes {
    (`lower(id)`) [type: hash, name: 'idx_orders_id']
  }
}
Ref: public.orders.(org_id, user_id) > u.(org_id, id) [delete: cascade]
";
    let s = analyze(src);
    assert_eq!(s.project_note.as_deref(), Some("Core database"));
    assert_eq!(s.enums.len(), 1);
    assert_eq!(s.enums[0].schema.as_deref(), Some("auth"));
    assert_eq!(s.enums[0].name, "role");
    assert_eq!(s.enums[0].values[0].note.as_deref(), Some("Full access"));

    let u = s.table("users").unwrap();
    assert_eq!(u.schema.as_deref(), Some("auth"));
    assert_eq!(u.alias.as_deref(), Some("u"));
    assert_eq!(u.note.as_deref(), Some("Accounts"));
    assert!(u.columns[0].increment);
    assert_eq!(u.columns[2].nullability, Nullability::Nullable);
    assert_eq!(u.columns[2].note.as_deref(), Some("User biography"));

    let orders = s.table("orders").unwrap();
    assert_eq!(orders.indexes.len(), 1);
    assert_eq!(orders.indexes[0].index_type, Some(IndexType::Hash));
    assert!(orders.columns[1].fk && orders.columns[2].fk);

    assert_eq!(s.refs.len(), 1);
    assert_eq!(s.refs[0].from.cols(), vec!["org_id", "user_id"]);
    assert_eq!(s.refs[0].to.schema.as_deref(), Some("auth"));
    assert_eq!(s.refs[0].to.table, "users");
    assert_eq!(s.refs[0].to.cols(), vec!["org_id", "id"]);
}

#[test]
fn check_expressions_keep_their_own_quotes() {
    let s = analyze("Table t {\n a int [check: `\"a\" > 0`]\n b text [check: `b <> 'x'`]\n}\n");
    let checks: Vec<_> = s.tables[0]
        .columns
        .iter()
        .map(|c| c.check.as_deref())
        .collect();
    assert_eq!(checks, [Some("\"a\" > 0"), Some("b <> 'x'")]);
}

#[test]
fn parses_column_check_and_default_without_lint_errors() {
    let src = "\
Table products {
  id int [pk]
  price decimal [not null, default: 0, check: `price >= 0`]
  sku varchar(32) [unique]
  indexes {
    (sku, price) [unique, type: btree, name: 'idx_products_sku_price']
  }
}
";
    let s = analyze(src);
    let diags = crate::lint::lint(src);
    assert!(diags.is_empty(), "expected no lint diagnostics: {diags:?}");
    let p = s.table("products").unwrap();
    assert_eq!(p.columns[1].default_value.as_deref(), Some("0"));
    assert_eq!(p.columns[1].check.as_deref(), Some("price >= 0"));
    assert_eq!(p.indexes.len(), 1);
    assert!(p.indexes[0].unique);
    assert_eq!(p.indexes[0].index_type, Some(IndexType::BTree));
    assert_eq!(p.indexes[0].name.as_deref(), Some("idx_products_sku_price"));
}

#[test]
fn optional_relations_question_mark_are_parsed_and_lint_clean() {
    let src = "
Table users { id integer [pk] }
Table orders {
  id integer [pk]
  user_id integer [ref: >? users.id]
  coupon_id integer
}
Table coupons { id integer [pk] }
Ref: orders.coupon_id ?> coupons.id
Ref: orders.id ?-? users.id
";
    let s = analyze(src);
    assert_eq!(
        s.refs.len(),
        3,
        "expected all 3 optional refs: {:?}",
        s.refs
    );
    assert_eq!(s.refs[0].kind, RefKind::ManyToOne);
    assert!(!s.refs[0].from_optional && s.refs[0].to_optional);
    assert_eq!(s.refs[1].kind, RefKind::ManyToOne);
    assert!(s.refs[1].from_optional && !s.refs[1].to_optional);
    assert_eq!(s.refs[2].kind, RefKind::OneToOne);
    assert!(s.refs[2].from_optional && s.refs[2].to_optional);
    let diags = crate::lint::lint(src);
    assert!(diags.is_empty(), "expected no lint diagnostics: {diags:?}");
}

#[test]
fn legacy_fk_column_setting_emits_warning() {
    let src = "
Table orders {
  id int [pk]
  user_id int [fk]
}
";
    let diags = crate::lint::lint(src);
    assert!(
        diags
            .iter()
            .any(|d| d.severity == crate::Severity::Warning && d.message.contains("`fk`")),
        "expected warning for legacy [fk]: {diags:?}"
    );
}

#[test]
fn diagram_view_block_is_parsed_losslessly_without_warnings() {
    let src = "
Table users { id integer [pk] }
Table orders { id integer [pk] }

DiagramView vendas {
  Tables {
    orders
  }
}
";
    assert_eq!(dbml_syntax::parse(src).syntax().text().to_string(), src);
    let s = analyze(src);
    assert_eq!(s.views.len(), 1);
    assert_eq!(s.views[0].name, "vendas");
    assert_eq!(s.views[0].tables, vec!["orders"]);
    let diags = crate::lint::lint(src);
    assert!(diags.is_empty(), "expected no lint diagnostics: {diags:?}");
}

#[test]
fn multiline_project_note_exports_every_line_as_sql_comment() {
    let src = "
Project shop {
  database_type: 'PostgreSQL'
  Note: '''
  Shop example
  # Rules
  '''
}

Table users {
  id int [pk]
}
";
    for dialect in [
        crate::SqlDialect::Postgres,
        crate::SqlDialect::Mysql,
        crate::SqlDialect::Sqlite,
        crate::SqlDialect::SqlServer,
        crate::SqlDialect::Oracle,
    ] {
        let sql = crate::export_sql_ddl(src, dialect);
        assert!(
            sql.contains("-- Project: Shop example\n-- # Rules\n"),
            "dialect {dialect} produced broken comment:\n{sql}"
        );
        for line in sql.lines().take(6) {
            if line.contains("Shop example") || line.contains("# Rules") {
                assert!(
                    line.starts_with("-- "),
                    "uncommented note line in {dialect}: {line}"
                );
            }
        }
    }
}

#[test]
fn composite_pk_in_indexes_has_no_missing_pk_diagnostic_and_marks_columns_pk() {
    let src = "
Table order_items {
  order_id int
  product_id int
  qty int

  indexes {
    (order_id, product_id) [pk]
  }
}
";
    let s = analyze(src);
    let diags = crate::lint::lint(src);
    assert!(
        diags.is_empty(),
        "composite PK in indexes should not warn about missing PK: {diags:?}"
    );
    let t = s.table("order_items").unwrap();
    assert!(t.columns[0].pk, "order_id should be marked pk");
    assert!(t.columns[1].pk, "product_id should be marked pk");
    assert!(!t.columns[2].pk, "qty should not be marked pk");
}

#[test]
fn oracle_number_mysql_set_and_quoted_array_types_lint_clean_and_export_sql() {
    let src = r#"
Table t {
  id number(10,0) [pk]
  name varchar2(30)
  flags set('vip', 'late')
  a "character varying"
  b "double precision"
  c "timestamp with time zone"
  tags "text[]"
  nums int[]
}
"#;
    let diags = crate::lint::lint(src);
    assert!(diags.is_empty(), "expected no lint diagnostics: {diags:?}");

    let sql = crate::export_sql_ddl(src, crate::SqlDialect::Postgres);
    assert!(sql.contains("\"tags\" TEXT[]"), "{sql}");
    assert!(sql.contains("\"nums\" INTEGER[]"), "{sql}");
    assert!(sql.contains("\"a\" CHARACTER VARYING"), "{sql}");
    assert!(sql.contains("\"b\" DOUBLE PRECISION"), "{sql}");
    assert!(sql.contains("\"c\" TIMESTAMP WITH TIME ZONE"), "{sql}");
}

#[test]
fn sample_dbml_has_no_lint_warnings_and_exports_all_five_dialects() {
    let sample = include_str!("../../../app/assets/sample.dbml");
    let diags = crate::lint::lint(sample);
    assert!(
        diags.is_empty(),
        "sample.dbml should have no lint diagnostics: {diags:?}"
    );
    let schema = analyze(sample);
    assert_eq!(schema.tables.len(), 8);
    for dialect in [
        crate::SqlDialect::Postgres,
        crate::SqlDialect::Mysql,
        crate::SqlDialect::Sqlite,
        crate::SqlDialect::SqlServer,
        crate::SqlDialect::Oracle,
    ] {
        let sql = crate::try_export_sql_ddl(sample, dialect)
            .unwrap_or_else(|e| panic!("sample.dbml failed {dialect} export: {e}"));
        assert!(
            sql.contains("CREATE TABLE"),
            "missing CREATE TABLE in {dialect}:\n{sql}"
        );
    }
}
