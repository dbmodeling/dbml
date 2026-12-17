//! Validação de tipos de coluna: catálogo, sugestões e parâmetros de tamanho/precisão.

use super::{Diagnostic, Severity, diag, range};
use dbml_syntax::{SyntaxKind, SyntaxToken, unquote};
use std::collections::HashSet;

/// Catalog of recognized SQL/DBML data types.
const KNOWN_TYPES: &[&str] = &[
    "int",
    "integer",
    "tinyint",
    "smallint",
    "mediumint",
    "bigint",
    "int2",
    "int4",
    "int8",
    "serial",
    "smallserial",
    "bigserial",
    "decimal",
    "numeric",
    "number",
    "real",
    "float",
    "float4",
    "float8",
    "double",
    "double precision",
    "money",
    "varchar",
    "varchar2",
    "char",
    "character",
    "character varying",
    "nvarchar",
    "nvarchar2",
    "nchar",
    "text",
    "tinytext",
    "mediumtext",
    "longtext",
    "clob",
    "uuid",
    "uniqueidentifier",
    "boolean",
    "bool",
    "bit",
    "bit varying",
    "date",
    "datetime",
    "datetime2",
    "smalldatetime",
    "time",
    "timetz",
    "time with time zone",
    "time without time zone",
    "timestamp",
    "timestamptz",
    "timestamp with time zone",
    "timestamp without time zone",
    "interval",
    "year",
    "json",
    "jsonb",
    "xml",
    "bytea",
    "blob",
    "binary",
    "varbinary",
    "inet",
    "cidr",
    "macaddr",
    "point",
    "line",
    "polygon",
    "geometry",
    "geography",
    "tsvector",
    "tsquery",
    "array",
    "enum",
    "set",
];

/// Família de um tipo para comparar as pontas de uma FK: o tamanho (`int` x `bigint`) não conta.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TypeFamily {
    Number,
    Text,
    Uuid,
    Bool,
    Temporal,
    Binary,
    Json,
}

const NUMBER_TYPES: &[&str] = &[
    "int",
    "integer",
    "tinyint",
    "smallint",
    "mediumint",
    "bigint",
    "int2",
    "int4",
    "int8",
    "serial",
    "smallserial",
    "bigserial",
    "decimal",
    "numeric",
    "number",
    "real",
    "float",
    "float4",
    "float8",
    "double",
    "money",
];
const TEXT_TYPES: &[&str] = &[
    "varchar",
    "varchar2",
    "char",
    "character",
    "nvarchar",
    "nvarchar2",
    "nchar",
    "text",
    "tinytext",
    "mediumtext",
    "longtext",
    "clob",
];
const BOOL_TYPES: &[&str] = &["boolean", "bool", "bit"];
const TEMPORAL_TYPES: &[&str] = &[
    "date",
    "datetime",
    "datetime2",
    "smalldatetime",
    "time",
    "timetz",
    "timestamp",
    "timestamptz",
    "interval",
    "year",
];
const BINARY_TYPES: &[&str] = &["bytea", "blob", "binary", "varbinary"];
const JSON_TYPES: &[&str] = &["json", "jsonb"];
const UUID_TYPES: &[&str] = &["uuid", "uniqueidentifier"];

/// Tipos de tamanho variável que aceitam `(max)` no lugar do número (SQL Server).
const MAX_SIZE_TYPES: &[&str] = &["varchar", "nvarchar", "varbinary"];
/// Palavra que substitui o tamanho em `varchar(max)`; sem diferenciar maiúsculas.
const MAX_SIZE_KEYWORD: &str = "max";

/// Família do tipo-base (minúsculo); `None` para enums, tipos próprios e arrays.
pub(super) fn type_family(base: &str) -> Option<TypeFamily> {
    let families: [(&[&str], TypeFamily); 7] = [
        (NUMBER_TYPES, TypeFamily::Number),
        (TEXT_TYPES, TypeFamily::Text),
        (UUID_TYPES, TypeFamily::Uuid),
        (BOOL_TYPES, TypeFamily::Bool),
        (TEMPORAL_TYPES, TypeFamily::Temporal),
        (BINARY_TYPES, TypeFamily::Binary),
        (JSON_TYPES, TypeFamily::Json),
    ];
    families
        .iter()
        .find_map(|(names, family)| names.contains(&base).then_some(*family))
}

pub(super) fn levenshtein(a: &str, b: &str) -> usize {
    let b_chars: Vec<char> = b.chars().collect();
    let mut costs: Vec<usize> = (0..=b_chars.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut last = i;
        costs[0] = i + 1;
        for (j, &cb) in b_chars.iter().enumerate() {
            let old = costs[j + 1];
            costs[j + 1] = if ca == cb {
                last
            } else {
                1 + last.min(old).min(costs[j])
            };
            last = old;
        }
    }
    costs[b_chars.len()]
}

fn suggest_type(input: &str) -> Option<&'static str> {
    let low = input.to_ascii_lowercase();
    KNOWN_TYPES
        .iter()
        .copied()
        .filter_map(|t| {
            let d = levenshtein(&low, t);
            (d <= 2 || (low.len() >= 4 && t.starts_with(&low))).then_some((d, t))
        })
        .min_by_key(|(d, _)| *d)
        .map(|(_, t)| t)
}

pub(super) fn collect_enums(text: &str) -> HashSet<String> {
    let mut enums = HashSet::new();
    for e in crate::analyze(text).enums {
        let bare = e.name.to_ascii_lowercase();
        if let Some(s) = &e.schema {
            enums.insert(format!("{}.{bare}", s.to_ascii_lowercase()));
        }
        enums.insert(bare);
    }
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed
            .strip_prefix("Enum ")
            .or_else(|| trimmed.strip_prefix("enum "))
        {
            let name = rest
                .split(|c: char| c.is_whitespace() || c == '{')
                .next()
                .unwrap_or("")
                .trim();
            if !name.is_empty() {
                enums.insert(unquote(name).to_ascii_lowercase());
            }
        }
    }
    enums
}

/// Tipo-base de um array entre aspas: `"text[]"` → `text`, `"character varying(255)[]"` →
/// `character varying`. Sem `[]` no fim, devolve o tipo como veio.
fn array_element_type(base: &str) -> String {
    let mut elem = base.trim();
    if !elem.ends_with("[]") {
        return base.to_owned();
    }
    while let Some(rest) = elem.strip_suffix("[]") {
        elem = rest.trim_end();
    }
    if let Some((head, _)) = elem.split_once('(') {
        elem = head.trim_end();
    }
    elem.to_owned()
}

pub(super) fn check_column_type(
    cname: &str,
    ty_toks: &[SyntaxToken],
    enums: &HashSet<String>,
    out: &mut Vec<Diagnostic>,
) {
    let base_tok = &ty_toks[0];
    let (base, rest) = if ty_toks.len() >= 3
        && ty_toks[1].text() == "."
        && matches!(ty_toks[2].kind(), SyntaxKind::Ident | SyntaxKind::Str)
    {
        (
            format!(
                "{}.{}",
                unquote(ty_toks[0].text()).to_ascii_lowercase(),
                unquote(ty_toks[2].text()).to_ascii_lowercase()
            ),
            &ty_toks[3..],
        )
    } else {
        (unquote(base_tok.text()).to_ascii_lowercase(), &ty_toks[1..])
    };
    let base = array_element_type(&base);
    let is_known = KNOWN_TYPES.contains(&base.as_str()) || enums.contains(&base);
    if !is_known {
        let msg = match suggest_type(&base) {
            Some(sug) => format!(
                "Unknown type `{}` on column `{cname}` (did you mean `{sug}`?)",
                base_tok.text()
            ),
            None => format!("Unknown type `{}` on column `{cname}`", base_tok.text()),
        };
        out.push(diag(range(base_tok), Severity::Error, msg));
    }

    // Strip trailing unquoted array brackets `[]` (e.g. `int[]`, `varchar(50)[]`, #226).
    let mut rest = rest;
    while rest.len() >= 2
        && rest[rest.len() - 2].kind() == SyntaxKind::LBracket
        && rest[rest.len() - 1].kind() == SyntaxKind::RBracket
    {
        rest = &rest[..rest.len() - 2];
    }

    // Valida parênteses de precisão/tamanho e tokens extras antes de `[`
    if !rest.is_empty() {
        let lparen = rest.iter().position(|k| k.kind() == SyntaxKind::LParen);
        let rparen = rest.iter().position(|k| k.kind() == SyntaxKind::RParen);
        match (lparen, rparen) {
            (Some(0), Some(r)) => {
                let inner = &rest[1..r];
                let is_value_list = matches!(base.as_str(), "set" | "enum")
                    && !inner.is_empty()
                    && inner
                        .iter()
                        .all(|k| matches!(k.kind(), SyntaxKind::Str | SyntaxKind::Comma));
                let is_max_size = MAX_SIZE_TYPES.contains(&base.as_str())
                    && matches!(inner, [k] if k.kind() == SyntaxKind::Ident
                        && k.text().eq_ignore_ascii_case(MAX_SIZE_KEYWORD));
                if inner.is_empty() {
                    out.push(diag(
                        range(&rest[0]),
                        Severity::Error,
                        format!("Empty type parameters `()` in type `{}`", base_tok.text()),
                    ));
                } else if is_max_size {
                    // SQL Server `varchar(max)` / `nvarchar(max)` / `varbinary(max)`
                } else if is_value_list {
                    // MySQL `set('a', 'b')` / inline `enum('a', 'b')` (#225)
                } else if inner
                    .iter()
                    .any(|k| !matches!(k.kind(), SyntaxKind::Number | SyntaxKind::Comma))
                {
                    out.push(diag(
                        range(&inner[0]),
                        Severity::Error,
                        format!(
                            "Invalid size/precision for type `{}` (expected number)",
                            base_tok.text()
                        ),
                    ));
                } else {
                    check_type_param_values(cname, base_tok, &base, inner, out);
                }
                if let Some(extra) = rest.get(r + 1) {
                    out.push(diag(
                        range(extra),
                        Severity::Error,
                        format!(
                            "Unexpected token `{}` after column type on `{cname}`",
                            extra.text()
                        ),
                    ));
                }
            }
            (Some(l), None) => {
                out.push(diag(
                    range(&rest[l]),
                    Severity::Error,
                    format!("Missing `)` in type parameters for `{}`", base_tok.text()),
                ));
            }
            (None, Some(r)) => {
                out.push(diag(
                    range(&rest[r]),
                    Severity::Error,
                    format!("Unexpected `)` in column type on `{cname}`"),
                ));
            }
            _ => {
                out.push(diag(
                    range(&rest[0]),
                    Severity::Error,
                    format!(
                        "Unexpected token `{}` after type `{}` on column `{cname}`",
                        rest[0].text(),
                        base_tok.text()
                    ),
                ));
            }
        }
    }
}

fn check_type_param_values(
    cname: &str,
    base_tok: &SyntaxToken,
    base: &str,
    inner: &[SyntaxToken],
    out: &mut Vec<Diagnostic>,
) {
    let mut nums: Vec<(u64, &SyntaxToken)> = Vec::new();
    for part in inner.split(|k| k.kind() == SyntaxKind::Comma) {
        if part.len() != 1 || part[0].kind() != SyntaxKind::Number {
            let err_tok = part.first().unwrap_or(base_tok);
            out.push(diag(
                range(err_tok),
                Severity::Error,
                format!(
                    "Malformed type parameters in `{}` on column `{cname}`",
                    base_tok.text()
                ),
            ));
            return;
        }
        let Ok(n) = part[0].text().parse::<u64>() else {
            out.push(diag(
                range(&part[0]),
                Severity::Error,
                format!(
                    "Invalid integer parameter `{}` for type `{}` on column `{cname}`",
                    part[0].text(),
                    base_tok.text()
                ),
            ));
            return;
        };
        nums.push((n, &part[0]));
    }

    match base {
        "decimal" | "numeric" | "number" => {
            if nums.len() > 2 {
                out.push(diag(
                    range(nums[2].1),
                    Severity::Error,
                    format!(
                        "Type `{}` accepts at most 2 parameters (precision, scale)",
                        base_tok.text()
                    ),
                ));
                return;
            }
            let (precision, p_tok) = nums[0];
            if precision == 0 {
                out.push(diag(
                    range(p_tok),
                    Severity::Warning,
                    format!(
                        "Precision for `{}` on column `{cname}` should be greater than 0",
                        base_tok.text()
                    ),
                ));
            } else if precision > 65 {
                let hint = if nums.len() == 1 && (100..=659).contains(&precision) {
                    " — did you forget a comma (e.g., `decimal(10, 2)`)?"
                } else {
                    ""
                };
                out.push(diag(
                    range(p_tok),
                    Severity::Warning,
                    format!(
                        "Precision {precision} for `{}` on column `{cname}` exceeds SQL maximum (65){hint}",
                        base_tok.text()
                    ),
                ));
            }
            if let Some(&(scale, s_tok)) = nums.get(1)
                && scale > precision
            {
                out.push(diag(
                    range(s_tok),
                    Severity::Error,
                    format!(
                        "Scale ({scale}) cannot exceed precision ({precision}) in `{}` on column `{cname}`",
                        base_tok.text()
                    ),
                ));
            }
        }
        "varchar" | "varchar2" | "char" | "nvarchar" | "nvarchar2" | "nchar" => {
            if nums.len() > 1 {
                out.push(diag(
                    range(nums[1].1),
                    Severity::Error,
                    format!("Type `{}` accepts only 1 length parameter", base_tok.text()),
                ));
                return;
            }
            let (len, l_tok) = nums[0];
            if len == 0 {
                out.push(diag(
                    range(l_tok),
                    Severity::Warning,
                    format!(
                        "Length for `{}` on column `{cname}` should be greater than 0",
                        base_tok.text()
                    ),
                ));
            }
        }
        _ => {}
    }
}
