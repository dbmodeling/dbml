//! Deixa dois schemas comparáveis num dialeto: projeção física, grafia de tipos e defaults, nomes
//! do schema padrão e enums na forma que o dialeto guarda.
//!
//! Sem isso, `int4` contra `int` ou `now()` contra `CURRENT_TIMESTAMP` contariam como mudança.

use std::borrow::Cow;

use schema::{Column, IndexColumn, IndexDef, Ref, RefAction, Schema, Table, physical};

use super::super::dialect::SqlDialect;
use super::super::types::{
    CheckNames, EnumLookup, column_check_expr, enum_check_names, write_column_type,
    write_default_literal,
};

/// Quanto da comparação vale para os dois lados.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Matching {
    /// Dois documentos DBML: nomes de constraint e checks contam.
    Documents,
    /// Um documento contra o catálogo de um banco: o nome real da constraint prevalece, e o que a
    /// introspecção não lê (checks, tipo de índice, índice por expressão) fica de fora.
    Catalog,
}

/// Projeta `schema` para a forma física no `dialect`.
pub(super) fn for_dialect(schema: &Schema, dialect: SqlDialect) -> Schema {
    for_dialect_named(schema, dialect).0
}

/// Como [`for_dialect`], devolvendo também o nome do check de cada coluna de enum, que some quando
/// o enum vira texto.
pub(super) fn for_dialect_named(schema: &Schema, dialect: SqlDialect) -> (Schema, CheckNames) {
    let mut s = physical(schema);
    if let Some(default) = default_schema(dialect) {
        strip_schema(&mut s, default);
    }
    let mut check_names = CheckNames::new();
    if dialect == SqlDialect::Postgres {
        for c in s.tables.iter_mut().flat_map(|t| &mut t.columns) {
            expand_serial(c);
        }
    } else {
        check_names = enum_check_names(&s, dialect);
        inline_enums(&mut s, dialect);
    }
    for r in &mut s.refs {
        normalize_actions(r, dialect);
    }
    (s, check_names)
}

/// Schema que o banco assume quando o nome vem sem qualificador.
const fn default_schema(dialect: SqlDialect) -> Option<&'static str> {
    match dialect {
        SqlDialect::Postgres => Some("public"),
        SqlDialect::SqlServer => Some("dbo"),
        SqlDialect::Mysql | SqlDialect::Sqlite | SqlDialect::Oracle => None,
    }
}

fn strip_schema(s: &mut Schema, default: &str) {
    let strip = |name: &mut Option<String>| {
        if name.as_deref() == Some(default) {
            *name = None;
        }
    };
    let prefix = format!("{default}.");
    for t in &mut s.tables {
        strip(&mut t.schema);
        for c in &mut t.columns {
            if let Some(rest) = c.ty.strip_prefix(&prefix) {
                c.ty = rest.to_owned();
            }
        }
    }
    for e in &mut s.enums {
        strip(&mut e.schema);
    }
    for r in &mut s.refs {
        strip(&mut r.from.schema);
        strip(&mut r.to.schema);
    }
}

/// `serial` é só um atalho para inteiro com autoincremento.
fn expand_serial(c: &mut Column) {
    let base = match c.ty.to_ascii_lowercase().as_str() {
        "serial" | "serial4" => "int",
        "bigserial" | "serial8" => "bigint",
        "smallserial" | "serial2" => "smallint",
        _ => return,
    };
    base.clone_into(&mut c.ty);
    c.increment = true;
}

/// Fora do Postgres não existe tipo enum à parte: a coluna guarda o `ENUM(...)` do MySQL ou um
/// texto com check constraint.
fn inline_enums(s: &mut Schema, dialect: SqlDialect) {
    let source = s.clone();
    let enums = EnumLookup::new(&source);
    for c in s.tables.iter_mut().flat_map(|t| &mut t.columns) {
        let def = enums.get(&c.ty);
        c.check = column_check_expr(c, def, dialect);
        if def.is_some() {
            let mut ty = String::new();
            write_column_type(&mut ty, &c.ty, def, dialect);
            c.ty = ty;
        } else if dialect == SqlDialect::Oracle
            && matches!(c.ty.to_ascii_lowercase().as_str(), "json" | "jsonb")
        {
            // O `IS JSON` já foi para o check.
            "clob".clone_into(&mut c.ty);
        }
    }
    s.enums.clear();
}

/// Descarta ações que o dialeto trata como a ausência de ação ou não sabe representar.
fn normalize_actions(r: &mut Ref, dialect: SqlDialect) {
    let restrict_is_default = matches!(
        dialect,
        SqlDialect::Mysql | SqlDialect::SqlServer | SqlDialect::Oracle
    );
    if restrict_is_default {
        for action in [&mut r.on_delete, &mut r.on_update] {
            if *action == Some(RefAction::Restrict) {
                *action = None;
            }
        }
    }
    if dialect == SqlDialect::Oracle {
        r.on_update = None;
        if r.on_delete == Some(RefAction::SetDefault) {
            r.on_delete = None;
        }
    }
}

/// Dá a `base` a grafia de `head` onde os dois significam o mesmo, para que o diff só mostre
/// diferença real. As tabelas já precisam ter o nome final (renomeações aplicadas).
pub(super) fn align(base: &mut Schema, head: &mut Schema, dialect: SqlDialect, matching: Matching) {
    if matching == Matching::Catalog {
        keep_only_introspected(base, dialect);
        keep_only_introspected(head, dialect);
    }
    for b in &mut base.tables {
        let Some(h) = head
            .tables
            .iter_mut()
            .find(|h| h.name == b.name && h.schema == b.schema)
        else {
            continue;
        };
        for bc in &mut b.columns {
            if let Some(hc) = h.columns.iter().find(|hc| hc.name == bc.name) {
                align_column(bc, hc, dialect);
            }
        }
        align_indexes(b, h, matching);
    }
    if matching == Matching::Catalog {
        for r in &mut head.refs {
            if let Some(found) = base.refs.iter().find(|b| same_ref(b, r)) {
                r.name.clone_from(&found.name);
            }
        }
    }
}

/// A introspecção não lê estas partes do catálogo: compará-las só produziria ruído.
fn keep_only_introspected(s: &mut Schema, dialect: SqlDialect) {
    for t in &mut s.tables {
        if dialect != SqlDialect::Sqlite {
            for c in &mut t.columns {
                c.check = None;
            }
        }
        t.indexes
            .retain(|ix| ix.columns.iter().all(|c| c.column_name().is_some()));
        for ix in &mut t.indexes {
            ix.index_type = None;
        }
    }
}

fn same_ref(a: &Ref, b: &Ref) -> bool {
    a.from.schema == b.from.schema
        && a.from.table == b.from.table
        && a.from.cols() == b.from.cols()
        && a.to.schema == b.to.schema
        && a.to.table == b.to.table
        && a.to.cols() == b.to.cols()
}

fn align_column(base: &mut Column, head: &Column, dialect: SqlDialect) {
    if type_key(&base.ty, dialect) == type_key(&head.ty, dialect) {
        base.ty.clone_from(&head.ty);
    }
    if default_key(base.default_value.as_deref(), dialect)
        == default_key(head.default_value.as_deref(), dialect)
    {
        base.default_value.clone_from(&head.default_value);
    }
    if base.check.as_deref().map(expr_key) == head.check.as_deref().map(expr_key) {
        base.check.clone_from(&head.check);
    }
}

fn align_indexes(base: &Table, head: &mut Table, matching: Matching) {
    let mut taken = vec![false; base.indexes.len()];
    for h in &mut head.indexes {
        let same = |b: &IndexDef| b.pk == h.pk && b.unique == h.unique && b.columns == h.columns;
        let found = base
            .indexes
            .iter()
            .enumerate()
            .find(|(i, b)| !taken.get(*i).copied().unwrap_or(true) && same(b));
        // Sem nome declarado, a PK fica com o nome que já tem no banco.
        if let Some((i, b)) = found
            && (matching == Matching::Catalog || (h.pk && h.name.is_none()))
        {
            h.name.clone_from(&b.name);
            if let Some(t) = taken.get_mut(i) {
                *t = true;
            }
        }
    }
}

/// Dois tipos com a mesma chave são o mesmo tipo no dialeto.
pub(super) fn type_key(ty: &str, dialect: SqlDialect) -> String {
    if ty.to_ascii_lowercase().starts_with("enum(") {
        return without_outer_spaces(ty);
    }
    let compact: String = ty.trim().trim_matches('"').to_ascii_lowercase();
    let (base, params) = match compact.split_once('(') {
        Some((b, p)) => (b.trim(), p.split_whitespace().collect::<String>()),
        None => (compact.as_str(), String::new()),
    };
    let alias = canonical_base(base, dialect);
    let canonical: Cow<'_, str> = if params.is_empty() {
        alias.into()
    } else if dialect == SqlDialect::Mysql && has_display_width(base) && params != "1)" {
        // `int(11)`: a largura de exibição não muda o tipo.
        let suffix = params.split_once(')').map_or("", |(_, rest)| rest);
        if suffix.is_empty() {
            alias.into()
        } else {
            format!("{alias} {suffix}").into()
        }
    } else {
        format!("{alias}({params}").into()
    };
    let mut out = String::new();
    write_column_type(&mut out, &canonical, None, dialect);
    out.to_ascii_uppercase()
}

/// Tira os espaços que estão fora das aspas simples: `ENUM('a', 'b c')` → `ENUM('a','b c')`.
fn without_outer_spaces(s: &str) -> String {
    let mut quoted = false;
    s.chars()
        .filter(|c| {
            quoted ^= *c == '\'';
            quoted || !c.is_whitespace()
        })
        .collect()
}

fn has_display_width(base: &str) -> bool {
    matches!(
        base,
        "tinyint" | "smallint" | "mediumint" | "int" | "integer" | "bigint"
    )
}

/// Nome canônico de um tipo, entre os sinônimos que o dialeto aceita.
fn canonical_base(base: &str, dialect: SqlDialect) -> &str {
    use SqlDialect::{Mysql, Postgres, SqlServer};
    match (dialect, base) {
        (_, "integer") | (Postgres, "int4") => "int",
        (_, "character varying") | (SqlServer, "nvarchar") => "varchar",
        (_, "character") | (Postgres, "bpchar") => "char",
        (Postgres, "int8") => "bigint",
        (Postgres, "int2") => "smallint",
        (Postgres, "float8" | "double precision" | "float") | (Mysql, "double precision") => {
            "double"
        }
        (Postgres, "float4") => "real",
        (Postgres, "timestamp without time zone") | (SqlServer, "datetime2") => "timestamp",
        (Postgres, "timestamp with time zone") => "timestamptz",
        (Postgres, "time without time zone") => "time",
        (Postgres, "time with time zone") => "timetz",
        (SqlServer, "bit") => "boolean",
        (SqlServer, "uniqueidentifier") => "uuid",
        (SqlServer, "double" | "double precision") => "float",
        (Postgres | Mysql | SqlServer, "numeric" | "dec") => "decimal",
        _ => base,
    }
}

/// Dois defaults com a mesma chave gravam o mesmo valor.
fn default_key(raw: Option<&str>, dialect: SqlDialect) -> Option<String> {
    let raw = raw?.trim();
    let inner = raw
        .strip_prefix('`')
        .and_then(|s| s.strip_suffix('`'))
        .unwrap_or(raw);
    if inner.starts_with('\'') {
        // Um número entre aspas é o mesmo default que o número.
        let literal = inner.trim_matches('\'');
        return Some(number_key(literal).unwrap_or_else(|| inner.to_owned()));
    }
    let lower = strip_parens(inner).to_ascii_lowercase();
    if is_now(&lower) {
        return Some("now()".to_owned());
    }
    let mut out = String::new();
    write_default_literal(&mut out, &lower, dialect);
    if dialect == SqlDialect::Mysql {
        // No MySQL, TRUE e FALSE são 1 e 0.
        if out == "TRUE" {
            return Some("1".to_owned());
        } else if out == "FALSE" {
            return Some("0".to_owned());
        }
    }
    Some(number_key(&out).unwrap_or(out))
}

fn number_key(s: &str) -> Option<String> {
    s.parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .map(|n| n.to_string())
}

fn is_now(lower: &str) -> bool {
    matches!(
        lower.trim_end_matches("()"),
        "now" | "current_timestamp" | "getdate" | "sysdatetime" | "systimestamp" | "localtimestamp"
    ) || lower == "current_timestamp(0)"
}

fn strip_parens(s: &str) -> &str {
    let mut t = s.trim();
    while let Some(inner) = t.strip_prefix('(').and_then(|r| r.strip_suffix(')')) {
        let mut depth = 0i32;
        let balanced = inner.chars().all(|c| {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            depth >= 0
        });
        if !balanced || depth != 0 {
            break;
        }
        t = inner.trim();
    }
    t
}

/// Expressão sem espaços, aspas de identificador e maiúsculas fora dos literais.
fn expr_key(expr: &str) -> String {
    let mut out = String::with_capacity(expr.len());
    let mut in_literal = false;
    for ch in strip_parens(expr).chars() {
        if ch == '\'' {
            in_literal = !in_literal;
            out.push(ch);
        } else if in_literal {
            out.push(ch);
        } else if !ch.is_whitespace() && !matches!(ch, '"' | '`' | '[' | ']') {
            out.extend(ch.to_lowercase());
        }
    }
    out
}

/// Colunas simples de um índice, na ordem.
pub(super) fn index_columns(ix: &IndexDef) -> Vec<&str> {
    ix.columns
        .iter()
        .filter_map(IndexColumn::column_name)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synonyms_share_a_type_key() {
        for (dialect, a, b) in [
            (SqlDialect::Postgres, "int4", "integer"),
            (SqlDialect::Postgres, "character varying(20)", "varchar(20)"),
            (SqlDialect::Postgres, "numeric(10, 2)", "decimal(10,2)"),
            (SqlDialect::Postgres, "double", "float8"),
            (SqlDialect::Mysql, "int(11)", "int"),
            (SqlDialect::Mysql, "int(10) unsigned", "int unsigned"),
            (SqlDialect::Mysql, "tinyint(1)", "boolean"),
            (SqlDialect::Sqlite, "varchar(20)", "text"),
            (SqlDialect::SqlServer, "nvarchar(50)", "varchar(50)"),
        ] {
            assert_eq!(type_key(a, dialect), type_key(b, dialect), "{a} / {b}");
        }
    }

    #[test]
    fn different_types_keep_different_keys() {
        for (dialect, a, b) in [
            (SqlDialect::Postgres, "int", "bigint"),
            (SqlDialect::Postgres, "varchar(20)", "varchar(30)"),
            (SqlDialect::Mysql, "int unsigned", "int"),
            (SqlDialect::Mysql, "tinyint", "boolean"),
        ] {
            assert_ne!(type_key(a, dialect), type_key(b, dialect), "{a} / {b}");
        }
    }

    #[test]
    fn equivalent_defaults_share_a_key() {
        for (dialect, a, b) in [
            (SqlDialect::Postgres, "`now()`", "`CURRENT_TIMESTAMP`"),
            (SqlDialect::SqlServer, "`now()`", "`getdate()`"),
            (SqlDialect::SqlServer, "true", "1"),
            (SqlDialect::Mysql, "true", "1"),
            (SqlDialect::Mysql, "0", "'0.00'"),
        ] {
            assert_eq!(
                default_key(Some(a), dialect),
                default_key(Some(b), dialect),
                "{a} / {b}"
            );
        }
        assert_ne!(
            default_key(Some("'a'"), SqlDialect::Postgres),
            default_key(Some("'A'"), SqlDialect::Postgres)
        );
        assert_ne!(
            default_key(None, SqlDialect::Postgres),
            default_key(Some("0"), SqlDialect::Postgres)
        );
    }
}
