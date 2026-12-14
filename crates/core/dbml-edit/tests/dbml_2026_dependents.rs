//! Edições de tabela/coluna mantêm `Records`, `Metadata` e `Dep` válidos (issue #193).

use dbml_analysis::{Severity, analyze, lint};
use dbml_edit::{
    add_record_row, delete_column, delete_inherited_column, delete_ref, delete_table,
    rename_column, rename_table,
};

fn assert_valid(text: &str) {
    let errors: Vec<_> = lint(text)
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| d.message)
        .collect();
    assert!(errors.is_empty(), "{errors:?}\n{text}");
}

const FULL: &str = "Table users {
  id int [pk]
  name varchar
  age int
}

Table stats [dep: <- users] {
  id int [pk]
  label varchar [not null, dep: <- users.name]
  total int
}

Table resumo {
  id int [pk]
}

records users(id, name, age) {
  1, 'Ana, a \"boa\"', 30 // comentário
  2, , 40
}

Metadata Table users {
  owner: 'x'
}

Metadata Column users.name {
  pii: true
}

Dep: users -> resumo [note: 'carga']
Dep: users.name -> stats.total

Dep fluxo {
  users.age -> stats.total
  users.id -> stats.id
}

Metadata Dep fluxo {
  owner: 'y'
}
";

#[test]
fn fixture_is_valid() {
    assert_valid(FULL);
}

#[test]
fn rename_column_updates_records_header() {
    let out = rename_column(FULL, "users", "name", "nome").expect("rename");
    assert_valid(&out);
    assert!(out.contains("records users(id, nome, age) {"), "{out}");
    assert!(out.contains("Metadata Column users.nome"), "{out}");
    assert!(out.contains("Dep: users.nome -> stats.total"), "{out}");
}

#[test]
fn rename_inherited_column_updates_records_of_every_table() {
    let src = "TablePartial ts {\n  at timestamp\n}\n\nTable a {\n  id int [pk]\n  ~ts\n\n  records (id, at) {\n    1, null\n  }\n}\n\nTable b {\n  ~ts\n}\n\nrecords b(at) {\n  null\n}\n";
    let out = rename_column(src, "a", "at", "quando").expect("rename");
    assert_valid(&out);
    assert!(out.contains("records (id, quando)"), "{out}");
    assert!(out.contains("records b(quando)"), "{out}");
}

#[test]
fn rename_table_updates_records_metadata_and_table_level_deps() {
    let out = rename_table(FULL, "users", "pessoas");
    assert_valid(&out);
    assert!(out.contains("records pessoas(id, name, age)"), "{out}");
    assert!(out.contains("Metadata Table pessoas"), "{out}");
    assert!(out.contains("Table stats [dep: <- pessoas]"), "{out}");
    assert!(out.contains("Dep: pessoas -> resumo"), "{out}");
    assert!(!out.contains("users"), "{out}");
}

#[test]
fn rename_schema_qualified_table_updates_dependents() {
    let src = "Table auth.users {\n  id int [pk]\n}\n\nTable b {\n  id int [pk]\n}\n\nrecords auth.users(id) {\n  1\n}\n\nMetadata Table auth.users {\n  owner: 'x'\n}\n\nDep: auth.users -> b\nDep: auth.users.id -> b.id\n";
    assert_valid(src);
    let out = rename_table(src, "auth.users", "auth.people");
    assert_valid(&out);
    assert!(!out.contains("auth.users"), "{out}");
    assert!(out.contains("Dep: auth.people -> b\n"), "{out}");
}

#[test]
fn rename_table_keeps_alias_citations() {
    let src =
        "Table users as U {\n  id int [pk]\n}\n\nTable b {\n  id int [pk]\n}\n\nDep: U -> b\n";
    let out = rename_table(src, "users", "people");
    assert!(out.contains("Dep: U -> b"), "{out}");
}

#[test]
fn delete_column_drops_record_values_metadata_and_deps() {
    let out = delete_column(FULL, "users", "name").expect("delete");
    assert_valid(&out);
    assert!(
        out.contains("records users(id, age) {\n  1, 30 // comentário\n  2, 40\n}"),
        "{out}"
    );
    assert!(out.contains("label varchar [not null]"), "{out}");
    assert!(!out.contains("Metadata Column"), "{out}");
    assert!(!out.contains("users.name"), "{out}");
    assert!(out.contains("Dep: users -> resumo"), "{out}");
}

#[test]
fn delete_first_and_last_columns_of_records() {
    let first = delete_column(FULL, "users", "id").expect("delete");
    assert_valid(&first);
    assert!(
        first.contains("(name, age) {\n  'Ana, a \"boa\"', 30 // comentário\n  , 40\n}"),
        "{first}"
    );
    let last = delete_column(FULL, "users", "age").expect("delete");
    assert_valid(&last);
    assert!(
        last.contains("(id, name) {\n  1, 'Ana, a \"boa\"' // comentário\n  2, \n}")
            || last.contains("(id, name) {\n  1, 'Ana, a \"boa\"' // comentário\n  2,\n}"),
        "{last}"
    );
}

#[test]
fn delete_column_of_implicit_nested_records_drops_value_by_position() {
    let src = "TablePartial p {\n  a int\n}\n\nTable t {\n  id int [pk]\n  ~p\n  z int\n\n  records {\n    1, 2, 3\n  }\n}\n";
    let local = delete_inherited_column(src, "t", "a", false).expect("hide");
    assert_valid(&local);
    assert!(local.contains("    1, 3\n"), "{local}");
    let shared = delete_inherited_column(src, "t", "a", true).expect("delete");
    assert_valid(&shared);
    assert!(shared.contains("    1, 3\n"), "{shared}");
    let last = delete_column(src, "t", "z").expect("delete");
    assert_valid(&last);
    assert!(last.contains("    1, 2\n"), "{last}");
}

#[test]
fn delete_only_records_column_removes_the_block() {
    let src = "Table t {\n  id int [pk]\n  a int\n}\n\nrecords t(a) {\n  1\n}\n";
    let out = delete_column(src, "t", "a").expect("delete");
    assert_valid(&out);
    assert!(!out.contains("records"), "{out}");
}

#[test]
fn delete_table_removes_dependents() {
    let out = delete_table(FULL, "users");
    assert_valid(&out);
    assert!(!out.contains("users"), "{out}");
    assert!(!out.contains("fluxo"), "{out}");
    assert!(out.contains("Table stats {"), "{out}");
    assert!(out.contains("label varchar [not null]"), "{out}");
}

#[test]
fn delete_table_cleans_dependents_of_removed_fk_column() {
    let src = "Table users {\n  id int [pk]\n}\n\nTable posts {\n  id int [pk]\n  id_users int\n}\n\nRef: posts.id_users > users.id\n\nrecords posts(id, id_users) {\n  1, 2\n}\n";
    let out = delete_table(src, "users");
    assert_valid(&out);
    assert!(out.contains("records posts(id) {\n  1\n}"), "{out}");
    let by_ref = delete_ref(src, ("posts", "id_users"), ("users", "id"));
    assert_valid(&by_ref);
    assert!(by_ref.contains("records posts(id) {\n  1\n}"), "{by_ref}");
}

#[test]
fn add_record_row_follows_the_block_columns() {
    let src = "Table t {\n  id int [pk]\n  a int\n  b int\n}\n\nrecords t(b, id) {\n  1, 2\n}\n";
    let out = add_record_row(src, "t", &["id", "a", "b"], &["9", "null", "7"]).expect("add");
    assert_valid(&out);
    assert!(out.contains("  1, 2\n  7, 9\n}"), "{out}");
    // Valor real sem coluna no bloco não pode sumir em silêncio.
    assert_eq!(add_record_row(src, "t", &["id", "a"], &["9", "5"]), None);
}

#[test]
fn hide_inherited_column_keeps_partial_settings_indexes_and_checks() {
    let src = "TablePartial p [headerColor: #ff0000, note: 'da, base'] {\n  a int\n  b int [not null]\n  c int\n\n  indexes {\n    a\n    (a, b)\n    b [unique]\n  }\n\n  checks {\n    `a > 0`\n    `b > 0`\n  }\n}\n\nTable t {\n  id int [pk]\n  ~p\n  c bigint\n}\n\nTable u {\n  ~p\n}\n";
    assert_valid(src);
    let out = delete_inherited_column(src, "t", "a", false).expect("hide");
    assert_valid(&out);
    let (before, after) = (analyze(src), analyze(&out));
    let (tb, ta) = (before.table("t").unwrap(), after.table("t").unwrap());
    let names: Vec<_> = ta.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["id", "b", "c"], "{out}");
    assert_eq!(ta.columns[2].ty, "bigint", "{out}");
    assert_eq!((&ta.note, &ta.color), (&tb.note, &tb.color), "{out}");
    assert_eq!(ta.indexes.len(), 1, "{out}");
    assert!(ta.indexes[0].unique, "{out}");
    let table = &out[out.find("Table t").unwrap()..out.find("Table u").unwrap()];
    assert!(table.contains("`b > 0`"), "{out}");
    assert!(!table.contains("`a > 0`"), "{out}");
    assert_eq!(before.table("u"), after.table("u"), "{out}");
}

#[test]
fn hide_inherited_column_respects_local_settings_and_other_partials() {
    let src = "TablePartial p [note: 'p'] {\n  a int\n  b int\n}\n\nTablePartial q [note: 'q'] {\n  a bigint\n  d int\n}\n\nTable t [headerColor: #000000] {\n  ~p\n  ~q\n}\n";
    let out = delete_inherited_column(src, "t", "a", false).expect("hide");
    assert_valid(&out);
    let schema = analyze(&out);
    let t = schema.table("t").unwrap();
    let names: Vec<_> = t.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["b", "d"], "{out}");
    assert_eq!(t.note.as_deref(), Some("q"), "{out}");
    assert_eq!(t.color.as_deref(), Some("#000000"), "{out}");
}
