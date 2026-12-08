//! Static navigable documentation generator (Markdown and self-contained HTML) from a [`Schema`].

mod html;
mod markdown;
#[cfg(test)]
mod tests;

use schema::{Column, Ref, RefKind, Schema, Table};
use std::collections::HashMap;

pub use html::to_html;
pub use markdown::to_markdown;

const DEFAULT_TITLE: &str = "Database Documentation";

/// Empty or blank titles fall back to [`DEFAULT_TITLE`]; otherwise the title is trimmed.
fn resolve_title(title: &str) -> &str {
    if title.trim().is_empty() {
        DEFAULT_TITLE
    } else {
        title.trim()
    }
}

/// Trimmed text, or `None` when it is absent or blank.
fn non_blank(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|s| !s.is_empty())
}

fn slug(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_dash = false;
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

fn esc_md_cell(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace("\r\n", "<br>")
        .replace(['\n', '\r'], "<br>")
}

fn esc_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn ref_cardinality_label(kind: RefKind) -> &'static str {
    match kind {
        RefKind::ManyToOne => "N:1 (`>`)",
        RefKind::OneToMany => "1:N (`<`)",
        RefKind::OneToOne => "1:1 (`-`)",
        RefKind::ManyToMany => "N:N (`<>`)",
    }
}

fn ref_cardinality_badge(kind: RefKind) -> &'static str {
    match kind {
        RefKind::ManyToOne => "N:1",
        RefKind::OneToMany => "1:N",
        RefKind::OneToOne => "1:1",
        RefKind::ManyToMany => "N:N",
    }
}

fn fk_targets_for(schema: &Schema) -> HashMap<(String, String), Vec<(String, String)>> {
    let mut map: HashMap<(String, String), Vec<(String, String)>> = HashMap::new();
    for r in &schema.refs {
        let from_t = schema
            .table(&r.from.qualified_table())
            .map_or_else(|| r.from.qualified_table(), Table::qualified_name);
        let to_t = schema
            .table(&r.to.qualified_table())
            .map_or_else(|| r.to.qualified_table(), Table::qualified_name);
        for (fc, tc) in r.from.cols().into_iter().zip(r.to.cols()) {
            map.entry((from_t.clone(), fc.to_string()))
                .or_default()
                .push((to_t.clone(), tc.to_string()));
        }
    }
    map
}

fn table_refs<'a>(schema: &'a Schema, qname: &str) -> Vec<(&'a Ref, String, String)> {
    schema
        .refs
        .iter()
        .filter_map(|r| {
            let from_t = schema
                .table(&r.from.qualified_table())
                .map_or_else(|| r.from.qualified_table(), Table::qualified_name);
            let to_t = schema
                .table(&r.to.qualified_table())
                .map_or_else(|| r.to.qualified_table(), Table::qualified_name);
            if from_t == qname || to_t == qname {
                Some((r, from_t, to_t))
            } else {
                None
            }
        })
        .collect()
}

fn col_badges(col: &Column, is_fk: bool) -> Vec<&'static str> {
    let mut badges = Vec::new();
    if col.pk {
        badges.push("PK");
    }
    if col.fk || is_fk {
        badges.push("FK");
    }
    if col.unique {
        badges.push("UK");
    }
    if col.not_null {
        badges.push("NN");
    }
    if col.increment {
        badges.push("INC");
    }
    badges
}

/// Lower-cased text the HTML live search matches against for a table card.
fn table_search_blob(t: &Table) -> String {
    let mut parts = vec![t.qualified_name()];
    if let Some(note) = &t.note {
        parts.push(note.clone());
    }
    for c in &t.columns {
        parts.push(c.name.clone());
        parts.push(c.ty.clone());
        if let Some(n) = &c.note {
            parts.push(n.clone());
        }
    }
    parts.join(" ").to_ascii_lowercase()
}
