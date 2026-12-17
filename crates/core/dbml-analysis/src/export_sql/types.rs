//! SQL identifier quoting, string escaping, column type mapping, and default literals.

use super::dialect::SqlDialect;
use schema::{Column, EnumDef, Schema, Table, naming};
use std::collections::HashMap;

/// Schema e nome de uma tabela.
pub(super) type TableKey = (Option<String>, String);

/// Nome do `CHECK` de cada `(tabela, coluna)` quando não é o `naming::check_name` padrão.
pub(super) type CheckNames = HashMap<(TableKey, String), String>;

/// Enums do schema, encontrados pelo nome que a coluna usa: simples ou `schema.nome`.
pub(super) struct EnumLookup<'a>(HashMap<String, &'a EnumDef>);

impl<'a> EnumLookup<'a> {
    pub(super) fn new(schema: &'a Schema) -> Self {
        let mut map: HashMap<String, &EnumDef> = HashMap::new();
        for e in &schema.enums {
            map.insert(e.name.clone(), e);
            map.insert(e.qualified_name(), e);
        }
        Self(map)
    }

    pub(super) fn get(&self, ty: &str) -> Option<&'a EnumDef> {
        self.0.get(ty.trim()).copied()
    }
}

pub(super) fn write_qualified_ident(
    out: &mut String,
    schema_name: Option<&str>,
    ident: &str,
    dialect: SqlDialect,
) {
    if let Some(s) = schema_name.filter(|s| !s.is_empty()) {
        write_single_ident(out, s, dialect);
        out.push('.');
    }
    write_single_ident(out, ident, dialect);
}

pub(super) fn write_single_ident(out: &mut String, ident: &str, dialect: SqlDialect) {
    match dialect {
        SqlDialect::Postgres | SqlDialect::Sqlite | SqlDialect::Oracle => {
            out.push('"');
            for ch in ident.chars() {
                if ch == '"' {
                    out.push_str("\"\"");
                } else {
                    out.push(ch);
                }
            }
            out.push('"');
        }
        SqlDialect::Mysql => {
            out.push('`');
            for ch in ident.chars() {
                if ch == '`' {
                    out.push_str("``");
                } else {
                    out.push(ch);
                }
            }
            out.push('`');
        }
        SqlDialect::SqlServer => {
            out.push('[');
            for ch in ident.chars() {
                if ch == ']' {
                    out.push_str("]]");
                } else {
                    out.push(ch);
                }
            }
            out.push(']');
        }
    }
}

/// Escreve um literal de string SQL: `'` é duplicado em todos os dialetos; no MySQL a barra
/// invertida também é escapada, senão uma nota terminada em `\` engoliria a aspa de fechamento.
pub(super) fn write_sql_string(out: &mut String, val: &str, dialect: SqlDialect) {
    out.push('\'');
    for ch in val.chars() {
        match ch {
            '\'' => out.push_str("''"),
            '\\' if dialect == SqlDialect::Mysql => out.push_str("\\\\"),
            _ => out.push(ch),
        }
    }
    out.push('\'');
}

/// `"col" IN ('a', 'b')`: restringe a coluna aos valores do enum, nos dialetos sem enum nativo.
fn enum_check_expr(col_name: &str, edef: &EnumDef, dialect: SqlDialect) -> String {
    let mut out = String::new();
    write_single_ident(&mut out, col_name, dialect);
    out.push_str(" IN (");
    for (i, v) in edef.values.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        write_sql_string(&mut out, &v.name, dialect);
    }
    out.push(')');
    out
}

/// `true` quando o dialeto restringe a coluna aos valores do enum com um check constraint: os que
/// guardam o enum como texto e o MySQL, cujo `ENUM(...)` não leva o nome do enum, só o check leva.
const fn enum_is_check(dialect: SqlDialect) -> bool {
    matches!(
        dialect,
        SqlDialect::Sqlite | SqlDialect::SqlServer | SqlDialect::Oracle | SqlDialect::Mysql
    )
}

/// Enum cujo check restringe a coluna, quando o dialeto usa check para isso.
fn checked_enum(enum_def: Option<&EnumDef>, dialect: SqlDialect) -> Option<&EnumDef> {
    enum_def.filter(|e| enum_is_check(dialect) && !e.values.is_empty())
}

/// Nomes de check de enum de todas as colunas de `schema` que têm um (ver
/// [`naming::enum_check_name`]). Calculado antes de os enums virarem texto, pois depois o nome do
/// enum se perde.
pub(super) fn enum_check_names(schema: &Schema, dialect: SqlDialect) -> CheckNames {
    let enums = EnumLookup::new(schema);
    schema
        .tables
        .iter()
        .flat_map(|t| {
            let key = (t.schema.clone(), t.name.clone());
            let enums = &enums;
            t.columns.iter().filter_map(move |c| {
                let edef = checked_enum(enums.get(&c.ty), dialect)?;
                Some((
                    (key.clone(), c.name.clone()),
                    naming::enum_check_name(&edef.name, &t.name, &c.name),
                ))
            })
        })
        .collect()
}

/// Nome do `CHECK` da coluna `column`: o de enum em `names` ou o padrão.
pub(super) fn column_check_name(names: &CheckNames, table: &Table, column: &str) -> String {
    names
        .get(&(
            (table.schema.clone(), table.name.clone()),
            column.to_owned(),
        ))
        .cloned()
        .unwrap_or_else(|| naming::check_name(&table.name, column))
}

/// Escreve o tipo SQL da coluna, sem constraints (ver [`column_check_expr`]).
pub(super) fn write_column_type(
    out: &mut String,
    ty: &str,
    enum_def: Option<&EnumDef>,
    dialect: SqlDialect,
) {
    if let Some(edef) = enum_def {
        match dialect {
            SqlDialect::Postgres => {
                write_qualified_ident(out, edef.schema.as_deref(), &edef.name, dialect);
                return;
            }
            SqlDialect::Mysql => {
                out.push_str("ENUM(");
                for (i, v) in edef.values.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    write_sql_string(out, &v.name, dialect);
                }
                out.push(')');
                return;
            }
            SqlDialect::Sqlite | SqlDialect::SqlServer | SqlDialect::Oracle => {
                let base = match dialect {
                    SqlDialect::SqlServer => "NVARCHAR(255)",
                    SqlDialect::Oracle => "VARCHAR2(255)",
                    _ => "TEXT",
                };
                out.push_str(base);
                return;
            }
        }
    }

    // Strip surrounding DBML quotes (e.g. `"character varying"`, `"text[]"`) and extract trailing
    // array dimensions `[]` so they are emitted unquoted as `TEXT[]`, `INTEGER[]`, etc. (#226).
    let unquoted = ty.trim().trim_matches('"').trim();
    let mut elem = unquoted;
    let mut array_dims = 0usize;
    while let Some(rest) = elem.strip_suffix("[]") {
        array_dims += 1;
        elem = rest.trim_end();
    }

    let (base, params) = match elem.find('(') {
        Some(idx) => (elem[..idx].trim(), Some(&elem[idx..])),
        None => (elem.trim(), None),
    };
    let low = base.to_ascii_lowercase();
    match (dialect, low.as_str()) {
        (SqlDialect::Postgres, "int" | "integer") => out.push_str("INTEGER"),
        (SqlDialect::Postgres | SqlDialect::SqlServer, "bigint") => out.push_str("BIGINT"),
        (SqlDialect::Postgres, "double" | "double precision") => out.push_str("DOUBLE PRECISION"),
        (SqlDialect::Postgres, "bool" | "boolean") => out.push_str("BOOLEAN"),
        (SqlDialect::Postgres, "json" | "jsonb") => out.push_str("JSONB"),
        (SqlDialect::Postgres, "uuid") => out.push_str("UUID"),
        (SqlDialect::Postgres, "text") => out.push_str("TEXT"),
        (SqlDialect::Postgres | SqlDialect::Oracle, "timestamp" | "datetime") => {
            out.push_str("TIMESTAMP");
        }

        // O MySQL recusa `VARCHAR` sem tamanho.
        (SqlDialect::Mysql, "varchar") if params.is_none() => out.push_str("VARCHAR(255)"),
        (SqlDialect::Mysql, "bool" | "boolean") => out.push_str("TINYINT(1)"),
        (SqlDialect::Mysql, "uuid") => out.push_str("CHAR(36)"),
        (SqlDialect::Mysql, "json" | "jsonb") => out.push_str("JSON"),

        (
            SqlDialect::Sqlite,
            "int" | "integer" | "bigint" | "smallint" | "tinyint" | "bool" | "boolean",
        ) => {
            out.push_str("INTEGER");
        }
        (
            SqlDialect::Sqlite,
            "varchar" | "char" | "text" | "uuid" | "timestamp" | "datetime" | "json" | "jsonb",
        ) => {
            out.push_str("TEXT");
        }

        (SqlDialect::SqlServer, "int" | "integer") => out.push_str("INT"),
        (SqlDialect::SqlServer, "bool" | "boolean") => out.push_str("BIT"),
        (SqlDialect::SqlServer, "varchar") => {
            out.push_str("NVARCHAR");
            out.push_str(params.unwrap_or("(255)"));
        }
        (SqlDialect::SqlServer, "text" | "json" | "jsonb") => out.push_str("NVARCHAR(MAX)"),
        (SqlDialect::SqlServer, "timestamp" | "datetime") => out.push_str("DATETIME2"),
        (SqlDialect::SqlServer, "uuid") => out.push_str("UNIQUEIDENTIFIER"),

        (SqlDialect::Oracle, "int" | "integer") => out.push_str("NUMBER(10)"),
        (SqlDialect::Oracle, "bigint") => out.push_str("NUMBER(19)"),
        (SqlDialect::Oracle, "bool" | "boolean") => out.push_str("NUMBER(1)"),
        (SqlDialect::Oracle, "varchar") => {
            out.push_str("VARCHAR2");
            out.push_str(params.unwrap_or("(255)"));
        }
        (SqlDialect::Oracle, "text" | "json" | "jsonb") => out.push_str("CLOB"),
        (SqlDialect::Oracle, "uuid") => out.push_str("RAW(16)"),

        _ => {
            out.push_str(&base.to_ascii_uppercase());
            if let Some(p) = params {
                out.push_str(p);
            }
        }
    }
    for _ in 0..array_dims {
        out.push_str("[]");
    }
}

/// Expressão do `CHECK` da coluna: a exigida pelo tipo (valores do enum, `IS JSON` no Oracle) e a
/// declarada em `[check: ...]`, unidas com `AND` quando há as duas.
pub(super) fn column_check_expr(
    col: &Column,
    enum_def: Option<&EnumDef>,
    dialect: SqlDialect,
) -> Option<String> {
    let from_type = if let Some(edef) = enum_def {
        checked_enum(Some(edef), dialect).map(|e| enum_check_expr(&col.name, e, dialect))
    } else if dialect == SqlDialect::Oracle
        && matches!(
            col.ty.trim().to_ascii_lowercase().as_str(),
            "json" | "jsonb"
        )
    {
        let mut expr = String::new();
        write_single_ident(&mut expr, &col.name, dialect);
        expr.push_str(" IS JSON");
        Some(expr)
    } else {
        None
    };
    let declared = col
        .check
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match (from_type, declared) {
        (Some(t), Some(d)) => Some(format!("({t}) AND ({d})")),
        (Some(t), None) => Some(t),
        (None, d) => d.map(str::to_owned),
    }
}

pub(super) fn write_default_literal(out: &mut String, raw: &str, dialect: SqlDialect) {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("true") || trimmed.eq_ignore_ascii_case("false") {
        let is_true = trimmed.eq_ignore_ascii_case("true");
        match dialect {
            SqlDialect::Postgres | SqlDialect::Mysql => {
                out.push_str(if is_true { "TRUE" } else { "FALSE" });
            }
            SqlDialect::Sqlite | SqlDialect::SqlServer | SqlDialect::Oracle => {
                out.push(if is_true { '1' } else { '0' });
            }
        }
        return;
    }
    if let Some(expr) = trimmed.strip_prefix('`').and_then(|s| s.strip_suffix('`')) {
        if expr.trim().eq_ignore_ascii_case("now()") {
            match dialect {
                SqlDialect::SqlServer => out.push_str("GETDATE()"),
                SqlDialect::Oracle => out.push_str("SYSTIMESTAMP"),
                _ => out.push_str("CURRENT_TIMESTAMP"),
            }
        } else {
            out.push_str(expr);
        }
        return;
    }
    out.push_str(trimmed);
}
