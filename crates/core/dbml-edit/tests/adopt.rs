#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Trazer um diff para o texto: o resultado precisa ser igual ao head e tocar só o necessário.

use dbml_analysis::SqlDialect;
use dbml_analysis::migration::diff_for_database;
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

/// Traz o que está em `database` e confere que o modelo continua válido e sem divergência.
fn adopt_database(model: &str, database: &str, dialect: SqlDialect) -> String {
    let diff = |model: &str| diff_for_database(&analyze(model), &analyze(database), dialect);
    let out = apply_diff(model, &analyze(model), &diff(model));
    let errors: Vec<_> = lint(&out)
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:?}\n{out}");
    let left = diff(&out);
    assert!(left.is_empty(), "{left:#?}\n--- resultado ---\n{out}");
    out
}

#[test]
fn the_default_schema_never_reaches_a_table_of_another_schema() {
    let auth = "Table auth.users {\n  id int [pk]\n  token text\n}\n";
    let posts = "Table posts {\n  id int [pk]\n  user_id int\n}\n";
    for (dialect, schema) in [
        (SqlDialect::Postgres, "public"),
        (SqlDialect::SqlServer, "dbo"),
    ] {
        let model = format!("{auth}Table {schema}.users {{\n  id int [pk]\n}}\n{posts}");
        // Some só a do schema padrão.
        let out = adopt_database(&model, &format!("{auth}{posts}"), dialect);
        assert!(
            out.starts_with(auth) && !out.contains(&format!("{schema}.users")),
            "{out}"
        );
        // A coluna e a relação novas vão para ela.
        let out = adopt_database(
            &model,
            &format!(
                "{auth}Table users {{\n  id int [pk]\n  email text\n}}\n{posts}Ref: posts.user_id > users.id\n"
            ),
            dialect,
        );
        assert!(out.starts_with(auth), "{out}");
        assert!(out.contains(&format!("> {schema}.users.id")), "{out}");
    }
}

#[test]
fn enums_of_another_schema_are_left_alone() {
    let auth = "Enum auth.status {\n  on\n}\n";
    let table = "Table t {\n  id int [pk]\n  s status\n}\n";
    let out = adopt_database(
        &format!("{auth}Enum status {{\n  new\n}}\n{table}"),
        &format!("{auth}Enum status {{\n  new\n  paid\n}}\n{table}"),
        SqlDialect::Postgres,
    );
    assert!(out.starts_with(auth), "{out}");
}

#[test]
fn mysql_enum_columns_become_enum_blocks() {
    let mysql = |model: &str, database: &str| adopt_database(model, database, SqlDialect::Mysql);
    let column =
        "Enum e {\n  a\n  \"it's\"\n}\nTable t {\n  id int [pk]\n  s e [default: 'a']\n}\n";
    let out = mysql("Table t {\n  id int [pk]\n}\n", column);
    assert!(out.contains("Enum t_s {") && out.contains("s t_s"), "{out}");
    let out = mysql(
        "Table x {\n  id int [pk]\n}\n",
        &format!("Table x {{\n  id int [pk]\n}}\n{column}"),
    );
    assert!(out.contains("Enum t_s {"), "{out}");

    // Um enum só desta coluna muda no lugar, com os comentários.
    let model =
        "Enum status {\n  new // recém-criado\n  old\n}\nTable t {\n  id int [pk]\n  s status\n}\n";
    let out = mysql(
        model,
        "Enum x {\n  new\n  paid\n}\nTable t {\n  id int [pk]\n  s x\n}\n",
    );
    assert_eq!(out, model.replace("old", "paid"));
    // A ordem faz parte do tipo.
    mysql(
        model,
        "Enum x {\n  old\n  new\n}\nTable t {\n  id int [pk]\n  s x\n}\n",
    );

    // Um enum que outra coluna ainda usa não muda.
    let shared = "Enum status {\n  new\n  old\n}\nTable t {\n  id int [pk]\n  s status\n}\nTable u {\n  id int [pk]\n  s status\n}\n";
    let out = mysql(
        shared,
        "Enum status {\n  new\n  old\n}\nEnum x {\n  new\n}\nTable t {\n  id int [pk]\n  s x\n}\nTable u {\n  id int [pk]\n  s status\n}\n",
    );
    assert!(out.starts_with("Enum status {\n  new\n  old\n}"), "{out}");
    // Se todas mudam para o mesmo, ele muda uma vez só.
    let out = mysql(shared, &shared.replace("  old\n", ""));
    assert_eq!(out, shared.replace("  old\n", ""));
}

#[test]
fn column_only_in_public_schema_database_reaches_unqualified_model_table() {
    let base =
        "Table items {\n  id uuid [pk, default: `gen_random_uuid()`]\n  name text [not null]\n}\n";
    let head = "Table public.items {\n  id uuid [pk, default: `gen_random_uuid()`]\n  name text [not null]\n  color varchar(255)\n}\n";
    let out = apply_diff(base, &analyze(base), &diff(base, head));
    assert!(out.contains("color varchar(255)"), "{out}");
}
