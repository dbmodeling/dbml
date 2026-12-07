
use super::*;
use dbml_analysis::{Severity, analyze, lint};

fn clean(out: &str) {
    let errs: Vec<_> = lint(out)
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert!(errs.is_empty(), "{errs:?}\n{out}");
    assert_eq!(dbml_syntax::parse(out).syntax().text().to_string(), out);
}

fn note_of(out: &str, table: &str) -> Option<String> {
    analyze(out)
        .tables
        .into_iter()
        .find(|t| t.name == table)
        .and_then(|t| t.note)
}

fn cols(out: &str, table: &str) -> Vec<String> {
    analyze(out)
        .tables
        .into_iter()
        .find(|t| t.name == table)
        .map(|t| t.columns.into_iter().map(|c| c.name).collect())
        .unwrap_or_default()
}

fn note(src: &str, table: &str, n: Option<&str>) -> String {
    let out = set_table_note(src, table, n).unwrap().apply(src);
    clean(&out);
    out
}

// ---------- table_range ----------

#[test]
fn range_covers_block_only() {
    let src = "// c\nTable a {\n  id int\n}\n\nTable s.\"b x\" {\n  id int\n}\n";
    let r = table_range(src, "a").unwrap();
    assert_eq!(&src[r], "Table a {\n  id int\n}");
    let r = table_range(src, "s.b x").unwrap();
    assert_eq!(&src[r], "Table s.\"b x\" {\n  id int\n}");
    assert_eq!(table_range(src, "zz"), None);
}

// ---------- set_table_note ----------

#[test]
fn note_inserted_as_last_body_line_with_column_indent() {
    let src = "// topo\nTable t {\n    id int // pk\n    indexes {\n      id\n    }\n}\n";
    let out = note(src, "t", Some("Clientes"));
    assert_eq!(
        out,
        "// topo\nTable t {\n    id int // pk\n    indexes {\n      id\n    }\n    Note: 'Clientes'\n}\n"
    );
    assert_eq!(note_of(&out, "t").as_deref(), Some("Clientes"));
}

#[test]
fn note_body_replaced_in_place_and_removed_with_line() {
    let src = "Table t {\n  id int\n  Note: 'old' // c\n  name text\n}\n";
    let out = note(src, "t", Some("new"));
    assert_eq!(
        out,
        "Table t {\n  id int\n  Note: 'new' // c\n  name text\n}\n"
    );
    let gone = note(&out, "t", None);
    assert_eq!(gone, "Table t {\n  id int\n  name text\n}\n");
    assert_eq!(note(src, "t", Some("")), gone);
}

#[test]
fn note_block_form_replaced_in_place() {
    let src = "Table t {\n  id int\n  Note {\n    'old'\n  }\n}\n";
    let out = note(src, "t", Some("new"));
    assert_eq!(out, "Table t {\n  id int\n  Note {\n    'new'\n  }\n}\n");
    assert_eq!(note(src, "t", None), "Table t {\n  id int\n}\n");
}

#[test]
fn note_header_setting_kept_in_header() {
    let src = "Table t [headercolor: #fff, note: 'old'] {\n  id int\n}\n";
    let out = note(src, "t", Some("new"));
    assert_eq!(
        out,
        "Table t [headercolor: #fff, note: 'new'] {\n  id int\n}\n"
    );
    assert_eq!(
        note(src, "t", None),
        "Table t [headercolor: #fff] {\n  id int\n}\n"
    );
    let only = "Table t [note: 'x'] {\n  id int\n}\n";
    assert_eq!(note(only, "t", None), "Table t {\n  id int\n}\n");
}

#[test]
fn note_with_quote_or_newline_uses_triple_quotes() {
    let src = "Table t {\n  id int\n}\n";
    let out = note(src, "t", Some("it's\nmulti"));
    assert!(out.contains("  Note: '''it's\nmulti'''\n}"), "{out}");
    assert_eq!(note_of(&out, "t").as_deref(), Some("it's\nmulti"));
}

#[test]
fn note_qualified_quoted_and_crlf() {
    let src = "Table s.\"my t\" {\r\n  id int\r\n}\r\n";
    let out = note(src, "s.my t", Some("x"));
    assert_eq!(
        out,
        "Table s.\"my t\" {\r\n  id int\r\n  Note: 'x'\r\n}\r\n"
    );
    assert_eq!(note(&out, "s.my t", None), src);
}

#[test]
fn note_on_empty_and_single_line_table() {
    assert_eq!(
        note("Table t {\n}\n", "t", Some("x")),
        "Table t {\n  Note: 'x'\n}\n"
    );
    assert_eq!(
        note("Table t {}\n", "t", Some("x")),
        "Table t {\n  Note: 'x'\n}\n"
    );
}

#[test]
fn note_removal_without_note_is_noop() {
    let src = "Table t {\n  id int\n}\n";
    let p = set_table_note(src, "t", None).unwrap();
    assert_eq!(p.apply(src), src);
    assert!(p.new_text.is_empty() && p.range.is_empty());
}

#[test]
fn note_column_named_note_is_not_a_note() {
    let src = "Table t {\n  note text\n}\n";
    let out = note(src, "t", Some("x"));
    assert_eq!(out, "Table t {\n  note text\n  Note: 'x'\n}\n");
}

#[test]
fn note_unknown_table() {
    assert_eq!(
        set_table_note("Table t {}", "x", Some("a")),
        Err(EditError::TableNotFound("x".into()))
    );
}

// ---------- move_column ----------

fn mv(src: &str, table: &str, col: &str, d: isize) -> String {
    let out = move_column(src, table, col, d).unwrap().apply(src);
    clean(&out);
    out
}

#[test]
fn move_down_and_up_carries_comments() {
    let src = "Table t {\n  // a doc\n  a int // ea\n  b int\n  c int\n}\n";
    let out = mv(src, "t", "a", 1);
    assert_eq!(
        out,
        "Table t {\n  b int\n  // a doc\n  a int // ea\n  c int\n}\n"
    );
    assert_eq!(mv(&out, "t", "a", -1), src);
    assert_eq!(
        mv(src, "t", "c", -2),
        "Table t {\n  c int\n  // a doc\n  a int // ea\n  b int\n}\n"
    );
}

#[test]
fn move_out_of_bounds_is_noop() {
    let src = "Table t {\n  a int\n  b int\n}\n";
    for (c, d) in [("a", -1), ("b", 1), ("a", 5), ("a", 0)] {
        let p = move_column(src, "t", c, d).unwrap();
        assert!(p.new_text.is_empty() && p.range.is_empty(), "{c} {d}");
    }
    let p = move_column(src, "t", "zz", 1).unwrap();
    assert!(p.new_text.is_empty() && p.range.is_empty());
}

#[test]
fn move_never_crosses_note_or_indexes() {
    let src = "Table t {\n  a int\n  Note: 'n'\n  b int\n  indexes {\n    a\n  }\n  c int\n}\n";
    for (c, d) in [("a", 1), ("b", -1), ("b", 1), ("c", -1)] {
        assert_eq!(mv(src, "t", c, d), src, "{c} {d}");
    }
}

#[test]
fn move_keeps_blank_lines_in_place_qualified_and_crlf() {
    let src = "Table s.\"t x\" {\r\n  a int\r\n\r\n  b int\r\n}\r\n";
    let out = mv(src, "s.t x", "b", -1);
    assert_eq!(out, "Table s.\"t x\" {\r\n  b int\r\n\r\n  a int\r\n}\r\n");
    assert_eq!(cols(&out, "t x"), ["b", "a"]);
}

#[test]
fn move_unknown_table() {
    assert_eq!(
        move_column("Table t {}", "x", "a", 1),
        Err(EditError::TableNotFound("x".into()))
    );
}

// ---------- duplicate_table ----------

fn dup(src: &str, table: &str) -> (String, String) {
    let (p, name) = duplicate_table(src, table).unwrap();
    let out = p.apply(src);
    clean(&out);
    (out, name)
}

#[test]
fn duplicate_strips_inline_refs_and_keeps_the_rest() {
    let src = "// c\nTable orders [headercolor: #fff] {\n  id int [pk] // k\n  user_id int [ref: > users.id]\n  total int [not null, ref: > x.id, default: 0, note: 'n']\n  indexes {\n    user_id\n  }\n  Note: 'o'\n}\n\nTable users {\n  id int [pk]\n}\n\nTable x {\n  id int [pk]\n}\n\nRef: orders.id - users.id\n\nTableGroup g {\n  orders\n}\n";
    let (out, name) = dup(src, "orders");
    assert_eq!(name, "orders_copy");
    let copy = "Table orders_copy [headercolor: #fff] {\n  id int [pk] // k\n  user_id int\n  total int [not null, default: 0, note: 'n']\n  indexes {\n    user_id\n  }\n  Note: 'o'\n}";
    assert!(
        out.contains(&format!("  Note: 'o'\n}}\n\n{copy}\n\nTable users")),
        "{out}"
    );
    let s = analyze(&out);
    assert_eq!(s.refs.len(), analyze(src).refs.len());
    let c = s.tables.iter().find(|t| t.name == "orders_copy").unwrap();
    assert_eq!(c.indexes.len(), 1);
    assert_eq!(c.note.as_deref(), Some("o"));
    assert!(out.ends_with("TableGroup g {\n  orders\n}\n"));
}

#[test]
fn duplicate_twice_generates_unique_names() {
    let src = "Table orders {\n  id int\n}\n";
    let (once, _) = dup(src, "orders");
    let (twice, name) = dup(&once, "orders");
    assert_eq!(name, "orders_copy_2");
    assert_eq!(cols(&twice, "orders_copy_2"), ["id"]);
}

#[test]
fn duplicate_qualified_quoted_alias_and_crlf() {
    let src = "Table s.\"my t\" as M {\r\n  id int\r\n}\r\n";
    let (out, name) = dup(src, "s.my t");
    assert_eq!(name, "s.my t_copy");
    assert_eq!(
        out,
        "Table s.\"my t\" as M {\r\n  id int\r\n}\r\n\r\nTable s.\"my t_copy\" {\r\n  id int\r\n}\r\n"
    );
    assert!(table_range(&out, &name).is_some());
}

#[test]
fn duplicate_unknown_table() {
    assert_eq!(
        duplicate_table("Table t {}", "x"),
        Err(EditError::TableNotFound("x".into()))
    );
}
