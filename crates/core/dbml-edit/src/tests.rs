
use super::*;

fn add(src: &str, table: &str) -> String {
    let cmd = Command::AddColumn {
        table: table.into(),
        name: "email".into(),
        ty: "varchar".into(),
    };
    edit(src, &cmd).unwrap().apply(src)
}

#[test]
fn preserves_comments_and_formatting() {
    let src = "// topo\nTable users {\n    id int [pk] // chave\n    name text\n}\n\n// fim\n";
    insta::assert_snapshot!(add(src, "users"), @r"
        // topo
        Table users {
            id int [pk] // chave
            name text
            email varchar
        }

        // fim
        ");
}

#[test]
fn empty_table() {
    insta::assert_snapshot!(add("Table t {\n}\n", "t"), @r"
        Table t {
          email varchar
        }
        ");
}

#[test]
fn column_before_indexes_block_keeps_block() {
    let src = "Table t {\n  id int\n  indexes {\n    id\n  }\n}\n";
    let out = add(src, "t");
    assert!(out.contains("id int\n  email varchar\n  indexes {"));
}

fn preset(src: &str, table: &str, p: ColumnPreset) -> String {
    add_column_preset_text(src, table, p).unwrap()
}

#[test]
fn preset_uuid_pk_snapshot() {
    let src = "Table t {\n  name text\n}\n";
    insta::assert_snapshot!(preset(src, "t", ColumnPreset::UuidPk), @r"
        Table t {
          name text
          id uuid [pk, default: `gen_random_uuid()`]
        }
        ");
}

#[test]
fn preset_bigint_pk_snapshot() {
    let src = "Table t {\n  name text\n}\n";
    insta::assert_snapshot!(preset(src, "t", ColumnPreset::BigIntPk), @r"
        Table t {
          name text
          id bigserial [pk]
        }
        ");
}

#[test]
fn preset_timestamps_single_patch_keeps_indent() {
    let src = "Table t {\n    id int [pk]\n}\n";
    let cmd = Command::AddColumnPreset {
        table: "t".into(),
        preset: ColumnPreset::Timestamps,
    };
    let out = edit(src, &cmd).unwrap().apply(src);
    insta::assert_snapshot!(out, @r"
        Table t {
            id int [pk]
            created_at timestamp [not null, default: `now()`]
            updated_at timestamp [not null, default: `now()`]
        }
        ");
}

#[test]
fn preset_soft_delete_snapshot() {
    insta::assert_snapshot!(preset("Table t {\n  id int\n}\n", "t", ColumnPreset::SoftDelete), @r"
        Table t {
          id int
          deleted_at timestamp
        }
        ");
}

#[test]
fn preset_partial_inserts_only_missing() {
    let src = "Table t {\n  \"Created_At\" timestamp\n}\n";
    let out = preset(src, "t", ColumnPreset::Timestamps);
    assert_eq!(
        out.matches("created_at").count() + out.matches("Created_At").count(),
        1
    );
    assert!(out.contains("updated_at timestamp"));
}

#[test]
fn preset_all_present_is_noop() {
    let src = "Table t {\n  deleted_at timestamp\n}\n";
    assert_eq!(preset(src, "t", ColumnPreset::SoftDelete), src);
}

#[test]
fn preset_empty_table_and_indexes_block() {
    insta::assert_snapshot!(preset("Table t {\n}\n", "t", ColumnPreset::SoftDelete), @r"
        Table t {
          deleted_at timestamp
        }
        ");
    let src = "Table t {\n  a int\n  indexes {\n    a\n  }\n}\n";
    let out = preset(src, "t", ColumnPreset::SoftDelete);
    assert!(out.contains("a int\n  deleted_at timestamp\n  indexes {"));
}

#[test]
fn preset_tab_indent() {
    let out = preset("Table t {\n\ta int\n}\n", "t", ColumnPreset::SoftDelete);
    assert!(out.contains("\n\tdeleted_at timestamp"));
}

#[test]
fn preset_unknown_table() {
    assert_eq!(
        add_column_preset_text("Table t {}", "x", ColumnPreset::UuidPk),
        None
    );
}

#[test]
fn preset_ids_roundtrip() {
    for p in ColumnPreset::all() {
        assert_eq!(ColumnPreset::from_id(p.id()), Some(p));
    }
}

#[test]
fn unknown_table() {
    let cmd = Command::AddColumn {
        table: "x".into(),
        name: "a".into(),
        ty: "int".into(),
    };
    assert_eq!(
        edit("Table t {}", &cmd),
        Err(EditError::TableNotFound("x".into()))
    );
}

#[test]
fn create_junction_table_matches_pk_types_and_preserves_comments() {
    let src = "// schema header\nTable users {\n  id uuid [pk]\n  name text\n}\n\nTable roles {\n  role_id bigint [pk]\n  label varchar\n}\n";
    let cmd = Command::CreateJunctionTable {
        left_table: "users".into(),
        right_table: "roles".into(),
        junction_name: "user_roles".into(),
    };
    let patch = edit(src, &cmd).unwrap();
    let out = patch.apply(src);
    assert!(out.starts_with("// schema header\n"));
    assert!(out.contains("Table user_roles {\n  users_id uuid [not null]\n  roles_id bigint [not null]\n\n  indexes {\n    (users_id, roles_id) [pk]\n  }\n}"));
    assert!(out.contains("Ref: user_roles.users_id > users.id"));
    assert!(out.contains("Ref: user_roles.roles_id > roles.role_id"));
}

#[test]
fn create_junction_table_auto_suggests_unique_name_and_preserves_crlf() {
    let src = "Table users {\r\n  id int [pk]\r\n}\r\n\r\nTable roles {\r\n  id int [pk]\r\n}\r\n\r\nTable users_roles {\r\n  id int [pk]\r\n}\r\n";
    assert_eq!(
        suggest_junction_name(src, "users", "roles"),
        "users_roles_2"
    );
    let cmd = Command::CreateJunctionTable {
        left_table: "users".into(),
        right_table: "roles".into(),
        junction_name: String::new(),
    };
    let out = edit(src, &cmd).unwrap().apply(src);
    assert!(out.contains("Table users_roles_2 {\r\n"));
    assert!(!out.replace("\r\n", "").contains('\n'));
}

#[test]
fn create_junction_table_self_reference_disambiguates_fk_columns() {
    let src = "Table users {\n  id int [pk]\n}\n";
    let cmd = Command::CreateJunctionTable {
        left_table: "users".into(),
        right_table: "users".into(),
        junction_name: "user_links".into(),
    };
    let out = edit(src, &cmd).unwrap().apply(src);
    assert!(out.contains("users_id_1 int [not null]"));
    assert!(out.contains("users_id_2 int [not null]"));
    assert!(out.contains("(users_id_1, users_id_2) [pk]"));
}

#[test]
fn create_junction_table_errors_on_missing_table() {
    let src = "Table users {\n  id int [pk]\n}\n";
    let cmd = Command::CreateJunctionTable {
        left_table: "users".into(),
        right_table: "missing".into(),
        junction_name: "users_missing".into(),
    };
    assert_eq!(
        edit(src, &cmd),
        Err(EditError::TableNotFound("missing".into()))
    );
}

proptest::proptest! {
    #[test]
    fn patch_apply_never_panics_on_arbitrary_utf8_and_bounds(
        text in ".*",
        a in 0usize..=256,
        b in 0usize..=256,
        replacement in ".*",
    ) {
        let start = rowan::TextSize::try_from(a).unwrap_or(rowan::TextSize::from(0));
        let end = rowan::TextSize::try_from(b).unwrap_or(rowan::TextSize::from(0));
        let (lo, hi) = if start <= end { (start, end) } else { (end, start) };
        let patch = Patch {
            range: rowan::TextRange::new(lo, hi),
            new_text: replacement,
        };
        let _ = patch.apply(&text);
    }
}
