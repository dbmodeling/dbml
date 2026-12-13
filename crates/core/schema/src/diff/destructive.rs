//! Mudanças que podem perder dados ou falhar numa tabela com linhas, sem depender de dialeto.

use serde::{Deserialize, Serialize};

use super::{Change, EnumChange, SchemaDiff, TableChange, TableModified};
use crate::model::format_qualified;
use crate::{Column, EnumDef};

/// Tipo de mudança destrutiva.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DestructiveKind {
    /// A tabela e todas as linhas dela somem.
    TableDropped,
    /// A coluna e os dados dela somem.
    ColumnDropped,
    /// O tipo novo não comporta todos os valores do antigo.
    TypeNarrowed,
    /// `not null` sem default: falha se já houver linhas sem valor.
    NotNullWithoutDefault,
    /// Linhas que usam o valor removido ficam inválidas.
    EnumValueRemoved,
}

/// Uma mudança destrutiva e o objeto que ela atinge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DestructiveChange {
    /// O que torna a mudança arriscada.
    pub kind: DestructiveKind,
    /// Objeto atingido: `tabela`, `tabela.coluna` ou `enum.valor`.
    pub target: String,
}

/// Lista as mudanças destrutivas de `diff`, na ordem do diff.
#[must_use]
pub fn destructive_changes(diff: &SchemaDiff) -> Vec<DestructiveChange> {
    let mut out = Vec::new();
    for change in &diff.tables {
        match change {
            TableChange::Added(_) => {}
            TableChange::Removed(t) => {
                push(&mut out, DestructiveKind::TableDropped, t.qualified_name());
            }
            TableChange::Modified(m) => modified_table(&mut out, m),
        }
    }
    for change in &diff.enums {
        if let EnumChange::Modified(m) = change {
            let name = EnumDef {
                schema: m.schema.clone(),
                name: m.name.clone(),
                ..EnumDef::default()
            }
            .qualified_name();
            for value in &m.values {
                if let Change::Removed(v) = value {
                    push(
                        &mut out,
                        DestructiveKind::EnumValueRemoved,
                        format!("{name}.{}", v.name),
                    );
                }
            }
        }
    }
    out
}

fn push(out: &mut Vec<DestructiveChange>, kind: DestructiveKind, target: String) {
    out.push(DestructiveChange { kind, target });
}

fn modified_table(out: &mut Vec<DestructiveChange>, m: &TableModified) {
    let table = format_qualified(m.schema.as_deref(), &m.name);
    let needs_value =
        |c: &Column| (c.not_null || c.pk) && c.default_value.is_none() && !c.increment;
    for change in &m.columns {
        match change {
            Change::Removed(c) => push(
                out,
                DestructiveKind::ColumnDropped,
                format!("{table}.{}", c.name),
            ),
            Change::Added(c) => {
                if needs_value(c) {
                    push(
                        out,
                        DestructiveKind::NotNullWithoutDefault,
                        format!("{table}.{}", c.name),
                    );
                }
            }
            Change::Modified { before, after } => {
                if is_narrowing(&before.ty, &after.ty) {
                    push(
                        out,
                        DestructiveKind::TypeNarrowed,
                        format!("{table}.{}", after.name),
                    );
                }
                if needs_value(after) && !(before.not_null || before.pk) {
                    push(
                        out,
                        DestructiveKind::NotNullWithoutDefault,
                        format!("{table}.{}", after.name),
                    );
                }
            }
        }
    }
}

/// Família de um tipo SQL, com o que é preciso para comparar capacidade dentro dela.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Family {
    /// Inteiro, com a largura em bytes.
    Integer(u8),
    /// Decimal exato `(dígitos, escala)`; `None` = sem limite declarado.
    Decimal(Option<(u32, u32)>),
    /// Ponto flutuante, com a largura em bytes.
    Float(u8),
    /// Texto com limite de caracteres; `None` = sem limite.
    Text(Option<u32>),
    /// Qualquer outro tipo: só é igual a si mesmo.
    Other(String),
}

/// Dígitos decimais que cabem com folga num inteiro de `bytes` bytes.
const fn integer_digits(bytes: u8) -> u32 {
    match bytes {
        1 => 3,
        2 => 5,
        3 => 7,
        4 => 10,
        _ => 19,
    }
}

fn family(ty: &str) -> Family {
    let lower = ty.trim().trim_matches('"').to_ascii_lowercase();
    let (base, params) = match lower.split_once('(') {
        Some((b, p)) => (b.trim(), Some(p.trim_end().trim_end_matches(')'))),
        None => (lower.as_str(), None),
    };
    let numbers: Vec<u32> = params
        .into_iter()
        .flat_map(|p| p.split(','))
        .filter_map(|n| n.trim().parse().ok())
        .collect();
    match base {
        "tinyint" => Family::Integer(1),
        "smallint" | "int2" | "smallserial" => Family::Integer(2),
        "mediumint" => Family::Integer(3),
        "int" | "integer" | "int4" | "serial" => Family::Integer(4),
        "bigint" | "int8" | "bigserial" => Family::Integer(8),
        "decimal" | "numeric" | "number" | "dec" => Family::Decimal(
            numbers
                .first()
                .map(|p| (*p, numbers.get(1).copied().unwrap_or(0))),
        ),
        "real" | "float4" => Family::Float(4),
        "float" | "double" | "float8" | "double precision" => Family::Float(8),
        "varchar" | "character varying" | "char" | "character" | "nvarchar" | "nchar"
        | "varchar2" | "nvarchar2" | "bpchar" => Family::Text(numbers.first().copied()),
        "text" | "clob" | "longtext" | "string" => Family::Text(None),
        _ => Family::Other(lower),
    }
}

/// `true` quando um valor válido em `before` pode não caber em `after`.
///
/// Trocas entre famílias contam como estreitamento, exceto para texto sem limite, inteiro para
/// decimal com dígitos suficientes e inteiro para ponto flutuante de 8 bytes.
#[must_use]
pub fn is_narrowing(before: &str, after: &str) -> bool {
    let limit_shrinks = |b: Option<u32>, a: Option<u32>| match (b, a) {
        (_, None) => false,
        (None, Some(_)) => true,
        (Some(b), Some(a)) => a < b,
    };
    match (family(before), family(after)) {
        (Family::Integer(b), Family::Integer(a)) | (Family::Float(b), Family::Float(a)) => a < b,
        (Family::Decimal(b), Family::Decimal(a)) => match (b, a) {
            (_, None) => false,
            (None, Some(_)) => true,
            (Some((bp, bs)), Some((ap, a_scale))) => {
                a_scale < bs || ap.saturating_sub(a_scale) < bp.saturating_sub(bs)
            }
        },
        (Family::Integer(b), Family::Decimal(a)) => {
            a.is_some_and(|(p, s)| p.saturating_sub(s) < integer_digits(b))
        }
        (Family::Integer(b), Family::Float(a)) => a <= b,
        (Family::Text(b), Family::Text(a)) => limit_shrinks(b, a),
        (_, Family::Text(None)) => false,
        (b, a) => b != a,
    }
}
