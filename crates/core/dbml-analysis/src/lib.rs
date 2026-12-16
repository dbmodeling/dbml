#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Tolerant CST-to-schema semantic analysis, autocompletion, and diagnostics ([`lint()`]).

mod complete;
mod cst;
mod dep;
mod export_sql;
mod lint;
mod project;
mod props;
mod records;
mod search;
#[cfg(test)]
mod tests;
pub use complete::{Completion, CompletionKind, complete};
pub use export_sql::migration;
pub use export_sql::{
    SqlDialect, SqlExportError, export_sql_ddl, export_sql_ddl_with_records, try_export_sql_ddl,
    try_export_sql_ddl_with_records,
};
pub use lint::{Diagnostic, Severity, lint};
pub use records::query_records;
pub use search::{SearchHit, SearchKind, search_schema};

use cst::extract_note;
use dbml_syntax::{SyntaxKind, parse};
use dep::{disambiguate_dep_endpoint, top_level_dep};
use project::{
    PartialTemplate, diagram_view, enum_def, group, resolve_aliases, table, table_partial,
    top_level_ref,
};
use props::apply_metadata_block;
use records::{count_record_rows, extract_records, parse_records_header};
use schema::{EnumDef, Schema, Table};
use std::collections::{HashMap, HashSet};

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

    // Pass 1: collect TablePartial definitions so tables can resolve `~partial` regardless of order.
    let mut partial_templates: Vec<PartialTemplate> = Vec::new();
    for node in root.children() {
        if node.kind() == SyntaxKind::TablePartial
            && let Some(tmpl) = table_partial(&node, text)
        {
            schema.partials.push(tmpl.def.clone());
            partial_templates.push(tmpl);
        }
    }
    let partials_map: HashMap<String, &PartialTemplate> = partial_templates
        .iter()
        .map(|t| (t.def.name.clone(), t))
        .collect();

    // Pass 2: tables, enums, project, refs, groups, deps.
    let mut top_records = Vec::new();
    let mut metadata_blocks = Vec::new();
    for node in root.children() {
        match node.kind() {
            SyntaxKind::Table => {
                if let Some(t) = table(
                    &node,
                    text,
                    &partials_map,
                    &mut schema.refs,
                    &mut schema.deps,
                ) {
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
            SyntaxKind::Dep => schema.deps.extend(top_level_dep(&node)),
            SyntaxKind::Records => top_records.push(node),
            SyntaxKind::Metadata => metadata_blocks.push(node),
            SyntaxKind::DiagramView => schema.views.extend(diagram_view(&node)),
            _ => {}
        }
    }

    resolve_aliases(&mut schema);

    // Disambiguate `schema.table` vs `table.column` in Dep endpoints now that all tables exist.
    let mut deps = std::mem::take(&mut schema.deps);
    for d in &mut deps {
        for edge in &mut d.edges {
            disambiguate_dep_endpoint(&mut edge.upstream, &schema);
            disambiguate_dep_endpoint(&mut edge.downstream, &schema);
        }
    }
    schema.deps = deps;

    // Pass 3: attach top-level `Records` to their target tables (first block wins if duplicated).
    for rec_node in top_records {
        let hdr = parse_records_header(&rec_node);
        if let Some((sch, name)) = hdr.table_target {
            let idx = if let Some(s) = sch.as_deref() {
                schema
                    .tables
                    .iter()
                    .position(|t| t.schema.as_deref() == Some(s) && t.name == name)
            } else {
                schema
                    .tables
                    .iter()
                    .position(|t| t.schema.is_none() && t.name == name)
                    .or_else(|| schema.tables.iter().position(|t| t.name == name))
            };
            if let Some(i) = idx
                && let Some(tbl) = schema.tables.get_mut(i)
                && tbl.records.is_none()
            {
                tbl.record_count = count_record_rows(&rec_node);
                tbl.records = Some(extract_records(&rec_node, None));
            }
        }
    }

    // Pass 4: apply top-level `Metadata` blocks in source order (later wins over inline & earlier).
    for meta_node in metadata_blocks {
        apply_metadata_block(&meta_node, &mut schema);
    }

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
