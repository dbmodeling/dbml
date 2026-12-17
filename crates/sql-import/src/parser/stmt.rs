//! Statement dispatch: `CREATE`, `ALTER` and `COMMENT ON`.

use super::cursor::{name_from, render, split_commas, text_of};
use super::table::{Item, create_table, table_item};
use super::{Cursor, PResult, SILENT_CREATE, SILENT_STATEMENTS};
use crate::SqlDialect;
use crate::lexer::{Token, TokenKind};
use crate::model::{
    AlterConstraint, Comment, EnumType, Index, IndexCol, InsertStmt, Ir, Name, Sequence,
    SequenceDefault, Text,
};
use std::borrow::Cow;

/// Index clauses after the column list that DBML cannot express.
const KW_WHERE: &str = "where";
const KW_INCLUDE: &str = "include";
const KW_WITH: &str = "with";
const KW_TABLESPACE: &str = "tablespace";
/// Keywords that end the predicate of a partial index.
const WHERE_TERMINATORS: &[&str] = &[KW_WITH, KW_TABLESPACE, KW_INCLUDE];

const WARN_PARTIAL_INDEX: &str =
    "WHERE clause cannot be represented in DBML and was skipped (kept in the index note)";
const WARN_INDEX_WITH: &str = "WITH options cannot be represented in DBML and were skipped";
const WARN_INDEX_INCLUDE: &str = "cannot be represented in DBML and were skipped";

/// T-SQL procedure that attaches a description to a table or column.
const MSSQL_ADD_PROPERTY_PROC: &str = "sp_addextendedproperty";
/// Extended property that holds a description (the exporter writes it, see `export_sql/comments.rs`).
const MSSQL_DESCRIPTION_PROPERTY: &str = "MS_Description";
const MSSQL_LEVEL_TABLE: &str = "TABLE";
const MSSQL_LEVEL_COLUMN: &str = "COLUMN";
const MSSQL_PARAM_NAME: &str = "name";
const MSSQL_PARAM_VALUE: &str = "value";
const MSSQL_PARAM_LEVEL0_NAME: &str = "level0name";
const MSSQL_PARAM_LEVEL1_TYPE: &str = "level1type";
const MSSQL_PARAM_LEVEL1_NAME: &str = "level1name";
const MSSQL_PARAM_LEVEL2_TYPE: &str = "level2type";
const MSSQL_PARAM_LEVEL2_NAME: &str = "level2name";

const KW_SEQUENCE: &str = "sequence";
const KW_OWNED: &str = "owned";
const KW_NEXTVAL: &str = "nextval";
const KW_NONE: &str = "none";
const SCHEMA_SEPARATOR: char = '.';
const QUOTE_CHARS: &[char] = &['"', '`', '[', ']'];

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
    } else if first.is_kw("exec") || first.is_kw("execute") {
        if !exec_description(ir, cur) {
            unsupported(ir, cur, 0);
        }
        Ok(())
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
    } else if cur.eat_kw(KW_SEQUENCE) {
        create_sequence(ir, cur)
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
    let label = name
        .as_deref()
        .map_or_else(|| format!("on {}", table.name), str::to_owned);
    let note = index_options(ir, cur, &label, (line, col));
    ir.indexes.push(Index {
        name,
        table,
        cols: index_cols(inner),
        unique,
        note,
        line,
        col,
    });
    Ok(())
}

/// Reads what follows the key list of `CREATE INDEX` (`INCLUDE`, `WHERE`, `WITH`), warning about
/// each clause DBML cannot represent. Returns the partial-index predicate to keep as a note.
fn index_options(
    ir: &mut Ir<'_>,
    cur: &mut Cursor<'_, '_>,
    label: &str,
    (line, col): (u32, u32),
) -> Option<String> {
    let mut note = None;
    while cur.peek().is_some() {
        if cur.eat_kw(KW_INCLUDE) {
            let (inner, _) = cur.balanced();
            ir.warn(
                line,
                col,
                format!(
                    "index `{label}`: INCLUDE columns ({}) {WARN_INDEX_INCLUDE}",
                    render(inner)
                ),
            );
        } else if cur.eat_kw(KW_WHERE) {
            let start = cur.i;
            let mut depth = 0usize;
            while let Some(t) = cur.peek() {
                match t.kind {
                    TokenKind::Punct('(') => depth += 1,
                    TokenKind::Punct(')') => depth = depth.saturating_sub(1),
                    _ if depth == 0 && WHERE_TERMINATORS.iter().any(|k| t.is_kw(k)) => break,
                    _ => {}
                }
                cur.i += 1;
            }
            let predicate = render(cur.toks.get(start..cur.i).unwrap_or(&[]));
            ir.warn(
                line,
                col,
                format!("partial index `{label}`: {WARN_PARTIAL_INDEX}"),
            );
            note = Some(format!("WHERE {predicate}"));
        } else if cur.eat_kw(KW_WITH) {
            cur.skip_balanced();
            ir.warn(line, col, format!("index `{label}`: {WARN_INDEX_WITH}"));
        } else {
            cur.i += 1;
        }
    }
    note
}

/// `CREATE SEQUENCE [IF NOT EXISTS] name ...`: remembers the name and its `OWNED BY` column.
fn create_sequence<'a>(ir: &mut Ir<'a>, cur: &mut Cursor<'_, 'a>) -> PResult<()> {
    eat_if_not_exists(cur);
    let name = cur.name()?;
    let owned_by = owned_by(cur);
    ir.sequences.push(Sequence { name, owned_by });
    Ok(())
}

/// Finds `OWNED BY table.column` anywhere in the rest of the statement (`OWNED BY NONE` is no owner).
fn owned_by<'a>(cur: &mut Cursor<'_, 'a>) -> Option<(Name<'a>, Text<'a>)> {
    while cur.peek().is_some() {
        if cur.eat_kw(KW_OWNED) && cur.eat_kw("by") {
            if cur.at_kw(KW_NONE) {
                return None;
            }
            let mut path = cur.path().ok()?;
            let column = path.pop()?;
            return Some((name_from(path), column));
        }
        cur.i += 1;
    }
    None
}

/// `ALTER SEQUENCE name OWNED BY table.column` (the `pg_dump` form of `serial` ownership).
fn alter_sequence<'a>(ir: &mut Ir<'a>, cur: &mut Cursor<'_, 'a>) -> PResult<()> {
    if cur.at_kw("if") && cur.at_kw_n(1, "exists") {
        cur.i += 2;
    }
    let name = cur.name()?;
    if let Some(owner) = owned_by(cur) {
        ir.sequences.push(Sequence {
            name,
            owned_by: Some(owner),
        });
    }
    Ok(())
}

/// Splits a `nextval` argument such as `public.users_id_seq` into schema and name.
fn sequence_name(text: &str) -> Name<'static> {
    let parts = text
        .split(SCHEMA_SEPARATOR)
        .map(|p| Cow::Owned(p.trim_matches(QUOTE_CHARS).to_owned()))
        .collect();
    name_from(parts)
}

/// `ALTER COLUMN c SET DEFAULT nextval('seq'[::regclass])`: returns the column and sequence text.
fn sequence_default<'a>(c: &mut Cursor<'_, 'a>) -> Option<(Text<'a>, String)> {
    c.eat_kw("column");
    let column = c.ident().ok()?;
    if !(c.eat_kw("set") && c.eat_kw("default") && c.eat_kw(KW_NEXTVAL)) {
        return None;
    }
    let (inner, _) = c.balanced();
    match inner.first().map(|t| &t.kind) {
        Some(TokenKind::Str(s)) => Some((column, s.to_string())),
        _ => None,
    }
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

/// Reads `EXEC sp_addextendedproperty @name = N'MS_Description', @value = N'...', @level0type =
/// N'SCHEMA', @level0name = N'dbo', @level1type = N'TABLE', @level1name = N't'[, @level2type =
/// N'COLUMN', @level2name = N'c']` (T-SQL) as a table or column comment. Returns `false`, leaving
/// the cursor where it was, for any other `EXEC`.
fn exec_description<'a>(ir: &mut Ir<'a>, cur: &mut Cursor<'_, 'a>) -> bool {
    let start = cur.i;
    cur.i += 1;
    if let Some(comment) = description_property(cur) {
        ir.comments.push(comment);
        true
    } else {
        cur.i = start;
        false
    }
}

fn description_property<'a>(cur: &mut Cursor<'_, 'a>) -> Option<Comment<'a>> {
    let procedure = cur.path().ok()?;
    if !procedure
        .last()?
        .eq_ignore_ascii_case(MSSQL_ADD_PROPERTY_PROC)
    {
        return None;
    }
    let mut params: Vec<(String, String)> = Vec::new();
    while cur.peek().is_some() {
        if !matches!(cur.peek()?.kind, TokenKind::Unknown('@')) {
            return None;
        }
        cur.i += 1;
        let key = cur.ident().ok()?.to_ascii_lowercase();
        cur.eat_punct('=');
        // `N'text'`: the lexer reads the `N` as an identifier right before the literal.
        if cur.at_kw("n") && matches!(cur.peek_at(1)?.kind, TokenKind::Str(_)) {
            cur.i += 1;
        }
        let value = cur.string().unwrap_or_default();
        if !cur.at_punct(',') && cur.peek().is_some() {
            return None;
        }
        cur.eat_punct(',');
        params.push((key, value));
    }
    let param = |key: &str| {
        params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    };
    if !param(MSSQL_PARAM_NAME)?.eq_ignore_ascii_case(MSSQL_DESCRIPTION_PROPERTY)
        || !param(MSSQL_PARAM_LEVEL1_TYPE)?.eq_ignore_ascii_case(MSSQL_LEVEL_TABLE)
    {
        return None;
    }
    let column = match param(MSSQL_PARAM_LEVEL2_TYPE) {
        None => None,
        Some(kind) if kind.eq_ignore_ascii_case(MSSQL_LEVEL_COLUMN) => {
            Some(Cow::Owned(param(MSSQL_PARAM_LEVEL2_NAME)?.to_owned()))
        }
        Some(_) => return None,
    };
    Some(Comment {
        table: Name {
            schema: param(MSSQL_PARAM_LEVEL0_NAME).map(|s| Cow::Owned(s.to_owned())),
            name: Cow::Owned(param(MSSQL_PARAM_LEVEL1_NAME)?.to_owned()),
        },
        column,
        text: param(MSSQL_PARAM_VALUE)?.to_owned(),
    })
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
    if cur.eat_kw(KW_SEQUENCE) {
        return alter_sequence(ir, cur);
    }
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
        let (line, col) = c.pos();
        if c.eat_kw("alter") {
            if let Some((column, sequence_text)) = sequence_default(&mut c) {
                ir.sequence_defaults.push(SequenceDefault {
                    table: table.clone(),
                    column,
                    sequence: sequence_name(&sequence_text),
                    sequence_text,
                    line,
                    col,
                });
            }
            continue;
        }
        if !c.eat_kw("add") {
            continue; // OWNER TO, ENABLE ROW LEVEL SECURITY, ...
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
