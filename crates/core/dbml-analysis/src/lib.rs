#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Tolerant CST-to-schema semantic analysis, autocompletion, and diagnostics ([`lint()`]).

mod complete;
mod cst;
mod export_sql;
mod lint;
mod project;
mod search;
#[cfg(test)]
mod tests;
pub use complete::{Completion, CompletionKind, complete};
pub use export_sql::{SqlDialect, SqlExportError, export_sql_ddl, try_export_sql_ddl};
pub use lint::{Diagnostic, Severity, lint};
pub use search::{SearchHit, SearchKind, search_schema};

use cst::extract_note;
use dbml_syntax::{SyntaxKind, parse};
use project::{enum_def, group, resolve_aliases, table, top_level_ref};
use schema::{EnumDef, Schema, Table};
use std::collections::HashSet;

/// Returns names that would be duplicated by appending an imported document.
#[must_use]
pub fn import_conflicts(existing: &str, incoming: &str) -> Vec<String> {
    let existing = analyze(existing);
    let incoming = analyze(incoming);
    let mut tables: HashSet<_> = existing.tables.iter().map(Table::qualified_name).collect();
    let mut enums: HashSet<_> = existing.enums.iter().map(EnumDef::qualified_name).collect();
    let mut conflicts: Vec<_> = incoming
        .tables
        .iter()
        .map(Table::qualified_name)
        .filter(|name| !tables.insert(name.clone()))
        .collect();
    conflicts.extend(
        incoming
            .enums
            .iter()
            .map(EnumDef::qualified_name)
            .filter(|name| !enums.insert(name.clone())),
    );
    conflicts.sort();
    conflicts.dedup();
    conflicts
}

/// Parses `text` into a CST and projects it into a semantic [`Schema`].
#[must_use]
pub fn analyze(text: &str) -> Schema {
    let root = parse(text).syntax();
    let mut schema = Schema::default();
    for node in root.children() {
        match node.kind() {
            SyntaxKind::Table => {
                if let Some(t) = table(&node, text, &mut schema.refs) {
                    schema.tables.push(t);
                }
            }
            SyntaxKind::Enum => {
                if let Some(e) = enum_def(&node) {
                    schema.enums.push(e);
                }
            }
            SyntaxKind::Project => {
                if schema.project_note.is_none() {
                    schema.project_note = node
                        .children()
                        .find(|n| n.kind() == SyntaxKind::Note)
                        .and_then(|n| extract_note(&n));
                }
            }
            SyntaxKind::Ref => schema.refs.extend(top_level_ref(&node)),
            SyntaxKind::TableGroup => schema.groups.extend(group(&node)),
            _ => {}
        }
    }

    resolve_aliases(&mut schema);

    // Marca `fk = true` em toda coluna que é origem (`from`) de uma `Ref` (simples ou composta)
    let fk_cols: HashSet<(String, String)> = schema
        .refs
        .iter()
        .flat_map(|r| {
            let qt = r.from.qualified_table();
            r.from
                .cols()
                .into_iter()
                .map(|c| (qt.clone(), c.to_string()))
                .collect::<Vec<_>>()
        })
        .collect();
    for t in &mut schema.tables {
        let qt = t.qualified_name();
        for c in &mut t.columns {
            if fk_cols.contains(&(qt.clone(), c.name.clone())) {
                c.fk = true;
            }
        }
    }
    schema
}
