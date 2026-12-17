//! Public-API tests: snapshots, DBML validity, determinism and export round-trips.

use dbml_analysis::{Severity, SqlDialect as ExportDialect, analyze, export_sql_ddl, lint};
use sql_import::{SqlDialect, import_sql_ddl};

const PG: &str = include_str!("fixtures/postgres.sql");
const MYSQL: &str = include_str!("fixtures/mysql.sql");
const SQLITE: &str = include_str!("fixtures/sqlite.sql");

const ALL: [(SqlDialect, ExportDialect); 5] = [
    (SqlDialect::Postgres, ExportDialect::Postgres),
    (SqlDialect::Mysql, ExportDialect::Mysql),
    (SqlDialect::Sqlite, ExportDialect::Sqlite),
    (SqlDialect::SqlServer, ExportDialect::SqlServer),
    (SqlDialect::Oracle, ExportDialect::Oracle),
];

const ROUND_TRIP_SAMPLE: &str = "\
Enum role {
  admin
  member
}

Table users {
  id int [pk, increment]
  email varchar(120) [unique, not null]
  role role [not null, default: 'member']
  active bool [default: true]
  indexes {
    email [name: 'idx_users_email']
  }
}

Table memberships {
  org_id int [not null]
  user_id int [not null]
  indexes {
    (org_id, user_id) [pk]
  }
}

Table posts {
  id int [pk]
  user_id int [not null, ref: > users.id, delete: cascade, update: no action]
  title varchar(200) [not null, default: 'untitled']
}
";

fn errors(dbml: &str) -> Vec<String> {
    lint(dbml)
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| d.message)
        .collect()
}

/// Syntax-level errors only: arbitrary SQL may legitimately use types DBML does not know.
fn syntax_errors(dbml: &str) -> Vec<String> {
    errors(dbml)
        .into_iter()
        // Semânticos, não de sintaxe: o SQL truncado deixa enum e default incoerentes.
        .filter(|m| !m.starts_with("Unknown type") && !m.contains("is not a value of enum"))
        .collect()
}

#[test]
fn import_should_match_postgres_fixture_snapshot() {
    insta::assert_snapshot!(import_sql_ddl(PG, SqlDialect::Postgres).dbml);
}

#[test]
fn import_should_match_mysql_fixture_snapshot() {
    insta::assert_snapshot!(import_sql_ddl(MYSQL, SqlDialect::Mysql).dbml);
}

#[test]
fn import_should_match_sqlite_fixture_snapshot() {
    insta::assert_snapshot!(import_sql_ddl(SQLITE, SqlDialect::Sqlite).dbml);
}

#[test]
fn emitted_postgres_dbml_should_have_no_lint_errors() {
    let out = import_sql_ddl(PG, SqlDialect::Postgres).dbml;
    assert_eq!(errors(&out), Vec::<String>::new(), "{out}");
}

#[test]
fn emitted_mysql_dbml_should_have_no_lint_errors() {
    let out = import_sql_ddl(MYSQL, SqlDialect::Mysql).dbml;
    assert_eq!(errors(&out), Vec::<String>::new(), "{out}");
}

#[test]
fn emitted_sqlite_dbml_should_have_no_lint_errors() {
    let out = import_sql_ddl(SQLITE, SqlDialect::Sqlite).dbml;
    assert_eq!(errors(&out), Vec::<String>::new(), "{out}");
}

#[test]
fn import_should_be_deterministic() {
    assert_eq!(
        import_sql_ddl(PG, SqlDialect::Postgres),
        import_sql_ddl(PG, SqlDialect::Postgres)
    );
}

#[test]
fn import_should_return_empty_dbml_for_empty_script() {
    assert_eq!(import_sql_ddl("", SqlDialect::Sqlite).dbml, "");
}

#[test]
fn import_should_drop_ref_to_unknown_table_with_warning() {
    let out = import_sql_ddl(
        "CREATE TABLE a (id int, b_id int REFERENCES missing(id));",
        SqlDialect::Postgres,
    );
    assert_eq!(
        (out.dbml.contains("Ref:"), out.warnings.len()),
        (false, 1),
        "{out:?}"
    );
}

#[test]
fn import_should_drop_index_on_unknown_column_with_warning() {
    let out = import_sql_ddl(
        "CREATE TABLE a (id int); CREATE INDEX i ON a (nope);",
        SqlDialect::Postgres,
    );
    assert_eq!(
        (out.dbml.contains("indexes"), out.warnings.len()),
        (false, 1),
        "{out:?}"
    );
}

#[test]
fn import_should_keep_first_of_duplicate_tables_and_warn() {
    let out = import_sql_ddl(
        "CREATE TABLE a (x int); CREATE TABLE a (y int);",
        SqlDialect::Postgres,
    );
    assert_eq!(
        (
            out.dbml.contains("x integer") || out.dbml.contains("x int"),
            out.warnings.len()
        ),
        (true, 1),
        "{out:?}"
    );
}

#[test]
fn import_should_resolve_implicit_foreign_key_target_to_primary_key() {
    let out = import_sql_ddl(
        "CREATE TABLE a (id int PRIMARY KEY); CREATE TABLE b (a_id int REFERENCES a);",
        SqlDialect::Postgres,
    );
    assert!(out.dbml.contains("Ref: b.a_id > a.id"), "{}", out.dbml);
}

#[test]
fn import_should_emit_one_to_one_for_unique_foreign_key_column() {
    let out = import_sql_ddl(
        "CREATE TABLE a (id int PRIMARY KEY); CREATE TABLE b (a_id int UNIQUE REFERENCES a(id));",
        SqlDialect::Postgres,
    );
    assert!(out.dbml.contains("Ref: b.a_id - a.id"), "{}", out.dbml);
}

#[test]
fn import_should_drop_public_schema_qualifier_for_postgres() {
    let out = import_sql_ddl("CREATE TABLE public.a (id int);", SqlDialect::Postgres);
    assert!(out.dbml.starts_with("Table a {"), "{}", out.dbml);
}

#[test]
fn import_should_keep_non_public_schema_qualifier() {
    let out = import_sql_ddl("CREATE TABLE app.a (id int);", SqlDialect::Postgres);
    assert!(out.dbml.starts_with("Table app.a {"), "{}", out.dbml);
}

#[test]
fn import_should_quote_types_with_spaces_and_names_with_symbols() {
    let out = import_sql_ddl(
        r#"CREATE TABLE "my table" ("a b" bit varying(3));"#,
        SqlDialect::Postgres,
    );
    assert!(
        out.dbml.contains("\"my table\" {") && out.dbml.contains("\"a b\" \"bit varying(3)\""),
        "{}",
        out.dbml
    );
}

#[test]
fn import_should_use_double_quotes_for_strings_containing_apostrophes() {
    let out = import_sql_ddl(
        "CREATE TABLE a (n text DEFAULT 'it''s');",
        SqlDialect::Postgres,
    );
    assert!(out.dbml.contains("default: \"it's\""), "{}", out.dbml);
}

#[test]
fn import_should_synthesize_named_enum_for_mysql_inline_enum() {
    let out = import_sql_ddl(MYSQL, SqlDialect::Mysql).dbml;
    assert!(
        out.contains("Enum users_role {") && out.contains("role users_role"),
        "{out}"
    );
}

#[test]
fn round_trip_should_preserve_tables_columns_refs_and_enums() {
    for (import, export) in ALL {
        let sql = export_sql_ddl(ROUND_TRIP_SAMPLE, export);
        let out = import_sql_ddl(&sql, import);
        let (mut before, mut after) = (analyze(ROUND_TRIP_SAMPLE), analyze(&out.dbml));
        // The exporter orders tables topologically; compare as sets.
        before.tables.sort_by(|a, b| a.name.cmp(&b.name));
        after.tables.sort_by(|a, b| a.name.cmp(&b.name));

        let shape = |s: &schema::Schema| -> Vec<(String, Vec<String>)> {
            s.tables
                .iter()
                .map(|t| {
                    (
                        t.name.clone(),
                        t.columns.iter().map(|c| c.name.clone()).collect(),
                    )
                })
                .collect()
        };
        assert_eq!(
            shape(&before),
            shape(&after),
            "{import}\n{sql}\n{}",
            out.dbml
        );

        let refs = |s: &schema::Schema| -> Vec<(String, String, String, String)> {
            s.refs
                .iter()
                .map(|r| {
                    (
                        r.from.table.clone(),
                        r.from.column.clone(),
                        r.to.table.clone(),
                        r.to.column.clone(),
                    )
                })
                .collect()
        };
        assert_eq!(refs(&before), refs(&after), "{import}\n{}", out.dbml);

        let values = |s: &schema::Schema| -> Vec<Vec<String>> {
            s.enums
                .iter()
                .map(|e| e.values.iter().map(|v| v.name.clone()).collect())
                .collect()
        };
        assert_eq!(
            values(&before),
            values(&after),
            "{import}\n{sql}\n{}",
            out.dbml
        );
    }
}

#[test]
fn round_trip_should_preserve_composite_primary_key() {
    for (import, export) in ALL {
        let out = import_sql_ddl(&export_sql_ddl(ROUND_TRIP_SAMPLE, export), import);
        assert!(
            out.dbml.contains("(org_id, user_id) [pk]"),
            "{import}\n{}",
            out.dbml
        );
    }
}

#[test]
fn round_trip_should_preserve_referential_actions() {
    for (import, export) in ALL {
        let out = import_sql_ddl(&export_sql_ddl(ROUND_TRIP_SAMPLE, export), import);
        // Oracle não tem ON UPDATE: o exportador só deixa um comentário, então só o delete volta
        let expected = if import == SqlDialect::Oracle {
            "[delete: cascade]"
        } else {
            "[delete: cascade, update: no action]"
        };
        assert!(out.dbml.contains(expected), "{import}\n{}", out.dbml);
    }
}

#[test]
fn round_trip_output_should_have_no_lint_errors() {
    for (import, export) in ALL {
        let out = import_sql_ddl(&export_sql_ddl(ROUND_TRIP_SAMPLE, export), import);
        assert_eq!(
            errors(&out.dbml),
            Vec::<String>::new(),
            "{import}\n{}",
            out.dbml
        );
    }
}

mod never_panics {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn import_should_never_panic_and_always_emit_parseable_dbml(s in "\\PC*") {
            for (d, _) in ALL {
                let out = import_sql_ddl(&s, d);
                prop_assert!(syntax_errors(&out.dbml).is_empty(), "{}", out.dbml);
            }
        }

        #[test]
        fn import_should_never_panic_when_fixtures_are_truncated(cut in 0usize..2000) {
            for (sql, d) in [(PG, SqlDialect::Postgres), (MYSQL, SqlDialect::Mysql), (SQLITE, SqlDialect::Sqlite)] {
                let end = sql.char_indices().map(|(i, _)| i).nth(cut).unwrap_or(sql.len());
                let out = import_sql_ddl(sql.get(..end).unwrap_or(""), d);
                prop_assert!(syntax_errors(&out.dbml).is_empty(), "{}", out.dbml);
            }
        }
    }
}

#[test]
fn preserves_column_check_and_warns_for_table_check() {
    let out = import_sql_ddl(
        "CREATE TABLE t (amount integer CHECK (amount > 0), CHECK (amount < 100));",
        SqlDialect::Sqlite,
    );
    assert!(out.dbml.contains("check: `amount>0`"), "{}", out.dbml);
    assert!(
        out.warnings
            .iter()
            .any(|w| w.message.contains("constraint"))
    );
    let sql = export_sql_ddl(&out.dbml, ExportDialect::Sqlite);
    assert!(sql.contains("CHECK (amount>0)"), "{sql}");
}

#[test]
fn sqlserver_primary_key_clustered_and_nonclustered_index_are_imported() {
    let sql = "
CREATE TABLE [dbo].[users] (
  [id] INT IDENTITY(1,1) NOT NULL,
  [email] NVARCHAR(255) NOT NULL,
  CONSTRAINT [PK_users] PRIMARY KEY CLUSTERED ([id] ASC)
);
CREATE NONCLUSTERED INDEX [IX_users_email] ON [dbo].[users] ([email] ASC);
";
    let out = import_sql_ddl(sql, SqlDialect::SqlServer);
    assert!(out.warnings.is_empty(), "warnings: {:?}", out.warnings);
    assert!(out.dbml.contains("id int [pk, increment]"), "{}", out.dbml);
    assert!(
        out.dbml.contains("email [name: 'IX_users_email']"),
        "{}",
        out.dbml
    );
    assert_eq!(errors(&out.dbml), Vec::<String>::new(), "{}", out.dbml);
}

#[test]
fn postgres_copy_from_stdin_block_is_skipped_before_following_alter_table() {
    let sql = "
CREATE TABLE public.users (id integer NOT NULL, name text);
COPY public.users (id, name) FROM stdin;
1\tAna
2\tBia
\\.
ALTER TABLE ONLY public.users ADD CONSTRAINT users_pkey PRIMARY KEY (id);
";
    let out = import_sql_ddl(sql, SqlDialect::Postgres);
    assert!(out.dbml.contains("id integer [pk]"), "{}", out.dbml);
    assert!(
        !out.warnings.iter().any(|w| w.message.contains("ANA")),
        "warnings: {:?}",
        out.warnings
    );
}

#[test]
fn oracle_number_varchar2_byte_and_qualified_index_import_and_lint_clean() {
    let sql = r#"
CREATE TABLE "HR"."EMP" (
  "ID" NUMBER(10,0) NOT NULL,
  "NAME" VARCHAR2(30 BYTE),
  "SALARY" NUMBER,
  CONSTRAINT "EMP_PK" PRIMARY KEY ("ID")
);
CREATE INDEX "HR"."EMP_NAME_IX" ON "HR"."EMP" ("NAME");
"#;
    let out = import_sql_ddl(sql, SqlDialect::Oracle);
    assert!(out.warnings.is_empty(), "warnings: {:?}", out.warnings);
    assert!(out.dbml.contains("NAME varchar(30)"), "{}", out.dbml);
    assert!(
        out.dbml.contains("NAME [name: 'EMP_NAME_IX']"),
        "{}",
        out.dbml
    );
    assert_eq!(errors(&out.dbml), Vec::<String>::new(), "{}", out.dbml);
}

#[test]
fn mysql_set_type_lints_clean_and_dropped_details_emit_warnings() {
    let sql = "
CREATE TABLE `customers` (
  `id` int unsigned NOT NULL AUTO_INCREMENT,
  `name` varchar(120) NOT NULL,
  `flags` set('vip','late') DEFAULT NULL,
  `updated_at` timestamp NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP,
  PRIMARY KEY (`id`),
  FULLTEXT KEY `ft_name` (`name`)
) ENGINE=InnoDB;
";
    let out = import_sql_ddl(sql, SqlDialect::Mysql);
    assert_eq!(errors(&out.dbml), Vec::<String>::new(), "{}", out.dbml);
    assert!(
        out.warnings.iter().any(|w| w.message.contains("UNSIGNED")),
        "expected UNSIGNED warning: {:?}",
        out.warnings
    );
    assert!(
        out.warnings.iter().any(|w| w.message.contains("ON UPDATE")),
        "expected ON UPDATE warning: {:?}",
        out.warnings
    );
    assert!(
        out.warnings.iter().any(|w| w.message.contains("FULLTEXT")),
        "expected FULLTEXT warning: {:?}",
        out.warnings
    );
}

const PG_SEQUENCE_AND_PARTIAL_INDEX: &str = "\
CREATE TABLE public.users (id integer NOT NULL, role text, created_at timestamp);
CREATE SEQUENCE public.users_id_seq START WITH 1 INCREMENT BY 1;
ALTER TABLE ONLY public.users ALTER COLUMN id SET DEFAULT nextval('public.users_id_seq'::regclass);
ALTER TABLE ONLY public.users ADD CONSTRAINT users_pkey PRIMARY KEY (id);
CREATE INDEX users_admin_idx ON public.users USING btree (created_at) WHERE (role = 'admin'::text);
";

#[test]
fn postgres_nextval_default_should_mark_column_as_increment() {
    let out = import_sql_ddl(PG_SEQUENCE_AND_PARTIAL_INDEX, SqlDialect::Postgres);
    assert!(
        out.dbml.contains("id integer [pk, increment]"),
        "{}",
        out.dbml
    );
    assert_eq!(errors(&out.dbml), Vec::<String>::new(), "{}", out.dbml);
}

#[test]
fn postgres_owned_sequence_should_mark_column_as_increment_even_when_shared() {
    let sql = "\
CREATE TABLE a (id integer NOT NULL, other integer);
CREATE SEQUENCE a_id_seq;
ALTER SEQUENCE a_id_seq OWNED BY a.id;
ALTER TABLE ONLY a ALTER COLUMN id SET DEFAULT nextval('a_id_seq'::regclass);
ALTER TABLE ONLY a ALTER COLUMN other SET DEFAULT nextval('a_id_seq'::regclass);
";
    let out = import_sql_ddl(sql, SqlDialect::Postgres);
    assert!(
        out.dbml.contains("id integer [increment, not null]"),
        "{}",
        out.dbml
    );
    assert!(
        out.dbml
            .contains("other integer [default: `nextval('a_id_seq')`]"),
        "{}",
        out.dbml
    );
}

#[test]
fn postgres_shared_unowned_sequence_should_stay_a_default_expression() {
    let sql = "\
CREATE TABLE a (x integer);
CREATE TABLE b (y integer);
ALTER TABLE ONLY a ALTER COLUMN x SET DEFAULT nextval('public.s'::regclass);
ALTER TABLE ONLY b ALTER COLUMN y SET DEFAULT nextval('public.s'::regclass);
";
    let out = import_sql_ddl(sql, SqlDialect::Postgres);
    assert!(
        out.dbml
            .contains("x integer [default: `nextval('public.s')`]"),
        "{}",
        out.dbml
    );
    assert!(!out.dbml.contains("increment"), "{}", out.dbml);
}

#[test]
fn postgres_partial_index_should_warn_and_keep_condition_in_note() {
    let out = import_sql_ddl(PG_SEQUENCE_AND_PARTIAL_INDEX, SqlDialect::Postgres);
    assert!(
        out.warnings
            .iter()
            .any(|w| w.message.contains("users_admin_idx") && w.message.contains("WHERE")),
        "{:?}",
        out.warnings
    );
    assert!(
        out.dbml
            .contains("created_at [name: 'users_admin_idx', note: \"WHERE (role='admin'::text)\"]"),
        "{}",
        out.dbml
    );
    assert_eq!(errors(&out.dbml), Vec::<String>::new(), "{}", out.dbml);
}

#[test]
fn postgres_index_include_and_with_should_warn() {
    let sql = "\
CREATE TABLE t (a int, b int);
CREATE INDEX t_idx ON t (a) INCLUDE (b) WITH (fillfactor = 70);
";
    let out = import_sql_ddl(sql, SqlDialect::Postgres);
    assert!(
        out.warnings
            .iter()
            .any(|w| w.message.contains("t_idx") && w.message.contains("INCLUDE")),
        "{:?}",
        out.warnings
    );
    assert!(
        out.warnings
            .iter()
            .any(|w| w.message.contains("t_idx") && w.message.contains("WITH")),
        "{:?}",
        out.warnings
    );
    assert!(out.dbml.contains("a [name: 't_idx']"), "{}", out.dbml);
}

const MSSQL_OPTIONS: &str = "\
CREATE TABLE [dbo].[Products] (
 [ProductID] [int] IDENTITY(1,1) NOT NULL PRIMARY KEY,
 [Name] [nvarchar](100) NOT NULL,
 [Price] [money] NOT NULL,
 [RowGuid] [uniqueidentifier] ROWGUIDCOL NOT NULL DEFAULT (newid()),
 [Photo] [varbinary](max) SPARSE NULL
);
CREATE NONCLUSTERED INDEX [IX_Products_Name] ON [dbo].[Products] ([Name] ASC) INCLUDE ([Price]);
";

#[test]
fn sqlserver_column_options_should_not_leak_into_the_type() {
    let out = import_sql_ddl(MSSQL_OPTIONS, SqlDialect::SqlServer);
    assert!(
        out.dbml
            .contains("RowGuid uuid [not null, default: `newid()`]"),
        "{}",
        out.dbml
    );
    assert!(out.dbml.contains("Photo varbinary(max)"), "{}", out.dbml);
    // O linter ainda não aceita `(max)` como tamanho (limitação separada do import).
    let unknown_type: Vec<String> = errors(&out.dbml)
        .into_iter()
        .filter(|e| e.contains("Unknown type"))
        .collect();
    assert_eq!(unknown_type, Vec::<String>::new(), "{}", out.dbml);
    for option in ["ROWGUIDCOL", "SPARSE"] {
        assert!(
            out.warnings.iter().any(|w| w.message.contains(option)),
            "{option}: {:?}",
            out.warnings
        );
    }
}

#[test]
fn sqlserver_filestream_and_persisted_should_end_the_type() {
    let sql = "\
CREATE TABLE t (
 a int,
 b varbinary(max) FILESTREAM,
 c AS (a + 1) PERSISTED
);
";
    let out = import_sql_ddl(sql, SqlDialect::SqlServer);
    assert!(
        !out.dbml.to_lowercase().contains("filestream"),
        "{}",
        out.dbml
    );
    assert!(
        !out.dbml.to_lowercase().contains("persisted"),
        "{}",
        out.dbml
    );
    for option in ["FILESTREAM", "PERSISTED"] {
        assert!(
            out.warnings.iter().any(|w| w.message.contains(option)),
            "{option}: {:?}",
            out.warnings
        );
    }
}

#[test]
fn sqlserver_index_include_should_warn_and_keep_key_columns() {
    let out = import_sql_ddl(MSSQL_OPTIONS, SqlDialect::SqlServer);
    assert!(
        out.warnings
            .iter()
            .any(|w| w.message.contains("IX_Products_Name") && w.message.contains("INCLUDE")),
        "{:?}",
        out.warnings
    );
    assert!(
        out.dbml.contains("Name [name: 'IX_Products_Name']"),
        "{}",
        out.dbml
    );
}
