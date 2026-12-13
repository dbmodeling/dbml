//! Lint rules for DBML 2025–2026 features: `TablePartial`, `Records`, Custom Properties/`Metadata`, and `Dep`.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use dbml_syntax::{SyntaxKind, SyntaxNode, SyntaxToken, descendant_tokens as sig_tokens, unquote};
use schema::{DepEdge, DepEndpoint, RecordValueKind, Schema};

use super::{Diagnostic, Severity, TableIndex, diag, range};
use crate::cst::header;
use crate::dep::{disambiguate_dep_endpoint, parse_dep_edge_tokens};
use crate::props::{
    DEP_NATIVE_KEYS, GROUP_NATIVE_KEYS, REF_NATIVE_KEYS, TABLE_NATIVE_KEYS, parse_typed_value,
};
use crate::records::{parse_record_cell, parse_records_header};

fn node_range(n: &SyntaxNode) -> Range<usize> {
    usize::from(n.text_range().start())..usize::from(n.text_range().end())
}

/// Validates `TablePartial` injections (missing partial, duplicate injection).
pub(super) fn lint_partials(root: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let mut defined: HashSet<String> = HashSet::new();
    for p in root
        .children()
        .filter(|n| n.kind() == SyntaxKind::TablePartial)
    {
        let head = header(&p);
        let (_, name_opt, _) = crate::cst::parse_qualified_header(&head, "tablepartial");
        if let Some(name) = name_opt {
            if !defined.insert(name.clone()) {
                out.push(diag(
                    node_range(&p),
                    Severity::Error,
                    format!("Duplicate TablePartial `{name}`"),
                ));
            }
        } else {
            out.push(diag(
                node_range(&p),
                Severity::Error,
                "TablePartial without a name",
            ));
        }
    }

    for t in root.children().filter(|n| n.kind() == SyntaxKind::Table) {
        let mut seen_injections: HashSet<String> = HashSet::new();
        for inj in t.children().filter(|n| n.kind() == SyntaxKind::Injection) {
            let toks = sig_tokens(&inj);
            let Some(name_tok) = toks
                .iter()
                .find(|k| matches!(k.kind(), SyntaxKind::Ident | SyntaxKind::Str))
            else {
                out.push(diag(
                    node_range(&inj),
                    Severity::Error,
                    "Incomplete TablePartial injection `~`",
                ));
                continue;
            };
            let pname = unquote(name_tok.text()).to_string();
            if !defined.contains(&pname) {
                out.push(diag(
                    range(name_tok),
                    Severity::Error,
                    format!("Unknown TablePartial `{pname}`"),
                ));
            } else if !seen_injections.insert(pname.clone()) {
                out.push(diag(
                    range(name_tok),
                    Severity::Warning,
                    format!("Duplicate TablePartial injection `~{pname}`"),
                ));
            }
        }
    }
}

/// Validates `Records` blocks (duplicates per table, unknown table/column, row arity, value kinds/types).
pub(super) fn lint_records(
    root: &SyntaxNode,
    schema: &Schema,
    idx: &TableIndex,
    out: &mut Vec<Diagnostic>,
) {
    let mut seen_tables: HashSet<String> = HashSet::new();

    // 1. Nested records inside Tables
    for t in root.children().filter(|n| n.kind() == SyntaxKind::Table) {
        let head = header(&t);
        let (sch, name_opt, _) = crate::cst::parse_qualified_header(&head, "table");
        let Some(tname) = name_opt else { continue };
        let qname = match sch {
            Some(ref s) if !s.is_empty() => format!("{s}.{tname}"),
            _ => tname.clone(),
        };
        for rec in t.children().filter(|n| n.kind() == SyntaxKind::Records) {
            if !seen_tables.insert(qname.clone()) {
                out.push(diag(
                    node_range(&rec),
                    Severity::Error,
                    format!("Duplicate Records blocks for the same Table `{qname}`"),
                ));
            }
            lint_records_node(&rec, Some(&qname), schema, idx, out);
        }
    }

    // 2. Top-level records
    for rec in root.children().filter(|n| n.kind() == SyntaxKind::Records) {
        let hdr = parse_records_header(&rec);
        let Some((sch, tname)) = hdr.table_target else {
            out.push(diag(
                node_range(&rec),
                Severity::Error,
                "Top-level Records block must specify a target table and column list",
            ));
            continue;
        };
        let qname = match sch {
            Some(ref s) if !s.is_empty() => format!("{s}.{tname}"),
            _ => tname.clone(),
        };
        let resolved_table = schema.table(&qname);
        let Some(tbl) = resolved_table else {
            out.push(diag(
                node_range(&rec),
                Severity::Error,
                format!("Records references unknown table `{qname}`"),
            ));
            continue;
        };
        let canonical = tbl.qualified_name();
        if !seen_tables.insert(canonical.clone()) {
            out.push(diag(
                node_range(&rec),
                Severity::Error,
                format!("Duplicate Records blocks for the same Table `{canonical}`"),
            ));
        }
        if hdr.columns.is_none() {
            out.push(diag(
                node_range(&rec),
                Severity::Error,
                format!("Top-level Records for `{canonical}` requires an explicit column list"),
            ));
        }
        lint_records_node(&rec, Some(&canonical), schema, idx, out);
    }
}

fn lint_records_node(
    rec: &SyntaxNode,
    table_qname: Option<&str>,
    schema: &Schema,
    idx: &TableIndex,
    out: &mut Vec<Diagnostic>,
) {
    let head = header(rec);
    let hdr = parse_records_header(rec);
    let tbl = table_qname.and_then(|q| schema.table(q));

    // Validate header column tokens point to existing columns on `tbl`
    let col_names: Vec<String> = if let Some(explicit) = hdr.columns {
        if let (Some(tbl), Some(lp)) = (
            tbl,
            head.iter().position(|k| k.kind() == SyntaxKind::LParen),
        ) {
            let rp = head
                .iter()
                .rposition(|k| k.kind() == SyntaxKind::RParen)
                .unwrap_or(head.len());
            for tok in &head[lp + 1..rp] {
                if matches!(tok.kind(), SyntaxKind::Ident | SyntaxKind::Str) {
                    let cname = unquote(tok.text());
                    if !tbl.columns.iter().any(|c| c.name == cname) {
                        out.push(diag(
                            range(tok),
                            Severity::Error,
                            format!(
                                "Records references unknown column `{cname}` on table `{}`",
                                tbl.qualified_name()
                            ),
                        ));
                    }
                }
            }
        }
        explicit
    } else if let Some(tbl) = tbl {
        tbl.columns.iter().map(|c| c.name.clone()).collect()
    } else {
        Vec::new()
    };

    let expected_cols = col_names.len();
    let tbl_key = tbl.map(schema::Table::qualified_name);
    let enum_values: HashMap<String, HashSet<String>> = schema
        .enums
        .iter()
        .map(|e| {
            (
                e.name.to_ascii_lowercase(),
                e.values.iter().map(|v| v.name.clone()).collect(),
            )
        })
        .collect();

    for row in rec.children().filter(|n| n.kind() == SyntaxKind::RecordRow) {
        let toks = sig_tokens(&row);
        if toks.is_empty() {
            continue;
        }
        let cells: Vec<&[SyntaxToken]> = toks.split(|t| t.kind() == SyntaxKind::Comma).collect();
        if expected_cols > 0 && cells.len() != expected_cols {
            out.push(diag(
                node_range(&row),
                Severity::Error,
                format!(
                    "Records row has {} value(s), expected {expected_cols}",
                    cells.len()
                ),
            ));
        }

        for (ci, cell) in cells.iter().enumerate() {
            if cell.is_empty() {
                continue;
            }
            // Reject bare invalid identifiers (anything other than null/true/false or Enum.val)
            if cell.len() == 1 && cell[0].kind() == SyntaxKind::Ident {
                let txt = cell[0].text();
                if !txt.eq_ignore_ascii_case("null")
                    && !txt.eq_ignore_ascii_case("true")
                    && !txt.eq_ignore_ascii_case("false")
                {
                    out.push(diag(
                        range(&cell[0]),
                        Severity::Error,
                        format!("Records can only contain simple values, found `{txt}`"),
                    ));
                    continue;
                }
            }

            let val = parse_record_cell(cell);
            if matches!(
                val.kind,
                RecordValueKind::Null | RecordValueKind::Empty | RecordValueKind::Expr
            ) {
                continue;
            }
            if let (Some(tq), Some(cname)) = (tbl_key.as_deref(), col_names.get(ci))
                && let Some(ty) = idx.col_types.get(&(tq.to_string(), cname.clone()))
            {
                check_record_value_type(ty, &val, cell, &enum_values, out);
            }
        }
    }
}

fn check_record_value_type(
    col_ty: &str,
    val: &schema::RecordValue,
    cell: &[SyntaxToken],
    enum_values: &HashMap<String, HashSet<String>>,
    out: &mut Vec<Diagnostic>,
) {
    let base = col_ty.split('(').next().unwrap_or(col_ty).trim();
    let is_numeric = matches!(
        base,
        "int"
            | "integer"
            | "bigint"
            | "smallint"
            | "tinyint"
            | "serial"
            | "bigserial"
            | "decimal"
            | "numeric"
            | "float"
            | "double"
            | "real"
            | "number"
    );
    let is_bool = matches!(base, "bool" | "boolean");

    if is_numeric {
        match val.kind {
            RecordValueKind::Number => {}
            RecordValueKind::String if val.raw.trim().parse::<f64>().is_ok() => {}
            _ => {
                out.push(diag(
                    range(&cell[0]),
                    Severity::Error,
                    format!(
                        "Value `{}` is incompatible with numeric column type `{col_ty}`",
                        val.raw
                    ),
                ));
            }
        }
    } else if is_bool {
        let valid_str_bool = val.kind == RecordValueKind::String
            && (val.raw.eq_ignore_ascii_case("true") || val.raw.eq_ignore_ascii_case("false"));
        if val.kind != RecordValueKind::Bool && !valid_str_bool {
            out.push(diag(
                range(&cell[0]),
                Severity::Error,
                format!(
                    "Value `{}` is incompatible with boolean column type `{col_ty}`",
                    val.raw
                ),
            ));
        }
    } else if let Some(variants) = enum_values.get(base) {
        let variant = if val.kind == RecordValueKind::Enum {
            val.raw.rsplit('.').next().unwrap_or(&val.raw)
        } else {
            val.raw.as_str()
        };
        if !variants.contains(variant) {
            out.push(diag(
                range(&cell[0]),
                Severity::Error,
                format!("Unknown enum value `{variant}` for type `{col_ty}`"),
            ));
        }
    }
}

/// Validates inline custom properties on `Table`, `TableGroup`, `Ref`, `Dep` and top-level `Metadata` blocks.
pub(super) fn lint_custom_properties_and_metadata(
    root: &SyntaxNode,
    schema: &Schema,
    out: &mut Vec<Diagnostic>,
) {
    for node in root.children() {
        match node.kind() {
            SyntaxKind::Table => lint_bracket_props(&header(&node), TABLE_NATIVE_KEYS, out),
            SyntaxKind::TableGroup => lint_bracket_props(&header(&node), GROUP_NATIVE_KEYS, out),
            SyntaxKind::Ref => lint_bracket_props(&sig_tokens(&node), REF_NATIVE_KEYS, out),
            SyntaxKind::Dep => lint_bracket_props(&header(&node), DEP_NATIVE_KEYS, out),
            SyntaxKind::Metadata => lint_metadata_block(&node, schema, out),
            _ => {}
        }
    }
}

fn lint_bracket_props(toks: &[SyntaxToken], native_keys: &[&str], out: &mut Vec<Diagnostic>) {
    let Some(open) = toks.iter().position(|t| t.kind() == SyntaxKind::LBracket) else {
        return;
    };
    let close = toks[open..]
        .iter()
        .position(|t| t.kind() == SyntaxKind::RBracket)
        .map_or(toks.len(), |r| open + r);
    let mut seen_keys: HashSet<String> = HashSet::new();
    for part in toks[open + 1..close].split(|t| t.kind() == SyntaxKind::Comma) {
        let Some(first) = part.first() else { continue };
        let key = unquote(first.text()).to_ascii_lowercase();
        if !seen_keys.insert(key.clone()) {
            out.push(diag(
                range(first),
                Severity::Error,
                format!("Duplicate setting key `{key}`"),
            ));
        }
        if native_keys.iter().any(|nk| key == *nk) {
            continue;
        }
        if part.get(1).is_none_or(|t| t.kind() != SyntaxKind::Colon) {
            out.push(diag(
                range(first),
                Severity::Error,
                format!("Custom property `{key}` requires a `: value`"),
            ));
            continue;
        }
        if parse_typed_value(&part[2..]).is_none() {
            out.push(diag(
                range(first),
                Severity::Error,
                format!(
                    "Invalid value for custom property `{key}` (expected string, number, boolean, or #hex color)"
                ),
            ));
        }
    }
}

fn lint_metadata_block(node: &SyntaxNode, schema: &Schema, out: &mut Vec<Diagnostic>) {
    let head = header(node);
    let sig: Vec<&SyntaxToken> = head
        .iter()
        .filter(|t| t.kind() != SyntaxKind::LBracket && t.kind() != SyntaxKind::RBracket)
        .collect();
    if sig.len() < 3 {
        out.push(diag(
            node_range(node),
            Severity::Error,
            "Metadata block requires `<Kind> <target>` (e.g., `Metadata Table users { ... }`)",
        ));
        return;
    }
    let kind_tok = sig[1];
    let kind_kw = kind_tok.text().to_ascii_lowercase();
    let valid_kind = matches!(
        kind_kw.as_str(),
        "table" | "column" | "tablegroup" | "note" | "ref" | "dep"
    );
    if !valid_kind {
        out.push(diag(
            range(kind_tok),
            Severity::Error,
            format!(
                "Invalid Metadata kind `{}` (expected Table, Column, TableGroup, Note, Ref, or Dep)",
                kind_tok.text()
            ),
        ));
        return;
    }

    let target: String = sig[2..]
        .iter()
        .map(|t| {
            if t.kind() == SyntaxKind::Str {
                unquote(t.text())
            } else {
                t.text()
            }
        })
        .collect();
    let target_clean = target
        .trim()
        .strip_prefix("public.")
        .unwrap_or(target.trim());

    let target_exists = match kind_kw.as_str() {
        "table" => schema.table(target_clean).is_some(),
        "column" => target_clean
            .rsplit_once('.')
            .and_then(|(t, c)| {
                schema
                    .table(t)
                    .map(|tbl| tbl.columns.iter().any(|col| col.name == c))
            })
            .unwrap_or(false),
        "tablegroup" => schema.groups.iter().any(|g| g.name == target_clean),
        "ref" => schema
            .refs
            .iter()
            .any(|r| r.name.as_deref() == Some(target_clean)),
        "dep" => schema
            .deps
            .iter()
            .any(|d| d.name.as_deref() == Some(target_clean)),
        "note" => true,
        _ => false,
    };
    if !target_exists {
        out.push(diag(
            range(sig[2]),
            Severity::Error,
            format!("Metadata target `{target_clean}` does not exist"),
        ));
    }

    let mut seen_keys: HashSet<String> = HashSet::new();
    for child in node.children() {
        if !matches!(child.kind(), SyntaxKind::Column | SyntaxKind::Note) {
            continue;
        }
        let ct = sig_tokens(&child);
        if ct.is_empty() {
            continue;
        }
        if ct.len() < 3 || ct[1].kind() != SyntaxKind::Colon {
            out.push(diag(
                node_range(&child),
                Severity::Error,
                "Metadata entries must be `key: value` pairs",
            ));
            continue;
        }
        let key = unquote(ct[0].text()).to_ascii_lowercase();
        if !seen_keys.insert(key.clone()) {
            out.push(diag(
                range(&ct[0]),
                Severity::Error,
                format!("Duplicate key `{key}` in Metadata block"),
            ));
        }
        if parse_typed_value(&ct[2..]).is_none() {
            out.push(diag(
                range(&ct[0]),
                Severity::Error,
                format!(
                    "Invalid Metadata value for `{key}` (expected string, number, boolean, or #hex color)"
                ),
            ));
        }
    }
}

/// Validates Data Lineage (`Dep`) declarations: target existence, self-loops, duplicate edges,
/// and single-downstream-table constraint inside block form (D14).
pub(super) fn lint_deps(root: &SyntaxNode, schema: &Schema, out: &mut Vec<Diagnostic>) {
    let mut seen_edges: HashSet<DepEdge> = HashSet::new();

    for dep in root.children().filter(|n| n.kind() == SyntaxKind::Dep) {
        let is_block = dep
            .children_with_tokens()
            .any(|e| e.kind() == SyntaxKind::LBrace);
        if is_block {
            let mut block_downstream: Option<String> = None;
            for child in dep.children() {
                if child.kind() != SyntaxKind::DepEdge {
                    continue;
                }
                let ct = sig_tokens(&child);
                if let Some(mut edge) = parse_dep_edge_tokens(&ct) {
                    disambiguate_dep_endpoint(&mut edge.upstream, schema);
                    disambiguate_dep_endpoint(&mut edge.downstream, schema);
                    let ds_tbl = edge.downstream.qualified_table();
                    if let Some(ref expected) = block_downstream {
                        if expected != &ds_tbl {
                            out.push(diag(
                                node_range(&child),
                                Severity::Error,
                                format!(
                                    "All edges in a Dep block must target the same downstream table (`{expected}`, found `{ds_tbl}`)"
                                ),
                            ));
                        }
                    } else {
                        block_downstream = Some(ds_tbl);
                    }
                    validate_dep_edge(&edge, node_range(&child), schema, &mut seen_edges, out);
                }
            }
        } else {
            let toks = sig_tokens(&dep);
            if let Some(colon) = toks.iter().position(|t| t.kind() == SyntaxKind::Colon)
                && let Some(mut edge) = parse_dep_edge_tokens(&toks[colon + 1..])
            {
                disambiguate_dep_endpoint(&mut edge.upstream, schema);
                disambiguate_dep_endpoint(&mut edge.downstream, schema);
                validate_dep_edge(&edge, node_range(&dep), schema, &mut seen_edges, out);
            }
        }
    }

    // Also validate inline `[dep: ...]` edges already projected onto `schema.deps`
    // (find tables/columns with inline dep to attach accurate spans)
    for t in root.children().filter(|n| n.kind() == SyntaxKind::Table) {
        let head = header(&t);
        let (sch, name_opt, _) = crate::cst::parse_qualified_header(&head, "table");
        let Some(tname) = name_opt else { continue };
        let tbl_ep = DepEndpoint {
            schema: sch.clone(),
            table: tname.clone(),
            column: None,
        };
        for d in crate::dep::extract_inline_deps(&head, &tbl_ep) {
            for mut edge in d.edges {
                disambiguate_dep_endpoint(&mut edge.upstream, schema);
                disambiguate_dep_endpoint(&mut edge.downstream, schema);
                validate_dep_edge(&edge, node_range(&t), schema, &mut seen_edges, out);
            }
        }
        for c in t.children().filter(|n| n.kind() == SyntaxKind::Column) {
            let ct = sig_tokens(&c);
            let Some(first) = ct.first() else { continue };
            let col_ep = DepEndpoint {
                schema: sch.clone(),
                table: tname.clone(),
                column: Some(unquote(first.text()).to_string()),
            };
            for d in crate::dep::extract_inline_deps(&ct, &col_ep) {
                for mut edge in d.edges {
                    disambiguate_dep_endpoint(&mut edge.upstream, schema);
                    disambiguate_dep_endpoint(&mut edge.downstream, schema);
                    validate_dep_edge(&edge, node_range(&c), schema, &mut seen_edges, out);
                }
            }
        }
    }
}

fn validate_dep_edge(
    edge: &DepEdge,
    span: Range<usize>,
    schema: &Schema,
    seen_edges: &mut HashSet<DepEdge>,
    out: &mut Vec<Diagnostic>,
) {
    if edge.upstream == edge.downstream {
        out.push(diag(
            span.clone(),
            Severity::Error,
            format!(
                "Self-loop Dep edge not allowed (`{}`)",
                edge.upstream.display_name()
            ),
        ));
        return;
    }
    if !seen_edges.insert(edge.clone()) {
        out.push(diag(
            span.clone(),
            Severity::Error,
            format!(
                "Duplicate Dep edge `{} -> {}`",
                edge.upstream.display_name(),
                edge.downstream.display_name()
            ),
        ));
    }
    for ep in [&edge.upstream, &edge.downstream] {
        let tbl = schema.table_by(ep.schema.as_deref(), &ep.table);
        let Some(t) = tbl else {
            out.push(diag(
                span.clone(),
                Severity::Error,
                format!("Dep references unknown table `{}`", ep.qualified_table()),
            ));
            continue;
        };
        if let Some(col) = ep.column.as_deref()
            && !t.columns.iter().any(|c| c.name == col)
        {
            out.push(diag(
                span.clone(),
                Severity::Error,
                format!(
                    "Dep references unknown column `{col}` on table `{}`",
                    t.qualified_name()
                ),
            ));
        }
    }
}
