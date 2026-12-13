#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Trazer um diff para o texto: o resultado precisa ser igual ao head e tocar só o necessário.

use dbml_analysis::{Severity, analyze, lint};
use dbml_edit::apply_diff;
use schema::{SchemaDiff, diff_schemas, physical};

fn diff(base: &str, head: &str) -> SchemaDiff {
    diff_schemas(&physical(&analyze(base)), &physical(&analyze(head)))
}

/// Aplica o diff e confere que o resultado é DBML válido e igual a `head` para um banco.
fn adopt(base: &str, head: &str) -> String {
    let out = apply_diff(base, &analyze(base), &diff(base, head));
    let errors: Vec<_> = lint(&out)
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:?}\n{out}");
    let left = diff(&out, head);
    assert!(left.is_empty(), "{left:#?}\n--- resultado ---\n{out}");
    out
}

#[test]
fn a_new_column_is_the_only_line_that_changes() {
    let base = "// clientes\nTable  users  {\n   id int [pk]   // chave\n\n   name text\n}\n";
    let out = adopt(
        base,
        "Table users {\n id int [pk]\n name text\n last_login timestamp [not null, default: `now()`]\n}\n",
    );
    let line = out
        .lines()
        .find(|l| l.contains("last_login"))
        .unwrap()
        .to_owned()
        + "\n";
    assert!(
        line.contains("last_login timestamp [not null, default: `now()`]"),
        "{line}"
    );
    assert_eq!(out.replacen(&line, "", 1), base);
}

#[test]
fn every_kind_of_change_reaches_the_head_both_ways() {
    let a = "Enum status {\n  new\n  paid\n}\nTable customers as C {\n  id int [pk, increment]\n  name varchar(80) [not null, note: 'nome']\n  code text [unique]\n}\nTable orders {\n  id int [pk]\n  customer_id int [not null, ref: > C.id]\n  status status [default: 'new']\n  total int [check: `total > 0`]\n  indexes {\n    status\n    (customer_id, status) [unique, name: 'uq_um_status']\n  }\n}\nTable audit {\n  id int [pk]\n  order_id int\n}\nRef antiga: audit.order_id > orders.id [delete: cascade]\n";
    let b = "Enum status {\n  new\n  refunded\n}\nEnum sales.\"order kind\" {\n  \"in store\"\n  web\n}\nTable customers {\n  id bigint [pk]\n  name varchar(120)\n  code text\n}\nTable orders {\n  id int\n  customer_id int\n  status status [not null]\n  total decimal(10,2) [default: 0]\n  at timestamptz\n  indexes {\n    (id, customer_id) [pk]\n    total [name: 'ix_total']\n  }\n}\nTable sales.\"order items\" {\n  order_id int\n  customer_id int\n  sku text [unique]\n  kind text\n}\nRef: sales.\"order items\".(order_id, customer_id) > orders.(id, customer_id) [update: cascade]\nRef dono: orders.customer_id > customers.id\n";
    adopt(a, b);
    adopt(b, a);
    adopt("", a);
    adopt(a, "");
}

#[test]
fn removing_a_ref_keeps_the_column() {
    let out = adopt(
        "Table a {\n  id int [pk]\n}\nTable b {\n  a_id int [not null, ref: > a.id]\n}\n",
        "Table a {\n  id int [pk]\n}\nTable b {\n  a_id int [not null]\n}\n",
    );
    assert!(out.contains("a_id int [not null]"), "{out}");
}

#[test]
fn a_column_from_a_partial_changes_only_in_the_table() {
    let base = "TablePartial audit {\n  created_at timestamp\n  by int\n}\nTable a {\n  id int [pk]\n  ~audit\n}\nTable b {\n  id int [pk]\n  ~audit\n}\n";
    let head = "Table a {\n  id int [pk]\n  created_at timestamptz\n}\nTable b {\n  id int [pk]\n  created_at timestamp\n  by int\n}\n";
    let out = adopt(base, head);
    assert!(
        out.contains("TablePartial audit {\n  created_at timestamp\n  by int\n}"),
        "{out}"
    );
}

#[test]
fn leaving_the_primary_key_keeps_not_null_explicit() {
    let out = adopt(
        "Table a {\n  id int [pk]\n  b int [not null]\n}\n",
        "Table a {\n  id int [not null]\n  b int [pk]\n}\n",
    );
    assert!(out.contains("id int [not null]"), "{out}");
}

#[test]
fn a_ref_to_something_missing_is_not_written() {
    let base = "Table a {\n  id int [pk]\n}\n";
    let head = "Table a {\n  id int [pk]\n}\nTable b {\n  a_id int [ref: > a.id]\n}\n";
    let only_ref = SchemaDiff {
        refs: diff(base, head).refs,
        ..SchemaDiff::default()
    };
    assert_eq!(apply_diff(base, &analyze(base), &only_ref), base);
}

#[test]
fn line_endings_are_preserved() {
    let base = "Table a {\r\n  id int\r\n}\r\n";
    let head = "Table a {\n  id int\n  b int\n}\n";
    let out = apply_diff(base, &analyze(base), &diff(base, head));
    assert_eq!(out, "Table a {\r\n  id int\r\n  b int\r\n}\r\n");
}
