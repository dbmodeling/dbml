use super::*;
use crate::{duplicate_tables, table_range};

const DOC: &str = "\
Enum order_status {
  open
  closed
}

Table users as U {
  id int [pk] // chave
  manager_id int [ref: > users.id]
}

Table orders {
  id int [pk]
  user_id int [not null, ref: > U.id]
  store_id int [ref: > stores.id]
  status order_status
}

Table stores {
  id int [pk]
}

Ref owner: orders.user_id > users.id [delete: cascade]
Ref: stores.id < orders.store_id
";

fn lint_errors(text: &str) -> Vec<String> {
    dbml_analysis::lint(text)
        .into_iter()
        .filter(|d| d.severity == dbml_analysis::Severity::Error)
        .map(|d| format!("{d:?}"))
        .collect()
}

#[test]
fn copy_keeps_inner_relations_and_used_enums() {
    let clip = copy_tables(DOC, &["orders", "users"]).unwrap();
    assert!(clip.contains("Enum order_status"));
    assert!(clip.contains("Table users as U {\n  id int [pk] // chave"));
    assert!(clip.contains("user_id int [not null, ref: > U.id]"));
    assert!(clip.contains("\n  store_id int\n"), "{clip}");
    assert!(clip.contains("Ref owner: orders.user_id > users.id [delete: cascade]"));
    assert!(!clip.contains("stores"));
    assert_eq!(lint_errors(&clip).len(), 0);
}

#[test]
fn copy_of_unknown_tables_is_none() {
    assert_eq!(copy_tables(DOC, &["ghost"]), None);
    assert_eq!(copy_tables(DOC, &[]), None);
}

#[test]
fn paste_renames_and_relations_follow_the_copies() {
    let clip = copy_tables(DOC, &["orders", "users"]).unwrap();
    let out = paste_tables(DOC, &clip).unwrap();
    assert!(out.text.starts_with(DOC.trim_end()), "original intacto");
    assert_eq!(
        out.tables,
        [
            ("users".to_string(), "users_copy".to_string()),
            ("orders".to_string(), "orders_copy".to_string()),
        ]
    );
    let added = &out.text[DOC.len()..];
    assert!(added.contains("Table users_copy {"), "{added}");
    assert!(added.contains("manager_id int [ref: > users_copy.id]"));
    assert!(added.contains("user_id int [not null, ref: > users_copy.id]"));
    assert!(added.contains("Ref: orders_copy.user_id > users_copy.id [delete: cascade]"));
    assert!(!added.contains("Enum"));
    assert!(
        lint_errors(&out.text).is_empty(),
        "{:?}",
        lint_errors(&out.text)
    );

    let again = paste_tables(&out.text, &clip).unwrap();
    assert_eq!(again.tables[0].1, "users_copy_2");
}

#[test]
fn paste_into_another_file_keeps_names_and_brings_the_enum() {
    let clip = copy_tables(DOC, &["orders"]).unwrap();
    let out = paste_tables("", &clip).unwrap();
    assert_eq!(out.text, clip);
    assert_eq!(out.tables, [("orders".to_string(), "orders".to_string())]);
}

#[test]
fn paste_drops_relations_to_tables_outside_the_clip() {
    let clip = "Table a {\n  id int [ref: > ghost.id, pk]\n}\nRef: a.id > ghost.id\n";
    let out = paste_tables("Table z {\n  id int\n}\n", clip).unwrap();
    assert_eq!(
        out.text,
        "Table z {\n  id int\n}\n\nTable a {\n  id int [pk]\n}\n"
    );
}

#[test]
fn paste_handles_schema_quotes_and_composite_refs() {
    let doc = "Table core.\"user list\" {\n  a int\n  b int\n}\n\nTable core.x {\n  a int\n  b int\n}\n\nRef: core.x.(a, b) > core.\"user list\".(a, b)\n";
    let clip = copy_tables(doc, &["core.user list", "core.x"]).unwrap();
    let out = paste_tables(doc, &clip).unwrap();
    assert!(
        out.text
            .contains("Ref: core.x_copy.(a, b) > core.\"user list_copy\".(a, b)"),
        "{}",
        out.text
    );
    assert!(table_range(&out.text, "core.user list_copy").is_some());
}

#[test]
fn paste_of_text_without_tables_is_none() {
    for clip in ["", "olá mundo", "Enum e {\n  a\n}", "Table"] {
        assert_eq!(paste_tables(DOC, clip), None, "{clip:?}");
    }
}

#[test]
fn paste_drops_an_alias_already_used_by_another_table() {
    let out = paste_tables(
        "Table a as X {\n  id int\n}\n",
        "Table b as X {\n  id int\n  p int [ref: > X.id]\n}\n",
    )
    .unwrap();
    assert!(
        out.text
            .contains("Table b {\n  id int\n  p int [ref: > b.id]")
    );
}

#[test]
fn paste_preserves_crlf() {
    let doc = "Table a {\r\n  id int\r\n}\r\n";
    let out = paste_tables(doc, "Table b {\n  id int\n}\n").unwrap();
    assert_eq!(
        out.text,
        "Table a {\r\n  id int\r\n}\r\n\r\nTable b {\r\n  id int\r\n}\r\n"
    );
}

#[test]
fn copy_brings_injected_partials() {
    let doc = "TablePartial base {\n  id int [pk]\n}\n\nTable a {\n  ~base\n  n int\n}\n";
    let clip = copy_tables(doc, &["a"]).unwrap();
    assert!(clip.starts_with("TablePartial base {"));
    assert_eq!(
        paste_tables(doc, &clip).unwrap().text,
        format!("{doc}\nTable a_copy {{\n  ~base\n  n int\n}}\n")
    );
}

#[test]
fn duplicate_one_stays_next_to_the_original_and_many_keep_relations() {
    let one = duplicate_tables(DOC, &["users"]).unwrap();
    let pos = |t: &str| table_range(&one.text, t).unwrap().start;
    assert!(pos("users") < pos("users_copy") && pos("users_copy") < pos("orders"));
    let many = duplicate_tables(DOC, &["users", "orders"]).unwrap();
    assert_eq!(many.tables.len(), 2);
    assert!(
        many.text
            .contains("Ref: orders_copy.user_id > users_copy.id")
    );
}
