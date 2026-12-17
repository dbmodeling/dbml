//! `CREATE TABLE` bodies: columns, table constraints, indexes and foreign keys.

use super::column::column;
use super::cursor::{split_commas, text_of};
use super::stmt::eat_if_not_exists;
use super::stmt::index_cols;
use super::{Cursor, PResult};
use crate::SqlDialect;
use crate::lexer::{NoteScope, Token, TokenKind};
use crate::model::{
    Column, Fk, FkAction, ImportWarning, Index, Ir, Name, Table, TableConstraint, Text,
};

pub(super) enum Item<'a> {
    Column(Column<'a>),
    Constraint(TableConstraint<'a>),
    Index(Index<'a>),
    Ignored,
}

pub(super) fn create_table<'a>(
    ir: &mut Ir<'a>,
    cur: &mut Cursor<'_, 'a>,
    dialect: SqlDialect,
) -> PResult<()> {
    eat_if_not_exists(cur);
    let (line, col) = cur.pos();
    let name = cur.name()?;
    if !cur.at_punct('(') {
        let (line, col) = cur.pos();
        ir.warn(
            line,
            col,
            format!(
                "skipped unsupported CREATE TABLE form for `{}` (no column list)",
                name.name
            ),
        );
        return Ok(());
    }
    let (open_line, open_col) = cur.pos();
    let (inner, closed) = cur.balanced();
    if !closed {
        ir.warn(
            open_line,
            open_col,
            format!(
                "table `{}` is not terminated; kept the items read so far",
                name.name
            ),
        );
    }
    let mut table = Table {
        name: name.clone(),
        columns: Vec::new(),
        constraints: Vec::new(),
        comment: None,
        line,
        col,
    };
    let mut table_note: Vec<&str> = Vec::new();
    for item in split_commas(inner) {
        let (notes, item) = split_notes(item);
        table_note.extend(notes.table.iter().copied());
        if item.is_empty() && !notes.is_empty() {
            continue;
        }
        let mut c = Cursor::new(&item);
        match table_item(&mut c, dialect, &name, &mut ir.warnings) {
            Ok(Item::Column(mut col)) => {
                if let Some(note) = notes.column_note() {
                    col.comment = Some(note);
                }
                table.columns.push(col);
            }
            Ok(Item::Constraint(k)) => table.constraints.push(k),
            Ok(Item::Index(i)) => ir.indexes.push(i),
            Ok(Item::Ignored) => {}
            Err(e) => ir.warn(e.line, e.col, e.message),
        }
    }
    if !table_note.is_empty() {
        table.comment = Some(table_note.join("\n"));
    }
    // MySQL table options: `... ) ENGINE=InnoDB COMMENT='text'`.
    while cur.peek().is_some() {
        if cur.eat_kw("comment") {
            cur.eat_punct('=');
            table.comment = cur.string();
        } else {
            cur.i += 1;
        }
    }
    ir.tables.push(table);
    Ok(())
}

/// Notes the SQLite exporter wrote as comments around one item of a `CREATE TABLE` body.
#[derive(Default)]
struct ItemNotes<'a> {
    table: Vec<&'a str>,
    column: Vec<&'a str>,
}

impl ItemNotes<'_> {
    fn is_empty(&self) -> bool {
        self.table.is_empty() && self.column.is_empty()
    }

    /// The note of the column the item defines: one line per comment.
    fn column_note(&self) -> Option<String> {
        (!self.column.is_empty()).then(|| self.column.join("\n"))
    }
}

/// Separates the [`TokenKind::Note`] tokens of `item` from the tokens that define the item.
fn split_notes<'a>(item: &[Token<'a>]) -> (ItemNotes<'a>, Vec<Token<'a>>) {
    let mut notes = ItemNotes::default();
    let mut rest = Vec::with_capacity(item.len());
    for t in item {
        match t.kind {
            TokenKind::Note(NoteScope::Table, text) => notes.table.push(text),
            TokenKind::Note(NoteScope::Column, text) => notes.column.push(text),
            _ => rest.push(t.clone()),
        }
    }
    (notes, rest)
}

pub(super) fn table_item<'a>(
    c: &mut Cursor<'_, 'a>,
    dialect: SqlDialect,
    table: &Name<'a>,
    warns: &mut Vec<ImportWarning>,
) -> PResult<Item<'a>> {
    let mysql = dialect == SqlDialect::Mysql;
    let (line, col) = c.pos();
    let constraint_name = if c.eat_kw("constraint")
        && !c.at_kw("primary")
        && !c.at_kw("unique")
        && !c.at_kw("foreign")
        && !c.at_kw("check")
    {
        Some(c.ident()?)
    } else {
        None
    };
    if c.eat_kw("primary") {
        c.eat_kw("key");
        if !c.eat_kw("clustered") {
            c.eat_kw("nonclustered");
        }
        return Ok(Item::Constraint(TableConstraint::PrimaryKey(col_list(c)?)));
    }
    if c.eat_kw("unique") {
        if !c.eat_kw("key") {
            c.eat_kw("index");
        }
        if !c.eat_kw("clustered") {
            c.eat_kw("nonclustered");
        }
        let name = if c.at_punct('(') {
            constraint_name
        } else {
            Some(c.ident()?)
        };
        return Ok(Item::Constraint(TableConstraint::Unique {
            name,
            cols: col_list(c)?,
        }));
    }
    if c.eat_kw("foreign") {
        c.eat_kw("key");
        let name = if c.at_punct('(') {
            constraint_name
        } else {
            Some(c.ident()?)
        };
        let from_cols = col_list(c)?;
        c.expect_kw("references")?;
        let mut fk = references(c, from_cols)?;
        fk.name = name;
        return Ok(Item::Constraint(TableConstraint::ForeignKey(fk)));
    }
    if c.at_kw("check") || c.at_kw("exclude") {
        warns.push(ImportWarning {
            line,
            column: col,
            message: "table constraint cannot be represented in DBML and was skipped".into(),
        });
        return Ok(Item::Ignored);
    }
    if c.at_kw("like") {
        return c.fail("LIKE clause in CREATE TABLE is not supported");
    }
    if mysql {
        let special = if c.eat_kw("fulltext") {
            Some("FULLTEXT")
        } else if c.eat_kw("spatial") {
            Some("SPATIAL")
        } else {
            None
        };
        let is_index = special.is_some() || c.eat_kw("key") || c.eat_kw("index");
        if is_index {
            if let Some(mod_kw) = special {
                warns.push(ImportWarning {
                    line,
                    column: col,
                    message: format!(
                        "{mod_kw} index modifier cannot be represented in DBML; imported as a regular index"
                    ),
                });
            }
            if !c.eat_kw("key") {
                c.eat_kw("index");
            }
            let name = if c.at_punct('(') {
                None
            } else {
                Some(c.ident()?)
            };
            let (inner, _) = c.balanced();
            return Ok(Item::Index(Index {
                name,
                table: table.clone(),
                cols: index_cols(inner),
                unique: false,
                note: None,
                line,
                col,
            }));
        }
    }
    column(c, dialect, warns).map(Item::Column)
}

pub(super) fn col_list<'a>(c: &mut Cursor<'_, 'a>) -> PResult<Vec<Text<'a>>> {
    if !c.at_punct('(') {
        return c.fail("expected a parenthesised column list");
    }
    let (inner, _) = c.balanced();
    Ok(split_commas(inner)
        .into_iter()
        .filter_map(|item| item.first().and_then(text_of))
        .collect())
}

pub(super) fn references<'a>(c: &mut Cursor<'_, 'a>, from_cols: Vec<Text<'a>>) -> PResult<Fk<'a>> {
    let (line, col) = c.pos();
    let to_table = c.name()?;
    let to_cols = if c.at_punct('(') {
        col_list(c)?
    } else {
        Vec::new()
    };
    let mut fk = Fk {
        name: None,
        from_cols,
        to_table,
        to_cols,
        on_delete: None,
        on_update: None,
        line,
        col,
    };
    loop {
        if c.eat_kw("match") {
            c.bump();
        } else if c.at_kw("on") && (c.at_kw_n(1, "delete") || c.at_kw_n(1, "update")) {
            c.i += 1;
            let is_delete = c.eat_kw("delete");
            if !is_delete {
                c.i += 1;
            }
            let action = fk_action(c)?;
            if is_delete {
                fk.on_delete = Some(action);
            } else {
                fk.on_update = Some(action);
            }
        } else if c.at_kw("not") && c.at_kw_n(1, "deferrable") {
            c.i += 2;
        } else if c.eat_kw("deferrable") {
        } else if c.eat_kw("initially") {
            c.bump();
        } else {
            break;
        }
    }
    Ok(fk)
}

pub(super) fn fk_action(c: &mut Cursor<'_, '_>) -> PResult<FkAction> {
    if c.eat_kw("cascade") {
        Ok(FkAction::Cascade)
    } else if c.eat_kw("restrict") {
        Ok(FkAction::Restrict)
    } else if c.eat_kw("no") && c.eat_kw("action") {
        Ok(FkAction::NoAction)
    } else if c.eat_kw("set") {
        let action = if c.eat_kw("null") {
            FkAction::SetNull
        } else if c.eat_kw("default") {
            FkAction::SetDefault
        } else {
            return c.fail("expected NULL or DEFAULT after SET");
        };
        c.skip_balanced(); // PostgreSQL 15 column list: SET NULL (col)
        Ok(action)
    } else {
        c.fail("unknown referential action")
    }
}
