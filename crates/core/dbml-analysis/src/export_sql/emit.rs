//! DDL statement emitters for schemas, tables, constraints, comments, and indexes.

use super::dialect::SqlDialect;
use super::types::{
    EnumLookup, column_check_expr, write_column_type, write_default_literal, write_qualified_ident,
    write_single_ident, write_sql_string,
};
use schema::{
    Column, Endpoint, EnumDef, IndexColumn, IndexDef, Nullability, Ref, RefAction, Schema, Table,
    naming,
};
use std::collections::BTreeSet;
use std::fmt::Write as _;

pub(super) fn emit_schemas(out: &mut String, schema: &Schema, dialect: SqlDialect) {
    if !matches!(dialect, SqlDialect::Postgres | SqlDialect::SqlServer) {
        return;
    }
    let schemas: BTreeSet<&str> = schema
        .tables
        .iter()
        .filter_map(|t| t.schema.as_deref())
        .chain(schema.enums.iter().filter_map(|e| e.schema.as_deref()))
        .filter(|s| !s.is_empty())
        .collect();
    if schemas.is_empty() {
        return;
    }
    out.push('\n');
    for s in schemas {
        write_create_schema(out, s, dialect);
    }
}

/// Não escreve nada nos dialetos em que o schema não é criado pelo DDL da tabela.
pub(super) fn write_create_schema(out: &mut String, name: &str, dialect: SqlDialect) {
    match dialect {
        SqlDialect::Postgres => {
            out.push_str("CREATE SCHEMA IF NOT EXISTS ");
            write_single_ident(out, name, dialect);
            out.push_str(";\n");
        }
        SqlDialect::SqlServer => {
            out.push_str("IF SCHEMA_ID(N");
            write_sql_string(out, name, dialect);
            out.push_str(") IS NULL EXEC(N'CREATE SCHEMA ");
            // O identificador vai dentro de um literal N'...': as aspas simples dele dobram.
            let mut ident = String::new();
            write_single_ident(&mut ident, name, dialect);
            out.push_str(&ident.replace('\'', "''"));
            out.push_str("');\n");
        }
        _ => {}
    }
}

pub(super) fn emit_table_comments(out: &mut String, table: &Table, dialect: SqlDialect) {
    if !matches!(dialect, SqlDialect::Postgres | SqlDialect::Oracle) {
        return;
    }
    if let Some(note) = &table.note {
        out.push_str("COMMENT ON TABLE ");
        write_qualified_ident(out, table.schema.as_deref(), &table.name, dialect);
        out.push_str(" IS ");
        write_sql_string(out, note, dialect);
        out.push_str(";\n");
    }
    for col in &table.columns {
        if let Some(note) = &col.note {
            out.push_str("COMMENT ON COLUMN ");
            write_qualified_ident(out, table.schema.as_deref(), &table.name, dialect);
            out.push('.');
            write_single_ident(out, &col.name, dialect);
            out.push_str(" IS ");
            write_sql_string(out, note, dialect);
            out.push_str(";\n");
        }
    }
}

pub(super) fn write_create_enum(out: &mut String, e: &EnumDef, dialect: SqlDialect) {
    out.push_str("CREATE TYPE ");
    write_qualified_ident(out, e.schema.as_deref(), &e.name, dialect);
    out.push_str(" AS ENUM (");
    for (idx, v) in e.values.iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        write_sql_string(out, &v.name, dialect);
    }
    out.push_str(");\n");
}

fn begin_table_item(out: &mut String, first: &mut bool) {
    if *first {
        *first = false;
    } else {
        out.push_str(",\n");
    }
    out.push_str("  ");
}

pub(super) fn write_create_table(
    out: &mut String,
    table: &Table,
    enums: &EnumLookup<'_>,
    inline_fks: &[&Ref],
    dialect: SqlDialect,
) {
    out.push_str("CREATE TABLE ");
    write_qualified_ident(out, table.schema.as_deref(), &table.name, dialect);
    out.push_str(" (\n");

    let pk_count = table.columns.iter().filter(|c| c.pk).count();
    let composite_pk_index = table.indexes.iter().find(|ix| ix.pk);
    let indexed_pk = composite_pk_index.and_then(|ix| match ix.columns.as_slice() {
        [col] => col.column_name(),
        _ => None,
    });
    let inline_single_pk = (pk_count == 1 && composite_pk_index.is_none()) || indexed_pk.is_some();
    let mut first = true;

    for col in &table.columns {
        begin_table_item(out, &mut first);
        write_single_ident(out, &col.name, dialect);
        out.push(' ');
        write_column_type(out, &col.ty, enums.get(&col.ty), dialect);
        write_identity(out, col, dialect);
        // Emit DEFAULT before inline constraints (required by Oracle: DEFAULT must precede NOT NULL).
        write_default_clause(out, col, dialect);
        if inline_single_pk && indexed_pk.map_or(col.pk, |name| name == col.name) {
            out.push(' ');
            write_primary_key_name(out, composite_pk_index, dialect);
            out.push_str("PRIMARY KEY");
            if dialect == SqlDialect::Sqlite && col.increment {
                out.push_str(" AUTOINCREMENT");
            }
        }
        if col.not_null && !col.pk {
            out.push_str(" NOT NULL");
        } else if col.nullability == Nullability::Nullable && !col.pk {
            out.push_str(" NULL");
        }
        // O MySQL não aceita nomear a constraint na linha da coluna: ela vai no fim da tabela.
        if col.unique && !col.pk && dialect != SqlDialect::Mysql {
            out.push_str(" CONSTRAINT ");
            write_single_ident(out, &naming::unique_name(&table.name, &col.name), dialect);
            out.push_str(" UNIQUE");
        }
        if let Some(expr) = column_check_expr(col, enums.get(&col.ty), dialect) {
            out.push_str(" CONSTRAINT ");
            write_single_ident(out, &naming::check_name(&table.name, &col.name), dialect);
            out.push_str(" CHECK (");
            out.push_str(&expr);
            out.push(')');
        }
        if dialect == SqlDialect::Mysql
            && let Some(note) = &col.note
        {
            out.push_str(" COMMENT ");
            write_sql_string(out, note, dialect);
        }
    }

    if pk_count > 1 && composite_pk_index.is_none() {
        begin_table_item(out, &mut first);
        out.push_str("PRIMARY KEY (");
        let mut first_pk = true;
        for c in table.columns.iter().filter(|c| c.pk) {
            if !first_pk {
                out.push_str(", ");
            }
            first_pk = false;
            write_single_ident(out, &c.name, dialect);
        }
        out.push(')');
    } else if let Some(ix) = composite_pk_index.filter(|_| indexed_pk.is_none()) {
        begin_table_item(out, &mut first);
        write_primary_key_name(out, Some(ix), dialect);
        out.push_str("PRIMARY KEY (");
        write_index_cols(out, ix, dialect);
        out.push(')');
    }

    if dialect == SqlDialect::Mysql {
        for col in table.columns.iter().filter(|c| c.unique && !c.pk) {
            begin_table_item(out, &mut first);
            out.push_str("CONSTRAINT ");
            write_single_ident(out, &naming::unique_name(&table.name, &col.name), dialect);
            out.push_str(" UNIQUE (");
            write_single_ident(out, &col.name, dialect);
            out.push(')');
        }
    }

    for r in inline_fks {
        let (child, parent) = r.child_parent();
        begin_table_item(out, &mut first);
        out.push_str("CONSTRAINT ");
        write_single_ident(out, &naming::foreign_key_name(r), dialect);
        write_fk_body(out, child, parent, r, dialect);
    }

    if dialect == SqlDialect::Mysql {
        out.push_str("\n) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4");
        if let Some(note) = &table.note {
            out.push_str(" COMMENT=");
            write_sql_string(out, note, dialect);
        }
        out.push_str(";\n");
    } else {
        out.push_str("\n);\n");
    }
}

/// `CONSTRAINT nome `, só quando a PK tem nome declarado. O MySQL a chama sempre de `PRIMARY`.
pub(super) fn write_primary_key_name(out: &mut String, pk: Option<&IndexDef>, dialect: SqlDialect) {
    if let Some(name) = pk.and_then(|ix| ix.name.as_deref()).map(str::trim)
        && !name.is_empty()
        && dialect != SqlDialect::Mysql
    {
        out.push_str("CONSTRAINT ");
        write_single_ident(out, name, dialect);
        out.push(' ');
    }
}

pub(super) fn write_identity(out: &mut String, col: &Column, dialect: SqlDialect) {
    if !col.increment {
        return;
    }
    match dialect {
        SqlDialect::Postgres | SqlDialect::Oracle => {
            out.push_str(" GENERATED BY DEFAULT AS IDENTITY");
        }
        SqlDialect::Mysql => out.push_str(" AUTO_INCREMENT"),
        SqlDialect::SqlServer => out.push_str(" IDENTITY(1,1)"),
        // No SQLite o autoincremento acompanha a PK, escrita depois.
        SqlDialect::Sqlite => {}
    }
}

pub(super) fn write_default_clause(out: &mut String, col: &Column, dialect: SqlDialect) {
    if let Some(def) = col.default_value.as_deref() {
        out.push_str(" DEFAULT ");
        write_default_literal(out, def, dialect);
    }
}

fn write_fk_body(
    out: &mut String,
    child: &Endpoint,
    parent: &Endpoint,
    r: &Ref,
    dialect: SqlDialect,
) {
    out.push_str(" FOREIGN KEY (");
    for (i, c) in child.cols().iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        write_single_ident(out, c, dialect);
    }
    out.push_str(") REFERENCES ");
    write_qualified_ident(out, parent.schema.as_deref(), &parent.table, dialect);
    out.push('(');
    for (i, c) in parent.cols().iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        write_single_ident(out, c, dialect);
    }
    fk_close_with_actions(out, r, dialect);
}

pub(super) fn write_alter_fk(out: &mut String, r: &Ref, dialect: SqlDialect) {
    let (child, parent) = r.child_parent();
    out.push_str("ALTER TABLE ");
    write_qualified_ident(out, child.schema.as_deref(), &child.table, dialect);
    out.push_str(" ADD CONSTRAINT ");
    write_single_ident(out, &naming::foreign_key_name(r), dialect);
    write_fk_body(out, child, parent, r, dialect);
    out.push_str(";\n");
}

fn fk_close_with_actions(out: &mut String, r: &Ref, dialect: SqlDialect) {
    out.push(')');
    write_ref_actions(out, r, dialect);
}

fn write_ref_actions(out: &mut String, r: &Ref, dialect: SqlDialect) {
    if let Some(del) = r.on_delete {
        match (dialect, del) {
            (SqlDialect::Oracle, RefAction::NoAction | RefAction::Restrict) => {}
            (SqlDialect::Oracle, RefAction::SetDefault) => {
                out.push_str(" /* ON DELETE SET DEFAULT not supported in Oracle */");
            }
            (SqlDialect::SqlServer, RefAction::Restrict) => {
                out.push_str(" ON DELETE NO ACTION");
            }
            _ => {
                out.push_str(" ON DELETE ");
                out.push_str(&del.as_dbml_str().to_ascii_uppercase());
            }
        }
    }
    if let Some(upd) = r.on_update {
        match dialect {
            SqlDialect::Oracle => {
                let _ = write!(
                    out,
                    " /* ON UPDATE {} not supported in Oracle */",
                    upd.as_dbml_str().to_ascii_uppercase()
                );
            }
            SqlDialect::SqlServer if upd == RefAction::Restrict => {
                out.push_str(" ON UPDATE NO ACTION");
            }
            _ => {
                out.push_str(" ON UPDATE ");
                out.push_str(&upd.as_dbml_str().to_ascii_uppercase());
            }
        }
    }
}

pub(super) fn write_create_index(
    out: &mut String,
    table: &Table,
    ix: &IndexDef,
    name: &str,
    dialect: SqlDialect,
) {
    out.push_str(if ix.unique {
        "CREATE UNIQUE INDEX "
    } else {
        "CREATE INDEX "
    });
    write_single_ident(out, name, dialect);
    out.push_str(" ON ");
    write_qualified_ident(out, table.schema.as_deref(), &table.name, dialect);
    if dialect == SqlDialect::Postgres
        && let Some(ity) = ix.index_type
    {
        out.push_str(" USING ");
        out.push_str(ity.as_sql_str());
    }
    out.push_str(" (");
    write_index_cols(out, ix, dialect);
    out.push(')');
    if dialect == SqlDialect::Mysql
        && let Some(ity) = ix.index_type
    {
        out.push_str(" USING ");
        out.push_str(ity.as_sql_str());
    }
    out.push_str(";\n");
}

pub(super) fn write_index_cols(out: &mut String, ix: &IndexDef, dialect: SqlDialect) {
    for (i, c) in ix.columns.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        match c {
            IndexColumn::Column(name) => write_single_ident(out, name, dialect),
            IndexColumn::Expression(expr) => {
                out.push('(');
                out.push_str(expr);
                out.push(')');
            }
        }
    }
}
