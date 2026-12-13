//! Parsing and projection of DBML Custom Properties (inline `[k: v]` and `Metadata` blocks).

use std::collections::BTreeMap;

use dbml_syntax::{
    SyntaxKind, SyntaxNode, SyntaxToken, descendant_tokens as tokens, unescape_string, unquote,
};
use schema::{CustomProperty, CustomPropertyKind, Schema};

use crate::cst::header;

/// Native bracket setting keys for `Table`.
pub(crate) const TABLE_NATIVE_KEYS: &[&str] = &["headercolor", "note", "dep"];
/// Native bracket setting keys for `Column`.
pub(crate) const COLUMN_NATIVE_KEYS: &[&str] = &[
    "pk",
    "primary",
    "fk",
    "null",
    "not",
    "unique",
    "increment",
    "default",
    "check",
    "note",
    "ref",
    "dep",
];
/// Native bracket setting keys for `TableGroup`.
pub(crate) const GROUP_NATIVE_KEYS: &[&str] = &["color", "note"];
/// Native bracket setting keys for `Ref`.
pub(crate) const REF_NATIVE_KEYS: &[&str] = &["delete", "update", "color", "note", "inactive"];
/// Native bracket setting keys for `Dep`.
pub(crate) const DEP_NATIVE_KEYS: &[&str] = &["note", "color"];

/// Parses a single typed custom-property value slice (tokens after `key:`).
///
/// Valid types per DBML spec: String (`'...'` / `"..."`), Number (`Number`),
/// Bool (`true` / `false`), or Color (`#hex`).
pub(crate) fn parse_typed_value(val_toks: &[SyntaxToken]) -> Option<(String, CustomPropertyKind)> {
    if val_toks.len() != 1 {
        return None;
    }
    let tok = &val_toks[0];
    match tok.kind() {
        SyntaxKind::Str if !tok.text().starts_with('`') => {
            Some((unescape_string(tok.text()), CustomPropertyKind::String))
        }
        SyntaxKind::Number => Some((tok.text().to_string(), CustomPropertyKind::Number)),
        SyntaxKind::Color => Some((tok.text().to_string(), CustomPropertyKind::Color)),
        SyntaxKind::Ident
            if tok.text().eq_ignore_ascii_case("true")
                || tok.text().eq_ignore_ascii_case("false") =>
        {
            Some((tok.text().to_ascii_lowercase(), CustomPropertyKind::Bool))
        }
        _ => None,
    }
}

/// Extracts custom properties from bracket tokens (`[...]`) excluding `native_keys`.
pub(crate) fn extract_inline_custom_props(
    toks: &[SyntaxToken],
    native_keys: &[&str],
) -> BTreeMap<String, CustomProperty> {
    let mut props = BTreeMap::new();
    let Some(open) = toks.iter().position(|t| t.kind() == SyntaxKind::LBracket) else {
        return props;
    };
    let close = toks[open..]
        .iter()
        .position(|t| t.kind() == SyntaxKind::RBracket)
        .map_or(toks.len(), |rel| open + rel);
    for part in toks[open + 1..close].split(|t| t.kind() == SyntaxKind::Comma) {
        let Some(first) = part.first() else { continue };
        if !matches!(first.kind(), SyntaxKind::Ident | SyntaxKind::Str) {
            continue;
        }
        let key = unquote(first.text());
        if native_keys.iter().any(|nk| key.eq_ignore_ascii_case(nk)) {
            continue;
        }
        if part.get(1).is_some_and(|t| t.kind() == SyntaxKind::Colon)
            && let Some((value, kind)) = parse_typed_value(&part[2..])
        {
            props.insert(
                key.to_string(),
                CustomProperty {
                    key: key.to_string(),
                    value,
                    kind,
                },
            );
        }
    }
    props
}

/// Applies a top-level `Metadata <Kind> <target> { key: val }` block to `schema`.
///
/// Later `Metadata` blocks overwrite earlier ones and inline properties (D13).
#[expect(
    clippy::too_many_lines,
    reason = "Applies Metadata blocks across all 5 target kinds (Table, Column, TableGroup, Ref, Dep)"
)]
pub(crate) fn apply_metadata_block(node: &SyntaxNode, schema: &mut Schema) {
    let head = header(node);
    // Header: Metadata <Kind> <target...>
    let sig: Vec<&SyntaxToken> = head
        .iter()
        .filter(|t| t.kind() != SyntaxKind::LBracket && t.kind() != SyntaxKind::RBracket)
        .collect();
    if sig.len() < 3 {
        return;
    }
    let kind_kw = sig[1].text().to_ascii_lowercase();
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
    let target = target.trim();
    if target.is_empty() {
        return;
    }

    let mut entries: Vec<(String, String, CustomPropertyKind)> = Vec::new();
    for child in node.children() {
        if !matches!(child.kind(), SyntaxKind::Column | SyntaxKind::Note) {
            continue;
        }
        let ct = tokens(&child);
        if ct.len() >= 3 && ct[1].kind() == SyntaxKind::Colon {
            let key = unquote(ct[0].text()).to_string();
            if let Some((val, kind)) = parse_typed_value(&ct[2..]) {
                entries.push((key, val, kind));
            }
        }
    }

    match kind_kw.as_str() {
        "table" => {
            if let Some(t) = find_table_mut(schema, target) {
                for (key, val, kind) in entries {
                    if key.eq_ignore_ascii_case("note") && kind == CustomPropertyKind::String {
                        t.note = Some(val);
                    } else if (key.eq_ignore_ascii_case("color")
                        || key.eq_ignore_ascii_case("headercolor"))
                        && kind == CustomPropertyKind::Color
                    {
                        t.color = Some(val);
                    } else {
                        t.properties.insert(
                            key.clone(),
                            CustomProperty {
                                key,
                                value: val,
                                kind,
                            },
                        );
                    }
                }
            }
        }
        "column" => {
            if let Some((tbl_part, col_name)) = target.rsplit_once('.')
                && let Some(t) = find_table_mut(schema, tbl_part)
                && let Some(c) = t.columns.iter_mut().find(|c| c.name == col_name)
            {
                for (key, val, kind) in entries {
                    if key.eq_ignore_ascii_case("note") && kind == CustomPropertyKind::String {
                        c.note = Some(val);
                    } else {
                        c.properties.insert(
                            key.clone(),
                            CustomProperty {
                                key,
                                value: val,
                                kind,
                            },
                        );
                    }
                }
            }
        }
        "tablegroup" => {
            if let Some(g) = schema.groups.iter_mut().find(|g| g.name == target) {
                for (key, val, kind) in entries {
                    if key.eq_ignore_ascii_case("note") && kind == CustomPropertyKind::String {
                        g.note = Some(val);
                    } else if key.eq_ignore_ascii_case("color") && kind == CustomPropertyKind::Color
                    {
                        g.color = Some(val);
                    } else {
                        g.properties.insert(
                            key.clone(),
                            CustomProperty {
                                key,
                                value: val,
                                kind,
                            },
                        );
                    }
                }
            }
        }
        "ref" => {
            for r in schema
                .refs
                .iter_mut()
                .filter(|r| r.name.as_deref() == Some(target))
            {
                for (key, val, kind) in &entries {
                    r.properties.insert(
                        key.clone(),
                        CustomProperty {
                            key: key.clone(),
                            value: val.clone(),
                            kind: *kind,
                        },
                    );
                }
            }
        }
        "dep" => {
            for d in schema
                .deps
                .iter_mut()
                .filter(|d| d.name.as_deref() == Some(target))
            {
                for (key, val, kind) in &entries {
                    if key.eq_ignore_ascii_case("note") && *kind == CustomPropertyKind::String {
                        d.note = Some(val.clone());
                    } else if key.eq_ignore_ascii_case("color")
                        && *kind == CustomPropertyKind::Color
                    {
                        d.color = Some(val.clone());
                    } else {
                        d.properties.insert(
                            key.clone(),
                            CustomProperty {
                                key: key.clone(),
                                value: val.clone(),
                                kind: *kind,
                            },
                        );
                    }
                }
            }
        }
        _ => {}
    }
}

fn find_table_mut<'a>(schema: &'a mut Schema, target: &str) -> Option<&'a mut schema::Table> {
    let target = target.strip_prefix("public.").unwrap_or(target);
    let idx = if let Some((sch, tbl)) = target.split_once('.') {
        schema
            .tables
            .iter()
            .position(|t| t.schema.as_deref() == Some(sch) && t.name == tbl)
    } else {
        schema
            .tables
            .iter()
            .position(|t| t.schema.is_none() && t.name == target)
            .or_else(|| schema.tables.iter().position(|t| t.name == target))
    }?;
    schema.tables.get_mut(idx)
}
