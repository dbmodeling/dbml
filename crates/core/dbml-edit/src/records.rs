//! Minimal textual edits for DBML `Records` blocks (Task 4.5).

use std::fmt::Write as _;

use dbml_syntax::{SyntaxKind, SyntaxNode, descendant_tokens as sig, parse, unquote};

use crate::model::{
    apply, bare_table_name, effective_columns, find_effective_column, find_table, line_of, range,
    records_header_columns, table_qualified_name,
};
use crate::props::{is_closed_string, quoted};

const NULL_LITERAL: &str = "null";

/// Finds the `SyntaxKind::Records` node belonging to `table` (nested inside `Table` or top-level).
pub(crate) fn find_records_block(root: &SyntaxNode, table: &str) -> Option<SyntaxNode> {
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

/// Columns of a `Records` block: the explicit list, or every column of the table in order.
fn block_columns(root: &SyntaxNode, table: &SyntaxNode, rec: &SyntaxNode) -> Vec<String> {
    match records_header_columns(rec) {
        Some(toks) => toks.iter().map(|k| unquote(k.text()).to_string()).collect(),
        None => effective_columns(root, table)
            .into_iter()
            .map(|(name, _)| name)
            .collect(),
    }
}

/// Reorders `values` (named by `columns`) to the columns of the existing block, filling gaps with
/// `null`. Returns `None` when a real value has no matching column, instead of dropping it.
/// Without `columns`, `values` are already in block order.
fn align_values<'a>(
    block_columns: &[String],
    columns: &[&str],
    values: &[&'a str],
) -> Option<Vec<&'a str>> {
    if columns.is_empty() {
        return Some(values.to_vec());
    }
    let is_null = |v: &str| v.trim().is_empty() || v.trim().eq_ignore_ascii_case(NULL_LITERAL);
    let loses_value = columns
        .iter()
        .zip(values)
        .any(|(c, v)| !is_null(v) && !block_columns.iter().any(|b| b == c));
    if loses_value {
        return None;
    }
    Some(
        block_columns
            .iter()
            .map(|b| {
                columns
                    .iter()
                    .zip(values)
                    .find(|(c, _)| *c == b)
                    .map_or(NULL_LITERAL, |(_, v)| *v)
            })
            .collect(),
    )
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

    if let Some(rec) = find_records_block(&root, table) {
        let row_text = format_row(&align_values(
            &block_columns(&root, &t_node, &rec),
            columns,
            values,
        )?);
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
        effective_columns(&root, &t_node)
            .into_iter()
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        columns.join(", ")
    };
    let row_text = format_row(values);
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

/// Converts what the user typed into a valid `Records` literal. Literals stay as they are (a bare
/// number or boolean only when the column is not textual); empty means `null`; the rest is quoted.
fn record_literal(input: &str, textual_column: bool, enum_names: &[String]) -> String {
    let input = input.trim();
    if input.is_empty() {
        return NULL_LITERAL.to_string();
    }
    let toks = sig(&parse(input).syntax());
    let is_literal = match toks.as_slice() {
        [t] => match t.kind() {
            SyntaxKind::Number => !textual_column,
            SyntaxKind::Str => is_closed_string(t.text()),
            SyntaxKind::Ident => {
                t.text().eq_ignore_ascii_case(NULL_LITERAL)
                    || (!textual_column
                        && (t.text().eq_ignore_ascii_case("true")
                            || t.text().eq_ignore_ascii_case("false")))
            }
            _ => false,
        },
        // `Enum.valor` ou `schema.Enum.valor`
        [.., name, dot, _] if dot.text() == "." => {
            enum_names.iter().any(|e| e == unquote(name.text()))
        }
        _ => false,
    };
    if is_literal {
        input.to_string()
    } else {
        quoted(input)
    }
}

/// Type-name fragments of columns whose unquoted input is always text.
const TEXTUAL_TYPES: &[&str] = &["char", "text", "string", "clob"];

fn is_textual_column(root: &SyntaxNode, table: &SyntaxNode, column: &str) -> bool {
    find_effective_column(root, table, column)
        .and_then(|(node, _)| sig(&node).get(1).map(|t| t.text().to_ascii_lowercase()))
        .is_some_and(|ty| TEXTUAL_TYPES.iter().any(|t| ty.contains(t)))
}

/// Replaces one cell of `table`'s `Records` block with `input`, typed by the user.
#[must_use]
pub(crate) fn update_record_cell(
    text: &str,
    table: &str,
    row_index: usize,
    column_index: usize,
    input: &str,
) -> Option<String> {
    let root = parse(text).syntax();
    let t_node = find_table(&root, table)?;
    let rec = find_records_block(&root, table)?;
    let column = block_columns(&root, &t_node, &rec)
        .into_iter()
        .nth(column_index)?;
    let enum_names: Vec<String> = root
        .children()
        .filter(|n| n.kind() == SyntaxKind::Enum)
        .filter_map(|n| table_qualified_name(&n))
        .map(|q| bare_table_name(&q).to_string())
        .collect();
    let value = record_literal(
        input,
        is_textual_column(&root, &t_node, &column),
        &enum_names,
    );
    let row = rec
        .children()
        .filter(|n| n.kind() == SyntaxKind::RecordRow)
        .nth(row_index)?;
    let toks = sig(&row);
    let cell = toks
        .split(|t| t.kind() == SyntaxKind::Comma)
        .nth(column_index)?;
    let edit = if let (Some(first), Some(last)) = (cell.first(), cell.last()) {
        (range(first).start..range(last).end, value)
    } else {
        // Célula vazia: ocupa o espaço entre as vírgulas.
        let commas: Vec<_> = toks
            .iter()
            .filter(|t| t.kind() == SyntaxKind::Comma)
            .map(range)
            .collect();
        if let Some(prev) = column_index.checked_sub(1).and_then(|i| commas.get(i)) {
            let end = commas.get(column_index).map_or(prev.end, |c| c.start);
            (prev.end..end, format!(" {value}"))
        } else {
            let at = commas.first()?.start;
            (at..at, value)
        }
    };
    Some(apply(text, vec![edit]))
}

/// Inserts `null` for `column`, just added to `table`, in every row of a nested `Records` block
/// without a column list: there each value belongs to a column by position.
pub(crate) fn fill_implicit_column(text: &str, table: &str, column: &str) -> Option<String> {
    let root = parse(text).syntax();
    let t_node = find_table(&root, table)?;
    let rec = find_records_block(&root, table)?;
    if records_header_columns(&rec).is_some() {
        return None;
    }
    let index = block_columns(&root, &t_node, &rec)
        .iter()
        .position(|c| c == column)?;
    let edits = rec
        .children()
        .filter(|n| n.kind() == SyntaxKind::RecordRow)
        .filter_map(|row| {
            let toks = sig(&row);
            if index == 0 {
                let at = range(toks.first()?).start;
                return Some((at..at, format!("{NULL_LITERAL}, ")));
            }
            let mut commas = toks.iter().filter(|t| t.kind() == SyntaxKind::Comma);
            let at = match commas.nth(index - 1) {
                Some(comma) => range(comma).start,
                None => range(toks.last()?).end,
            };
            Some((at..at, format!(", {NULL_LITERAL}")))
        })
        .collect();
    Some(apply(text, edits))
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
