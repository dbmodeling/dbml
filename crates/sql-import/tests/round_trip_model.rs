//! Ida e volta DBML -> SQL -> DBML (#244): o modelo exportado e importado de volta no mesmo
//! dialeto mantém o nome do enum, não repete o `check:` e devolve as notas de tabela e coluna.

#![allow(clippy::panic)]

use dbml_analysis::{SqlDialect as ExportDialect, analyze, export_sql_ddl};
use schema::Schema;
use sql_import::{SqlDialect, import_sql_ddl};

const ALL: [(SqlDialect, ExportDialect); 5] = [
    (SqlDialect::Postgres, ExportDialect::Postgres),
    (SqlDialect::Mysql, ExportDialect::Mysql),
    (SqlDialect::Sqlite, ExportDialect::Sqlite),
    (SqlDialect::SqlServer, ExportDialect::SqlServer),
    (SqlDialect::Oracle, ExportDialect::Oracle),
];

const SAMPLE: &str = "\
Enum order_status {
  pending
  shipped [note: 'saiu para entrega']
}

Table orders {
  id int [pk, note: 'id do pedido']
  status order_status [not null]
  Note: 'pedidos da loja'
}
";

/// Enum com maiúsculas usado por duas tabelas, nota com `:` e uma coluna que mistura enum e
/// `check:` próprio.
const AWKWARD_SAMPLE: &str = "\
Enum Order_Status {
  pending
  shipped
}

Table orders {
  id int [pk, note: 'id: do pedido']
  status Order_Status [not null, check: `status <> 'pending'`, note: 'situação']
  Note: 'pedidos: da loja'
}

Table returns {
  id int [pk]
  status Order_Status
}
";

fn round_trip(dbml: &str, import: SqlDialect, export: ExportDialect) -> (String, Schema) {
    let sql = export_sql_ddl(dbml, export);
    let out = import_sql_ddl(&sql, import);
    let schema = analyze(&out.dbml);
    (format!("{sql}\n---\n{}", out.dbml), schema)
}

fn table<'a>(schema: &'a Schema, name: &str) -> &'a schema::Table {
    schema
        .tables
        .iter()
        .find(|t| t.name == name)
        .unwrap_or_else(|| panic!("tabela `{name}` ausente"))
}

#[test]
fn round_trip_should_keep_the_enum_name_in_every_dialect() {
    for (import, export) in ALL {
        let (dump, after) = round_trip(SAMPLE, import, export);
        let names: Vec<&str> = after.enums.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["order_status"], "{import}\n{dump}");
        assert_eq!(
            table(&after, "orders")
                .columns
                .iter()
                .find(|c| c.name == "status")
                .map(|c| c.ty.as_str()),
            Some("order_status"),
            "{import}\n{dump}"
        );
    }
}

#[test]
fn round_trip_should_not_repeat_the_enum_values_as_a_check() {
    for (import, export) in ALL {
        let (dump, after) = round_trip(SAMPLE, import, export);
        for column in &table(&after, "orders").columns {
            assert_eq!(column.check, None, "{import}\n{dump}");
        }
    }
}

#[test]
fn round_trip_should_keep_table_and_column_notes_in_every_dialect() {
    for (import, export) in ALL {
        let (dump, after) = round_trip(SAMPLE, import, export);
        let orders = table(&after, "orders");
        assert_eq!(
            orders.note.as_deref(),
            Some("pedidos da loja"),
            "{import}\n{dump}"
        );
        assert_eq!(
            orders.columns.first().and_then(|c| c.note.as_deref()),
            Some("id do pedido"),
            "{import}\n{dump}"
        );
    }
}

#[test]
fn round_trip_should_keep_awkward_notes_and_a_declared_check_next_to_the_enum() {
    for (import, export) in ALL {
        let (dump, after) = round_trip(AWKWARD_SAMPLE, import, export);
        let orders = table(&after, "orders");
        assert_eq!(
            orders.note.as_deref(),
            Some("pedidos: da loja"),
            "{import}\n{dump}"
        );
        assert_eq!(
            orders.columns.first().and_then(|c| c.note.as_deref()),
            Some("id: do pedido"),
            "{import}\n{dump}"
        );
        let status = orders.columns.iter().find(|c| c.name == "status");
        assert_eq!(
            status.and_then(|c| c.note.as_deref()),
            Some("situação"),
            "{import}\n{dump}"
        );
        assert_eq!(
            status.and_then(|c| c.check.as_deref()),
            Some("status<>'pending'"),
            "{import}\n{dump}"
        );
        let names: Vec<&str> = after.enums.iter().map(|e| e.name.as_str()).collect();
        // A coluna de `returns` usa o mesmo enum e não pode criar outro.
        assert_eq!(names, ["Order_Status"], "{import}\n{dump}");
    }
}

#[test]
fn enum_value_notes_should_be_reported_by_the_export() {
    for (_, export) in ALL {
        let sql = export_sql_ddl(SAMPLE, export);
        assert!(sql.contains("-- Warning: the note on enum value"), "{sql}");
    }
}
