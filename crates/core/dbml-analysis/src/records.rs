//! Parsing, projection, and paginated querying of DBML `Records` blocks (D5 & D6).

use dbml_syntax::{
    SyntaxKind, SyntaxNode, SyntaxToken, descendant_tokens as tokens, parse, unescape_string,
    unquote,
};
use schema::{RecordValue, RecordValueKind, RecordsPage, TableRecords};

use crate::cst::header;

/// Parsed header of a `Records` CST node.
pub(crate) struct RecordsHeader {
    /// Target table name (`[schema.]table`) for top-level records, or `None` when nested.
    pub(crate) table_target: Option<(Option<String>, String)>,
    /// Explicit column list `(col1, col2)` if present; `None` means implicit columns (nested only).
    pub(crate) columns: Option<Vec<String>>,
    /// Whether `[example]` setting is present.
    pub(crate) example: bool,
}

/// Parses the header of a `SyntaxKind::Records` node.
pub(crate) fn parse_records_header(node: &SyntaxNode) -> RecordsHeader {
    let head = header(node);
    let example = has_example_setting(&head);

    // Strip leading `records` keyword and any trailing `[...]` settings
    let before_bracket = match head.iter().position(|t| t.kind() == SyntaxKind::LBracket) {
        Some(i) => &head[..i],
        None => &head[..],
    };
    let rest = if before_bracket
        .first()
        .is_some_and(|t| t.text().eq_ignore_ascii_case("records"))
    {
        &before_bracket[1..]
    } else {
        before_bracket
    };

    let lparen = rest.iter().position(|t| t.kind() == SyntaxKind::LParen);
    let rparen = rest.iter().rposition(|t| t.kind() == SyntaxKind::RParen);

    let table_toks = match lparen {
        Some(i) => &rest[..i],
        None => rest,
    };
    let table_target = parse_table_target(table_toks);

    let columns = match (lparen, rparen) {
        (Some(l), Some(r)) if r > l => {
            let cols: Vec<String> = rest[l + 1..r]
                .iter()
                .filter(|t| matches!(t.kind(), SyntaxKind::Ident | SyntaxKind::Str))
                .map(|t| unquote(t.text()).to_string())
                .collect();
            Some(cols)
        }
        _ => None,
    };

    RecordsHeader {
        table_target,
        columns,
        example,
    }
}

fn has_example_setting(head: &[SyntaxToken]) -> bool {
    let Some(open) = head.iter().position(|t| t.kind() == SyntaxKind::LBracket) else {
        return false;
    };
    let close = head[open..]
        .iter()
        .position(|t| t.kind() == SyntaxKind::RBracket)
        .map_or(head.len(), |r| open + r);
    head[open + 1..close]
        .iter()
        .any(|t| t.kind() == SyntaxKind::Ident && t.text().eq_ignore_ascii_case("example"))
}

fn parse_table_target(toks: &[SyntaxToken]) -> Option<(Option<String>, String)> {
    let parts: Vec<&SyntaxToken> = toks
        .iter()
        .filter(|t| matches!(t.kind(), SyntaxKind::Ident | SyntaxKind::Str) || t.text() == ".")
        .collect();
    if parts.is_empty() {
        return None;
    }
    if parts.len() >= 3 && parts[1].text() == "." {
        Some((
            Some(unquote(parts[0].text()).to_string()),
            unquote(parts[2].text()).to_string(),
        ))
    } else if matches!(parts[0].kind(), SyntaxKind::Ident | SyntaxKind::Str) {
        Some((None, unquote(parts[0].text()).to_string()))
    } else {
        None
    }
}

/// Type name without arguments, lowercased (`DECIMAL(10,2)` -> `decimal`).
pub(crate) fn base_type(ty: &str) -> String {
    ty.split('(').next().unwrap_or(ty).trim().to_lowercase()
}

pub(crate) fn is_numeric_type(base: &str) -> bool {
    matches!(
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
    )
}

pub(crate) fn is_bool_type(base: &str) -> bool {
    matches!(base, "bool" | "boolean")
}

pub(crate) fn is_temporal_type(base: &str) -> bool {
    base.starts_with("date") || base.starts_with("time")
}

/// Boolean constants accepted by the DBML reference in `Records`, quoted or not.
pub(crate) fn record_bool(raw: &str) -> Option<bool> {
    match raw.to_ascii_lowercase().as_str() {
        "true" | "y" | "t" | "1" => Some(true),
        "false" | "n" | "f" | "0" => Some(false),
        _ => None,
    }
}

/// Parses a single `RecordRow` node into a list of [`RecordValue`] cells.
pub(crate) fn parse_record_row(row_node: &SyntaxNode) -> Vec<RecordValue> {
    let toks = tokens(row_node);
    if toks.is_empty() {
        return Vec::new();
    }
    toks.split(|t| t.kind() == SyntaxKind::Comma)
        .map(parse_record_cell)
        .collect()
}

/// Exact DBML source of each cell of a `RecordRow`, aligned with [`parse_record_row`].
fn record_row_literals(row_node: &SyntaxNode) -> Vec<String> {
    let toks = tokens(row_node);
    toks.split(|t| t.kind() == SyntaxKind::Comma)
        .map(|cell| cell.iter().map(SyntaxToken::text).collect())
        .collect()
}

/// Parses the non-trivia tokens of a single comma-separated cell in a `Records` row.
pub(crate) fn parse_record_cell(cell: &[SyntaxToken]) -> RecordValue {
    if cell.is_empty() {
        return RecordValue {
            raw: String::new(),
            kind: RecordValueKind::Empty,
        };
    }
    if cell.len() == 1 {
        let t = &cell[0];
        return match t.kind() {
            SyntaxKind::Number => RecordValue {
                raw: t.text().to_string(),
                kind: RecordValueKind::Number,
            },
            SyntaxKind::Str if t.text().starts_with('`') => RecordValue {
                raw: unquote(t.text()).to_string(),
                kind: RecordValueKind::Expr,
            },
            SyntaxKind::Str => RecordValue {
                raw: unescape_string(t.text()),
                kind: RecordValueKind::String,
            },
            SyntaxKind::Ident if t.text().eq_ignore_ascii_case("null") => RecordValue {
                raw: "null".to_string(),
                kind: RecordValueKind::Null,
            },
            SyntaxKind::Ident
                if t.text().eq_ignore_ascii_case("true")
                    || t.text().eq_ignore_ascii_case("false") =>
            {
                RecordValue {
                    raw: t.text().to_ascii_lowercase(),
                    kind: RecordValueKind::Bool,
                }
            }
            _ => RecordValue {
                raw: t.text().to_string(),
                kind: RecordValueKind::String,
            },
        };
    }
    // Qualified enum constant: `EnumName.variant` or `schema.EnumName.variant`
    if cell.len() >= 3
        && cell.iter().enumerate().all(|(i, t)| {
            if i % 2 == 0 {
                matches!(t.kind(), SyntaxKind::Ident | SyntaxKind::Str)
            } else {
                t.text() == "."
            }
        })
    {
        let raw: String = cell.iter().map(SyntaxToken::text).collect();
        return RecordValue {
            raw,
            kind: RecordValueKind::Enum,
        };
    }
    let raw: String = cell.iter().map(SyntaxToken::text).collect();
    RecordValue {
        raw,
        kind: RecordValueKind::String,
    }
}

/// Extracts [`TableRecords`] from a `SyntaxKind::Records` node.
pub(crate) fn extract_records(
    node: &SyntaxNode,
    implicit_columns: Option<&[String]>,
) -> TableRecords {
    let hdr = parse_records_header(node);
    let columns = hdr
        .columns
        .or_else(|| implicit_columns.map(<[String]>::to_vec))
        .unwrap_or_default();
    let rows = node
        .children()
        .filter(|n| n.kind() == SyntaxKind::RecordRow)
        .map(|r| parse_record_row(&r))
        .collect();
    TableRecords {
        columns,
        rows,
        example: hdr.example,
    }
}

/// Counts data rows in a `Records` CST node without parsing cell values.
#[must_use]
pub(crate) fn count_record_rows(node: &SyntaxNode) -> usize {
    node.children()
        .filter(|n| n.kind() == SyntaxKind::RecordRow)
        .count()
}

/// Returns a paginated slice of `Records` rows for `table` (qualified or bare name) on demand (D6).
#[must_use]
pub fn query_records(text: &str, table: &str, offset: usize, limit: usize) -> Option<RecordsPage> {
    let schema = crate::analyze(text);
    let tbl = schema.table(table)?;
    let target_qt = tbl.qualified_name();
    let target_name = tbl.name.as_str();
    let target_schema = tbl.schema.as_deref();
    let implicit_cols: Vec<String> = tbl.columns.iter().map(|c| c.name.clone()).collect();

    let root = parse(text).syntax();
    // 1. Check nested `Records` inside the matching `Table`
    for node in root.children() {
        if node.kind() == SyntaxKind::Table {
            let head = header(&node);
            let (sch, name_opt, _) = crate::cst::parse_qualified_header(&head, "table");
            if name_opt.as_deref() == Some(target_name)
                && sch.as_deref() == target_schema
                && let Some(rec_node) = node.children().find(|c| c.kind() == SyntaxKind::Records)
            {
                return Some(paginate_records_node(
                    &rec_node,
                    Some(&implicit_cols),
                    offset,
                    limit,
                ));
            }
        }
    }
    // 2. Check top-level `Records` targeting this table
    for node in root.children() {
        if node.kind() == SyntaxKind::Records {
            let hdr = parse_records_header(&node);
            if let Some((sch, name)) = &hdr.table_target {
                let qt = match sch {
                    Some(s) if !s.is_empty() => format!("{s}.{name}"),
                    _ => name.clone(),
                };
                if qt == target_qt || (sch.is_none() && name == target_name) {
                    return Some(paginate_records_node(&node, None, offset, limit));
                }
            }
        }
    }
    None
}

fn paginate_records_node(
    node: &SyntaxNode,
    implicit_columns: Option<&[String]>,
    offset: usize,
    limit: usize,
) -> RecordsPage {
    let hdr = parse_records_header(node);
    let columns = hdr
        .columns
        .or_else(|| implicit_columns.map(<[String]>::to_vec))
        .unwrap_or_default();
    let row_nodes: Vec<SyntaxNode> = node
        .children()
        .filter(|n| n.kind() == SyntaxKind::RecordRow)
        .collect();
    let total_rows = row_nodes.len();
    let end = offset.saturating_add(limit).min(total_rows);
    let window = row_nodes.get(offset..end).unwrap_or_default();
    let rows = window.iter().map(parse_record_row).collect();
    let literals = window.iter().map(record_row_literals).collect();
    RecordsPage {
        columns,
        rows,
        literals,
        total_rows,
        offset,
        example: hdr.example,
    }
}
