//! Minimal textual edits for DBML Custom Properties (inline `[k: v]` and `Metadata` blocks, D13).

use dbml_syntax::{SyntaxKind, SyntaxNode, descendant_tokens as sig, parse, unquote};

use crate::model::{apply, find_effective_column, find_table, line_of};

/// Target element for setting or removing a DBML custom property.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropertyTarget<'a> {
    /// A table (`[schema.]table`).
    Table(&'a str),
    /// A column on a table (`[schema.]table`, `column`).
    Column {
        /// Qualified or bare table name.
        table: &'a str,
        /// Column name.
        column: &'a str,
    },
    /// A `TableGroup` by name.
    Group(&'a str),
}

/// Sets (`Some(value_literal)`) or removes (`None`) a custom property `key` on `target`.
///
/// Follows D13: if the key already lives in a `Metadata` block for `target`, edits that block in
/// place; otherwise edits the inline `[...]` settings without normalizing existing syntax.
#[must_use]
pub(crate) fn set_custom_property(
    text: &str,
    target: PropertyTarget<'_>,
    key: &str,
    value_literal: Option<&str>,
) -> Option<String> {
    let root = parse(text).syntax();

    // 1. Check if the key already exists in a `Metadata <Kind> <target>` block (last one wins)
    if let Some(patched) = try_edit_in_metadata(&root, text, &target, key, value_literal) {
        return Some(patched);
    }

    // 2. Otherwise edit inline `[...]` on the target CST node
    match target {
        PropertyTarget::Table(tbl) => {
            let t = find_table(&root, tbl)?;
            edit_header_bracket_prop(text, &t, key, value_literal)
        }
        PropertyTarget::Column { table, column } => {
            let t = find_table(&root, table)?;
            let (c, _) = find_effective_column(&root, &t, column)?;
            edit_column_bracket_prop(text, &c, key, value_literal)
        }
        PropertyTarget::Group(grp) => {
            let g = root
                .children()
                .filter(|n| n.kind() == SyntaxKind::TableGroup)
                .find(|n| {
                    n.children_with_tokens()
                        .filter_map(rowan::NodeOrToken::into_token)
                        .filter(|k| matches!(k.kind(), SyntaxKind::Ident | SyntaxKind::Str))
                        .nth(1)
                        .is_some_and(|k| unquote(k.text()) == grp)
                })?;
            edit_header_bracket_prop(text, &g, key, value_literal)
        }
    }
}

fn try_edit_in_metadata(
    root: &SyntaxNode,
    text: &str,
    target: &PropertyTarget<'_>,
    key: &str,
    value_literal: Option<&str>,
) -> Option<String> {
    let (want_kind, want_target) = match target {
        PropertyTarget::Table(t) => ("table", (*t).to_string()),
        PropertyTarget::Column { table, column } => ("column", format!("{table}.{column}")),
        PropertyTarget::Group(g) => ("tablegroup", (*g).to_string()),
    };

    let mut matched_entry: Option<SyntaxNode> = None;
    for meta in root.children().filter(|n| n.kind() == SyntaxKind::Metadata) {
        let head: Vec<_> = meta
            .children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .filter(|k| !k.kind().is_trivia())
            .take_while(|k| k.kind() != SyntaxKind::LBrace)
            .collect();
        if head.len() < 3 || !head[1].text().eq_ignore_ascii_case(want_kind) {
            continue;
        }
        let tgt: String = head[2..]
            .iter()
            .map(|t| {
                if t.kind() == SyntaxKind::Str {
                    unquote(t.text())
                } else {
                    t.text()
                }
            })
            .collect();
        let tgt_clean = tgt.trim().strip_prefix("public.").unwrap_or(tgt.trim());
        if tgt_clean != want_target {
            continue;
        }
        for child in meta.children() {
            if !matches!(child.kind(), SyntaxKind::Column | SyntaxKind::Note) {
                continue;
            }
            let ct = sig(&child);
            if ct.len() >= 3
                && ct[1].kind() == SyntaxKind::Colon
                && unquote(ct[0].text()).eq_ignore_ascii_case(key)
            {
                matched_entry = Some(child);
            }
        }
    }

    let entry = matched_entry?;
    let r = usize::from(entry.text_range().start())..usize::from(entry.text_range().end());
    match value_literal {
        Some(val) => Some(apply(text, vec![(r, format!("{key}: {val}"))])),
        None => Some(apply(text, vec![(line_of(text, r), String::new())])),
    }
}

fn edit_header_bracket_prop(
    text: &str,
    node: &SyntaxNode,
    key: &str,
    value_literal: Option<&str>,
) -> Option<String> {
    let head: Vec<_> = node
        .children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|k| !k.kind().is_trivia())
        .take_while(|k| k.kind() != SyntaxKind::LBrace)
        .collect();
    let lbrace = node
        .children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .find(|k| k.kind() == SyntaxKind::LBrace)?;
    let open = head.iter().position(|k| k.kind() == SyntaxKind::LBracket);
    let close = head.iter().position(|k| k.kind() == SyntaxKind::RBracket);

    match (open, close) {
        (Some(o), Some(cl)) if o < cl => {
            let start = usize::from(head[o].text_range().end());
            let end = usize::from(head[cl].text_range().start());
            let mut parts: Vec<String> = text[start..end]
                .split(',')
                .map(|p| p.trim().to_string())
                .filter(|p| {
                    !p.is_empty()
                        && !p
                            .split(':')
                            .next()
                            .is_some_and(|k| unquote(k.trim()).eq_ignore_ascii_case(key))
                })
                .collect();
            if let Some(val) = value_literal {
                parts.push(format!("{key}: {val}"));
            }
            if parts.is_empty() {
                let mut del_start = usize::from(head[o].text_range().start());
                if del_start > 0 && text.as_bytes()[del_start - 1] == b' ' {
                    del_start -= 1;
                }
                let del_end = usize::from(head[cl].text_range().end());
                Some(apply(text, vec![(del_start..del_end, String::new())]))
            } else {
                Some(apply(text, vec![(start..end, parts.join(", "))]))
            }
        }
        _ => {
            let val = value_literal?;
            let at = usize::from(lbrace.text_range().start());
            let mut ins = at;
            while ins > 0 && text.as_bytes()[ins - 1] == b' ' {
                ins -= 1;
            }
            Some(apply(text, vec![(ins..ins, format!(" [{key}: {val}]"))]))
        }
    }
}

fn edit_column_bracket_prop(
    text: &str,
    col_node: &SyntaxNode,
    key: &str,
    value_literal: Option<&str>,
) -> Option<String> {
    let toks = sig(col_node);
    let open = toks.iter().position(|k| k.kind() == SyntaxKind::LBracket);
    let close = toks.iter().position(|k| k.kind() == SyntaxKind::RBracket);

    match (open, close) {
        (Some(o), Some(cl)) if o < cl => {
            let start = usize::from(toks[o].text_range().end());
            let end = usize::from(toks[cl].text_range().start());
            let mut parts: Vec<String> = text[start..end]
                .split(',')
                .map(|p| p.trim().to_string())
                .filter(|p| {
                    !p.is_empty()
                        && !p
                            .split(':')
                            .next()
                            .is_some_and(|k| unquote(k.trim()).eq_ignore_ascii_case(key))
                })
                .collect();
            if let Some(val) = value_literal {
                parts.push(format!("{key}: {val}"));
            }
            if parts.is_empty() {
                let mut del_start = usize::from(toks[o].text_range().start());
                if del_start > 0 && text.as_bytes()[del_start - 1] == b' ' {
                    del_start -= 1;
                }
                let del_end = usize::from(toks[cl].text_range().end());
                Some(apply(text, vec![(del_start..del_end, String::new())]))
            } else {
                Some(apply(text, vec![(start..end, parts.join(", "))]))
            }
        }
        _ => {
            let val = value_literal?;
            let last_end = usize::from(toks.last()?.text_range().end());
            Some(apply(
                text,
                vec![(last_end..last_end, format!(" [{key}: {val}]"))],
            ))
        }
    }
}
