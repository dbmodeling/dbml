use dbml_edit::{
    PropertyTarget, add_record_row, delete_inherited_column, delete_record_row, rename_column,
    set_column_flag, set_column_type, set_custom_property, update_record_row,
};

#[test]
fn rename_inherited_column_updates_partial_and_all_referencing_tables() {
    let src = r"TablePartial timestamps {
  created_at timestamp
  updated_at timestamp
}

Table users {
  id int [pk]
  ~timestamps
}

Table posts {
  id int [pk]
  ~timestamps
}

Ref: users.created_at > posts.created_at
";
    let out = rename_column(src, "users", "created_at", "inserted_at").expect("rename");
    assert!(out.contains("inserted_at timestamp"), "{out}");
    assert!(!out.contains("created_at"), "{out}");
    assert!(
        out.contains("Ref: users.inserted_at > posts.inserted_at"),
        "{out}"
    );
}

#[test]
fn edit_type_and_flag_on_inherited_column_modifies_partial() {
    let src =
        "TablePartial ts {\n  created_at timestamp\n}\nTable users {\n  id int [pk]\n  ~ts\n}\n";
    let t = set_column_type(src, "users", "created_at", "timestamptz").expect("type");
    assert!(t.contains("created_at timestamptz"), "{t}");
    let f = set_column_flag(&t, "users", "created_at", "not null", true).expect("flag");
    assert!(f.contains("created_at timestamptz [not null]"), "{f}");
}

#[test]
fn delete_inherited_column_supports_both_partial_and_local_override() {
    let src = "TablePartial ts {\n  created_at timestamp\n  updated_at timestamp\n}\nTable users {\n  id int [pk]\n  ~ts\n}\nTable posts {\n  id int [pk]\n  ~ts\n}\n";

    // Option 1: remove from partial (affects all tables)
    let from_partial = delete_inherited_column(src, "users", "created_at", true).expect("del");
    assert!(!from_partial.contains("created_at"), "{from_partial}");
    assert!(from_partial.contains("~ts"), "{from_partial}");

    // Option 2: local override in users only (partial and posts keep created_at)
    let local_only = delete_inherited_column(src, "users", "created_at", false).expect("local");
    assert!(
        local_only.contains("TablePartial ts {\n  created_at timestamp"),
        "{local_only}"
    );
    assert!(
        local_only.contains("Table users {\n  id int [pk]\n  updated_at timestamp\n}"),
        "{local_only}"
    );
    assert!(
        local_only.contains("Table posts {\n  id int [pk]\n  ~ts\n}"),
        "{local_only}"
    );
}

#[test]
fn records_add_update_delete_rows_with_minimal_patches() {
    let src = "Table users {\n  id int [pk]\n  name varchar\n}\n";
    let added1 = add_record_row(src, "users", &["id", "name"], &["1", "'Alice'"]).expect("add1");
    assert!(
        added1.contains("records users(id, name) {\n  1, 'Alice'\n}"),
        "{added1}"
    );
    let added2 = add_record_row(&added1, "users", &["id", "name"], &["2", "'Bob'"]).expect("add2");
    assert!(added2.contains("  1, 'Alice'\n  2, 'Bob'\n}"), "{added2}");
    let updated = update_record_row(&added2, "users", 1, &["2", "'Robert'"]).expect("update");
    assert!(updated.contains("  2, 'Robert'\n"), "{updated}");
    let deleted = delete_record_row(&updated, "users", 0).expect("delete");
    assert!(!deleted.contains("'Alice'"), "{deleted}");
    assert!(deleted.contains("'Robert'"), "{deleted}");
}

#[test]
fn custom_properties_edit_inline_and_metadata_in_place() {
    let src = "Table users {\n  id int [pk]\n  email varchar\n}\n\nMetadata Table users {\n  owner: 'old'\n}\n";
    // Inline add on column
    let c1 = set_custom_property(
        src,
        PropertyTarget::Column {
            table: "users",
            column: "email",
        },
        "pii",
        Some("true"),
    )
    .expect("add col prop");
    assert!(c1.contains("email varchar [pii: true]"), "{c1}");

    // Existing key in Metadata Table is updated in place without moving to inline
    let c2 = set_custom_property(&c1, PropertyTarget::Table("users"), "owner", Some("'new'"))
        .expect("update metadata");
    assert!(
        c2.contains("Metadata Table users {\n  owner: 'new'\n}"),
        "{c2}"
    );
    assert!(!c2.contains("Table users [owner"), "{c2}");

    // Removing inline prop cleans empty brackets
    let c3 = set_custom_property(
        &c2,
        PropertyTarget::Column {
            table: "users",
            column: "email",
        },
        "pii",
        None,
    )
    .expect("remove col prop");
    assert!(c3.contains("email varchar\n"), "{c3}");
}
