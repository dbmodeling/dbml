//! Resolve pass: binds late constraints, indexes and comments to their tables and drops anything
//! that points at an unknown table or column, so the emitter can only produce valid references.

use crate::SqlDialect;
use crate::model::{
    Column, Comment, DefaultExpr, EnumType, Fk, FkAction, ImportWarning, Index, IndexCol, Ir,
    KnownTable, Name, Sequence, SequenceDefault, TableConstraint, Text,
};
use std::borrow::Cow;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IndexKind {
    Plain,
    Unique,
    PrimaryKey,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RIndex<'a> {
    pub(crate) name: Option<Text<'a>>,
    pub(crate) cols: Vec<IndexCol<'a>>,
    pub(crate) kind: IndexKind,
    pub(crate) note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RTable<'a> {
    pub(crate) name: Name<'a>,
    pub(crate) columns: Vec<Column<'a>>,
    pub(crate) indexes: Vec<RIndex<'a>>,
    pub(crate) comment: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RRef<'a> {
    pub(crate) from_table: Name<'a>,
    pub(crate) from_cols: Vec<Text<'a>>,
    pub(crate) to_table: Name<'a>,
    pub(crate) to_cols: Vec<Text<'a>>,
    pub(crate) one_to_one: bool,
    pub(crate) on_delete: Option<FkAction>,
    pub(crate) on_update: Option<FkAction>,
}

/// Resolved `Records` block for a single table (all `INSERT` statements merged per table).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RRecords<'a> {
    pub(crate) table: Name<'a>,
    pub(crate) columns: Vec<Text<'a>>,
    pub(crate) rows: Vec<Vec<String>>,
}

/// An [`Ir`] whose references are all valid; the only input accepted by the emitter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Resolved<'a> {
    pub(crate) tables: Vec<RTable<'a>>,
    pub(crate) enums: Vec<EnumType<'a>>,
    pub(crate) refs: Vec<RRef<'a>>,
    pub(crate) records: Vec<RRecords<'a>>,
    pub(crate) warnings: Vec<ImportWarning>,
}

type Pos = (u32, u32);

/// Postgres function that draws the next value of a sequence.
const NEXTVAL_FN: &str = "nextval";

fn warn(warnings: &mut Vec<ImportWarning>, (line, column): Pos, message: String) {
    warnings.push(ImportWarning {
        line,
        column,
        message,
    });
}

fn same_name(a: &Name<'_>, b: &Name<'_>) -> bool {
    a.name.eq_ignore_ascii_case(&b.name)
        && match (&a.schema, &b.schema) {
            (Some(x), Some(y)) => x.eq_ignore_ascii_case(y),
            (None, None) => true,
            _ => false,
        }
}

/// Finds the table `target` refers to: same schema first, then any table with that name.
fn find_table(tables: &[RTable<'_>], target: &Name<'_>) -> Option<usize> {
    tables
        .iter()
        .position(|t| same_name(&t.name, target))
        .or_else(|| {
            tables
                .iter()
                .position(|t| t.name.name.eq_ignore_ascii_case(&target.name))
        })
}

fn strip_public(name: &mut Name<'_>, default_schema: &str) {
    if name
        .schema
        .as_deref()
        .is_some_and(|s| s.eq_ignore_ascii_case(default_schema))
    {
        name.schema = None;
    }
}

fn strip_public_type(ty: &mut String) {
    const PREFIX: &str = "public.";
    if ty.len() >= PREFIX.len()
        && ty
            .get(..PREFIX.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(PREFIX))
    {
        ty.drain(..PREFIX.len());
    }
}

/// The default schema (`public` on PostgreSQL, `dbo` on SQL Server) is noise in DBML: drop the
/// qualifier everywhere.
fn strip_public_schema(ir: &mut Ir<'_>, default_schema: &str) {
    fn fk(f: &mut Fk<'_>, d: &str) {
        strip_public(&mut f.to_table, d);
    }
    fn constraint(k: &mut TableConstraint<'_>, d: &str) {
        if let TableConstraint::ForeignKey(f) = k {
            fk(f, d);
        }
    }
    for t in &mut ir.tables {
        strip_public(&mut t.name, default_schema);
        t.constraints
            .iter_mut()
            .for_each(|k| constraint(k, default_schema));
        for c in &mut t.columns {
            strip_public_type(&mut c.ty);
            c.references.iter_mut().for_each(|f| fk(f, default_schema));
        }
    }
    ir.enums
        .iter_mut()
        .for_each(|e| strip_public(&mut e.name, default_schema));
    ir.indexes
        .iter_mut()
        .for_each(|i| strip_public(&mut i.table, default_schema));
    ir.comments
        .iter_mut()
        .for_each(|c| strip_public(&mut c.table, default_schema));
    for s in &mut ir.sequences {
        strip_public(&mut s.name, default_schema);
        if let Some((table, _)) = &mut s.owned_by {
            strip_public(table, default_schema);
        }
    }
    for d in &mut ir.sequence_defaults {
        strip_public(&mut d.table, default_schema);
        strip_public(&mut d.sequence, default_schema);
    }
    for a in &mut ir.alter_constraints {
        strip_public(&mut a.table, default_schema);
        constraint(&mut a.constraint, default_schema);
    }
    for ins in &mut ir.inserts {
        strip_public(&mut ins.table, default_schema);
    }
}

/// Maps `cols` to the table's own spelling; `None` (with a warning) when one does not exist.
fn known_cols<'a>(
    table: &RTable<'a>,
    cols: &[Text<'a>],
    what: &str,
    pos: Pos,
    warnings: &mut Vec<ImportWarning>,
) -> Option<Vec<Text<'a>>> {
    let mut out = Vec::with_capacity(cols.len());
    for c in cols {
        let Some(actual) = table
            .columns
            .iter()
            .find(|k| k.name.eq_ignore_ascii_case(c))
        else {
            warn(
                warnings,
                pos,
                format!(
                    "{what} on `{}` references unknown column `{c}`; dropped",
                    table.name.name
                ),
            );
            return None;
        };
        out.push(actual.name.clone());
    }
    (!out.is_empty()).then_some(out)
}

fn apply_constraint<'a>(
    tables: &mut [RTable<'a>],
    idx: usize,
    constraint: TableConstraint<'a>,
    pending: &mut Vec<(usize, Fk<'a>)>,
    warnings: &mut Vec<ImportWarning>,
    pos: Pos,
) {
    let Some(table) = tables.get_mut(idx) else {
        return;
    };
    match constraint {
        TableConstraint::ForeignKey(fk) => pending.push((idx, fk)),
        TableConstraint::PrimaryKey(cols) => {
            let Some(cols) = known_cols(table, &cols, "primary key", pos, warnings) else {
                return;
            };
            fold_key(table, cols, None, IndexKind::PrimaryKey);
        }
        TableConstraint::Unique { name, cols } => {
            let Some(cols) = known_cols(table, &cols, "unique constraint", pos, warnings) else {
                return;
            };
            fold_key(table, cols, name, IndexKind::Unique);
        }
    }
}

/// A single-column key becomes a column setting; a composite key becomes an `indexes` entry.
fn fold_key<'a>(
    table: &mut RTable<'a>,
    cols: Vec<Text<'a>>,
    name: Option<Text<'a>>,
    kind: IndexKind,
) {
    if let [only] = cols.as_slice() {
        if let Some(c) = table.columns.iter_mut().find(|c| c.name == *only) {
            match kind {
                IndexKind::PrimaryKey => c.primary_key = true,
                _ => c.unique = true,
            }
        }
    } else {
        table.indexes.push(RIndex {
            name,
            cols: cols.into_iter().map(IndexCol::Column).collect(),
            kind,
            note: None,
        });
    }
}

/// Prefix of the `CHECK` constraint name the exporter gives to enum checks. Keep in sync with
/// `schema::naming::enum_check_name`.
const ENUM_CHECK_PREFIX: &str = "enum_";
/// Separates the enum name from the `<table>_<column>` tail in that name.
const ENUM_CHECK_SEPARATOR: &str = "__";

/// Enum name carried by the check constraint `constraint` of `table.column`, when it has one
/// (`enum_<enum>__<table>_<column>`).
fn enum_name_from_constraint(constraint: &str, table: &str, column: &str) -> Option<String> {
    let rest = constraint.strip_prefix(ENUM_CHECK_PREFIX)?;
    let tail = format!("{ENUM_CHECK_SEPARATOR}{table}_{column}");
    let name = rest
        .strip_suffix(&tail)
        // The tail may differ from the raw names (the exporter replaces symbols with `_`).
        .or_else(|| rest.split_once(ENUM_CHECK_SEPARATOR).map(|(name, _)| name))?;
    (!name.is_empty()).then(|| name.to_owned())
}

/// Turns inline enums (MySQL `ENUM(..)`, SQLite `CHECK (.. IN ..)`) into named enums.
///
/// The name comes from the constraint the exporter wrote when there is one (columns that share an
/// enum then share the type), otherwise it is `<table>_<column>`.
fn synthesize_enums<'a>(tables: &mut [RTable<'a>], enums: &mut Vec<EnumType<'a>>) {
    for table in tables {
        for col in &mut table.columns {
            let Some(values) = col.enum_values.take() else {
                continue;
            };
            let carried = col.enum_constraint.take().and_then(|constraint| {
                enum_name_from_constraint(&constraint, &table.name.name, &col.name)
            });
            let base = carried
                .clone()
                .unwrap_or_else(|| format!("{}_{}", table.name.name, col.name));
            let same_enum = |e: &EnumType<'_>, name: &str| {
                e.name.schema == table.name.schema && e.name.name == name
            };
            if carried.is_some()
                && let Some(shared) = enums
                    .iter()
                    .find(|e| same_enum(e, &base) && e.values == values)
            {
                col.ty = qualified(&shared.name);
                continue;
            }
            let mut name = base.clone();
            let mut n = 2;
            while enums.iter().any(|e| same_enum(e, &name)) {
                name = format!("{base}_{n}");
                n += 1;
            }
            col.ty = match &table.name.schema {
                Some(s) => format!("{s}.{name}"),
                None => name.clone(),
            };
            enums.push(EnumType {
                name: Name {
                    schema: table.name.schema.clone(),
                    name: Cow::Owned(name),
                },
                values,
            });
        }
    }
}

/// `schema.name`, or `name` when unqualified.
fn qualified(name: &Name<'_>) -> String {
    match &name.schema {
        Some(s) => format!("{s}.{}", name.name),
        None => name.name.to_string(),
    }
}

fn sorted_eq(a: &[Text<'_>], b: &[IndexCol<'_>]) -> bool {
    let mut x: Vec<&str> = a.iter().map(AsRef::as_ref).collect();
    let mut y: Vec<&str> = b
        .iter()
        .filter_map(|c| match c {
            IndexCol::Column(c) => Some(c.as_ref()),
            IndexCol::Expr(_) => None,
        })
        .collect();
    x.sort_unstable();
    y.sort_unstable();
    x == y
}

fn target_key_cols<'a>(target: &RTable<'a>) -> Vec<Text<'a>> {
    let single: Vec<Text<'a>> = target
        .columns
        .iter()
        .filter(|c| c.primary_key)
        .map(|c| c.name.clone())
        .collect();
    if !single.is_empty() {
        return single;
    }
    target
        .indexes
        .iter()
        .find(|i| i.kind == IndexKind::PrimaryKey)
        .map(|i| {
            i.cols
                .iter()
                .filter_map(|c| match c {
                    IndexCol::Column(c) => Some(c.clone()),
                    IndexCol::Expr(_) => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

fn resolve_fk<'a>(
    tables: &[RTable<'a>],
    known: &[RTable<'a>],
    idx: usize,
    fk: Fk<'a>,
    warnings: &mut Vec<ImportWarning>,
) -> Option<RRef<'a>> {
    let pos = (fk.line, fk.col);
    let from = tables.get(idx)?;
    let target = find_table(tables, &fk.to_table)
        .and_then(|i| tables.get(i))
        .or_else(|| find_table(known, &fk.to_table).and_then(|i| known.get(i)));
    let Some(to) = target else {
        warn(
            warnings,
            pos,
            format!(
                "foreign key on `{}` references unknown table `{}`; dropped",
                from.name.name, fk.to_table.name
            ),
        );
        return None;
    };
    let from_cols = known_cols(from, &fk.from_cols, "foreign key", pos, warnings)?;
    let to_cols = if fk.to_cols.is_empty() {
        target_key_cols(to)
    } else {
        fk.to_cols
    };
    if to_cols.is_empty() {
        warn(
            warnings,
            pos,
            format!(
                "foreign key from `{}` to `{}` omits the target columns and the target has no primary key; dropped",
                from.name.name, to.name.name
            ),
        );
        return None;
    }
    let to_cols = known_cols(to, &to_cols, "foreign key target", pos, warnings)?;
    if to_cols.len() != from_cols.len() {
        warn(
            warnings,
            pos,
            format!(
                "foreign key from `{}` to `{}` has mismatched column counts; dropped",
                from.name.name, to.name.name
            ),
        );
        return None;
    }
    let one_to_one = match from_cols.as_slice() {
        [only] => from
            .columns
            .iter()
            .any(|c| c.name == *only && (c.primary_key || c.unique)),
        _ => from.indexes.iter().any(|i| {
            matches!(i.kind, IndexKind::PrimaryKey | IndexKind::Unique)
                && sorted_eq(&from_cols, &i.cols)
        }),
    };
    Some(RRef {
        from_table: from.name.clone(),
        from_cols,
        to_table: to.name.clone(),
        to_cols,
        one_to_one,
        on_delete: fk.on_delete,
        on_update: fk.on_update,
    })
}

/// Attaches standalone `CREATE INDEX` statements to their tables, dropping unknown targets.
fn bind_indexes<'a>(
    out: &mut [RTable<'a>],
    indexes: Vec<Index<'a>>,
    warnings: &mut Vec<ImportWarning>,
) {
    for ix in indexes {
        let pos = (ix.line, ix.col);
        let Some(idx) = find_table(out, &ix.table) else {
            warn(
                warnings,
                pos,
                format!("index on unknown table `{}` dropped", ix.table.name),
            );
            continue;
        };
        let Some(table) = out.get_mut(idx) else {
            continue;
        };
        let mut cols = Vec::with_capacity(ix.cols.len());
        let mut valid = true;
        for c in ix.cols {
            match c {
                IndexCol::Column(name) => {
                    match known_cols(table, std::slice::from_ref(&name), "index", pos, warnings)
                        .and_then(|mut v| v.pop())
                    {
                        Some(actual) => cols.push(IndexCol::Column(actual)),
                        None => valid = false,
                    }
                }
                expr @ IndexCol::Expr(_) => cols.push(expr),
            }
        }
        if valid && !cols.is_empty() {
            table.indexes.push(RIndex {
                name: ix.name,
                cols,
                kind: if ix.unique {
                    IndexKind::Unique
                } else {
                    IndexKind::Plain
                },
                note: ix.note,
            });
        }
    }
}

/// Same sequence: names match, and schemas too when both are written.
fn same_sequence(a: &Name<'_>, b: &Name<'_>) -> bool {
    a.name.eq_ignore_ascii_case(&b.name)
        && match (&a.schema, &b.schema) {
            (Some(x), Some(y)) => x.eq_ignore_ascii_case(y),
            _ => true,
        }
}

/// Applies `ALTER COLUMN ... SET DEFAULT nextval('seq')`: a sequence owned by the column (or used
/// by that column alone) is an auto-increment; any other sequence stays a default expression.
fn bind_sequence_defaults<'a>(
    out: &mut [RTable<'a>],
    sequences: &[Sequence<'a>],
    defaults: &[SequenceDefault<'a>],
) {
    for d in defaults {
        let Some(table) = find_table(out, &d.table).and_then(|i| out.get_mut(i)) else {
            continue;
        };
        let Some(column) = table
            .columns
            .iter_mut()
            .find(|c| c.name.eq_ignore_ascii_case(&d.column))
        else {
            continue;
        };
        let owner = sequences
            .iter()
            .filter(|s| same_sequence(&s.name, &d.sequence))
            .find_map(|s| s.owned_by.as_ref());
        let increment = match owner {
            Some((owner_table, owner_col)) => {
                owner_table.name.eq_ignore_ascii_case(&table.name.name)
                    && owner_col.eq_ignore_ascii_case(&d.column)
            }
            None => {
                defaults
                    .iter()
                    .filter(|o| same_sequence(&o.sequence, &d.sequence))
                    .count()
                    == 1
            }
        };
        if increment {
            column.auto_increment = true;
        } else {
            column.default = Some(DefaultExpr::Raw(format!(
                "{NEXTVAL_FN}('{}')",
                d.sequence_text
            )));
        }
    }
}

/// Applies `COMMENT ON` statements to tables and columns; unknown targets are ignored.
fn bind_comments<'a>(out: &mut [RTable<'a>], comments: Vec<Comment<'a>>) {
    for c in comments {
        let Some(table) = find_table(out, &c.table).and_then(|i| out.get_mut(i)) else {
            continue;
        };
        match c.column {
            None => table.comment = Some(c.text),
            Some(col) => {
                if let Some(target) = table
                    .columns
                    .iter_mut()
                    .find(|k| k.name.eq_ignore_ascii_case(&col))
                {
                    target.comment = Some(c.text);
                }
            }
        }
    }
}

/// Builds a column-only table for a [`KnownTable`]: just enough for FK validation.
fn known_to_table<'a>(known: &'a KnownTable, default_schema: Option<&str>) -> RTable<'a> {
    let mut name = Name {
        schema: known.schema.as_deref().map(Cow::Borrowed),
        name: Cow::Borrowed(known.name.as_str()),
    };
    if let Some(default) = default_schema {
        strip_public(&mut name, default);
    }
    let columns = known
        .columns
        .iter()
        .map(|c| Column {
            name: Cow::Borrowed(c.as_str()),
            ty: String::new(),
            not_null: false,
            default: None,
            unique: false,
            primary_key: known.primary_key.iter().any(|k| k.eq_ignore_ascii_case(c)),
            auto_increment: false,
            references: None,
            enum_values: None,
            comment: None,
            check: None,
            enum_constraint: None,
        })
        .collect();
    RTable {
        name,
        columns,
        indexes: Vec::new(),
        comment: None,
    }
}

/// Binds late constraints, indexes and comments, then validates every reference. `known` are
/// tables of the host document: valid FK targets that are never emitted.
pub(crate) fn resolve<'a>(
    mut ir: Ir<'a>,
    dialect: SqlDialect,
    known: &'a [KnownTable],
) -> Resolved<'a> {
    let default_schema = match dialect {
        SqlDialect::Postgres => Some("public"),
        SqlDialect::SqlServer => Some("dbo"),
        _ => None,
    };
    if let Some(default) = default_schema {
        strip_public_schema(&mut ir, default);
    }
    let known: Vec<RTable<'a>> = known
        .iter()
        .map(|k| known_to_table(k, default_schema))
        .collect();
    let Ir {
        tables,
        mut enums,
        indexes,
        sequences,
        sequence_defaults,
        alter_constraints,
        comments,
        inserts,
        mut warnings,
    } = ir;

    let mut out: Vec<RTable<'a>> = Vec::with_capacity(tables.len());
    let mut pending: Vec<(usize, Fk<'a>)> = Vec::new();
    for t in tables {
        let pos = (t.line, t.col);
        if out.iter().any(|o| same_name(&o.name, &t.name)) {
            warn(
                &mut warnings,
                pos,
                format!(
                    "table `{}` is defined more than once; the first definition is kept",
                    t.name.name
                ),
            );
            continue;
        }
        let idx = out.len();
        let mut table = RTable {
            name: t.name,
            columns: t.columns,
            indexes: Vec::new(),
            comment: t.comment,
        };
        for col in &mut table.columns {
            if let Some(fk) = col.references.take() {
                pending.push((idx, fk));
            }
        }
        out.push(table);
        for k in t.constraints {
            apply_constraint(&mut out, idx, k, &mut pending, &mut warnings, pos);
        }
    }

    for a in alter_constraints {
        let pos = (a.line, a.col);
        match find_table(&out, &a.table) {
            Some(idx) => apply_constraint(
                &mut out,
                idx,
                a.constraint,
                &mut pending,
                &mut warnings,
                pos,
            ),
            None => warn(
                &mut warnings,
                pos,
                format!(
                    "ALTER TABLE references unknown table `{}`; dropped",
                    a.table.name
                ),
            ),
        }
    }

    bind_indexes(&mut out, indexes, &mut warnings);
    bind_comments(&mut out, comments);
    bind_sequence_defaults(&mut out, &sequences, &sequence_defaults);

    synthesize_enums(&mut out, &mut enums);

    let refs = pending
        .into_iter()
        .filter_map(|(idx, fk)| resolve_fk(&out, &known, idx, fk, &mut warnings))
        .collect();

    let records = resolve_inserts(&out, inserts, &mut warnings);

    Resolved {
        tables: out,
        enums,
        refs,
        records,
        warnings,
    }
}

fn resolve_inserts<'a>(
    tables: &[RTable<'a>],
    inserts: Vec<crate::model::InsertStmt<'a>>,
    warnings: &mut Vec<ImportWarning>,
) -> Vec<RRecords<'a>> {
    let mut by_table: Vec<(usize, RRecords<'a>)> = Vec::new();
    for ins in inserts {
        let pos = (ins.line, ins.col);
        let Some(tidx) = find_table(tables, &ins.table) else {
            warn(
                warnings,
                pos,
                format!(
                    "INSERT references unknown table `{}`; dropped",
                    ins.table.name
                ),
            );
            continue;
        };
        let Some(tbl) = tables.get(tidx) else {
            continue;
        };
        let cols: Vec<Text<'a>> = if ins.columns.is_empty() {
            tbl.columns.iter().map(|c| c.name.clone()).collect()
        } else {
            let Some(valid) = known_cols(tbl, &ins.columns, "INSERT", pos, warnings) else {
                continue;
            };
            valid
        };

        if let Some((_, existing)) = by_table.iter_mut().find(|(i, _)| *i == tidx) {
            // Merge columns if needed, padding missing columns with `null`
            let mut col_map = Vec::with_capacity(cols.len());
            for c in &cols {
                if let Some(pos_c) = existing
                    .columns
                    .iter()
                    .position(|ec| ec.eq_ignore_ascii_case(c))
                {
                    col_map.push(pos_c);
                } else {
                    let new_idx = existing.columns.len();
                    existing.columns.push(c.clone());
                    for prev_row in &mut existing.rows {
                        prev_row.push("null".to_string());
                    }
                    col_map.push(new_idx);
                }
            }
            for row in ins.rows {
                let mut merged = vec!["null".to_string(); existing.columns.len()];
                for (ri, val) in row.into_iter().enumerate() {
                    if let Some(&dst) = col_map.get(ri)
                        && let Some(slot) = merged.get_mut(dst)
                    {
                        *slot = val;
                    }
                }
                existing.rows.push(merged);
            }
        } else {
            let col_len = cols.len();
            let rows: Vec<Vec<String>> = ins
                .rows
                .into_iter()
                .map(|mut r| {
                    r.resize(col_len, "null".to_string());
                    r
                })
                .collect();
            by_table.push((
                tidx,
                RRecords {
                    table: tbl.name.clone(),
                    columns: cols,
                    rows,
                },
            ));
        }
    }
    by_table.into_iter().map(|(_, r)| r).collect()
}
