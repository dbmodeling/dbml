//! Migração no SQLite, que só inclui, renomeia e remove colunas simples. O resto exige recriar a
//! tabela, como manda a documentação oficial ("Making Other Kinds Of Table Schema Changes").

use std::fmt::Write as _;

use schema::{Change, Column, IndexDef, Ref, Table, TableChange, TableModified};

use super::super::dialect::SqlDialect;
use super::super::emit::{write_create_index, write_create_table, write_default_clause};
use super::super::graph::topological_order;
use super::super::types::{
    CheckNames, EnumLookup, column_check_name, write_column_type, write_default_literal,
    write_single_ident,
};
use super::plan::{Input, key};
use super::rename::Rename;
use super::{Stmt, Warning, WarningCode};

const D: SqlDialect = SqlDialect::Sqlite;
/// Prefixo da tabela antiga enquanto as linhas passam para a nova.
const OLD_PREFIX: &str = "__old_";
const SAVEPOINT: &str = "dbml_rebuild";
/// Tabela temporária que confere se todas as linhas foram copiadas.
const COPIED: &str = "__copied";

const ALL_DESTRUCTIVE: &[WarningCode] = &[
    WarningCode::ColumnDropped,
    WarningCode::TypeNarrowed,
    WarningCode::NotNullWithoutDefault,
    WarningCode::EnumValueRemoved,
];

pub(super) fn plan(input: &Input<'_>) -> Vec<Stmt> {
    let mut out = Vec::new();
    let enums = EnumLookup::new(input.head);
    for r in input.renames {
        push(&mut out, rename(r));
    }
    for change in &input.diff.tables {
        if let TableChange::Removed(t) = change {
            let warnings = input.warnings(&t.qualified_name(), &[WarningCode::TableDropped]);
            push_warned(
                &mut out,
                format!("DROP TABLE {};", ident(&t.name)),
                warnings,
            );
        }
    }
    let (ordered, _) = topological_order(input.head);
    for t in ordered {
        let base = input.base.tables.iter().find(|b| key(b) == key(t));
        let modified = input.diff.tables.iter().find_map(|c| match c {
            TableChange::Modified(m) if m.name == t.name => Some(m),
            _ => None,
        });
        let refs = refs_of(&input.head.refs, t);
        match base {
            None => {
                push(&mut out, create_table(t, &refs, &enums, input.head_checks));
                create_indexes(&mut out, t);
            }
            Some(b) => {
                let refs_changed = refs != refs_of(&input.base.refs, b);
                if refs_changed || modified.is_some_and(|m| needs_rebuild(b, t, m)) {
                    rebuild(&mut out, input, b, t, &refs, &enums);
                } else if let Some(m) = modified {
                    alter(&mut out, input, t, m, &enums);
                }
            }
        }
    }
    out
}

fn push(out: &mut Vec<Stmt>, sql: impl AsRef<str>) {
    push_warned(out, sql, Vec::new());
}

fn push_warned(out: &mut Vec<Stmt>, sql: impl AsRef<str>, warnings: Vec<Warning>) {
    out.push(Stmt {
        sql: sql.as_ref().trim_end().to_owned(),
        warnings,
        transactional: true,
    });
}

fn ident(name: &str) -> String {
    let mut out = String::new();
    write_single_ident(&mut out, name, D);
    out
}

fn rename(r: &Rename) -> String {
    match r {
        Rename::Table { from, to, .. } => {
            format!("ALTER TABLE {} RENAME TO {};", ident(from), ident(to))
        }
        Rename::Column {
            table, from, to, ..
        } => format!(
            "ALTER TABLE {} RENAME COLUMN {} TO {};",
            ident(table),
            ident(from),
            ident(to)
        ),
    }
}

/// FKs que saem de `t`. No SQLite elas só existem dentro do `CREATE TABLE`.
fn refs_of<'a>(refs: &'a [Ref], t: &Table) -> Vec<&'a Ref> {
    let mut out: Vec<&Ref> = refs
        .iter()
        .filter(|r| r.from.table == t.name && r.from.schema == t.schema)
        .collect();
    out.sort_by_key(|r| r.name.clone());
    out
}

fn create_table(
    t: &Table,
    refs: &[&Ref],
    enums: &EnumLookup<'_>,
    check_names: &CheckNames,
) -> String {
    let mut sql = String::new();
    write_create_table(&mut sql, t, enums, check_names, refs, D);
    sql
}

fn create_index(t: &Table, ix: &IndexDef) -> String {
    let mut sql = String::new();
    write_create_index(&mut sql, t, ix, ix.name.as_deref().unwrap_or_default(), D);
    sql
}

fn create_indexes(out: &mut Vec<Stmt>, t: &Table) {
    for ix in t.indexes.iter().filter(|ix| !ix.pk) {
        push(out, create_index(t, ix));
    }
}

/// O `ADD COLUMN` do SQLite recusa default que não seja constante e `NOT NULL` sem default.
fn can_add(c: &Column) -> bool {
    let default = c.default_value.as_deref().map(str::trim);
    let constant = default.is_none_or(|d| {
        d.parse::<f64>().is_ok()
            || d.starts_with('\'')
            || d.eq_ignore_ascii_case("true")
            || d.eq_ignore_ascii_case("false")
    });
    constant && !c.increment && (!c.not_null || default.is_some())
}

fn needs_rebuild(base: &Table, head: &Table, m: &TableModified) -> bool {
    let columns = m.columns.iter().any(|c| match c {
        Change::Added(c) => !can_add(c),
        // O `DROP COLUMN` recusa coluna com check, e a expressão de outra pode citá-la.
        Change::Removed(c) => {
            c.check.is_some()
                || base.columns.iter().any(|b| b.check.is_some())
                || base
                    .indexes
                    .iter()
                    .any(|ix| ix.unique && ix.references_column(&c.name))
                || head.indexes.iter().any(|ix| ix.references_column(&c.name))
        }
        Change::Modified { .. } => true,
    });
    // Um único pode ter nascido dentro do `CREATE TABLE`, de onde o `DROP INDEX` não o tira.
    let indexes = m.indexes.iter().any(|c| match c {
        Change::Added(ix) => ix.pk,
        Change::Removed(ix) | Change::Modified { before: ix, .. } => ix.pk || ix.unique,
    });
    columns || indexes
}

fn alter(
    out: &mut Vec<Stmt>,
    input: &Input<'_>,
    head: &Table,
    m: &TableModified,
    enums: &EnumLookup<'_>,
) {
    let table = ident(&head.name);
    for c in &m.indexes {
        if let Change::Removed(ix) | Change::Modified { before: ix, .. } = c {
            push(
                out,
                format!(
                    "DROP INDEX {};",
                    ident(ix.name.as_deref().unwrap_or_default())
                ),
            );
        }
    }
    for c in &m.columns {
        match c {
            Change::Added(c) => {
                let mut def = format!("{} ", ident(&c.name));
                write_column_type(&mut def, &c.ty, enums.get(&c.ty), D);
                write_default_clause(&mut def, c, D);
                if c.not_null {
                    def.push_str(" NOT NULL");
                }
                if let Some(check) = &c.check {
                    def.push_str(" CONSTRAINT ");
                    def.push_str(&ident(&column_check_name(input.head_checks, head, &c.name)));
                    let _ = write!(def, " CHECK ({check})");
                }
                push(out, format!("ALTER TABLE {table} ADD COLUMN {def};"));
            }
            Change::Removed(c) => {
                let warnings = input.warnings(
                    &format!("{}.{}", head.name, c.name),
                    &[WarningCode::ColumnDropped],
                );
                push_warned(
                    out,
                    format!("ALTER TABLE {table} DROP COLUMN {};", ident(&c.name)),
                    warnings,
                );
            }
            Change::Modified { .. } => {}
        }
    }
    for c in &m.indexes {
        if let Change::Added(ix) | Change::Modified { after: ix, .. } = c {
            push(out, create_index(head, ix));
        }
    }
}

/// Renomeia a tabela, cria a nova, copia as colunas em comum, apaga a antiga e recria os índices.
///
/// O `sqlite3` continua depois de um erro. Por isso a cópia usa `OR ROLLBACK`: se uma linha não
/// couber na tabela nova, a renomeação também é desfeita e o `DROP` não acha o que apagar. O
/// savepoint reabre a transação para a próxima tabela quando a anterior falhou. Com
/// `legacy_alter_table`, as FKs e views que citam a tabela continuam apontando para o nome dela.
fn rebuild(
    out: &mut Vec<Stmt>,
    input: &Input<'_>,
    base: &Table,
    head: &Table,
    refs: &[&Ref],
    enums: &EnumLookup<'_>,
) {
    let mut warnings: Vec<Warning> = base
        .columns
        .iter()
        .chain(
            head.columns
                .iter()
                .filter(|h| !base.columns.iter().any(|b| b.name == h.name)),
        )
        .flat_map(|c| input.warnings(&format!("{}.{}", head.name, c.name), ALL_DESTRUCTIVE))
        .collect();
    warnings.push(Warning {
        code: WarningCode::TableRebuilt,
        target: head.name.clone(),
    });

    let (table, old) = (
        ident(&head.name),
        ident(&format!("{OLD_PREFIX}{}", head.name)),
    );
    push_warned(out, format!("SAVEPOINT {SAVEPOINT};"), warnings);
    push(out, "PRAGMA legacy_alter_table = ON;");
    push(out, format!("ALTER TABLE {table} RENAME TO {old};"));
    push(out, create_table(head, refs, enums, input.head_checks));

    let (columns, values): (Vec<String>, Vec<String>) = head
        .columns
        .iter()
        .filter_map(|h| {
            let b = base.columns.iter().find(|b| b.name == h.name)?;
            Some((ident(&h.name), copied_value(b, h)))
        })
        .unzip();
    if !columns.is_empty() {
        push(
            out,
            format!(
                "INSERT OR ROLLBACK INTO {table} ({}) SELECT {} FROM {old};",
                columns.join(", "),
                values.join(", ")
            ),
        );
    }
    // Um valor que não vira `INTEGER PRIMARY KEY` é erro de tipo, que ignora o `OR ROLLBACK`: a
    // contagem o transforma numa violação de check, que não ignora.
    let key_retyped = head.columns.iter().any(|h| {
        let in_pk = |ix: &IndexDef| ix.pk && ix.references_column(&h.name);
        head.indexes.iter().any(in_pk)
            && base
                .columns
                .iter()
                .any(|b| b.name == h.name && b.ty != h.ty)
    });
    if key_retyped {
        push(
            out,
            format!("CREATE TEMP TABLE {COPIED} (all_rows INTEGER CHECK (all_rows));"),
        );
        push(
            out,
            format!(
                "INSERT OR ROLLBACK INTO {COPIED} SELECT (SELECT COUNT(*) FROM {table}) = (SELECT COUNT(*) FROM {old});"
            ),
        );
        push(out, format!("DROP TABLE {COPIED};"));
    }
    push(out, format!("DROP TABLE {old};"));
    push(out, "PRAGMA legacy_alter_table = OFF;");
    create_indexes(out, head);
    // A comparação com um banco ignora os índices por expressão, mas a tabela antiga os levou.
    let declared = input.source.tables.iter().find(|t| key(t) == key(head));
    for ix in declared.iter().flat_map(|t| &t.indexes) {
        let by_expression = ix.columns.iter().any(|c| c.column_name().is_none());
        if by_expression && !head.indexes.contains(ix) {
            push(out, create_index(head, ix));
        }
    }
    push(out, format!("RELEASE {SAVEPOINT};"));
}

/// O que a cópia grava na coluna: uma linha sem valor recebe o default se a coluna virou
/// `not null`.
fn copied_value(base: &Column, head: &Column) -> String {
    let name = ident(&head.name);
    match &head.default_value {
        Some(default) if head.not_null && !base.not_null => {
            let mut value = String::new();
            write_default_literal(&mut value, default, D);
            format!("COALESCE({name}, {value})")
        }
        _ => name,
    }
}
