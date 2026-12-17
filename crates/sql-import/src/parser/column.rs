//! Column definitions: type, inline constraints, defaults and CHECK-derived enums.

use super::cursor::{render, split_commas};
use super::table::references;
use super::{Cursor, PResult};
use crate::SqlDialect;
use crate::lexer::{Token, TokenKind};
use crate::model::{Column, DefaultExpr, ImportWarning};

/// T-SQL column options with no DBML equivalent: they end the type and are reported.
const UNREPRESENTABLE_OPTIONS: &[&str] = &["rowguidcol", "sparse", "filestream", "persisted"];

/// Keywords that end the type of a column and start its constraints.
pub(super) fn ends_type(c: &Cursor<'_, '_>) -> bool {
    const STOP: &[&str] = &[
        "constraint",
        "not",
        "null",
        "default",
        "primary",
        "unique",
        "references",
        "check",
        "generated",
        "identity",
        "auto_increment",
        "autoincrement",
        "comment",
        "collate",
        "charset",
        "on",
        "unsigned",
        "signed",
        "zerofill",
        "as",
        "key",
        "deferrable",
        "initially",
    ];
    STOP.iter()
        .chain(UNREPRESENTABLE_OPTIONS)
        .any(|k| c.at_kw(k))
        || (c.at_kw("character") && c.at_kw_n(1, "set"))
}

pub(super) fn column<'a>(
    c: &mut Cursor<'_, 'a>,
    dialect: SqlDialect,
    warns: &mut Vec<ImportWarning>,
) -> PResult<Column<'a>> {
    let name = c.ident()?;
    let (ty, enum_values) = column_type(c);
    let mut col = Column {
        name,
        ty,
        not_null: false,
        default: None,
        unique: false,
        primary_key: false,
        auto_increment: false,
        references: None,
        enum_values,
        comment: None,
        check: None,
        enum_constraint: None,
    };
    let mut pending_name = None;
    while c.peek().is_some() {
        column_constraint(c, &mut col, &mut pending_name, dialect, warns)?;
    }
    if dialect == SqlDialect::Postgres {
        let (base, serial) = match col.ty.to_ascii_lowercase().as_str() {
            "serial" | "serial4" => ("integer", true),
            "bigserial" | "serial8" => ("bigint", true),
            "smallserial" | "serial2" => ("smallint", true),
            _ => ("", false),
        };
        if serial {
            base.clone_into(&mut col.ty);
            col.auto_increment = true;
        }
    }
    Ok(col)
}

pub(super) fn column_type(c: &mut Cursor<'_, '_>) -> (String, Option<Vec<String>>) {
    let mut ty = String::new();
    let mut enum_values = None;
    while let Some(t) = c.peek() {
        if ends_type(c) {
            break;
        }
        match &t.kind {
            TokenKind::Ident(w) => {
                if !ty.is_empty() && !ty.ends_with('.') {
                    ty.push(' ');
                }
                ty.push_str(w);
                c.i += 1;
            }
            TokenKind::Quoted(q) if ty.is_empty() || ty.ends_with('.') => {
                ty.push_str(q);
                c.i += 1;
            }
            TokenKind::Punct('.') => {
                ty.push('.');
                c.i += 1;
            }
            TokenKind::Punct('(') => {
                let (inner, _) = c.balanced();
                if ty.eq_ignore_ascii_case("enum") {
                    enum_values = Some(
                        split_commas(inner)
                            .into_iter()
                            .filter_map(|i| match i.first().map(|t| &t.kind) {
                                Some(TokenKind::Str(s)) => Some(s.to_string()),
                                _ => None,
                            })
                            .collect(),
                    );
                } else {
                    // Truncated input can leave dangling commas or nothing at all (`varchar(`).
                    // Strip Oracle length semantics (`VARCHAR2(30 BYTE)` / `CHAR(10 CHAR)`) (#224).
                    let filtered: Vec<Token<'_>> = inner
                        .iter()
                        .filter(|tok| !(tok.is_kw("byte") || tok.is_kw("char")))
                        .cloned()
                        .collect();
                    let args = render(&filtered);
                    let args = args.trim_matches(',');
                    if !args.is_empty() {
                        ty.push('(');
                        ty.push_str(args);
                        ty.push(')');
                    }
                }
            }
            TokenKind::Punct('[') => {
                c.i += 1;
                while c.peek().is_some() && !c.eat_punct(']') {
                    c.i += 1;
                }
                ty.push_str("[]");
            }
            _ => break,
        }
    }
    (ty, enum_values)
}

pub(super) fn column_constraint<'a>(
    c: &mut Cursor<'_, 'a>,
    col: &mut Column<'a>,
    pending_name: &mut Option<String>,
    dialect: SqlDialect,
    warns: &mut Vec<ImportWarning>,
) -> PResult<()> {
    let (line, pos_col) = c.pos();
    // `CONSTRAINT name` names only the constraint right after it.
    let named = pending_name.take();
    if c.eat_kw("constraint") {
        *pending_name = c.ident().ok().map(std::borrow::Cow::into_owned);
    } else if c.eat_kw("not") {
        if c.eat_kw("null") {
            col.not_null = true;
        } else {
            c.eat_kw("deferrable");
        }
    } else if c.eat_kw("default") {
        col.default = Some(default_expr(c));
    } else if c.eat_kw("primary") {
        c.eat_kw("key");
        if !c.eat_kw("clustered") {
            c.eat_kw("nonclustered");
        }
        col.primary_key = true;
    } else if c.eat_kw("key") {
        col.primary_key = true;
    } else if c.eat_kw("unique") {
        c.eat_kw("key");
        col.unique = true;
    } else if c.eat_kw("references") {
        col.references = Some(references(c, vec![col.name.clone()])?);
    } else if c.eat_kw("check") {
        let (inner, _) = c.balanced();
        check_constraint(col, inner, named, dialect, (line, pos_col), warns);
    } else if c.eat_kw("identity") {
        // T-SQL `IDENTITY(1,1)`
        col.auto_increment = true;
        c.skip_balanced();
    } else if c.eat_kw("generated") {
        c.eat_kw("always");
        if c.eat_kw("by") {
            c.eat_kw("default");
            if c.at_kw("on") && c.at_kw_n(1, "null") {
                c.i += 2; // Oracle `BY DEFAULT ON NULL`
            }
        }
        generated_as(c, col);
    } else if c.at_kw("as") {
        generated_as(c, col);
    } else if c.eat_kw("auto_increment") || c.eat_kw("autoincrement") {
        col.auto_increment = true;
    } else if c.eat_kw("comment") {
        c.eat_punct('=');
        col.comment = c.string();
    } else if c.eat_kw("collate") || c.eat_kw("charset") {
        c.bump();
    } else if c.eat_kw("character") {
        c.eat_kw("set");
        c.bump();
    } else if c.eat_kw("on") {
        // `ON UPDATE CURRENT_TIMESTAMP(6)` (MySQL) / `ON CONFLICT REPLACE` (SQLite)
        let is_update = c.eat_kw("update");
        if !is_update {
            c.bump();
        }
        c.bump();
        c.skip_balanced();
        if is_update && dialect == SqlDialect::Mysql {
            warns.push(ImportWarning {
                line,
                column: pos_col,
                message: format!(
                    "ON UPDATE clause on column `{}` cannot be represented in DBML and was skipped",
                    col.name
                ),
            });
        }
    } else if c.eat_kw("unsigned") {
        if dialect == SqlDialect::Mysql {
            warns.push(ImportWarning {
                line,
                column: pos_col,
                message: format!(
                    "UNSIGNED modifier on column `{}` cannot be represented in DBML and was skipped",
                    col.name
                ),
            });
        }
    } else if let Some(option) = UNREPRESENTABLE_OPTIONS.iter().find(|k| c.eat_kw(k)) {
        warns.push(ImportWarning {
            line,
            column: pos_col,
            message: format!(
                "{} option on column `{}` cannot be represented in DBML and was skipped",
                option.to_ascii_uppercase(),
                col.name
            ),
        });
    } else if c.eat_kw("initially") {
        c.bump();
    } else {
        // asc/desc, unsigned, zerofill, deferrable, stored, ... or unknown: skip one token.
        c.bump();
    }
    Ok(())
}

/// Handles the part after `GENERATED ... ` / a bare `AS`: identity column or generated expression.
pub(super) fn generated_as(c: &mut Cursor<'_, '_>, col: &mut Column<'_>) {
    if !c.eat_kw("as") {
        return;
    }
    if c.eat_kw("identity") {
        col.auto_increment = true;
        c.skip_balanced();
    } else {
        c.skip_balanced();
        if !c.eat_kw("stored") {
            c.eat_kw("virtual");
        }
    }
}

/// Handles `CHECK (inner)`: a check the exporter wrote for an enum becomes the column's enum
/// (named after its constraint), any other becomes the `check:` setting.
fn check_constraint(
    col: &mut Column<'_>,
    inner: &[Token<'_>],
    named: Option<String>,
    dialect: SqlDialect,
    (line, pos_col): (u32, u32),
    warns: &mut Vec<ImportWarning>,
) {
    let enum_check = enum_check(inner, &col.name).filter(|(values, _)| {
        match (&col.enum_values, dialect) {
            // MySQL keeps the values in the `ENUM(..)` type; the check only has to agree.
            (Some(known), SqlDialect::Mysql) => known == values,
            (None, SqlDialect::Sqlite | SqlDialect::SqlServer | SqlDialect::Oracle) => true,
            _ => false,
        }
    });
    let Some((values, declared)) = enum_check else {
        keep_check(col, render(inner), line, pos_col, warns);
        return;
    };
    if col.enum_values.is_none() {
        warns.push(ImportWarning {
            line,
            column: pos_col,
            message: format!(
                "enum values of column `{}` were inferred from its CHECK constraint",
                col.name
            ),
        });
    }
    col.enum_values = Some(values);
    col.enum_constraint = named;
    if let Some(declared) = declared {
        keep_check(col, render(declared), line, pos_col, warns);
    }
}

/// Stores `check` as the column's `check:` unless DBML cannot hold it (then it only warns).
fn keep_check(
    col: &mut Column<'_>,
    check: String,
    line: u32,
    pos_col: u32,
    warns: &mut Vec<ImportWarning>,
) {
    if check.is_empty()
        || check.contains('`')
        || check.contains("--")
        || check.contains("/*")
        || col.check.is_some()
    {
        warns.push(ImportWarning {
            line,
            column: pos_col,
            message: format!(
                "CHECK on column `{}` cannot be represented in DBML and was skipped",
                col.name
            ),
        });
    } else {
        col.check = Some(check);
    }
}

/// Recognises the check the exporter writes for an enum column: `col IN ('a', 'b')`, optionally
/// followed by the column's own check as `(col IN (...)) AND (other)`. Returns the values and the
/// tokens of the other check.
fn enum_check<'t, 'a>(
    inner: &'t [Token<'a>],
    column: &str,
) -> Option<(Vec<String>, Option<&'t [Token<'a>]>)> {
    if let Some(values) = in_list_check(inner, column) {
        return Some((values, None));
    }
    let mut c = Cursor::new(inner);
    let (first, _) = c.balanced();
    if !c.eat_kw("and") {
        return None;
    }
    let (second, closed) = c.balanced();
    (closed && c.peek().is_none()).then_some(())?;
    in_list_check(first, column).map(|values| (values, Some(second)))
}

/// Recognises `col IN ('a', 'b', ...)` and returns the literal list.
pub(super) fn in_list_check(inner: &[Token<'_>], column: &str) -> Option<Vec<String>> {
    let mut c = Cursor::new(inner);
    let name = c.ident().ok()?;
    if !name.eq_ignore_ascii_case(column) || !c.eat_kw("in") {
        return None;
    }
    let (list, _) = c.balanced();
    let items = split_commas(list);
    let values: Vec<String> = items
        .iter()
        .filter_map(|i| match i {
            [
                Token {
                    kind: TokenKind::Str(s),
                    ..
                },
            ] => Some(s.to_string()),
            _ => None,
        })
        .collect();
    (!values.is_empty() && values.len() == items.len()).then_some(values)
}

pub(super) fn default_expr(c: &mut Cursor<'_, '_>) -> DefaultExpr {
    let start = c.i;
    match c.peek().map(|t| &t.kind) {
        Some(TokenKind::Punct('(')) => c.skip_balanced(),
        Some(TokenKind::Punct('-' | '+')) => {
            c.i += 1;
            c.bump();
        }
        Some(_) => {
            c.i += 1;
            if c.at_punct('(') {
                c.skip_balanced();
            }
        }
        None => {}
    }
    while let Some(t) = c.peek() {
        let continues = match &t.kind {
            TokenKind::Punct('(') => {
                c.skip_balanced();
                continue;
            }
            TokenKind::Punct(':' | '+' | '-' | '*' | '/' | '.')
            | TokenKind::Str(_)
            | TokenKind::Number(_)
            | TokenKind::Quoted(_) => true,
            TokenKind::Ident(_) => !ends_type(c),
            _ => false,
        };
        if !continues {
            break;
        }
        c.i += 1;
    }
    let toks = c.toks.get(start..c.i).unwrap_or(&[]);
    classify_default(toks)
}

pub(super) fn classify_default(toks: &[Token<'_>]) -> DefaultExpr {
    match toks {
        [
            Token {
                kind: TokenKind::Ident(w),
                ..
            },
        ] if w.eq_ignore_ascii_case("null") => DefaultExpr::Null,
        [
            Token {
                kind: TokenKind::Ident(w),
                ..
            },
        ] if w.eq_ignore_ascii_case("true") => DefaultExpr::Bool(true),
        [
            Token {
                kind: TokenKind::Ident(w),
                ..
            },
        ] if w.eq_ignore_ascii_case("false") => DefaultExpr::Bool(false),
        [
            Token {
                kind: TokenKind::Number(n),
                ..
            },
        ] => DefaultExpr::Number((*n).to_owned()),
        [
            Token {
                kind: TokenKind::Punct(sign @ ('-' | '+')),
                ..
            },
            Token {
                kind: TokenKind::Number(n),
                ..
            },
        ] => DefaultExpr::Number(format!("{sign}{n}")),
        // `'x'::text` and `'x'::character varying`: keep the literal only.
        [
            Token {
                kind: TokenKind::Str(s),
                ..
            },
            rest @ ..,
        ] if rest.is_empty()
            || matches!(rest.first().map(|t| &t.kind), Some(TokenKind::Punct(':'))) =>
        {
            DefaultExpr::Str(s.to_string())
        }
        _ => DefaultExpr::Raw(render(toks)),
    }
}
