//! Statement dispatch: `CREATE`, `ALTER` and `COMMENT ON`.

use super::cursor::{name_from, render, split_commas, text_of};
use super::table::{Item, create_table, table_item};
use super::{Cursor, PResult, SILENT_CREATE, SILENT_STATEMENTS};
use crate::SqlDialect;
use crate::lexer::{Token, TokenKind};
use crate::model::{AlterConstraint, Comment, EnumType, Index, IndexCol, InsertStmt, Ir};

pub(super) fn statement<'a>(
    ir: &mut Ir<'a>,
    cur: &mut Cursor<'_, 'a>,
    dialect: SqlDialect,
) -> PResult<()> {
    let Some(first) = cur.peek() else {
        return Ok(());
    };
    if first.is_kw("create") {
        cur.i += 1;
        create(ir, cur, dialect)
    } else if first.is_kw("alter") {
        cur.i += 1;
        alter(ir, cur, dialect)
    } else if first.is_kw("comment") {
        cur.i += 1;
        comment_on(ir, cur)
    } else if first.is_kw("insert") {
        cur.i += 1;
        insert_into(ir, cur)
    } else if SILENT_STATEMENTS.iter().any(|k| first.is_kw(k)) {
        Ok(())
    } else {
        unsupported(ir, cur, 0);
        Ok(())
    }
}

/// Warns about a skipped statement, quoting its first keywords (from `skip` onwards).
pub(super) fn unsupported(ir: &mut Ir<'_>, cur: &Cursor<'_, '_>, skip: usize) {
    let words: Vec<&str> = cur
        .toks
        .iter()
        .take(skip + 2)
        .filter_map(|t| match &t.kind {
            TokenKind::Ident(s) => Some(*s),
            _ => None,
        })
        .collect();
    let (line, col) = cur.toks.first().map_or((1, 1), |t| (t.line, t.col));
    ir.warn(
        line,
        col,
        format!(
            "skipped unsupported statement: {}",
            words.join(" ").to_uppercase()
        ),
    );
}

pub(super) fn create<'a>(
    ir: &mut Ir<'a>,
    cur: &mut Cursor<'_, 'a>,
    dialect: SqlDialect,
) -> PResult<()> {
    let mut unique = false;
    loop {
        if cur.eat_kw("unique") {
            unique = true;
        } else if [
            "or",
            "replace",
            "temporary",
            "temp",
            "unlogged",
            "global",
            "local",
            "fulltext",
            "spatial",
            "clustered",
            "nonclustered",
        ]
        .iter()
        .any(|k| cur.eat_kw(k))
        {
        } else {
            break;
        }
    }
    if cur.eat_kw("table") {
        create_table(ir, cur, dialect)
    } else if cur.eat_kw("type") {
        create_type(ir, cur)
    } else if cur.eat_kw("index") {
        create_index(ir, cur, unique)
    } else {
        if !SILENT_CREATE.iter().any(|k| cur.at_kw(k)) {
            unsupported(ir, cur, 0);
        }
        Ok(())
    }
}

pub(super) fn eat_if_not_exists(cur: &mut Cursor<'_, '_>) {
    if cur.at_kw("if") && cur.at_kw_n(1, "not") && cur.at_kw_n(2, "exists") {
        cur.i += 3;
    }
}

pub(super) fn create_type<'a>(ir: &mut Ir<'a>, cur: &mut Cursor<'_, 'a>) -> PResult<()> {
    let name = cur.name()?;
    let (line, col) = cur.pos();
    if !(cur.eat_kw("as") && cur.eat_kw("enum")) {
        ir.warn(
            line,
            col,
            format!(
                "skipped unsupported CREATE TYPE `{}` (only ENUM is supported)",
                name.name
            ),
        );
        return Ok(());
    }
    let (inner, _) = cur.balanced();
    let values = split_commas(inner)
        .into_iter()
        .filter_map(|item| match item.first().map(|t| &t.kind) {
            Some(TokenKind::Str(s)) => Some(s.to_string()),
            _ => None,
        })
        .collect();
    ir.enums.push(EnumType { name, values });
    Ok(())
}

pub(super) fn create_index<'a>(
    ir: &mut Ir<'a>,
    cur: &mut Cursor<'_, 'a>,
    unique: bool,
) -> PResult<()> {
    let (line, col) = cur.pos();
    cur.eat_kw("concurrently");
    eat_if_not_exists(cur);
    let name = if cur.at_kw("on") {
        None
    } else {
        Some(cur.name()?.name)
    };
    cur.expect_kw("on")?;
    cur.eat_kw("only");
    let table = cur.name()?;
    if cur.eat_kw("using") {
        cur.bump();
    }
    if !cur.at_punct('(') {
        return cur.fail("expected `(` before the index column list");
    }
    let (inner, _) = cur.balanced();
    ir.indexes.push(Index {
        name,
        table,
        cols: index_cols(inner),
        unique,
        line,
        col,
    });
    Ok(())
}

pub(super) fn index_cols<'a>(inner: &[Token<'a>]) -> Vec<IndexCol<'a>> {
    split_commas(inner)
        .into_iter()
        .filter_map(|item| {
            let (first, rest) = item.split_first()?;
            let prefix_len = matches!(
                rest,
                [
                    Token {
                        kind: TokenKind::Punct('('),
                        ..
                    },
                    Token {
                        kind: TokenKind::Number(_),
                        ..
                    },
                    Token {
                        kind: TokenKind::Punct(')'),
                        ..
                    },
                    ..
                ]
            );
            let trailing_words = rest
                .iter()
                .skip(if prefix_len { 3 } else { 0 })
                .all(|t| matches!(t.kind, TokenKind::Ident(_)));
            match text_of(first) {
                Some(col) if trailing_words => Some(IndexCol::Column(col)),
                _ => Some(IndexCol::Expr(render(item))),
            }
        })
        .collect()
}

pub(super) fn comment_on<'a>(ir: &mut Ir<'a>, cur: &mut Cursor<'_, 'a>) -> PResult<()> {
    if !cur.eat_kw("on") {
        return Ok(());
    }
    let is_column = if cur.eat_kw("table") {
        false
    } else if cur.eat_kw("column") {
        true
    } else {
        return Ok(());
    };
    let mut path = cur.path()?;
    cur.expect_kw("is")?;
    let Some(text) = cur.string() else {
        return Ok(());
    };
    let column = if is_column { path.pop() } else { None };
    ir.comments.push(Comment {
        table: name_from(path),
        column,
        text,
    });
    Ok(())
}

pub(super) fn alter<'a>(
    ir: &mut Ir<'a>,
    cur: &mut Cursor<'_, 'a>,
    dialect: SqlDialect,
) -> PResult<()> {
    if !cur.eat_kw("table") {
        return Ok(());
    }
    if cur.at_kw("if") && cur.at_kw_n(1, "exists") {
        cur.i += 2;
    }
    cur.eat_kw("only");
    let table = cur.name()?;
    if cur.at_kw("with") && (cur.at_kw_n(1, "check") || cur.at_kw_n(1, "nocheck")) {
        cur.i += 2; // T-SQL `WITH CHECK ADD CONSTRAINT`
    }
    let rest = cur.toks.get(cur.i..).unwrap_or(&[]);
    for action in split_commas(rest) {
        let mut c = Cursor::new(action);
        if !c.eat_kw("add") {
            continue; // OWNER TO, ALTER COLUMN, ENABLE ROW LEVEL SECURITY, ...
        }
        let (line, col) = c.pos();
        if c.at_kw("column") {
            ir.warn(
                line,
                col,
                format!("ALTER TABLE `{}` ADD COLUMN is not applied", table.name),
            );
            continue;
        }
        match table_item(&mut c, dialect, &table, &mut ir.warnings) {
            Ok(Item::Constraint(constraint)) => ir.alter_constraints.push(AlterConstraint {
                table: table.clone(),
                constraint,
                line,
                col,
            }),
            Ok(Item::Index(index)) => ir.indexes.push(index),
            Ok(Item::Column(_)) => {
                ir.warn(
                    line,
                    col,
                    format!("ALTER TABLE `{}` ADD COLUMN is not applied", table.name),
                );
            }
            Ok(Item::Ignored) => {}
            Err(e) => ir.warn(e.line, e.col, e.message),
        }
    }
    Ok(())
}

/// Parses `INSERT [OR IGNORE|REPLACE] [IGNORE] [INTO] [schema.]table [(cols)] VALUES (...), (...)`.
fn insert_into<'a>(ir: &mut Ir<'a>, cur: &mut Cursor<'_, 'a>) -> PResult<()> {
    let (line, col) = cur.pos();
    if cur.eat_kw("or") {
        cur.i += 1;
    }
    cur.eat_kw("ignore");
    cur.eat_kw("into");
    let table = cur.name()?;

    let mut columns = Vec::new();
    if cur
        .peek()
        .is_some_and(|t| matches!(t.kind, TokenKind::Punct('(')))
    {
        let (inner, _) = cur.balanced();
        for part in split_commas(inner) {
            if let Some(first) = part.first()
                && let Some(c) = text_of(first)
            {
                columns.push(c);
            }
        }
    }

    if !cur.eat_kw("values") {
        // e.g. `INSERT INTO t SELECT ...` — skip without aborting
        return Ok(());
    }

    let mut rows = Vec::new();
    while cur
        .peek()
        .is_some_and(|t| matches!(t.kind, TokenKind::Punct('(')))
    {
        let (inner, _) = cur.balanced();
        let row: Vec<String> = split_commas(inner)
            .into_iter()
            .map(format_insert_cell)
            .collect();
        if !row.is_empty() {
            rows.push(row);
        }
        cur.eat_punct(',');
    }

    if !rows.is_empty() {
        ir.inserts.push(InsertStmt {
            table,
            columns,
            rows,
            line,
            col,
        });
    }
    Ok(())
}

fn format_insert_cell(cell: &[Token<'_>]) -> String {
    match cell {
        [] => "null".to_string(),
        [only] => match &only.kind {
            TokenKind::Str(s) => {
                let escaped = s
                    .replace('\\', "\\\\")
                    .replace('\'', "\\'")
                    .replace('\n', "\\n")
                    .replace('\r', "\\r")
                    .replace('\t', "\\t");
                format!("'{escaped}'")
            }
            TokenKind::Number(n) => (*n).to_string(),
            TokenKind::Ident(w) if w.eq_ignore_ascii_case("null") => "null".to_string(),
            TokenKind::Ident(w) if w.eq_ignore_ascii_case("true") => "true".to_string(),
            TokenKind::Ident(w) if w.eq_ignore_ascii_case("false") => "false".to_string(),
            _ => format!("`{}`", render(cell)),
        },
        [sign_tok, num_tok] if matches!(sign_tok.kind, TokenKind::Punct('-' | '+')) => {
            if let TokenKind::Number(n) = num_tok.kind {
                let sign = if matches!(sign_tok.kind, TokenKind::Punct('-')) {
                    "-"
                } else {
                    "+"
                };
                format!("{sign}{n}")
            } else {
                format!("`{}`", render(cell))
            }
        }
        _ => format!("`{}`", render(cell)),
    }
}
