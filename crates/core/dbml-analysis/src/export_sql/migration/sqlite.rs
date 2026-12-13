//! Migração no SQLite, que só inclui, renomeia e remove colunas simples. O resto exige recriar a
//! tabela, como manda a documentação oficial ("Making Other Kinds Of Table Schema Changes").

use std::fmt::Write as _;

use schema::{Change, Column, IndexDef, Ref, Table, TableChange, TableModified};

use super::super::dialect::SqlDialect;
use super::super::emit::{write_create_index, write_create_table, write_default_clause};
use super::super::graph::topological_order;
use super::super::types::{EnumLookup, write_column_type, write_single_ident};
use super::plan::{Input, key};
use super::rename::Rename;
use super::{Stmt, Warning, WarningCode};

const D: SqlDialect = SqlDialect::Sqlite;
/// Prefixo da tabela nova enquanto a antiga ainda existe.
const REBUILD_PREFIX: &str = "__new_";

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
                push(&mut out, create_table(t, &t.name, &refs, &enums));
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

fn create_table(t: &Table, name: &str, refs: &[&Ref], enums: &EnumLookup<'_>) -> String {
    let mut sql = String::new();
    let named = Table {
        name: name.to_owned(),
        ..t.clone()
    };
    write_create_table(&mut sql, &named, enums, refs, D);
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
                    def.push_str(&ident(&schema::naming::check_name(&head.name, &c.name)));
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

/// Cria a tabela nova, copia as colunas em comum, troca pela antiga e recria os índices.
fn rebuild(
    out: &mut Vec<Stmt>,
    input: &Input<'_>,
    base: &Table,
    head: &Table,
    refs: &[&Ref],
    enums: &EnumLookup<'_>,
) {
    let temp = format!("{REBUILD_PREFIX}{}", head.name);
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

    // O nome do check sai do nome da tabela: usa o definitivo, não o temporário.
    let mut create = create_table(head, &head.name, refs, enums);
    let prefix = format!("CREATE TABLE {}", ident(&head.name));
    create.replace_range(..prefix.len(), &format!("CREATE TABLE {}", ident(&temp)));
    push_warned(out, create, warnings);

    let shared: Vec<String> = head
        .columns
        .iter()
        .filter(|h| base.columns.iter().any(|b| b.name == h.name))
        .map(|c| ident(&c.name))
        .collect();
    let (table, temp) = (ident(&head.name), ident(&temp));
    if !shared.is_empty() {
        let columns = shared.join(", ");
        push(
            out,
            format!("INSERT INTO {temp} ({columns}) SELECT {columns} FROM {table};"),
        );
    }
    push(out, format!("DROP TABLE {table};"));
    push(out, format!("ALTER TABLE {temp} RENAME TO {table};"));
    create_indexes(out, head);
}
