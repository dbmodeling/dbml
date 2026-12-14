//! Edições do inspector: células de `Records`, propriedades customizadas e coluna nova (issue #193).

use dbml_analysis::{Severity, analyze, lint, query_records};
use dbml_edit::{
    PropertyTarget, add_column_preset_text, add_column_text, add_custom_property, property_literal,
    rename_custom_property, set_custom_property, update_record_cell,
};

fn assert_valid(text: &str) {
    let errors: Vec<_> = lint(text)
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| d.message)
        .collect();
    assert!(errors.is_empty(), "{errors:?}\n{text}");
}

const RECORDS: &str = "Enum Status {\n  active\n}\n\nTable t {\n  id int [pk]\n  name varchar\n  st Status\n}\n\nrecords t(id, name, st) {\n  1, 'Ana', Status.active // c\n  2, ,\n}\n";

#[test]
fn record_cell_accepts_plain_text_and_literals() {
    for (row, col, input, expected) in [
        (0, 1, "O'Brien", "  1, 'O\\'Brien', Status.active // c\n"),
        (0, 1, "a, b", "  1, 'a, b', Status.active // c\n"),
        (0, 1, "007", "  1, '007', Status.active // c\n"),
        (0, 1, "'x'", "  1, 'x', Status.active // c\n"),
        (0, 1, "", "  1, null, Status.active // c\n"),
        (
            0,
            1,
            "joao.silva",
            "  1, 'joao.silva', Status.active // c\n",
        ),
        (0, 0, "-3", "  -3, 'Ana', Status.active // c\n"),
        (0, 0, "`now()`", "  `now()`, 'Ana', Status.active // c\n"),
        (0, 2, "active", "  1, 'Ana', 'active' // c\n"),
        (1, 1, "Bia", "  2, 'Bia',\n"),
        (1, 2, "Status.active", "  2, , Status.active\n"),
    ] {
        let out = update_record_cell(RECORDS, "t", row, col, input).expect("cell");
        assert!(out.contains(expected), "{input:?} → {out}");
        assert_valid(&out);
    }
    assert_eq!(update_record_cell(RECORDS, "t", 9, 0, "1"), None);
    assert_eq!(update_record_cell(RECORDS, "t", 0, 9, "1"), None);
}

#[test]
fn records_page_exposes_exact_literals() {
    let page = query_records(RECORDS, "t", 0, 10).expect("page");
    assert_eq!(page.literals[0], ["1", "'Ana'", "Status.active"]);
    assert_eq!(page.literals[1], ["2", "", ""]);
}

#[test]
fn new_column_keeps_implicit_nested_records_valid() {
    let src = "Table t {\n  id int [pk]\n\n  records {\n    1\n    2 // c\n  }\n}\n";
    let out = add_column_text(src, "t", "a", "int").expect("add");
    assert_valid(&out);
    assert!(out.contains("    1, null\n    2, null // c\n"), "{out}");
    let preset =
        add_column_preset_text(src, "t", dbml_edit::ColumnPreset::Timestamps).expect("preset");
    assert_valid(&preset);
    assert!(preset.contains("    1, null, null\n"), "{preset}");
}

#[test]
fn property_literal_quotes_only_when_needed() {
    for (input, expected) in [
        ("42", "42"),
        ("true", "true"),
        ("#3498DB", "#3498DB"),
        ("'ok'", "'ok'"),
        ("time pagamentos", "'time pagamentos'"),
        ("d'água", "'d\\'água'"),
        ("", "''"),
    ] {
        assert_eq!(property_literal(input), expected, "{input:?}");
    }
}

const PROPS: &str = "Table t [note: 'a,b, owner: z', owner: 'x', sla: 1] {\n  id int [pk]\n  email varchar\n}\n\nTableGroup g {\n  t\n}\n\nMetadata Table t {\n  owner: 'y'\n}\n";

#[test]
fn editing_a_property_preserves_the_other_settings() {
    let t = PropertyTarget::Table("t");
    let set = set_custom_property(PROPS, t, "sla", Some("2")).expect("set");
    assert!(
        set.contains("[note: 'a,b, owner: z', owner: 'x', sla: 2]"),
        "{set}"
    );
    let removed = set_custom_property(PROPS, t, "sla", None).expect("remove");
    assert!(
        removed.contains("[note: 'a,b, owner: z', owner: 'x'] {"),
        "{removed}"
    );
    let added = set_custom_property(PROPS, t, "minha chave", Some("1")).expect("add");
    assert_valid(&added);
    assert_eq!(
        analyze(&added).table("t").unwrap().properties["minha chave"].value,
        "1"
    );
}

#[test]
fn removing_a_property_clears_metadata_and_inline() {
    let out = set_custom_property(PROPS, PropertyTarget::Table("t"), "owner", None).expect("rm");
    assert_valid(&out);
    assert!(
        !analyze(&out)
            .table("t")
            .unwrap()
            .properties
            .contains_key("owner"),
        "{out}"
    );
    assert!(!out.contains("Metadata"), "{out}");
}

#[test]
fn renaming_a_property_changes_every_definition() {
    let t = PropertyTarget::Table("t");
    let out = rename_custom_property(PROPS, t, "owner", "dono").expect("rename");
    assert_valid(&out);
    let schema = analyze(&out);
    let props = &schema.table("t").unwrap().properties;
    assert_eq!(props["dono"].value, "y");
    assert!(!props.contains_key("owner"), "{out}");
    for bad in ["", "note", "sla"] {
        assert_eq!(
            rename_custom_property(PROPS, t, "owner", bad),
            None,
            "{bad}"
        );
    }
}

#[test]
fn column_and_group_properties() {
    let col = PropertyTarget::Column {
        table: "t",
        column: "email",
    };
    let out = set_custom_property(PROPS, col, "pii", Some("true")).expect("column");
    assert!(out.contains("  email varchar [pii: true]\n"), "{out}");
    assert_eq!(
        set_custom_property(&out, col, "pii", None).as_deref(),
        Some(PROPS)
    );
    let grouped =
        set_custom_property(PROPS, PropertyTarget::Group("g"), "team", Some("'a'")).expect("group");
    assert_valid(&grouped);
    assert!(grouped.contains("TableGroup g [team: 'a'] {"), "{grouped}");
}

#[test]
fn new_property_never_overwrites_an_existing_one() {
    let t = PropertyTarget::Table("t");
    let src = "Table t [owner: 'x', prop_3: 1] {\n  id int [pk]\n}\n";
    let one = add_custom_property(src, t).expect("one");
    let two = add_custom_property(&one, t).expect("two");
    assert!(
        two.contains("[owner: 'x', prop_3: 1, prop_2: 'value', prop_4: 'value']"),
        "{two}"
    );
}
