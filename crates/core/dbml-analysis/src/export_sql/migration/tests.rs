#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::analyze;

const ALL: [SqlDialect; 5] = [
    SqlDialect::Postgres,
    SqlDialect::Mysql,
    SqlDialect::Sqlite,
    SqlDialect::SqlServer,
    SqlDialect::Oracle,
];

const SERVERS: [SqlDialect; 4] = [
    SqlDialect::Postgres,
    SqlDialect::Mysql,
    SqlDialect::SqlServer,
    SqlDialect::Oracle,
];

/// Par que passa por toda a ordem D4: enum, PK, FK, índice, check, tipo, nulidade e default.
const BASE: &str = "\
Enum status {
  new
  paid
}
Table customers {
  id int [pk, increment]
  name varchar(80) [not null]
  legacy_id int
}
Table orders {
  id int [pk]
  customer_id int [ref: > customers.id]
  status status [not null, default: 'new']
  total int [default: 0]
  note varchar(200)
  indexes {
    note
  }
}
Table audit {
  id int [pk]
  order_id int [ref: > orders.id]
}
";

const HEAD: &str = "\
Enum status {
  new
  paid
  refunded
}
Table customers {
  id int [pk, increment]
  name varchar(120) [not null]
  email varchar(255) [unique]
}
Table orders {
  id int [pk]
  customer_id int [not null]
  status status [not null, default: 'new']
  total decimal(10,2) [not null, default: 0, check: `total >= 0`]
  note varchar(200)
  indexes {
    (customer_id, status)
  }
}
Table items {
  order_id int
  line int
  indexes {
    (order_id, line) [pk]
  }
}
Ref: orders.customer_id > customers.id [delete: cascade]
Ref: items.order_id > orders.id
";

fn script(base: &str, head: &str, dialect: SqlDialect) -> MigrationScript {
    migrate(&analyze(base), &analyze(head), dialect, &[]).unwrap()
}

fn renamed(base: &str, head: &str, dialect: SqlDialect, hints: &[&str]) -> MigrationScript {
    let hints: Vec<RenameHint> = hints.iter().map(|h| h.parse().unwrap()).collect();
    migrate(&analyze(base), &analyze(head), dialect, &hints).unwrap()
}

fn codes(warnings: &[Warning]) -> Vec<(WarningCode, &str)> {
    warnings
        .iter()
        .map(|w| (w.code, w.target.as_str()))
        .collect()
}

fn position(sql: &str, needle: &str) -> usize {
    sql.find(needle)
        .unwrap_or_else(|| panic!("`{needle}` não está em:\n{sql}"))
}

#[test]
fn snapshots_per_dialect() {
    for dialect in ALL {
        let s = script(BASE, HEAD, dialect);
        insta::assert_snapshot!(
            format!("migracao_{dialect}"),
            format!("{}\n{}", s.render_up(), s.render_down())
        );
    }
}

#[test]
fn added_column_goes_up_and_comes_back_down() {
    let s = script(
        "Table users {\n id int [pk]\n}\n",
        "Table users {\n id int [pk]\n email varchar(255) [not null]\n}\n",
        SqlDialect::Postgres,
    );
    assert!(
        s.render_up()
            .contains("ALTER TABLE \"users\" ADD COLUMN \"email\" VARCHAR(255) NOT NULL;")
    );
    assert!(
        s.render_down()
            .contains("ALTER TABLE \"users\" DROP COLUMN \"email\";")
    );
    assert_eq!(
        codes(&s.warnings),
        [(WarningCode::NotNullWithoutDefault, "users.email")]
    );
    assert_eq!(
        codes(&s.down_warnings),
        [(WarningCode::ColumnDropped, "users.email")]
    );
}

#[test]
fn equal_schemas_and_metadata_only_changes_give_an_empty_script() {
    let plain = "Table a {\n id int [pk]\n b_id int\n}\nTable b {\n id int [pk]\n}\nTable c {\n id int [pk]\n}\nRef: a.b_id > b.id\nRef: a.id > c.id\n";
    let decorated = "// comentário\nTable a as x [headercolor: #ff0000] {\n id integer [pk, note: 'n']\n b_id int [null]\n Note: 'nota'\n}\nTable b {\n id int [pk, not null]\n}\nTable c {\n id int [pk]\n}\nRef: c.id < a.id\nRef: b.id < a.b_id [delete: no action]\n";
    for dialect in ALL {
        let s = script(plain, decorated, dialect);
        assert!(s.is_empty(), "{dialect}: {}", s.render_up());
        assert_eq!(s.render_up(), "");
        assert_eq!(s.render_down(), "");
        assert_eq!(s.warnings, []);
    }
}

#[test]
fn foreign_key_cycles_are_added_after_both_tables() {
    let head = "Table a {\n id int [pk]\n b_id int [ref: > b.id]\n}\nTable b {\n id int [pk]\n a_id int [ref: > a.id]\n}\n";
    for dialect in SERVERS {
        let up = script("", head, dialect).render_up();
        let last_table = up.rfind("CREATE TABLE").unwrap();
        let first_fk = position(&up, "ADD CONSTRAINT");
        assert!(last_table < first_fk, "{up}");
        assert_eq!(up.matches("FOREIGN KEY").count(), 2, "{up}");
    }
}

#[test]
fn parents_are_created_first_and_fks_dropped_before_tables() {
    let empty = "Table keep {\n id int [pk]\n}\n";
    let full = format!(
        "{empty}Table orders {{\n id int [pk]\n customer_id int [ref: > customers.id]\n}}\nTable customers {{\n id int [pk]\n}}\n"
    );
    for dialect in SERVERS {
        let up = script(empty, &full, dialect).render_up();
        let quote = |t: &str| {
            let mut out = String::new();
            super::super::types::write_single_ident(&mut out, t, dialect);
            out
        };
        assert!(
            position(&up, &format!("CREATE TABLE {}", quote("customers")))
                < position(&up, &format!("CREATE TABLE {}", quote("orders")))
        );
        let down = script(empty, &full, dialect).render_down();
        assert!(position(&down, "fk_orders_customer_id_customers") < position(&down, "DROP TABLE"));
    }
}

#[test]
fn new_enum_value_runs_outside_the_postgres_transaction() {
    let base = "Enum status {\n new\n paid\n}\nTable t {\n s status\n}\n";
    let head = "Enum status {\n draft\n new\n paid\n refunded\n}\nTable t {\n s status\n}\n";
    let s = script(base, head, SqlDialect::Postgres);
    let sql: Vec<&str> = s.up.iter().map(|s| s.sql.as_str()).collect();
    assert_eq!(
        sql,
        [
            "ALTER TYPE \"status\" ADD VALUE IF NOT EXISTS 'draft' BEFORE 'new';",
            "ALTER TYPE \"status\" ADD VALUE IF NOT EXISTS 'refunded' AFTER 'paid';",
        ]
    );
    assert!(s.up.iter().all(|s| !s.transactional));
    assert!(!s.render_up().contains("BEGIN"));
}

#[test]
fn removing_an_enum_value_is_destructive_in_every_dialect() {
    let base =
        "Enum status {\n new\n paid\n}\nTable t {\n id int [pk]\n s status [default: 'new']\n}\n";
    let head = "Enum status {\n new\n}\nTable t {\n id int [pk]\n s status [default: 'new']\n}\n";
    for dialect in ALL {
        let s = script(base, head, dialect);
        let destructive: Vec<_> = s
            .warnings
            .iter()
            .filter(|w| w.code.is_destructive())
            .cloned()
            .collect();
        assert_eq!(
            codes(&destructive),
            [(WarningCode::EnumValueRemoved, "status.paid")],
            "{dialect}"
        );
        assert!(
            s.render_up()
                .contains("-- WARNING: removes enum value status.paid"),
            "{}",
            s.render_up()
        );
        // Voltar a incluir o valor não perde nada.
        assert!(!s.down_warnings.iter().any(|w| w.code.is_destructive()));
    }
}

#[test]
fn rename_without_a_hint_drops_adds_and_suggests_the_hint() {
    let s = script(
        "Table users {\n id int [pk]\n name text\n}\n",
        "Table users {\n id int [pk]\n full_name text\n}\n",
        SqlDialect::Postgres,
    );
    let up = s.render_up();
    assert!(up.contains("DROP COLUMN \"name\""), "{up}");
    assert!(up.contains("ADD COLUMN \"full_name\""), "{up}");
    assert!(
        codes(&s.warnings).contains(&(WarningCode::PossibleRename, "users.name=users.full_name"))
    );
}

#[test]
fn rename_hint_uses_the_native_rename_and_is_undone_by_the_down() {
    let base = "Table users {\n id int [pk]\n name text\n}\n";
    let head = "Table users {\n id int [pk]\n full_name text\n}\n";
    for dialect in ALL {
        let s = renamed(base, head, dialect, &["users.name=users.full_name"]);
        assert_eq!(s.up.len(), 1, "{}", s.render_up());
        assert_eq!(s.down.len(), 1, "{}", s.render_down());
        assert_eq!(s.warnings, []);
        let expected = if dialect == SqlDialect::SqlServer {
            "sp_rename"
        } else {
            "RENAME COLUMN"
        };
        assert!(s.up[0].sql.contains(expected), "{}", s.up[0].sql);
        assert!(s.down[0].sql.contains(expected), "{}", s.down[0].sql);
    }
}

#[test]
fn table_and_column_hints_combine_and_rename_the_derived_constraints() {
    let base = "Table users {\n id int [pk]\n nick text [unique]\n}\nTable posts {\n id int [pk]\n user_id int [ref: > users.id]\n}\n";
    let head = "Table accounts {\n id int [pk]\n handle text [unique]\n}\nTable posts {\n id int [pk]\n user_id int [ref: > accounts.id]\n}\n";
    let s = renamed(
        base,
        head,
        SqlDialect::Postgres,
        &["users=accounts", "users.nick=accounts.handle"],
    );
    let up = s.render_up();
    assert!(!up.contains("DROP TABLE"), "{up}");
    assert!(
        position(&up, "ALTER TABLE \"users\" RENAME TO \"accounts\"")
            < position(
                &up,
                "ALTER TABLE \"accounts\" RENAME COLUMN \"nick\" TO \"handle\""
            )
    );
    // Os nomes derivados acompanham, senão o próximo DROP não os acharia.
    assert!(up.contains("DROP CONSTRAINT \"fk_posts_user_id_users\""));
    assert!(up.contains("ADD CONSTRAINT \"fk_posts_user_id_accounts\""));
    assert!(up.contains("\"uq_accounts_handle\""));
}

#[test]
fn invalid_hints_are_refused_with_the_reason() {
    let base = analyze("Table a {\n x int\n y int\n}\nTable b {\n z int\n}\n");
    let head = analyze("Table a {\n x int\n w int\n}\nTable b {\n z int\n}\n");
    for hint in ["a.nope=a.w", "a.y=a.nope", "a.y=a.x", "a.y=b.z", "nope=b"] {
        let hint: RenameHint = hint.parse().unwrap();
        let err = migrate(
            &base,
            &head,
            SqlDialect::Postgres,
            std::slice::from_ref(&hint),
        )
        .unwrap_err();
        assert!(err.to_string().contains(&hint.to_string()), "{err}");
    }
    for bad in ["a.y", "=a.y", "a.y="] {
        assert!(bad.parse::<RenameHint>().is_err(), "{bad}");
    }
}

#[test]
fn type_change_in_sqlite_rebuilds_the_table_in_a_transaction() {
    let s = script(
        "Table items {\n id int [pk]\n price int\n sku text\n indexes {\n sku\n }\n}\n",
        "Table items {\n id int [pk]\n price decimal\n sku text\n indexes {\n sku\n }\n}\n",
        SqlDialect::Sqlite,
    );
    let up = s.render_up();
    let steps = [
        "PRAGMA foreign_keys = OFF;",
        "BEGIN;",
        "SAVEPOINT dbml_rebuild;",
        "PRAGMA legacy_alter_table = ON;",
        "ALTER TABLE \"items\" RENAME TO \"__old_items\";",
        "CREATE TABLE \"items\"",
        "INSERT OR ROLLBACK INTO \"items\" (\"id\", \"price\", \"sku\") SELECT",
        "DROP TABLE \"__old_items\";",
        "PRAGMA legacy_alter_table = OFF;",
        "CREATE INDEX \"idx_items_sku\"",
        "RELEASE dbml_rebuild;",
        "PRAGMA foreign_key_check;",
        "COMMIT;",
        "PRAGMA foreign_keys = ON;",
    ];
    let positions: Vec<usize> = steps.iter().map(|s| position(&up, s)).collect();
    assert!(positions.is_sorted(), "{up}");
}

#[test]
fn sqlite_refuses_schemas() {
    let base = analyze("");
    let head = analyze("Table sales.orders {\n id int [pk]\n}\n");
    assert_eq!(
        migrate(&base, &head, SqlDialect::Sqlite, &[]),
        Err(MigrationError::SqliteSchema("sales".into()))
    );
}

#[test]
fn postgres_uses_using_only_when_the_cast_is_not_implicit() {
    let up = |from: &str, to: &str| {
        script(
            &format!("Table t {{\n id int [pk]\n c {from}\n}}\n"),
            &format!("Table t {{\n id int [pk]\n c {to}\n}}\n"),
            SqlDialect::Postgres,
        )
        .render_up()
    };
    assert!(!up("int", "bigint").contains("USING"));
    assert!(!up("int", "text").contains("USING"));
    assert!(up("text", "int").contains("TYPE INTEGER USING \"c\"::INTEGER"));
}

#[test]
fn changing_a_key_column_type_recreates_its_foreign_keys() {
    let schema = |ty: &str| {
        format!(
            "Table a {{\n id {ty} [pk]\n}}\nTable b {{\n id int [pk]\n a_id {ty} [ref: > a.id]\n}}\n"
        )
    };
    for dialect in SERVERS {
        let up = script(&schema("int"), &schema("bigint"), dialect).render_up();
        let drop = if dialect == SqlDialect::Mysql {
            "DROP FOREIGN KEY"
        } else {
            "DROP CONSTRAINT"
        };
        assert!(
            position(&up, drop) < up.rfind("FOREIGN KEY (").unwrap(),
            "{up}"
        );
    }
}

#[test]
fn mysql_modify_keeps_the_comment() {
    let s = script(
        "Table t {\n id int [pk]\n c int [note: 'saldo']\n}\n",
        "Table t {\n id int [pk]\n c bigint [note: 'saldo']\n}\n",
        SqlDialect::Mysql,
    );
    assert!(
        s.render_up()
            .contains("MODIFY COLUMN `c` BIGINT COMMENT 'saldo'")
    );
}

#[test]
fn mysql_never_leaves_an_auto_increment_column_without_a_key() {
    let s = script(
        "Table t {\n id int [pk, increment]\n code int [not null]\n}\n",
        "Table t {\n id int [increment, not null, unique]\n code int [pk]\n}\n",
        SqlDialect::Mysql,
    );
    let up = s.render_up();
    assert!(
        position(&up, "MODIFY COLUMN `id` INT NOT NULL;")
            < position(&up, "DROP PRIMARY KEY, ADD PRIMARY KEY (`code`)"),
        "{up}"
    );
    assert!(up.contains("MODIFY COLUMN `id` INT NOT NULL AUTO_INCREMENT"));
}

#[test]
fn identity_on_an_existing_column_is_reported_not_faked() {
    for dialect in [SqlDialect::SqlServer, SqlDialect::Oracle] {
        let s = script(
            "Table t {\n id int [pk]\n}\n",
            "Table t {\n id int [pk, increment]\n}\n",
            dialect,
        );
        assert_eq!(
            codes(&s.warnings),
            [(WarningCode::Unsupported, "t.id")],
            "{dialect}"
        );
        assert!(s.up.iter().all(|s| s.sql.starts_with("--")));
    }
}

#[test]
fn names_cannot_escape_a_comment() {
    let w = Warning {
        code: WarningCode::ColumnDropped,
        target: "t.a\nDROP TABLE x;".into(),
    };
    assert!(!w.to_string().contains('\n'));
}

// ---------- contra um catálogo ----------

#[test]
fn catalog_spellings_are_not_drift() {
    let model = analyze(
        "Enum role {\n admin\n member\n}\nTable public.users {\n id int [pk, increment]\n email varchar(120) [unique, not null]\n role role [default: 'member']\n created_at timestamp [default: `now()`]\n indexes {\n email [name: 'por_email']\n }\n}\nTable posts {\n id int [pk]\n user_id int\n}\nRef: users.id < posts.user_id\n",
    );
    let database = analyze(
        "Enum role {\n admin\n member\n}\nTable users {\n id integer [not null, increment]\n email \"character varying(120)\" [not null]\n role role [default: 'member']\n created_at timestamp [default: `CURRENT_TIMESTAMP`]\n indexes {\n id [pk, name: 'users_pkey']\n email [unique, name: 'users_email_key']\n email [name: 'ix_1']\n }\n}\nTable posts {\n id int4 [pk]\n user_id int\n}\nRef posts_user_id_fkey: posts.user_id > users.id\n",
    );
    let diff = diff_for_database(&model, &database, SqlDialect::Postgres);
    assert!(diff.is_empty(), "{diff:#?}");
    let s = migrate_database(&database, &model, SqlDialect::Postgres, &[]).unwrap();
    assert!(s.is_empty(), "{}", s.render_up());
}

#[test]
fn migrating_a_database_drops_constraints_by_their_real_name() {
    let database = analyze(
        "Table users {\n id int [pk]\n}\nTable posts {\n id int [pk]\n user_id int\n}\nRef posts_user_id_fkey: posts.user_id > users.id\n",
    );
    let model =
        analyze("Table users {\n id int [pk]\n}\nTable posts {\n id int [pk]\n user_id int\n}\n");
    let s = migrate_database(&database, &model, SqlDialect::Postgres, &[]).unwrap();
    assert_eq!(
        s.up[0].sql,
        "ALTER TABLE \"posts\" DROP CONSTRAINT \"posts_user_id_fkey\";"
    );
}

#[test]
fn a_new_default_on_a_recreated_enum_is_set_once_after_the_conversion() {
    let s = script(
        "Enum mood {\n happy\n sad\n}\nTable t {\n m mood [default: 'happy']\n}\n",
        "Enum mood {\n calm\n happy\n}\nTable t {\n m mood [default: 'calm']\n}\n",
        SqlDialect::Postgres,
    );
    let up = s.render_up();
    assert_eq!(up.matches("SET DEFAULT").count(), 1, "{up}");
    assert!(
        position(&up, "USING") < position(&up, "SET DEFAULT"),
        "{up}"
    );
}

#[test]
fn oracle_warns_when_a_type_change_needs_an_empty_column() {
    let needs_empty = |from: &str, to: &str| {
        script(
            &format!("Table t {{\n c {from}\n}}\n"),
            &format!("Table t {{\n c {to}\n}}\n"),
            SqlDialect::Oracle,
        )
        .warnings
        .iter()
        .any(|w| w.code == WarningCode::NeedsEmptyColumn)
    };
    for (from, to) in [
        ("int", "decimal(10,2)"),
        ("bigint", "int"),
        ("int", "varchar(20)"),
    ] {
        assert!(needs_empty(from, to), "{from} -> {to}");
    }
    for (from, to) in [
        ("int", "bigint"),
        ("int", "decimal(12,2)"),
        ("varchar(20)", "varchar(10)"),
    ] {
        assert!(!needs_empty(from, to), "{from} -> {to}");
    }
}

#[test]
fn sqlite_fills_missing_values_with_the_default_when_a_column_becomes_not_null() {
    let up = script(
        "Table users {\n id int [pk]\n name text\n}\n",
        "Table users {\n id int [pk]\n name text [not null, default: 'x']\n}\n",
        SqlDialect::Sqlite,
    )
    .render_up();
    assert!(
        up.contains("SELECT \"id\", COALESCE(\"name\", 'x') FROM"),
        "{up}"
    );
}

#[test]
fn sqlite_rebuild_keeps_the_expression_indexes_of_the_model() {
    let database = analyze("Table users {\n id int [pk]\n name text\n}\n");
    let model = analyze(
        "Table users {\n id int [pk]\n name text [not null]\n indexes {\n `lower(name)` [name: 'ix_lower']\n }\n}\n",
    );
    let up = migrate_database(&database, &model, SqlDialect::Sqlite, &[])
        .unwrap()
        .render_up();
    assert!(
        position(&up, "DROP TABLE") < position(&up, "\"ix_lower\""),
        "{up}"
    );
}

#[test]
fn a_check_leaves_before_its_column_is_renamed() {
    for dialect in [SqlDialect::Mysql, SqlDialect::SqlServer] {
        let up = renamed(
            "Table people {\n id int [pk]\n age int [check: `age > 0`]\n}\n",
            "Table persons {\n id int [pk]\n years int [check: `years > 0`]\n}\n",
            dialect,
            &["people=persons", "people.age=persons.years"],
        )
        .render_up();
        let drop = position(&up, "DROP CONSTRAINT");
        assert!(
            up[..drop].ends_with("people` ") || up[..drop].ends_with("[people] "),
            "{up}"
        );
        let rename = up
            .find("RENAME TO")
            .or_else(|| up.find("sp_rename"))
            .unwrap();
        assert!(
            drop < rename && rename < position(&up, "ADD CONSTRAINT"),
            "{up}"
        );
    }
}

#[test]
fn a_removed_enum_value_is_reported_even_if_the_column_is_renamed() {
    let base = "Enum s {\n a\n b\n}\nTable t {\n id int [pk]\n status s\n}\n";
    let head = "Enum s {\n a\n}\nTable t {\n id int [pk]\n state s\n}\n";
    for dialect in [SqlDialect::Mysql, SqlDialect::SqlServer, SqlDialect::Sqlite] {
        let s = renamed(base, head, dialect, &["t.status=t.state"]);
        assert!(
            codes(&s.warnings).contains(&(WarningCode::EnumValueRemoved, "s.b")),
            "{dialect}: {:?}",
            s.warnings
        );
    }
}

#[test]
fn postgres_identity_starts_after_the_existing_rows() {
    let up = script(
        "Table t {\n id int [pk]\n}\n",
        "Table t {\n id int [pk, increment]\n}\n",
        SqlDialect::Postgres,
    )
    .render_up();
    assert!(
        position(&up, "AS IDENTITY")
            < position(&up, "setval(pg_get_serial_sequence('\"t\"', 'id')"),
        "{up}"
    );
}

#[test]
fn sqlserver_recreates_the_foreign_key_when_nullability_changes() {
    let refs = "Table c {\n id int [pk]\n p_email varchar(20) [ref: > p.email]\n}\n";
    let up = script(
        &format!("Table p {{\n id int [pk]\n email varchar(20) [unique]\n}}\n{refs}"),
        &format!("Table p {{\n id int [pk]\n email varchar(20) [unique, not null]\n}}\n{refs}"),
        SqlDialect::SqlServer,
    )
    .render_up();
    assert!(
        position(&up, "DROP CONSTRAINT [fk_") < position(&up, "ALTER COLUMN")
            && position(&up, "ALTER COLUMN") < position(&up, "ADD CONSTRAINT [fk_"),
        "{up}"
    );
}

#[test]
fn sqlite_counts_the_copied_rows_when_the_key_type_changes() {
    let up = script(
        "Table t {\n id text [pk]\n}\n",
        "Table t {\n id int [pk]\n}\n",
        SqlDialect::Sqlite,
    )
    .render_up();
    assert!(
        position(&up, "INSERT OR ROLLBACK INTO __copied") < position(&up, "DROP TABLE \"__old_t\""),
        "{up}"
    );
}
