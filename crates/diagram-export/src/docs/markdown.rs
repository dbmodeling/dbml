//! Markdown documentation: table index, Mermaid `erDiagram`, tables and enums.

use super::{
    col_badges, esc_md_cell, fk_targets_for, non_blank, ref_cardinality_label, resolve_title, slug,
    table_refs,
};
use crate::to_mermaid;
use schema::{EnumDef, Schema, Table};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;

/// Generates structured Markdown documentation for `schema`, including a table index,
/// Mermaid `erDiagram`, column/index/relationship details, enums, and `Note`s.
#[must_use]
pub fn to_markdown(schema: &Schema, title: &str) -> String {
    let title = resolve_title(title);
    let mut out = String::new();
    let _ = writeln!(out, "# {title}\n");

    if let Some(note) = non_blank(schema.project_note.as_deref()) {
        write_quote(&mut out, note);
    }

    write_summary(&mut out, schema);
    write_index(&mut out, schema);

    // Mermaid ER Diagram
    if !schema.tables.is_empty() {
        out.push_str("## Entity Relationship Diagram\n\n```mermaid\n");
        out.push_str(&to_mermaid(schema));
        out.push_str("\n```\n\n");
    }

    write_tables(&mut out, schema);

    // Enums
    if !schema.enums.is_empty() {
        out.push_str("## Enums\n\n");
        for e in &schema.enums {
            write_enum_md(&mut out, e);
        }
    }

    out
}

/// Block quote with one `> ` line per note line, followed by a blank line.
fn write_quote(out: &mut String, note: &str) {
    for line in note.lines() {
        let _ = writeln!(out, "> {line}");
    }
    out.push('\n');
}

fn write_summary(out: &mut String, schema: &Schema) {
    let total_cols: usize = schema.tables.iter().map(|t| t.columns.len()).sum();
    let _ = writeln!(
        out,
        "| Tables | Columns | Relationships | Groups | Enums |\n| ---: | ---: | ---: | ---: | ---: |\n| {} | {} | {} | {} | {} |\n",
        schema.tables.len(),
        total_cols,
        schema.refs.len(),
        schema.groups.len(),
        schema.enums.len(),
    );
}

fn write_index(out: &mut String, schema: &Schema) {
    if schema.tables.is_empty() && schema.enums.is_empty() {
        return;
    }
    out.push_str("## Table Index\n\n");
    let mut grouped: HashSet<String> = HashSet::new();
    for g in &schema.groups {
        let members: Vec<&Table> = g
            .tables
            .iter()
            .filter_map(|name| schema.table(name))
            .collect();
        if members.is_empty() {
            continue;
        }
        let _ = writeln!(out, "### Group: {}\n", g.name);
        for t in members {
            grouped.insert(t.qualified_name());
            write_index_entry(out, t);
        }
        out.push('\n');
    }
    let ungrouped: Vec<&Table> = schema
        .tables
        .iter()
        .filter(|t| !grouped.contains(&t.qualified_name()))
        .collect();
    if !ungrouped.is_empty() {
        if !grouped.is_empty() {
            out.push_str("### Ungrouped Tables\n\n");
        }
        for t in ungrouped {
            write_index_entry(out, t);
        }
        out.push('\n');
    }
    if !schema.enums.is_empty() {
        out.push_str("### Enums\n\n");
        for e in &schema.enums {
            let q = e.qualified_name();
            let anchor = format!("enum-{}", slug(&q));
            let _ = writeln!(out, "- [`{q}`](#{anchor}) ({} values)", e.values.len());
        }
        out.push('\n');
    }
}

fn write_index_entry(out: &mut String, t: &Table) {
    let q = t.qualified_name();
    let anchor = format!("table-{}", slug(&q));
    let note_preview = non_blank(t.note.as_deref())
        .map(|n| format!(" — {}", n.lines().next().unwrap_or("")))
        .unwrap_or_default();
    let _ = writeln!(
        out,
        "- [`{q}`](#{anchor}) ({} cols){note_preview}",
        t.columns.len()
    );
}

fn write_tables(out: &mut String, schema: &Schema) {
    if schema.tables.is_empty() {
        return;
    }
    let fk_targets = fk_targets_for(schema);
    out.push_str("## Tables\n\n");
    for t in &schema.tables {
        let q = t.qualified_name();
        let anchor = format!("table-{}", slug(&q));
        let _ = writeln!(out, "<a id=\"{anchor}\"></a>");
        let _ = writeln!(out, "### `{q}`\n");

        let mut meta = Vec::new();
        if let Some(s) = &t.schema {
            meta.push(format!("**Schema:** `{s}`"));
        }
        if let Some(g) = schema.group_of(&q) {
            meta.push(format!("**Group:** `{}`", g.name));
            if !g.properties.is_empty() {
                meta.push(format!(
                    "**Group properties:** {}",
                    properties_list(&g.properties)
                ));
            }
        }
        if let Some(a) = &t.alias {
            meta.push(format!("**Alias:** `{a}`"));
        }
        if !t.properties.is_empty() {
            meta.push(format!(
                "**Properties:** {}",
                properties_list(&t.properties)
            ));
        }
        if !meta.is_empty() {
            let _ = writeln!(out, "{}\n", meta.join(" · "));
        }

        if let Some(note) = non_blank(t.note.as_deref()) {
            write_quote(out, note);
        }

        write_columns(out, t, &q, &fk_targets);
        write_indexes(out, t);
        write_relationships(out, schema, &q);
        write_lineage_md(out, schema, &q);
    }
}

fn properties_list(props: &BTreeMap<String, schema::CustomProperty>) -> String {
    props
        .values()
        .map(|p| format!("`{} = {}`", p.key, p.value))
        .collect::<Vec<_>>()
        .join(", ")
}

fn write_columns(
    out: &mut String,
    t: &Table,
    q: &str,
    fk_targets: &HashMap<(String, String), Vec<(String, String)>>,
) {
    out.push_str(
        "| Column | Type | Attributes | Default | Note |\n| :--- | :--- | :--- | :--- | :--- |\n",
    );
    for c in &t.columns {
        let targets = fk_targets.get(&(q.to_owned(), c.name.clone()));
        let mut attrs: Vec<String> = col_badges(c, targets.is_some())
            .into_iter()
            .map(|b| format!("`{b}`"))
            .collect();
        if let Some(chk) = non_blank(c.check.as_deref()) {
            attrs.push(format!("`CHECK({})`", esc_md_cell(chk)));
        }
        if let Some(ts) = targets {
            for (tt, tc) in ts {
                attrs.push(format!("→ [`{tt}.{tc}`](#table-{})", slug(tt)));
            }
        }
        attrs.extend(
            c.properties
                .values()
                .map(|p| format!("`{} = {}`", esc_md_cell(&p.key), esc_md_cell(&p.value))),
        );
        let def = non_blank(c.default_value.as_deref())
            .map(|d| format!("`{}`", esc_md_cell(d)))
            .unwrap_or_default();
        let note = non_blank(c.note.as_deref())
            .map(esc_md_cell)
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "| `{}` | `{}` | {} | {} | {} |",
            esc_md_cell(&c.name),
            esc_md_cell(&c.ty),
            attrs.join(" "),
            def,
            note
        );
    }
    out.push('\n');
}

fn write_indexes(out: &mut String, t: &Table) {
    if t.indexes.is_empty() {
        return;
    }
    out.push_str(
        "**Indexes**\n\n| Columns | Flags | Type | Name |\n| :--- | :--- | :--- | :--- |\n",
    );
    for idx in &t.indexes {
        let cols: Vec<String> = idx
            .columns
            .iter()
            .map(|ic| format!("`{}`", esc_md_cell(&ic.as_dbml_str())))
            .collect();
        let mut flags = Vec::new();
        if idx.pk {
            flags.push("`PK`");
        }
        if idx.unique {
            flags.push("`UNIQUE`");
        }
        let ty = idx
            .index_type
            .map(|ty| format!("`{}`", ty.as_sql_str()))
            .unwrap_or_default();
        let name = non_blank(idx.name.as_deref())
            .map(|n| format!("`{}`", esc_md_cell(n)))
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} |",
            cols.join(", "),
            flags.join(" "),
            ty,
            name
        );
    }
    out.push('\n');
}

fn write_relationships(out: &mut String, schema: &Schema, q: &str) {
    let rels = table_refs(schema, q);
    if rels.is_empty() {
        return;
    }
    out.push_str("**Relationships**\n\n");
    for (r, from_t, to_t) in rels {
        let fc = r.from.cols().join(", ");
        let tc = r.to.cols().join(", ");
        let mut actions = Vec::new();
        if let Some(d) = r.on_delete {
            actions.push(format!("ON DELETE {}", d.as_dbml_str()));
        }
        if let Some(u) = r.on_update {
            actions.push(format!("ON UPDATE {}", u.as_dbml_str()));
        }
        let act_suffix = if actions.is_empty() {
            String::new()
        } else {
            format!(" ({})", actions.join(", "))
        };
        let _ = writeln!(
            out,
            "- [`{from_t}`](#table-{}).`{fc}` {} [`{to_t}`](#table-{}).`{tc}`{act_suffix}",
            slug(&from_t),
            ref_cardinality_label(r.kind),
            slug(&to_t),
        );
    }
    out.push('\n');
}

fn write_lineage_md(out: &mut String, schema: &Schema, q: &str) {
    let edges: Vec<(&schema::Dep, &schema::DepEdge)> = schema
        .deps
        .iter()
        .flat_map(|d| d.edges.iter().map(move |e| (d, e)))
        .filter(|(_, e)| e.upstream.qualified_table() == q || e.downstream.qualified_table() == q)
        .collect();
    if edges.is_empty() {
        return;
    }
    out.push_str("#### Data Lineage\n\n");
    for (dep, e) in edges {
        let note_suffix = non_blank(dep.note.as_deref())
            .map(|n| format!(" — {}", n.lines().next().unwrap_or("")))
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "- `{}` → `{}`{note_suffix}",
            e.upstream.display_name(),
            e.downstream.display_name(),
        );
    }
    out.push('\n');
}

fn write_enum_md(out: &mut String, e: &EnumDef) {
    let q = e.qualified_name();
    let _ = writeln!(out, "<a id=\"enum-{}\"></a>", slug(&q));
    let _ = writeln!(out, "### `{q}`\n");
    out.push_str("| Value | Note |\n| :--- | :--- |\n");
    for v in &e.values {
        let note = non_blank(v.note.as_deref())
            .map(esc_md_cell)
            .unwrap_or_default();
        let _ = writeln!(out, "| `{}` | {} |", esc_md_cell(&v.name), note);
    }
    out.push('\n');
}
