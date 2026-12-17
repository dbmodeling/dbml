//! FKs para tabelas que já existem no documento (modo Insert do import, #263).

use sql_import::{KnownTable, SqlDialect, import_sql_ddl, import_sql_ddl_with_known_tables};

const INLINE_FK: &str =
    "CREATE TABLE pagamentos (id SERIAL PRIMARY KEY, order_id INT NOT NULL REFERENCES orders(id));";
const ALTER_FK: &str = "CREATE TABLE pagamentos (id SERIAL PRIMARY KEY, order_id INT NOT NULL);\n\
     ALTER TABLE pagamentos ADD FOREIGN KEY (order_id) REFERENCES orders(id);";

fn orders() -> KnownTable {
    KnownTable {
        schema: None,
        name: "orders".to_owned(),
        columns: vec!["id".to_owned(), "total".to_owned()],
        primary_key: vec!["id".to_owned()],
    }
}

#[test]
fn import_should_keep_inline_fk_to_known_table() {
    let out = import_sql_ddl_with_known_tables(INLINE_FK, SqlDialect::Postgres, &[orders()]);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert!(
        out.dbml.contains("Ref: pagamentos.order_id > orders.id")
            || out.dbml.contains("ref: > orders.id"),
        "{}",
        out.dbml
    );
    assert!(!out.dbml.contains("Table orders"));
}

#[test]
fn import_should_keep_alter_fk_to_known_table() {
    let out = import_sql_ddl_with_known_tables(ALTER_FK, SqlDialect::Postgres, &[orders()]);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert!(out.dbml.contains("orders.id"), "{}", out.dbml);
}

#[test]
fn import_should_warn_when_target_is_unknown_everywhere() {
    let sql =
        "CREATE TABLE pagamentos (id INT PRIMARY KEY, cliente_id INT REFERENCES clientes(id));";
    let out = import_sql_ddl_with_known_tables(sql, SqlDialect::Postgres, &[orders()]);
    assert_eq!(out.warnings.len(), 1);
    assert!(
        out.warnings[0]
            .message
            .contains("references unknown table `clientes`; dropped"),
        "{:?}",
        out.warnings
    );
    assert!(!out.dbml.contains("clientes"));
}

#[test]
fn import_should_warn_when_known_target_column_is_missing() {
    let sql =
        "CREATE TABLE pagamentos (id INT PRIMARY KEY, order_id INT REFERENCES orders(codigo));";
    let out = import_sql_ddl_with_known_tables(sql, SqlDialect::Postgres, &[orders()]);
    assert_eq!(out.warnings.len(), 1);
    assert!(
        out.warnings[0]
            .message
            .contains("references unknown column `codigo`"),
        "{:?}",
        out.warnings
    );
    assert!(!out.dbml.contains("orders."));
}

#[test]
fn import_should_use_known_primary_key_for_implicit_target() {
    let sql = "CREATE TABLE pagamentos (id INT PRIMARY KEY, order_id INT REFERENCES orders);";
    let out = import_sql_ddl_with_known_tables(sql, SqlDialect::Postgres, &[orders()]);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert!(out.dbml.contains("orders.id"), "{}", out.dbml);
}

#[test]
fn import_should_match_known_table_by_schema_and_strip_default_schema() {
    let known = KnownTable {
        schema: Some("public".to_owned()),
        ..orders()
    };
    let out = import_sql_ddl_with_known_tables(INLINE_FK, SqlDialect::Postgres, &[known]);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert!(out.dbml.contains("orders.id"), "{}", out.dbml);
    assert!(!out.dbml.contains("public."), "{}", out.dbml);
}

#[test]
fn import_should_keep_schema_qualified_known_table() {
    let known = KnownTable {
        schema: Some("vendas".to_owned()),
        ..orders()
    };
    let sql =
        "CREATE TABLE pagamentos (id INT PRIMARY KEY, order_id INT REFERENCES vendas.orders(id));";
    let out = import_sql_ddl_with_known_tables(sql, SqlDialect::Postgres, &[known]);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert!(out.dbml.contains("vendas.orders.id"), "{}", out.dbml);
}

#[test]
fn import_should_prefer_table_from_sql_over_known_table() {
    let sql = "CREATE TABLE orders (id INT PRIMARY KEY);\n\
               CREATE TABLE pagamentos (id INT PRIMARY KEY, order_id INT REFERENCES orders(id));";
    let out = import_sql_ddl_with_known_tables(sql, SqlDialect::Postgres, &[orders()]);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert_eq!(out.dbml, import_sql_ddl(sql, SqlDialect::Postgres).dbml);
}

#[test]
fn import_without_known_tables_should_keep_current_behaviour() {
    let a = import_sql_ddl(INLINE_FK, SqlDialect::Postgres);
    let b = import_sql_ddl_with_known_tables(INLINE_FK, SqlDialect::Postgres, &[]);
    assert_eq!(a, b);
    assert_eq!(a.warnings.len(), 1);
    assert!(
        a.warnings[0]
            .message
            .contains("unknown table `orders`; dropped")
    );
}
