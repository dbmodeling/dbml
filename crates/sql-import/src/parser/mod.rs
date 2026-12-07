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
const SILENT_CREATE: &[&str] = &["schema", "extension", "sequence", "database", "collation"];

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
        let mut cur = Cursor::new(stmt);
        if let Err(e) = statement(&mut ir, &mut cur, dialect) {
            ir.warn(e.line, e.col, e.message);
        }
    }
    ir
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

fn statements<'t, 'a>(tokens: &'t [Token<'a>], dialect: SqlDialect) -> Vec<&'t [Token<'a>]> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, t) in tokens.iter().enumerate() {
        let sep = matches!(t.kind, TokenKind::Punct(';')) || is_batch_separator(tokens, i, dialect);
        if sep {
            out.extend(tokens.get(start..i).filter(|s| !s.is_empty()));
            start = i + 1;
        }
    }
    out.extend(tokens.get(start..).filter(|s| !s.is_empty()));
    out
}
