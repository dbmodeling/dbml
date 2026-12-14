//! Self-contained HTML documentation: sidebar, diagram card, entity cards and embedded assets.

use super::{
    col_badges, esc_html, fk_targets_for, non_blank, ref_cardinality_badge, resolve_title, slug,
    table_refs, table_search_blob,
};
use schema::{EnumDef, Schema, Table};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

/// Stylesheet embedded in the generated page (`assets/docs.css`).
const DOCS_CSS: &str = include_str!("assets/docs.css");
/// Script (theme toggle, search, diagram pan/zoom) embedded in the generated page.
const DOCS_JS: &str = include_str!("assets/docs.js");

/// Generates a self-contained, zero-dependency static HTML documentation page for `schema`
/// with live search, collapsible group/table sidebar, column/index/note details, and an
/// embedded interactive SVG diagram.
#[must_use]
pub fn to_html(schema: &Schema, svg: &str, title: &str) -> String {
    let title = resolve_title(title);
    let total_cols: usize = schema.tables.iter().map(|t| t.columns.len()).sum();
    let sidebar = sidebar_html(schema);
    let body = body_html(schema, svg);

    format!(
        r#"<!DOCTYPE html>
<html lang="en" data-theme="dark">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>{title_esc}</title>
<style>
{css}</style>
</head>
<body>
<div class="layout">
  <aside class="sidebar">
    <div class="brand">
      <h1 title="{title_esc}">{title_esc}</h1>
      <button type="button" class="theme-btn" id="theme-toggle">Light</button>
    </div>
    <div class="stats">{tables_cnt} tables · {cols_cnt} cols · {refs_cnt} refs · {enums_cnt} enums</div>
    <input id="doc-search" type="search" placeholder="Search tables, columns, enums…" autocomplete="off" />
    <nav id="doc-nav">{sidebar}</nav>
  </aside>
  <main class="main">{body}</main>
</div>
<script>
{js}</script>
</body>
</html>
"#,
        title_esc = esc_html(title),
        css = DOCS_CSS,
        js = DOCS_JS,
        tables_cnt = schema.tables.len(),
        cols_cnt = total_cols,
        refs_cnt = schema.refs.len(),
        enums_cnt = schema.enums.len(),
        sidebar = sidebar,
        body = body,
    )
}

fn sidebar_html(schema: &Schema) -> String {
    let mut sidebar = String::new();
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
        let _ = writeln!(
            sidebar,
            "<details class=\"nav-group\" open><summary>{} <span class=\"cnt\">{}</span></summary><ul>",
            esc_html(&g.name),
            members.len()
        );
        for t in members {
            grouped.insert(t.qualified_name());
            sidebar_table_item(&mut sidebar, t);
        }
        sidebar.push_str("</ul></details>");
    }

    let ungrouped: Vec<&Table> = schema
        .tables
        .iter()
        .filter(|t| !grouped.contains(&t.qualified_name()))
        .collect();
    if !ungrouped.is_empty() {
        let label = if grouped.is_empty() {
            "Tables"
        } else {
            "Ungrouped"
        };
        let _ = writeln!(
            sidebar,
            "<details class=\"nav-group\" open><summary>{label} <span class=\"cnt\">{}</span></summary><ul>",
            ungrouped.len()
        );
        for t in ungrouped {
            sidebar_table_item(&mut sidebar, t);
        }
        sidebar.push_str("</ul></details>");
    }

    if !schema.enums.is_empty() {
        let _ = writeln!(
            sidebar,
            "<details class=\"nav-group\" open><summary>Enums <span class=\"cnt\">{}</span></summary><ul>",
            schema.enums.len()
        );
        for e in &schema.enums {
            let q = e.qualified_name();
            let _ = writeln!(
                sidebar,
                "<li data-search=\"{}\"><a href=\"#enum-{}\">{}</a></li>",
                esc_html(&enum_search_blob(e)),
                slug(&q),
                esc_html(&q),
            );
        }
        sidebar.push_str("</ul></details>");
    }
    sidebar
}

fn sidebar_table_item(sidebar: &mut String, t: &Table) {
    let q = t.qualified_name();
    let _ = writeln!(
        sidebar,
        "<li data-search=\"{}\"><a href=\"#table-{}\">{}</a></li>",
        esc_html(&table_search_blob(t)),
        slug(&q),
        esc_html(&q),
    );
}

/// Lower-cased text the HTML live search matches against for an enum.
fn enum_search_blob(e: &EnumDef) -> String {
    let vals: Vec<&str> = e.values.iter().map(|v| v.name.as_str()).collect();
    format!("{} {}", e.qualified_name(), vals.join(" ")).to_ascii_lowercase()
}

/// Escaped text with line breaks turned into `<br>`.
fn multiline_html(s: &str) -> String {
    esc_html(s).replace('\n', "<br>")
}

fn body_html(schema: &Schema, svg: &str) -> String {
    let mut body = String::new();

    if let Some(note) = non_blank(schema.project_note.as_deref()) {
        let _ = writeln!(
            body,
            "<div class=\"project-note\">{}</div>",
            multiline_html(note)
        );
    }

    // Interactive SVG Diagram panel
    if !svg.trim().is_empty() {
        write_diagram_card(&mut body, svg);
    }

    let fk_targets = fk_targets_for(schema);
    for t in &schema.tables {
        write_table_card(&mut body, schema, t, &fk_targets);
    }
    for e in &schema.enums {
        write_enum_card(&mut body, e);
    }
    body
}

fn write_diagram_card(body: &mut String, svg: &str) {
    let _ = writeln!(
        body,
        "<section class=\"diagram-card\" id=\"diagram\">\
         <div class=\"diagram-bar\">\
           <span class=\"diagram-title\">ER Diagram</span>\
           <div class=\"diagram-controls\">\
             <button type=\"button\" data-zoom=\"-1\" title=\"Zoom out\">−</button>\
             <button type=\"button\" data-zoom=\"0\" title=\"Reset zoom\">100%</button>\
             <button type=\"button\" data-zoom=\"1\" title=\"Zoom in\">+</button>\
             <button type=\"button\" id=\"toggle-diagram\" title=\"Collapse/expand\">Hide</button>\
           </div>\
         </div>\
         <div class=\"diagram-stage\" id=\"diagram-stage\">\
           <div class=\"diagram-inner\" id=\"diagram-inner\">{svg}</div>\
         </div>\
         </section>"
    );
}

fn write_table_card(
    body: &mut String,
    schema: &Schema,
    t: &Table,
    fk_targets: &HashMap<(String, String), Vec<(String, String)>>,
) {
    let q = t.qualified_name();
    let _ = writeln!(
        body,
        "<article class=\"entity-card\" id=\"table-{}\" data-search=\"{}\">",
        slug(&q),
        esc_html(&table_search_blob(t))
    );
    let _ = write!(
        body,
        "<header class=\"entity-head\"><h2>{}</h2><div class=\"meta\">",
        esc_html(&q)
    );
    if let Some(s) = &t.schema {
        let _ = write!(body, "<span class=\"pill\">schema: {}</span>", esc_html(s));
    }
    if let Some(g) = schema.group_of(&q) {
        let _ = write!(
            body,
            "<span class=\"pill\">group: {}</span>",
            esc_html(&g.name)
        );
        for prop in g.properties.values() {
            let _ = write!(
                body,
                "<span class=\"pill\">group {} = {}</span>",
                esc_html(&prop.key),
                esc_html(&prop.value)
            );
        }
    }
    if let Some(a) = &t.alias {
        let _ = write!(body, "<span class=\"pill\">as {}</span>", esc_html(a));
    }
    for prop in t.properties.values() {
        let _ = write!(
            body,
            "<span class=\"pill\">{} = {}</span>",
            esc_html(&prop.key),
            esc_html(&prop.value)
        );
    }
    let _ = write!(
        body,
        "<span class=\"pill\">{} cols</span></div></header>",
        t.columns.len()
    );

    if let Some(note) = non_blank(t.note.as_deref()) {
        let _ = writeln!(
            body,
            "<p class=\"entity-note\">{}</p>",
            multiline_html(note)
        );
    }

    write_columns_table(body, t, &q, fk_targets);
    write_indexes(body, t);
    write_relationships(body, schema, &q);
    write_lineage_html(body, schema, &q);

    body.push_str("</article>");
}

fn write_columns_table(
    body: &mut String,
    t: &Table,
    q: &str,
    fk_targets: &HashMap<(String, String), Vec<(String, String)>>,
) {
    body.push_str("<div class=\"tbl-wrap\"><table><thead><tr><th>Column</th><th>Type</th><th>Constraints</th><th>Default</th><th>Note</th></tr></thead><tbody>");
    for c in &t.columns {
        let targets = fk_targets.get(&(q.to_owned(), c.name.clone()));
        let mut badges_html = String::new();
        for b in col_badges(c, targets.is_some()) {
            let cls = b.to_ascii_lowercase();
            let _ = write!(badges_html, "<span class=\"badge b-{cls}\">{b}</span>");
        }
        if let Some(chk) = non_blank(c.check.as_deref()) {
            let _ = write!(
                badges_html,
                "<span class=\"badge b-chk\" title=\"CHECK ({})\">CHK</span>",
                esc_html(chk)
            );
        }
        if let Some(ts) = targets {
            for (tt, tc) in ts {
                let _ = write!(
                    badges_html,
                    " <a class=\"fk-link\" href=\"#table-{}\">→ {}.{}</a>",
                    slug(tt),
                    esc_html(tt),
                    esc_html(tc)
                );
            }
        }
        for prop in c.properties.values() {
            let _ = write!(
                badges_html,
                " <code>{} = {}</code>",
                esc_html(&prop.key),
                esc_html(&prop.value)
            );
        }
        let def = non_blank(c.default_value.as_deref())
            .map(|d| format!("<code>{}</code>", esc_html(d)))
            .unwrap_or_default();
        let note = non_blank(c.note.as_deref())
            .map(multiline_html)
            .unwrap_or_default();
        let _ = writeln!(
            body,
            "<tr><td class=\"col-name\"><code>{}</code></td><td><code class=\"col-ty\">{}</code></td><td>{}</td><td>{}</td><td class=\"col-note\">{}</td></tr>",
            esc_html(&c.name),
            esc_html(&c.ty),
            badges_html,
            def,
            note
        );
    }
    body.push_str("</tbody></table></div>");
}

fn write_indexes(body: &mut String, t: &Table) {
    if t.indexes.is_empty() {
        return;
    }
    body.push_str("<div class=\"sub-sec\"><h3>Indexes</h3><ul class=\"idx-list\">");
    for idx in &t.indexes {
        let cols: Vec<String> = idx
            .columns
            .iter()
            .map(|ic| format!("<code>{}</code>", esc_html(&ic.as_dbml_str())))
            .collect();
        let mut tags = String::new();
        if idx.pk {
            tags.push_str("<span class=\"badge b-pk\">PK</span>");
        }
        if idx.unique {
            tags.push_str("<span class=\"badge b-uk\">UNIQUE</span>");
        }
        if let Some(ty) = idx.index_type {
            let _ = write!(tags, "<span class=\"pill\">{}</span>", ty.as_sql_str());
        }
        if let Some(name) = non_blank(idx.name.as_deref()) {
            let _ = write!(tags, "<span class=\"pill\">{}</span>", esc_html(name));
        }
        let _ = writeln!(body, "<li>{} {tags}</li>", cols.join(", "));
    }
    body.push_str("</ul></div>");
}

fn write_relationships(body: &mut String, schema: &Schema, q: &str) {
    let rels = table_refs(schema, q);
    if rels.is_empty() {
        return;
    }
    body.push_str("<div class=\"sub-sec\"><h3>Relationships</h3><ul class=\"rel-list\">");
    for (r, from_t, to_t) in rels {
        let fc = r.from.cols().join(", ");
        let tc = r.to.cols().join(", ");
        let mut actions = String::new();
        if let Some(d) = r.on_delete {
            let _ = write!(
                actions,
                " <span class=\"pill\">ON DELETE {}</span>",
                d.as_dbml_str()
            );
        }
        if let Some(u) = r.on_update {
            let _ = write!(
                actions,
                " <span class=\"pill\">ON UPDATE {}</span>",
                u.as_dbml_str()
            );
        }
        let _ = writeln!(
            body,
            "<li><a href=\"#table-{}\"><code>{}.{}</code></a> <span class=\"badge b-fk\">{}</span> <a href=\"#table-{}\"><code>{}.{}</code></a>{actions}</li>",
            slug(&from_t),
            esc_html(&from_t),
            esc_html(&fc),
            ref_cardinality_badge(r.kind),
            slug(&to_t),
            esc_html(&to_t),
            esc_html(&tc),
        );
    }
    body.push_str("</ul></div>");
}

fn write_lineage_html(body: &mut String, schema: &Schema, q: &str) {
    let edges: Vec<(&schema::Dep, &schema::DepEdge)> = schema
        .deps
        .iter()
        .flat_map(|d| d.edges.iter().map(move |e| (d, e)))
        .filter(|(_, e)| e.upstream.qualified_table() == q || e.downstream.qualified_table() == q)
        .collect();
    if edges.is_empty() {
        return;
    }
    body.push_str("<div class=\"sub-block\"><h3>Data Lineage</h3><ul class=\"rel-list\">");
    for (dep, e) in edges {
        let note_suffix = non_blank(dep.note.as_deref())
            .map(|n| format!(" — {}", esc_html(n.lines().next().unwrap_or(""))))
            .unwrap_or_default();
        let _ = write!(
            body,
            "<li><code>{}</code> → <code>{}</code>{note_suffix}</li>",
            esc_html(&e.upstream.display_name()),
            esc_html(&e.downstream.display_name()),
        );
    }
    body.push_str("</ul></div>");
}

fn write_enum_card(body: &mut String, e: &EnumDef) {
    let q = e.qualified_name();
    let _ = writeln!(
        body,
        "<article class=\"entity-card\" id=\"enum-{}\" data-search=\"{}\">\
         <header class=\"entity-head\"><h2>{}</h2><div class=\"meta\"><span class=\"pill\">ENUM</span><span class=\"pill\">{} values</span></div></header>\
         <div class=\"tbl-wrap\"><table><thead><tr><th>Value</th><th>Note</th></tr></thead><tbody>",
        slug(&q),
        esc_html(&enum_search_blob(e)),
        esc_html(&q),
        e.values.len()
    );
    for v in &e.values {
        let note = non_blank(v.note.as_deref())
            .map(multiline_html)
            .unwrap_or_default();
        let _ = writeln!(
            body,
            "<tr><td><code>{}</code></td><td class=\"col-note\">{}</td></tr>",
            esc_html(&v.name),
            note
        );
    }
    body.push_str("</tbody></table></div></article>");
}
