use super::lint;
use super::refs::detect_fk_cycles;
use std::collections::{BTreeMap, BTreeSet};

fn msgs(src: &str) -> Vec<String> {
    lint(src).into_iter().map(|d| d.message).collect()
}

/// Linha (base 1) onde o diagnóstico começa.
fn line_of(src: &str, d: &super::Diagnostic) -> usize {
    src[..d.range.start].matches('\n').count() + 1
}

/// Único diagnóstico cuja mensagem contém `needle`.
fn find_diag(src: &str, needle: &str) -> super::Diagnostic {
    let all = lint(src);
    let hits: Vec<_> = all.iter().filter(|d| d.message.contains(needle)).collect();
    assert_eq!(hits.len(), 1, "esperava 1 diagnóstico `{needle}`: {all:?}");
    hits[0].clone()
}

#[test]
fn clean_schema_has_only_infos() {
    let src = "Table a {\n  id int [pk]\n}\nTable b {\n  id int [pk]\n  a_id int [ref: > a.id]\n}\nRef: b.a_id > a.id\n";
    assert!(lint(src).is_empty(), "{:?}", lint(src));
}

#[test]
fn unknown_ref_targets() {
    let m = msgs("Table a {\n  id int [pk]\n}\nRef: a.id > x.id\nRef: a.nope > a.id\n");
    assert!(m.contains(&"Table `x` does not exist".to_string()), "{m:?}");
    assert!(
        m.contains(&"Column `nope` does not exist in `a`".to_string()),
        "{m:?}"
    );
}

#[test]
fn structural_errors() {
    let m = msgs("Table a {\n  id\n  id int [pk\n");
    assert!(m.iter().any(|s| s.contains("was not closed")), "{m:?}");
    assert!(m.iter().any(|s| s.contains("has no type")), "{m:?}");
    assert!(m.iter().any(|s| s.contains("Duplicate")), "{m:?}");
    assert!(m.iter().any(|s| s.contains("Missing `]`")), "{m:?}");
}

#[test]
fn stray_text_and_missing_pk() {
    let m = msgs("blah\nEnum status {\n}\nTable a {\n  x int\n}\n");
    assert!(
        m.iter()
            .any(|s| s.contains("Unrecognized construct: `blah`")),
        "{m:?}"
    );
    assert!(!m.iter().any(|s| s.contains("`Enum`")), "{m:?}");
    assert!(m.iter().any(|s| s.contains("has no primary key")), "{m:?}");
}

#[test]
fn ranges_point_at_tokens() {
    let src = "Ref: a.id > x.id\n";
    let d = lint(src);
    let r = d.iter().find(|d| d.message.contains("`a`")).unwrap();
    assert_eq!(&src[r.range.clone()], "a");
}

#[test]
fn quoted_array_types_are_known_even_with_settings() {
    let src = "Table c {\n  id int [pk]\n  ids \"text[]\" [not null]\n  vs \"varchar(255)[]\"\n  ns \"int[][]\"\n}\n";
    let m = msgs(src);
    assert!(m.is_empty(), "{m:?}");
    let bad = msgs("Table c {\n  id int [pk]\n  x \"textt[]\"\n}\n");
    assert!(bad.iter().any(|s| s.contains("Unknown type")), "{bad:?}");
}

#[test]
fn detects_unknown_column_types_and_suggests_fix() {
    let src = "Table users {\n  id int [pk]\n  created_at timestam}\n";
    let m = msgs(src);
    assert!(
        m.iter()
            .any(|s| s.contains("Unknown type `timestam`") && s.contains("`timestamp`")),
        "Should report error on timestam and suggest timestamp: {m:?}"
    );
}

#[test]
fn detects_malformed_type_params_and_settings() {
    let src =
        "Table users {\n  id int [pk, null]\n  email varchar() [uniq]\n  bio text [default:]\n}\n";
    let m = msgs(src);
    assert!(
        m.iter().any(|s| s.contains("Conflicting constraints")),
        "{m:?}"
    );
    assert!(
        m.iter().any(|s| s.contains("Empty type parameters")),
        "{m:?}"
    );
    assert!(
        m.iter().any(|s| s.contains("Unknown setting `uniq`")),
        "{m:?}"
    );
    assert!(m.iter().any(|s| s.contains("requires a value")), "{m:?}");
}

#[test]
fn fk_cycle_detection_survives_20000_table_chain_on_small_stack() {
    let out = std::thread::Builder::new()
        .stack_size(128 * 1024)
        .spawn(|| {
            let n = 20_000;
            let name = |i: usize| format!("t{i:05}");
            let mut graph: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
            let mut anchors = BTreeMap::new();
            for i in 0..n {
                let to = (i + 1) % n; // a última tabela fecha o ciclo
                graph.entry(name(i)).or_default().insert(name(to));
                anchors.insert((name(i), name(to)), 0..1);
            }
            let mut out = Vec::new();
            detect_fk_cycles(&graph, &anchors, &mut out);
            out
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(out.len(), 1, "um único ciclo de 20000 tabelas");
}

#[test]
fn raw_default_and_check_with_statement_terminator_warn() {
    let src = "Table t {\n  a int [default: `1; DROP TABLE t`]\n  b int [check: `b > 0; --`]\n  c text [default: `'a;b'`]\n  d int [default: `now()`]\n}\n";
    let m = msgs(src);
    let hits = m
        .iter()
        .filter(|s| s.contains("statement terminator"))
        .count();
    assert_eq!(hits, 2, "{m:?}");
}

#[test]
fn detects_ref_type_mismatch_and_self_ref() {
    let src = "Table a {\n  id int [pk]\n}\nTable b {\n  id int [pk]\n  a_id text\n}\nRef: b.a_id > a.id\nRef: a.id > a.id\n";
    let m = msgs(src);
    assert!(m.iter().any(|s| s.contains("types differ")), "{m:?}");
    assert!(m.iter().any(|s| s.contains("reference itself")), "{m:?}");
}

#[test]
fn valid_type_parameters_produce_no_diagnostics() {
    let valid = "Table t {\n  id int [pk]\n  price decimal(10, 2)\n  code varchar(32)\n}\n";
    assert!(lint(valid).is_empty(), "{:?}", lint(valid));
}

#[test]
fn decimal_precision_over_65_warns_with_comma_hint() {
    let m = msgs("Table t {\n  id int [pk]\n  a decimal(102)\n}\n");
    assert!(
        m.iter()
            .any(|s| s.contains("exceeds SQL maximum (65)") && s.contains("comma")),
        "{m:?}"
    );
}

#[test]
fn decimal_scale_exceeding_precision_errors() {
    let m = msgs("Table t {\n  id int [pk]\n  b decimal(5, 10)\n}\n");
    assert!(
        m.iter()
            .any(|s| s.contains("Scale (10) cannot exceed precision (5)")),
        "{m:?}"
    );
}

#[test]
fn zero_precision_or_length_and_extra_varchar_params_diagnose() {
    let m =
        msgs("Table t {\n  id int [pk]\n  c decimal(0)\n  d varchar(0)\n  e varchar(10, 2)\n}\n");
    assert!(
        m.iter()
            .any(|s| s.contains("Precision for `decimal`") && s.contains("greater than 0")),
        "{m:?}"
    );
    assert!(
        m.iter()
            .any(|s| s.contains("Length for `varchar`") && s.contains("greater than 0")),
        "{m:?}"
    );
    assert!(
        m.iter()
            .any(|s| s.contains("accepts only 1 length parameter")),
        "{m:?}"
    );
}

#[test]
fn ref_to_non_unique_column_warns() {
    let non_unique = "Table a {\n  id int [pk]\n  slug varchar(64)\n}\nTable b {\n  id int [pk]\n  a_slug varchar(64) [ref: > a.slug]\n}\n";
    let m = msgs(non_unique);
    assert!(
        m.iter()
            .any(|s| s.contains("Referenced column `a.slug` is neither `pk` nor `unique`")),
        "{m:?}"
    );
}

#[test]
fn ref_to_unique_index_column_is_clean() {
    let via_index = "Table a {\n  id int [pk]\n  slug varchar(64)\n  indexes {\n    slug [unique]\n  }\n}\nTable b {\n  id int [pk]\n  a_slug varchar(64) [ref: > a.slug]\n}\n";
    assert!(lint(via_index).is_empty(), "{:?}", lint(via_index));
}

#[test]
fn fk_cycle_across_tables_warns() {
    let cycle = "Table a {\n  id int [pk]\n  b_id int [ref: > b.id]\n}\nTable b {\n  id int [pk]\n  c_id int [ref: > c.id]\n}\nTable c {\n  id int [pk]\n  a_id int [ref: > a.id]\n}\n";
    let m = msgs(cycle);
    assert!(
        m.iter()
            .any(|s| s.contains("Circular foreign key dependency detected:")),
        "{m:?}"
    );
}

#[test]
fn acyclic_diamond_fks_have_no_warnings() {
    let acyclic = "Table root {\n  id int [pk]\n}\nTable left {\n  id int [pk]\n  root_id int [ref: > root.id]\n}\nTable right {\n  id int [pk]\n  root_id int [ref: > root.id]\n}\nTable leaf {\n  id int [pk]\n  left_id int [ref: > left.id]\n  right_id int [ref: > right.id]\n}\n";
    assert!(lint(acyclic).is_empty(), "{:?}", lint(acyclic));
}

#[test]
fn self_ref_not_null_without_default_warns_without_cycle_warning() {
    let bad =
        "Table categories {\n  id int [pk]\n  parent_id int [not null, ref: > categories.id]\n}\n";
    let m = msgs(bad);
    assert!(
        m.iter()
            .any(|s| s.contains("Self-referencing FK `categories.parent_id`")
                && s.contains("not null")),
        "{m:?}"
    );
    assert!(
        !m.iter().any(|s| s.contains("Circular foreign key")),
        "{m:?}"
    );
}

#[test]
fn self_ref_nullable_or_with_default_is_clean() {
    let ok_nullable =
        "Table categories {\n  id int [pk]\n  parent_id int [ref: > categories.id]\n}\n";
    assert!(lint(ok_nullable).is_empty(), "{:?}", lint(ok_nullable));

    let ok_default = "Table categories {\n  id int [pk]\n  parent_id int [not null, default: 0, ref: > categories.id]\n}\n";
    assert!(lint(ok_default).is_empty(), "{:?}", lint(ok_default));
}

#[test]
fn lint_accepts_valid_and_rejects_invalid_referential_action() {
    let valid = "Table users {\n  id int [pk]\n}\nTable posts {\n  id int [pk]\n  user_id int [ref: > users.id, delete: cascade, update: set null]\n}\n";
    assert!(lint(valid).is_empty(), "{:?}", lint(valid));

    let invalid = "Table users {\n  id int [pk]\n}\nTable posts {\n  id int [pk]\n  user_id int [ref: > users.id, delete: explode]\n}\n";
    let m = msgs(invalid);
    assert!(
        m.iter()
            .any(|s| s.contains("Invalid referential action `explode`")),
        "{m:?}"
    );
}

#[test]
fn lint_supports_multiple_schemas_same_table_name_and_cross_schema_refs() {
    let src = "\
Table auth.users {
  id int [pk]
}
Table billing.users {
  id int [pk]
  auth_id int [ref: > auth.users.id]
}
Table billing.invoices {
  id int [pk]
  user_id int
}
Ref: billing.invoices.user_id > auth.users.id
TableGroup core {
  auth.users
  billing.invoices
}
";
    assert!(lint(src).is_empty(), "{:?}", lint(src));
}

#[test]
fn enum_default_must_be_a_declared_value() {
    let src = "Enum st {\n  a\n  b\n}\nTable t {\n  id int [pk]\n  s st [default: 'zz']\n}\n";
    let d = find_diag(src, "is not a value of enum");
    assert_eq!(
        d.message,
        "Default `zz` is not a value of enum `st` (expected: a, b)"
    );
    assert_eq!(d.severity, super::Severity::Error);
    assert_eq!(line_of(src, &d), 7);
    assert_eq!(&src[d.range.clone()], "'zz'");
}

#[test]
fn enum_default_with_valid_value_or_non_enum_column_is_clean() {
    let ok = "Enum st {\n  a\n  b\n}\nTable t {\n  id int [pk]\n  s st [default: 'a']\n  n varchar [default: 'zz']\n}\n";
    assert!(lint(ok).is_empty(), "{:?}", lint(ok));
}

#[test]
fn fk_between_type_families_warns_with_both_types() {
    let src =
        "Table a {\n  id uuid [pk]\n}\nTable b {\n  id int [pk]\n  a_id int [ref: > a.id]\n}\n";
    let d = find_diag(src, "types differ");
    assert_eq!(
        d.message,
        "FK `b.a_id` (int) references `a.id` (uuid): types differ"
    );
    assert_eq!(d.severity, super::Severity::Warning);
    assert_eq!(line_of(src, &d), 6);

    let text = "Table a {\n  id int [pk]\n}\nTable b {\n  id int [pk]\n  a_id varchar(10) [ref: > a.id]\n}\n";
    assert_eq!(
        find_diag(text, "types differ").message,
        "FK `b.a_id` (varchar) references `a.id` (int): types differ"
    );
}

#[test]
fn fk_between_top_level_ref_warns_once_and_follows_direction() {
    let src = "Table a {\n  id uuid [pk]\n}\nTable b {\n  id int [pk]\n  a_id int\n}\nRef: a.id < b.a_id\n";
    let d = find_diag(src, "types differ");
    assert_eq!(
        d.message,
        "FK `b.a_id` (int) references `a.id` (uuid): types differ"
    );
}

#[test]
fn fk_same_family_with_different_size_is_clean() {
    let src = "Table a {\n  id bigint [pk]\n}\nTable b {\n  id int [pk]\n  a_id int [ref: > a.id]\n}\nTable c {\n  id varchar(10) [pk]\n}\nTable d {\n  id int [pk]\n  c_id text [ref: > c.id]\n}\n";
    assert!(lint(src).is_empty(), "{:?}", lint(src));
}

#[test]
fn unclosed_string_points_at_the_quote_not_the_bracket() {
    let src = "Table a {\n  id int [pk, note: 'abc]\n  name varchar\n}\n";
    let m = msgs(src);
    assert!(!m.iter().any(|s| s.contains("Missing `]`")), "{m:?}");
    let d = find_diag(src, "Unclosed string");
    assert_eq!(d.message, "Unclosed string starting here");
    assert_eq!(d.severity, super::Severity::Error);
    assert_eq!(line_of(src, &d), 2);
    assert_eq!(&src[d.range.clone()], "'");
}

#[test]
fn closed_strings_with_brackets_inside_are_fine() {
    let src = "Table a {\n  id int [pk, note: 'a]b']\n  n int [note: 'it\\'s']\n}\n";
    let m = msgs(src);
    assert!(!m.iter().any(|s| s.contains("Unclosed")), "{m:?}");
}

#[test]
fn misspelled_top_level_keyword_gets_one_suggestion() {
    let src = "Tabel users {\n  id int [pk]\n}\n";
    let all = lint(src);
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(
        all[0].message,
        "Unknown keyword `Tabel`. Did you mean `Table`?"
    );
    assert_eq!(all[0].severity, super::Severity::Warning);
    assert_eq!(line_of(src, &all[0]), 1);
    assert_eq!(&src[all[0].range.clone()], "Tabel");
}

#[test]
fn misspelled_keyword_suggests_closest_and_resumes_after_block() {
    let src = "Enm st {\n  a\n}\nTableGrop g {\n  t\n}\nblah\nTable t {\n  id int [pk]\n}\n";
    let m = msgs(src);
    assert!(
        m.contains(&"Unknown keyword `Enm`. Did you mean `Enum`?".to_string()),
        "{m:?}"
    );
    assert!(
        m.contains(&"Unknown keyword `TableGrop`. Did you mean `TableGroup`?".to_string()),
        "{m:?}"
    );
    assert!(
        m.contains(&"Unrecognized construct: `blah`".to_string()),
        "{m:?}"
    );
    assert_eq!(m.len(), 3, "{m:?}");
}

#[test]
fn far_word_keeps_generic_unrecognized_warning() {
    let m = msgs("Tablezzzzz users {\n}\n");
    assert!(
        m.iter().any(|s| s.starts_with("Unrecognized construct")),
        "{m:?}"
    );
}

#[test]
fn max_is_a_valid_size_for_variable_length_types() {
    let src =
        "Table t {\n  id int [pk]\n  a varchar(MAX)\n  b nvarchar(max)\n  c varbinary(Max)\n}\n";
    assert!(lint(src).is_empty(), "{:?}", lint(src));
}

#[test]
fn max_is_rejected_for_other_types_and_other_words() {
    let m = msgs("Table t {\n  id int [pk]\n  a int(max)\n  b varchar(big)\n}\n");
    assert_eq!(
        m.iter()
            .filter(|s| s.contains("Invalid size/precision"))
            .count(),
        2,
        "{m:?}"
    );
}

#[test]
fn uniqueidentifier_is_known_and_matches_uuid_fk_family() {
    let src = "\
Table users {
  id uuid [pk]
}
Table orders {
  id uniqueidentifier [pk]
  user_id uniqueidentifier [ref: > users.id]
}
";
    assert!(lint(src).is_empty(), "{:?}", lint(src));
}
