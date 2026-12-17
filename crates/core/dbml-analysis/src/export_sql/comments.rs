//! Notas (`note:`) de tabelas e colunas no SQL, e os avisos do que o SQL não consegue guardar.
//!
//! Cada dialeto tem o seu lugar: `COMMENT ON` (Postgres e Oracle), `COMMENT` na coluna e na tabela
//! (MySQL, em `emit.rs`), `sp_addextendedproperty` (SQL Server) e comentários `--` dentro do
//! `CREATE TABLE` (SQLite, que os guarda em `sqlite_master`). O importador de SQL (`sql-import`)
//! lê de volta cada um destes formatos; mudar um exige mudar o outro.

use super::dialect::SqlDialect;
use super::types::{write_qualified_ident, write_single_ident, write_sql_string};
use schema::{Schema, Table};

/// Marca da nota da tabela nos comentários `--` do `CREATE TABLE` do SQLite.
pub(super) const SQLITE_TABLE_NOTE_MARKER: &str = "table:";
/// Marca da nota da coluna, escrita na linha antes da coluna.
pub(super) const SQLITE_COLUMN_NOTE_MARKER: &str = "column:";

/// Nome da propriedade estendida do SQL Server que guarda a descrição de um objeto.
const MSSQL_DESCRIPTION_PROPERTY: &str = "MS_Description";
/// Schema que o SQL Server usa quando a tabela não declara um.
const MSSQL_DEFAULT_SCHEMA: &str = "dbo";
const MSSQL_LEVEL_SCHEMA: &str = "SCHEMA";
const MSSQL_LEVEL_TABLE: &str = "TABLE";
const MSSQL_LEVEL_COLUMN: &str = "COLUMN";

/// Notas que ficam depois do `CREATE TABLE`, em instruções à parte.
pub(super) fn emit_table_comments(out: &mut String, table: &Table, dialect: SqlDialect) {
    match dialect {
        SqlDialect::Postgres | SqlDialect::Oracle => emit_comment_on(out, table, dialect),
        SqlDialect::SqlServer => emit_extended_properties(out, table),
        // O MySQL escreve as notas no próprio `CREATE TABLE` e o SQLite, em comentários dele.
        SqlDialect::Mysql | SqlDialect::Sqlite => {}
    }
}

fn emit_comment_on(out: &mut String, table: &Table, dialect: SqlDialect) {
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

/// `N'texto'`: literal Unicode do T-SQL, com a aspa simples dobrada.
fn write_nstring(out: &mut String, text: &str) {
    out.push('N');
    write_sql_string(out, text, SqlDialect::SqlServer);
}

fn emit_extended_properties(out: &mut String, table: &Table) {
    let schema = table
        .schema
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(MSSQL_DEFAULT_SCHEMA);
    if let Some(note) = &table.note {
        write_extended_property(out, note, schema, &table.name, None);
    }
    for col in &table.columns {
        if let Some(note) = &col.note {
            write_extended_property(out, note, schema, &table.name, Some(&col.name));
        }
    }
}

fn write_extended_property(
    out: &mut String,
    note: &str,
    schema: &str,
    table: &str,
    column: Option<&str>,
) {
    out.push_str("EXEC sp_addextendedproperty @name = ");
    write_nstring(out, MSSQL_DESCRIPTION_PROPERTY);
    out.push_str(", @value = ");
    write_nstring(out, note);
    out.push_str(", @level0type = ");
    write_nstring(out, MSSQL_LEVEL_SCHEMA);
    out.push_str(", @level0name = ");
    write_nstring(out, schema);
    out.push_str(", @level1type = ");
    write_nstring(out, MSSQL_LEVEL_TABLE);
    out.push_str(", @level1name = ");
    write_nstring(out, table);
    if let Some(column) = column {
        out.push_str(", @level2type = ");
        write_nstring(out, MSSQL_LEVEL_COLUMN);
        out.push_str(", @level2name = ");
        write_nstring(out, column);
    }
    out.push_str(";\n");
}

/// Comentários `--` com a nota da tabela, para dentro do `CREATE TABLE` do SQLite.
pub(super) fn write_sqlite_table_note(out: &mut String, table: &Table) {
    if let Some(note) = &table.note {
        write_sqlite_note(out, SQLITE_TABLE_NOTE_MARKER, note);
    }
}

/// Uma linha `-- <marca> <texto>` por linha da nota, cada uma já indentada.
pub(super) fn write_sqlite_note(out: &mut String, marker: &str, note: &str) {
    for line in note.lines() {
        out.push_str("  -- ");
        out.push_str(marker);
        out.push(' ');
        out.push_str(line);
        out.push('\n');
    }
}

/// Substitui quebras de linha por espaço para que um comentário `--` nunca quebre o SQL.
fn push_sanitized_comment_text(out: &mut String, text: &str) {
    for ch in text.chars() {
        out.push(if matches!(ch, '\r' | '\n') { ' ' } else { ch });
    }
}

/// Avisos, como comentário `--`, das notas de valores de enum: nenhum dialeto as guarda.
pub(super) fn emit_enum_note_warnings(out: &mut String, schema: &Schema) {
    let mut wrote_any = false;
    for e in &schema.enums {
        for v in e.values.iter().filter(|v| v.note.is_some()) {
            if !wrote_any {
                out.push('\n');
                wrote_any = true;
            }
            out.push_str("-- Warning: the note on enum value ");
            push_sanitized_comment_text(out, &e.qualified_name());
            out.push('.');
            push_sanitized_comment_text(out, &v.name);
            out.push_str(" has no SQL equivalent and was not exported\n");
        }
    }
}
