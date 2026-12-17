//! SQLite introspector: `sqlite_master` plus table-valued `pragma_*` functions, read-only.
//!
//! Uses `rusqlite` with the bundled SQLite (not `sqlx-sqlite`, whose `libsqlite3-sys` range
//! excludes the patched releases). The blocking driver runs on tokio's blocking pool.

use crate::model::{Column, ForeignKey, Index, Introspected, Table};
use crate::{Error, sanitize};
use rusqlite::{Connection, OpenFlags};
use std::collections::HashMap;

/// `sqlite:relative.db`, `sqlite:///abs/app.db?mode=ro` or a plain path -> the file path.
fn file_path(target: &str) -> String {
    let t = target.trim();
    if t.to_ascii_lowercase().starts_with("sqlite:") {
        let rest = &t["sqlite:".len()..];
        let rest = rest.strip_prefix("//").unwrap_or(rest);
        return rest.split('?').next().unwrap_or(rest).to_owned();
    }
    t.to_owned()
}

fn open(target: &str) -> Result<Connection, Error> {
    let path = file_path(target);
    if path.is_empty() {
        return Err(Error::InvalidTarget("choose a SQLite database file".into()));
    }
    Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| Error::Connect(sanitize(&e.to_string(), target)))
}

fn qerr(target: &str, e: &rusqlite::Error) -> Error {
    Error::Query(sanitize(&e.to_string(), target))
}

/// Runs a blocking closure on tokio's blocking pool.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| Error::Query(format!("worker failed: {e}")))?
}

pub(crate) async fn read(target: &str) -> Result<Introspected, Error> {
    let target = target.to_owned();
    blocking(move || {
        let conn = open(&target)?;
        read_conn(&conn, &target)
    })
    .await
}

pub(crate) async fn ping(target: &str) -> Result<crate::TestOutcome, Error> {
    let target = target.to_owned();
    blocking(move || {
        let conn = open(&target)?;
        let version: String = conn
            .query_row("SELECT sqlite_version()", [], |r| r.get(0))
            .map_err(|e| qerr(&target, &e))?;
        // Opening an arbitrary non-database file succeeds lazily; this proves it is a database.
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
            r.get::<_, i64>(0)
        })
        .map_err(|e| qerr(&target, &e))?;
        Ok(crate::TestOutcome {
            server: format!("SQLite {version}"),
            schemas: Vec::new(),
        })
    })
    .await
}

fn action(raw: &str) -> Option<String> {
    match raw.to_ascii_uppercase().as_str() {
        "CASCADE" => Some("cascade".to_owned()),
        "SET NULL" => Some("set null".to_owned()),
        "SET DEFAULT" => Some("set default".to_owned()),
        "RESTRICT" => Some("restrict".to_owned()),
        _ => None, // NO ACTION is the default
    }
}

struct FkRow {
    id: i64,
    table: String,
    from: String,
    to: Option<String>,
    on_update: String,
    on_delete: String,
}

/// `(table name, CREATE TABLE statement)` for every user table, ordered by name.
type MasterRow = (String, Option<String>);

/// `(table, column)` -> CHECK expression, as recovered by re-parsing the table DDL.
type ColumnChecks = HashMap<(String, String), Option<String>>;

fn list_tables(conn: &Connection, target: &str) -> Result<Vec<MasterRow>, Error> {
    let e = |x: rusqlite::Error| qerr(target, &x);
    conn.prepare(
        "SELECT name, sql FROM sqlite_master \
         WHERE type = 'table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY name",
    )
    .map_err(e)?
    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
    .map_err(e)?
    .collect::<Result<_, _>>()
    .map_err(e)
}

/// Re-imports the DDL to recover column CHECK constraints (not exposed by the pragmas) and
/// forwards the importer's warnings to `db`.
fn column_checks(masters: &[MasterRow], db: &mut Introspected) -> ColumnChecks {
    let ddl = masters
        .iter()
        .filter_map(|(_, ddl)| ddl.as_deref())
        .collect::<Vec<_>>()
        .join(";\n");
    let imported = sql_import::import_sql_ddl(&ddl, sql_import::SqlDialect::Sqlite);
    db.warnings
        .extend(imported.warnings.into_iter().map(|warning| warning.message));
    let analyzed = dbml_analysis::analyze(&imported.dbml);
    let mut checks = ColumnChecks::new();
    for table in &analyzed.tables {
        for column in &table.columns {
            // SQLite has no enum type: every enum the importer finds came from a column CHECK, which
            // the importer moves out of `check:`. Put it back so the catalog shows the real CHECK.
            let enum_values = analyzed
                .enums
                .iter()
                .find(|e| e.name == column.ty)
                .map(|e| e.values.iter().map(|v| v.name.as_str()).collect::<Vec<_>>());
            let check = match enum_values {
                Some(values) => Some(enum_check(&column.name, &values, column.check.as_deref())),
                None => column.check.clone(),
            };
            // First match wins, as with `find` over tables and columns.
            checks
                .entry((table.name.clone(), column.name.clone()))
                .or_insert(check);
        }
    }
    checks
}

/// `"col" IN ('a', 'b')`, followed by the column's own check as `(..) AND (..)`: the CHECK the DB
/// Modeling exporter writes for an enum column.
fn enum_check(column: &str, values: &[&str], declared: Option<&str>) -> String {
    let list: Vec<String> = values
        .iter()
        .map(|v| format!("'{}'", v.replace('\'', "''")))
        .collect();
    let in_list = format!(
        "\"{}\" IN ({})",
        column.replace('"', "\"\""),
        list.join(", ")
    );
    match declared {
        Some(declared) => format!("({in_list}) AND ({declared})"),
        None => in_list,
    }
}

/// `(pk position, column name)` pairs of a table's primary key.
type PkParts = Vec<(i64, String)>;

/// Columns of `name` (checks applied) plus the `(pk position, column)` pairs, unsorted.
fn read_columns(
    conn: &Connection,
    target: &str,
    name: &str,
    checks: &ColumnChecks,
) -> Result<(Vec<Column>, PkParts), Error> {
    let e = |x: rusqlite::Error| qerr(target, &x);
    // (name, type, notnull, default, pk position)
    let col_rows: Vec<(String, String, i64, Option<String>, i64)> = conn
        .prepare(
            "SELECT name, type, \"notnull\", dflt_value, pk FROM pragma_table_xinfo(?1) \
             WHERE hidden != 1 ORDER BY cid",
        )
        .map_err(e)?
        .query_map([name], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .map_err(e)?
        .collect::<Result<_, _>>()
        .map_err(e)?;

    let mut columns = Vec::new();
    let mut pks: Vec<(i64, String)> = Vec::new();
    for (cname, ty, notnull, default, pk) in col_rows {
        if pk > 0 {
            pks.push((pk, cname.clone()));
        }
        columns.push(Column {
            name: cname,
            ty,
            not_null: notnull != 0,
            primary_key: false,
            unique: false,
            auto_increment: false,
            default,
            comment: None,
            check: None,
            unique_name: None,
        });
    }
    for column in &mut columns {
        if let Some(check) = checks.get(&(name.to_owned(), column.name.clone())) {
            column.check.clone_from(check);
        }
    }
    Ok((columns, pks))
}

/// Folds a single-column primary key into the column, or emits a composite primary-key index.
/// Sorts `pks` by position.
fn apply_primary_key(
    columns: &mut [Column],
    pks: &mut [(i64, String)],
    autoinc: bool,
) -> Vec<Index> {
    pks.sort_by_key(|(order, _)| *order);
    let mut indexes = Vec::new();
    match &*pks {
        [] => {}
        [(_, only)] => {
            if let Some(c) = columns.iter_mut().find(|c| &c.name == only) {
                c.primary_key = true;
                c.auto_increment = autoinc;
            }
        }
        many => indexes.push(Index {
            name: None,
            columns: many.iter().map(|(_, n)| n.clone()).collect(),
            unique: false,
            primary_key: true,
        }),
    }
    indexes
}

/// Secondary indexes of `name`; single-column UNIQUE constraints are folded into `columns`.
fn read_indexes(
    conn: &Connection,
    target: &str,
    name: &str,
    columns: &mut [Column],
    indexes: &mut Vec<Index>,
    warnings: &mut Vec<String>,
) -> Result<(), Error> {
    let e = |x: rusqlite::Error| qerr(target, &x);
    let idx_rows: Vec<(String, i64, String, bool)> = conn
        .prepare("SELECT name, \"unique\", origin, partial FROM pragma_index_list(?1) ORDER BY seq")
        .map_err(e)?
        .query_map([name], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .map_err(e)?
        .collect::<Result<_, _>>()
        .map_err(e)?;
    for (iname, unique, origin, partial) in idx_rows {
        if origin == "pk" {
            continue;
        }
        // Without its `WHERE`, a partial unique index would look like a constraint on every row.
        if partial {
            warnings.push(format!(
                "{name}: index `{iname}` is partial and was skipped"
            ));
            continue;
        }
        let cols: Vec<Option<String>> = conn
            .prepare("SELECT name FROM pragma_index_info(?1) ORDER BY seqno")
            .map_err(e)?
            .query_map([&iname], |r| r.get(0))
            .map_err(e)?
            .collect::<Result<_, _>>()
            .map_err(e)?;
        let Some(cols) = cols.into_iter().collect::<Option<Vec<String>>>() else {
            warnings.push(format!(
                "{name}: index `{iname}` uses an expression and was skipped"
            ));
            continue;
        };
        // Single-column UNIQUE constraint declared in the table: fold into the column.
        if origin == "u"
            && unique != 0
            && cols.len() == 1
            && let Some(c) = columns.iter_mut().find(|c| c.name == cols[0])
        {
            c.unique = true;
            continue;
        }
        indexes.push(Index {
            // Auto-named constraint indexes (`sqlite_autoindex_*`) carry no information.
            name: (!iname.starts_with("sqlite_autoindex_")).then_some(iname),
            columns: cols,
            unique: unique != 0,
            primary_key: false,
        });
    }
    Ok(())
}

fn read_fk_rows(conn: &Connection, target: &str, name: &str) -> Result<Vec<FkRow>, Error> {
    let e = |x: rusqlite::Error| qerr(target, &x);
    conn.prepare(
        "SELECT id, \"table\", \"from\", \"to\", on_update, on_delete \
         FROM pragma_foreign_key_list(?1) ORDER BY id, seq",
    )
    .map_err(e)?
    .query_map([name], |r| {
        Ok(FkRow {
            id: r.get(0)?,
            table: r.get(1)?,
            from: r.get(2)?,
            to: r.get(3)?,
            on_update: r.get(4)?,
            on_delete: r.get(5)?,
        })
    })
    .map_err(e)?
    .collect::<Result<_, _>>()
    .map_err(e)
}

/// Groups the raw per-table FK rows into foreign keys and resolves implicit parent columns
/// (`REFERENCES parent`) through `pk_cols`; unresolvable keys become warnings.
fn resolve_foreign_keys(
    raw_fks: Vec<(String, Vec<FkRow>)>,
    pk_cols: &HashMap<String, Vec<String>>,
    db: &mut Introspected,
) {
    for (from_table, rows) in raw_fks {
        let mut groups: Vec<(i64, ForeignKey, bool)> = Vec::new();
        for r in rows {
            if let Some(g) = groups.iter_mut().find(|(gid, _, _)| *gid == r.id) {
                g.1.from_cols.push(r.from);
                if let Some(t) = r.to {
                    g.1.to_cols.push(t);
                }
            } else {
                let wildcard = r.to.is_none();
                groups.push((
                    r.id,
                    ForeignKey {
                        name: None,
                        from_schema: None,
                        from_table: from_table.clone(),
                        from_cols: vec![r.from],
                        to_schema: None,
                        to_table: r.table,
                        to_cols: r.to.into_iter().collect(),
                        on_delete: action(&r.on_delete),
                        on_update: action(&r.on_update),
                    },
                    wildcard,
                ));
            }
        }
        for (_, mut fk, wildcard) in groups {
            if wildcard || fk.to_cols.is_empty() {
                // `REFERENCES parent` without columns targets the parent's primary key.
                fk.to_cols = pk_cols.get(&fk.to_table).cloned().unwrap_or_default();
            }
            if fk.to_cols.len() == fk.from_cols.len() {
                db.refs.push(fk);
            } else {
                db.warnings.push(format!(
                    "{}: foreign key to `{}` skipped (cannot resolve referenced columns)",
                    fk.from_table, fk.to_table
                ));
            }
        }
    }
}

fn read_conn(conn: &Connection, target: &str) -> Result<Introspected, Error> {
    let mut db = Introspected::default();
    let masters = list_tables(conn, target)?;
    let checks = column_checks(&masters, &mut db);

    let mut pk_cols: HashMap<String, Vec<String>> = HashMap::new();
    let mut raw_fks: Vec<(String, Vec<FkRow>)> = Vec::new();

    for (name, ddl) in &masters {
        let autoinc = ddl
            .as_deref()
            .is_some_and(|s| s.to_ascii_uppercase().contains("AUTOINCREMENT"));

        let (mut columns, mut pks) = read_columns(conn, target, name, &checks)?;
        let mut indexes = apply_primary_key(&mut columns, &mut pks, autoinc);
        pk_cols.insert(name.clone(), pks.iter().map(|(_, n)| n.clone()).collect());
        read_indexes(
            conn,
            target,
            name,
            &mut columns,
            &mut indexes,
            &mut db.warnings,
        )?;
        raw_fks.push((name.clone(), read_fk_rows(conn, target, name)?));

        db.tables.push(Table {
            schema: None,
            name: name.clone(),
            columns,
            indexes,
            comment: None,
            primary_key_name: None,
        });
    }

    resolve_foreign_keys(raw_fks, &pk_cols, &mut db);
    Ok(db)
}

#[cfg(test)]
mod tests {
    use super::{file_path, read_conn};

    #[test]
    fn preserves_column_checks_and_warns_on_table_checks() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE t (amount INTEGER CHECK (amount > 0), CHECK (amount < 100));",
        )
        .unwrap();
        let db = read_conn(&conn, "memory").unwrap();
        let text = crate::to_dbml(&db);
        assert!(text.contains("check: `amount>0`"), "{text}");
        assert!(db.warnings.iter().any(|w| w.contains("constraint")));
    }

    #[test]
    fn partial_indexes_are_skipped_with_a_warning() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE t (code TEXT, del INTEGER); CREATE UNIQUE INDEX ix ON t(code) WHERE del = 0;",
        )
        .unwrap();
        let db = read_conn(&conn, "memory").unwrap();
        assert!(db.tables[0].indexes.is_empty() && !db.tables[0].columns[0].unique);
        assert!(db.warnings.iter().any(|w| w.contains("`ix` is partial")));
    }

    #[test]
    fn extracts_the_file_path() {
        assert_eq!(file_path("/data/app.db"), "/data/app.db");
        assert_eq!(file_path("sqlite:app.db"), "app.db");
        assert_eq!(file_path("sqlite:///abs/app.db?mode=ro"), "/abs/app.db");
        assert_eq!(file_path("SQLITE:rel/app.db"), "rel/app.db");
        assert_eq!(file_path("  ./x.db  "), "./x.db");
    }
}
