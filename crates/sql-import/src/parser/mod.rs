//! Statement-level tolerant parser: tokens to [`Ir`].
//!
//! Every statement is parsed independently. A statement that cannot be understood is reported as
//! a warning and skipped, so one broken or unsupported statement never aborts the import.

mod column;
mod cursor;
mod stmt;
mod table;
#[cfg(test)]
mod tests;

use crate::SqlDialect;
use crate::lexer::{Token, TokenKind};
use crate::model::Ir;
use cursor::Cursor;
use std::borrow::Cow;
use stmt::statement;

/// Statements that are routine in dumps and carry no schema: skipped without a warning.
const SILENT_STATEMENTS: &[&str] = &[
    "set",
    "select",
    "begin",
    "commit",
    "start",
    "end",
    "rollback",
    "pragma",
    "use",
    "lock",
    "unlock",
    "drop",
    "grant",
    "revoke",
    "analyze",
    "vacuum",
    "delimiter",
    "reset",
    "show",
];

/// `CREATE <kind>` objects that carry no table structure: skipped without a warning.
const SILENT_CREATE: &[&str] = &["schema", "extension", "database", "collation"];

struct ParseError {
    line: u32,
    col: u32,
    message: String,
}

type PResult<T> = Result<T, ParseError>;

/// Parses `tokens` into an [`Ir`], collecting warnings for anything it cannot represent.
pub(crate) fn parse<'a>(tokens: &[Token<'a>], dialect: SqlDialect) -> Ir<'a> {
    let mut ir = Ir::default();
    for stmt in statements(tokens, dialect) {
        let plain = without_stray_notes(stmt);
        let mut cur = Cursor::new(&plain);
        if let Err(e) = statement(&mut ir, &mut cur, dialect) {
            ir.warn(e.line, e.col, e.message);
        }
    }
    ir
}

/// Notes only mean something inside a `CREATE TABLE` body; elsewhere they are plain comments and
/// must not reach the statement parsers.
fn without_stray_notes<'t, 'a>(stmt: &'t [Token<'a>]) -> Cow<'t, [Token<'a>]> {
    let is_note = |t: &Token<'_>| matches!(t.kind, TokenKind::Note(..));
    let creates_table = stmt.first().is_some_and(|t| t.is_kw("create"))
        && stmt
            .iter()
            .take_while(|t| !matches!(t.kind, TokenKind::Punct('(')))
            .any(|t| t.is_kw("table"));
    if creates_table || !stmt.iter().any(is_note) {
        Cow::Borrowed(stmt)
    } else {
        Cow::Owned(stmt.iter().filter(|t| !is_note(t)).cloned().collect())
    }
}

/// `GO` (T-SQL) and `/` (Oracle SQL*Plus) end a batch only when they sit alone on their line.
fn is_batch_separator(tokens: &[Token<'_>], i: usize, dialect: SqlDialect) -> bool {
    let Some(t) = tokens.get(i) else {
        return false;
    };
    let word = match (&t.kind, dialect) {
        (TokenKind::Ident(w), SqlDialect::SqlServer) => w.eq_ignore_ascii_case("go"),
        (TokenKind::Punct('/'), SqlDialect::Oracle) => true,
        _ => false,
    };
    word && i
        .checked_sub(1)
        .and_then(|p| tokens.get(p))
        .is_none_or(|p| p.line != t.line)
        && tokens.get(i + 1).is_none_or(|n| n.line != t.line)
}

/// Returns `true` if `stmt` is a Postgres `COPY ... FROM stdin` header whose data rows follow
/// until a terminator line containing only `\.`.
fn is_copy_from_stdin(stmt: &[Token<'_>], dialect: SqlDialect) -> bool {
    if dialect != SqlDialect::Postgres || !stmt.first().is_some_and(|t| t.is_kw("copy")) {
        return false;
    }
    stmt.windows(2)
        .any(|w| matches!(w, [a, b] if a.is_kw("from") && b.is_kw("stdin")))
}

/// Returns `true` when `tokens[i..=i+1]` is the `pg_dump` `\.` end-of-data marker on its own line.
fn is_copy_end_marker(tokens: &[Token<'_>], i: usize) -> bool {
    let (Some(a), Some(b)) = (tokens.get(i), tokens.get(i + 1)) else {
        return false;
    };
    matches!(a.kind, TokenKind::Unknown('\\'))
        && matches!(b.kind, TokenKind::Punct('.'))
        && a.line == b.line
        && i.checked_sub(1)
            .and_then(|p| tokens.get(p))
            .is_none_or(|p| p.line != a.line)
        && tokens.get(i + 2).is_none_or(|n| n.line != a.line)
}

fn statements<'t, 'a>(tokens: &'t [Token<'a>], dialect: SqlDialect) -> Vec<&'t [Token<'a>]> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while let Some(tok) = tokens.get(i) {
        let sep =
            matches!(tok.kind, TokenKind::Punct(';')) || is_batch_separator(tokens, i, dialect);
        if sep {
            if let Some(stmt) = tokens.get(start..i).filter(|s| !s.is_empty()) {
                let copy_stdin = is_copy_from_stdin(stmt, dialect);
                out.push(stmt);
                if copy_stdin {
                    // Skip inline `pg_dump` COPY data rows until the `\.` terminator line (#223).
                    let mut j = i + 1;
                    while j < tokens.len() {
                        if is_copy_end_marker(tokens, j) {
                            j += 2;
                            break;
                        }
                        j += 1;
                    }
                    start = j;
                    i = j;
                    continue;
                }
            }
            start = i + 1;
        }
        i += 1;
    }
    out.extend(tokens.get(start..).filter(|s| !s.is_empty()));
    out
}
