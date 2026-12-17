use super::*;
use crate::lexer::lex;
use crate::model::{Column, DefaultExpr, FkAction, IndexCol, Table, TableConstraint};
use proptest::prelude::*;

const PG: &str = include_str!("../../tests/fixtures/postgres.sql");
const MYSQL: &str = include_str!("../../tests/fixtures/mysql.sql");
const SQLITE: &str = include_str!("../../tests/fixtures/sqlite.sql");

fn ir(sql: &str, dialect: SqlDialect) -> Ir<'_> {
    parse(&lex(sql, dialect), dialect)
}

fn table<'a, 'b>(ir: &'b Ir<'a>, name: &str) -> &'b Table<'a> {
    ir.tables
        .iter()
        .find(|t| t.name.name == name)
        .unwrap_or_else(|| panic!("table {name} not found"))
}

fn col<'a, 'b>(t: &'b Table<'a>, name: &str) -> &'b Column<'a> {
    t.columns
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("column {name} not found"))
}

#[test]
fn parse_should_match_postgres_fixture_snapshot() {
    insta::assert_debug_snapshot!(ir(PG, SqlDialect::Postgres));
}

#[test]
fn parse_should_match_mysql_fixture_snapshot() {
    insta::assert_debug_snapshot!(ir(MYSQL, SqlDialect::Mysql));
}

#[test]
fn parse_should_match_sqlite_fixture_snapshot() {
    insta::assert_debug_snapshot!(ir(SQLITE, SqlDialect::Sqlite));
}

#[test]
fn parse_should_keep_columns_read_before_a_syntax_error() {
    let sql = "CREATE TABLE t (a int, b varchar(10) REFERENCES, c int);";
    let r = ir(sql, SqlDialect::Postgres);
    let names: Vec<_> = table(&r, "t")
        .columns
        .iter()
        .map(|c| c.name.to_string())
        .collect();
    assert_eq!(names, ["a", "c"]);
}

#[test]
fn parse_should_warn_about_the_item_that_failed() {
    let r = ir(
        "CREATE TABLE t (a int, b int REFERENCES);",
        SqlDialect::Postgres,
    );
    assert_eq!(r.warnings.len(), 1);
}

#[test]
fn parse_should_keep_items_of_unterminated_table() {
    let r = ir("CREATE TABLE t (a int, b te", SqlDialect::Postgres);
    assert_eq!(table(&r, "t").columns.len(), 2);
}

#[test]
fn parse_should_warn_and_continue_after_broken_statement() {
    let r = ir(
        "CREATE TABLE ; CREATE TABLE ok (a int);",
        SqlDialect::Postgres,
    );
    assert_eq!((r.warnings.len(), r.tables.len()), (1, 1));
}

#[test]
fn parse_should_warn_for_unsupported_statement_with_its_keywords() {
    let r = ir("CREATE VIEW v AS SELECT 1;", SqlDialect::Postgres);
    assert_eq!(
        r.warnings.first().map(|w| w.message.as_str()),
        Some("skipped unsupported statement: CREATE VIEW")
    );
}

#[test]
fn parse_should_skip_routine_statements_silently() {
    let r = ir(
        "SET x = 1; BEGIN; COMMIT; DROP TABLE a;",
        SqlDialect::Postgres,
    );
    assert_eq!(r.warnings.len(), 0);
}

#[test]
fn parse_should_read_multiword_types() {
    let r = ir(PG, SqlDialect::Postgres);
    let users = table(&r, "users");
    assert_eq!(col(users, "created_at").ty, "timestamp with time zone");
    assert_eq!(col(users, "email").ty, "character varying(255)");
    assert_eq!(col(users, "balance").ty, "numeric(10,2)");
    assert_eq!(col(users, "tags").ty, "text[]");
}

#[test]
fn parse_should_normalise_postgres_serial_to_increment() {
    let r = ir(PG, SqlDialect::Postgres);
    let id = col(table(&r, "items"), "id");
    assert_eq!(
        (id.ty.as_str(), id.auto_increment, id.primary_key),
        ("integer", true, true)
    );
}

#[test]
fn parse_should_read_identity_columns_as_auto_increment() {
    let r = ir(PG, SqlDialect::Postgres);
    assert!(col(table(&r, "orders"), "id").auto_increment);
}

#[test]
fn parse_should_read_inline_foreign_key_with_actions() {
    let r = ir(PG, SqlDialect::Postgres);
    let fk = col(table(&r, "orders"), "user_id").references.clone();
    assert_eq!(fk.map(|f| f.on_delete), Some(Some(FkAction::Cascade)));
}

#[test]
fn parse_should_read_table_level_foreign_key_with_actions() {
    let r = ir(PG, SqlDialect::Postgres);
    let found = table(&r, "items").constraints.iter().any(
        |k| matches!(k, TableConstraint::ForeignKey(f) if f.on_update == Some(FkAction::Restrict)),
    );
    assert!(found);
}

#[test]
fn parse_should_collect_alter_table_primary_keys() {
    let r = ir(PG, SqlDialect::Postgres);
    assert_eq!(r.alter_constraints.len(), 2);
}

#[test]
fn parse_should_read_postgres_enum_values_with_escaped_quote() {
    let r = ir(PG, SqlDialect::Postgres);
    assert_eq!(
        r.enums.first().map(|e| e.values.clone()),
        Some(vec![
            "pending".to_owned(),
            "paid".to_owned(),
            "it's done".to_owned()
        ])
    );
}

#[test]
fn parse_should_strip_casts_from_string_defaults() {
    let r = ir(PG, SqlDialect::Postgres);
    let note = col(table(&r, "orders"), "note");
    assert_eq!(note.default, Some(DefaultExpr::Str("n/a".to_owned())));
}

#[test]
fn parse_should_keep_function_defaults_as_raw_expression() {
    let r = ir(PG, SqlDialect::Postgres);
    let created = col(table(&r, "users"), "created_at");
    assert_eq!(created.default, Some(DefaultExpr::Raw("now()".to_owned())));
}

#[test]
fn parse_should_read_signed_number_default() {
    let r = ir(PG, SqlDialect::Postgres);
    assert_eq!(
        col(table(&r, "items"), "qty").default,
        Some(DefaultExpr::Number("-1".to_owned()))
    );
}

#[test]
fn parse_should_read_postgres_indexes_including_expressions() {
    let r = ir(PG, SqlDialect::Postgres);
    let expr = r
        .indexes
        .iter()
        .any(|i| i.cols.contains(&IndexCol::Expr("lower(name)".to_owned())));
    assert!(expr);
}

#[test]
fn parse_should_read_postgres_comments() {
    let r = ir(PG, SqlDialect::Postgres);
    assert_eq!(r.comments.len(), 2);
}

#[test]
fn parse_should_read_mysql_inline_enum_and_drop_charset_clauses() {
    let r = ir(MYSQL, SqlDialect::Mysql);
    let role = col(table(&r, "users"), "role");
    assert_eq!(
        role.enum_values.as_deref(),
        Some(&["admin".to_owned(), "user".to_owned()][..])
    );
}

#[test]
fn parse_should_read_mysql_auto_increment_and_comments() {
    let r = ir(MYSQL, SqlDialect::Mysql);
    let users = table(&r, "users");
    assert_eq!(
        (col(users, "id").auto_increment, users.comment.as_deref()),
        (true, Some("Users"))
    );
}

#[test]
fn parse_should_read_mysql_key_definitions_as_indexes() {
    let r = ir(MYSQL, SqlDialect::Mysql);
    assert_eq!(r.indexes.len(), 1);
}

#[test]
fn parse_should_read_mysql_foreign_key_set_null() {
    let r = ir(MYSQL, SqlDialect::Mysql);
    let found = table(&r, "posts").constraints.iter().any(
        |k| matches!(k, TableConstraint::ForeignKey(f) if f.on_delete == Some(FkAction::SetNull)),
    );
    assert!(found);
}

#[test]
fn parse_should_infer_enum_from_sqlite_check_in_list() {
    let r = ir(SQLITE, SqlDialect::Sqlite);
    let status = col(table(&r, "users"), "status");
    assert_eq!(status.enum_values.as_ref().map(Vec::len), Some(3));
}

#[test]
fn parse_should_warn_when_enum_is_inferred_from_check() {
    let r = ir(SQLITE, SqlDialect::Sqlite);
    assert_eq!(r.warnings.len(), 1);
}

#[test]
fn parse_should_read_untyped_sqlite_column() {
    let r = ir(SQLITE, SqlDialect::Sqlite);
    assert_eq!(col(table(&r, "posts"), "body").ty, "");
}

#[test]
fn parse_should_read_sqlite_autoincrement() {
    let r = ir(SQLITE, SqlDialect::Sqlite);
    assert!(col(table(&r, "users"), "id").auto_increment);
}

proptest! {
    #[test]
    fn parse_should_never_panic_on_arbitrary_input(s in "\\PC*") {
        for d in [SqlDialect::Postgres, SqlDialect::Mysql, SqlDialect::Sqlite] {
            let _ = ir(&s, d);
        }
    }

    #[test]
    fn parse_should_never_panic_when_fixtures_are_truncated(cut in 0usize..2000) {
        for (sql, d) in [(PG, SqlDialect::Postgres), (MYSQL, SqlDialect::Mysql), (SQLITE, SqlDialect::Sqlite)] {
            let end = sql.char_indices().map(|(i, _)| i).nth(cut).unwrap_or(sql.len());
            let _ = ir(sql.get(..end).unwrap_or(""), d);
        }
    }
}

#[test]
fn parse_should_read_sqlite_note_comments_inside_create_table() {
    let sql = "\
CREATE TABLE \"orders\" (
  -- table: pedidos da loja
  -- table: segunda linha
  -- column: id do pedido
  -- column: terceira linha
  \"id\" INTEGER PRIMARY KEY,
  -- um comentario qualquer
  \"name\" TEXT
);";
    let r = ir(sql, SqlDialect::Sqlite);
    let orders = table(&r, "orders");
    assert_eq!(
        orders.comment.as_deref(),
        Some("pedidos da loja\nsegunda linha")
    );
    assert_eq!(
        col(orders, "id").comment.as_deref(),
        Some("id do pedido\nterceira linha")
    );
    assert_eq!(col(orders, "name").comment, None);
}

#[test]
fn parse_should_ignore_note_markers_outside_sqlite_and_outside_create_table() {
    let sql = "CREATE TABLE a (\n  -- column: x\n  id int\n);";
    assert_eq!(
        col(table(&ir(sql, SqlDialect::Postgres), "a"), "id").comment,
        None
    );
    let sql = "CREATE TABLE a (id int);\nINSERT INTO a (id) VALUES (\n  -- column: x\n  1\n);";
    let r = ir(sql, SqlDialect::Sqlite);
    assert_eq!(r.inserts.len(), 1);
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

#[test]
fn parse_should_read_sqlserver_description_properties_as_comments() {
    let sql = "\
CREATE TABLE [orders] ([id] INT);
EXEC sp_addextendedproperty @name = N'MS_Description', @value = N'it''s a table', @level0type = N'SCHEMA', @level0name = N'dbo', @level1type = N'TABLE', @level1name = N'orders';
EXEC sp_addextendedproperty @name = N'MS_Description', @value = N'the id', @level0type = N'SCHEMA', @level0name = N'dbo', @level1type = N'TABLE', @level1name = N'orders', @level2type = N'COLUMN', @level2name = N'id';";
    let r = ir(sql, SqlDialect::SqlServer);
    let found: Vec<(Option<&str>, &str)> = r
        .comments
        .iter()
        .map(|c| (c.column.as_deref(), c.text.as_str()))
        .collect();
    assert_eq!(found, [(None, "it's a table"), (Some("id"), "the id")]);
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

#[test]
fn parse_should_warn_about_other_exec_statements() {
    let r = ir("EXEC sp_rename 'a', 'b';", SqlDialect::SqlServer);
    assert_eq!(r.warnings.len(), 1, "{:?}", r.warnings);
}

#[test]
fn parse_should_name_the_enum_after_the_check_constraint() {
    let sql = "CREATE TABLE t (s TEXT CONSTRAINT enum_kind__t_s CHECK (s IN ('a', 'b')));";
    let r = ir(sql, SqlDialect::Sqlite);
    let s = col(table(&r, "t"), "s");
    assert_eq!(s.enum_constraint.as_deref(), Some("enum_kind__t_s"));
    assert_eq!(s.check, None);
}

#[test]
fn parse_should_keep_the_declared_check_beside_the_enum_check() {
    let sql = "CREATE TABLE t (s TEXT CHECK ((s IN ('a', 'b')) AND (s <> 'a')));";
    let r = ir(sql, SqlDialect::Sqlite);
    let s = col(table(&r, "t"), "s");
    assert_eq!(s.enum_values.as_deref().map(<[String]>::len), Some(2));
    assert_eq!(s.check.as_deref(), Some("s<>'a'"));
}
