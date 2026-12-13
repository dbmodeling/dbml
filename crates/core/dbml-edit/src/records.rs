//! Minimal textual edits for DBML `Records` blocks (Task 4.5).

use std::fmt::Write as _;

use dbml_syntax::{SyntaxKind, SyntaxNode, descendant_tokens as sig, parse, unquote};

use crate::model::{apply, find_table, line_of, table_qualified_name};

/// Finds the `SyntaxKind::Records` node belonging to `table` (nested inside `Table` or top-level).
fn find_records_block(root: &SyntaxNode, table: &str) -> Option<SyntaxNode> {
    if let Some(t) = find_table(root, table)
        && let Some(rec) = t.children().find(|n| n.kind() == SyntaxKind::Records)
    {
        return Some(rec);
    }
    let bare = table.rsplit_once('.').map_or(table, |(_, t)| t);
    for rec in root.children().filter(|n| n.kind() == SyntaxKind::Records) {
        if let Some(target) = top_level_records_target(&rec)
            && (target == table || (!table.contains('.') && target == bare))
        {
            return Some(rec);
        }
    }
    None
}

fn top_level_records_target(rec: &SyntaxNode) -> Option<String> {
    let head: Vec<_> = rec
        .children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|k| !k.kind().is_trivia())
        .take_while(|k| k.kind() != SyntaxKind::LBrace && k.kind() != SyntaxKind::LParen)
        .collect();
    let rest = if head
        .first()
        .is_some_and(|k| k.text().eq_ignore_ascii_case("records"))
    {
        &head[1..]
    } else {
        &head[..]
    };
    let parts: Vec<&str> = rest
        .iter()
        .filter(|k| matches!(k.kind(), SyntaxKind::Ident | SyntaxKind::Str))
        .map(|k| unquote(k.text()))
        .collect();
    match parts.len() {
        1 => Some(parts[0].to_string()),
        2 => Some(format!("{}.{}", parts[0], parts[1])),
        _ => None,
    }
}

fn format_row(values: &[&str]) -> String {
    values
        .iter()
        .map(|v| v.trim())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Appends a new row to the `Records` block of `table`, creating a top-level `records` block
/// if the table does not have one yet.
#[must_use]
pub(crate) fn add_record_row(
    text: &str,
    table: &str,
    columns: &[&str],
    values: &[&str],
) -> Option<String> {
    let root = parse(text).syntax();
    let t_node = find_table(&root, table)?;
    let row_text = format_row(values);

    if let Some(rec) = find_records_block(&root, table) {
        let close = rec
            .children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .find(|k| k.kind() == SyntaxKind::RBrace)?;
        let close_start = usize::from(close.text_range().start());
        let line_start = text[..close_start].rfind('\n').map_or(0, |i| i + 1);
        let base_indent: String = text[line_start..close_start]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let row_indent = format!("{base_indent}  ");
        let insert_at = line_start;
        let prefix = if text[line_start..close_start].trim().is_empty() {
            format!("{row_indent}{row_text}\n")
        } else {
            // Single-line `records users(id) { }`
            return Some(apply(
                text,
                vec![(
                    close_start..close_start,
                    format!("\n{row_indent}{row_text}\n{base_indent}"),
                )],
            ));
        };
        return Some(apply(text, vec![(insert_at..insert_at, prefix)]));
    }

    // No Records block exists yet: append a new top-level block
    let qname = table_qualified_name(&t_node).unwrap_or_else(|| table.to_string());
    let cols_str = if columns.is_empty() {
        t_node
            .children()
            .filter(|n| n.kind() == SyntaxKind::Column)
            .filter_map(|c| sig(&c).first().map(|k| unquote(k.text()).to_string()))
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        columns.join(", ")
    };
    let mut out = text.trim_end().to_string();
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    let _ = write!(out, "records {qname}({cols_str}) {{\n  {row_text}\n}}\n");
    Some(out)
}

/// Replaces the `row_index`-th row inside `table`'s `Records` block with `values`.
#[must_use]
pub(crate) fn update_record_row(
    text: &str,
    table: &str,
    row_index: usize,
    values: &[&str],
) -> Option<String> {
    let root = parse(text).syntax();
    let rec = find_records_block(&root, table)?;
    let row = rec
        .children()
        .filter(|n| n.kind() == SyntaxKind::RecordRow)
        .nth(row_index)?;
    let r = usize::from(row.text_range().start())..usize::from(row.text_range().end());
    Some(apply(text, vec![(r, format_row(values))]))
}

/// Deletes the `row_index`-th row inside `table`'s `Records` block.
#[must_use]
pub(crate) fn delete_record_row(text: &str, table: &str, row_index: usize) -> Option<String> {
    let root = parse(text).syntax();
    let rec = find_records_block(&root, table)?;
    let row = rec
        .children()
        .filter(|n| n.kind() == SyntaxKind::RecordRow)
        .nth(row_index)?;
    let r = line_of(
        text,
        usize::from(row.text_range().start())..usize::from(row.text_range().end()),
    );
    Some(apply(text, vec![(r, String::new())]))
}
