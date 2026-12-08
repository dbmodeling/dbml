//! Tipos do modelo semântico: tabelas, colunas, grupos e enums.

use serde::{Deserialize, Serialize};

use crate::index::IndexDef;

/// An `Enum` definition (`Enum [schema.]name { ... }`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EnumDef {
    /// Optional schema qualifier (`schema.enum_name`).
    #[serde(default)]
    pub schema: Option<String>,
    /// Enum identifier.
    pub name: String,
    /// Ordered variants of the enum.
    pub values: Vec<EnumValue>,
}

impl EnumDef {
    /// Returns `schema.name` when qualified, or `name` otherwise.
    #[must_use]
    pub fn qualified_name(&self) -> String {
        format_qualified(self.schema.as_deref(), &self.name)
    }
}

pub(crate) fn format_qualified(schema: Option<&str>, name: &str) -> String {
    match schema {
        Some(s) if !s.is_empty() => format!("{s}.{name}"),
        _ => name.to_owned(),
    }
}

/// A single variant inside an [`EnumDef`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EnumValue {
    /// Variant identifier.
    pub name: String,
    /// Optional `[note: '...']` attached to this variant.
    #[serde(default)]
    pub note: Option<String>,
}

/// Explicit nullability state of a DBML [`Column`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Nullability {
    /// Neither `[not null]` nor `[null]` was specified.
    #[default]
    Unspecified,
    /// `[not null]` was specified.
    NotNull,
    /// `[null]` was explicitly specified.
    Nullable,
}

impl Nullability {
    /// Returns `true` when `[not null]` was specified.
    #[must_use]
    pub const fn is_not_null(self) -> bool {
        matches!(self, Self::NotNull)
    }
}

/// A `TableGroup name [color: #hex] { table ... }` container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    /// Group identifier.
    pub name: String,
    /// Names of tables belonging to this group.
    pub tables: Vec<String>,
    /// Optional hex header/group color (`[color: #hex]`).
    pub color: Option<String>,
}

/// A database table definition.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Table {
    /// Table name.
    pub name: String,
    /// Ordered list of columns in this table.
    pub columns: Vec<Column>,
    /// Optional hex header color (`[headercolor: #hex]`).
    pub color: Option<String>,
    /// Optional database schema qualifier (`schema.table`).
    #[serde(default)]
    pub schema: Option<String>,
    /// Optional DBML table alias (`Table users as u`).
    #[serde(default)]
    pub alias: Option<String>,
    /// Optional table-level `Note` (`Note: '...'` or `[note: '...']`).
    #[serde(default)]
    pub note: Option<String>,
    /// Indexes declared inside `indexes { ... }`.
    #[serde(default)]
    pub indexes: Vec<IndexDef>,
}

impl Table {
    /// Returns `schema.name` when qualified, or `name` otherwise.
    #[must_use]
    pub fn qualified_name(&self) -> String {
        format_qualified(self.schema.as_deref(), &self.name)
    }
}

/// A column inside a [`Table`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Column {
    /// Column name.
    pub name: String,
    /// Column data type (e.g., `int`, `varchar(255)`).
    pub ty: String,
    /// Whether this column is part of the primary key (`[pk]`).
    pub pk: bool,
    /// Whether this column participates in a foreign key relationship.
    #[serde(default)]
    pub fk: bool,
    /// Whether this column has a `not null` constraint (`[not null]`).
    pub not_null: bool,
    /// Whether this column has a `unique` constraint (`[unique]`).
    pub unique: bool,
    /// Optional `[default: ...]` expression or literal.
    #[serde(default)]
    pub default_value: Option<String>,
    /// Whether `[increment]` is set.
    #[serde(default)]
    pub increment: bool,
    /// Explicit nullability (`[not null]`, `[null]`, or unspecified).
    #[serde(default)]
    pub nullability: Nullability,
    /// Optional `[note: '...']` attached to this column.
    #[serde(default)]
    pub note: Option<String>,
    /// Optional `[check: ...]` constraint expression attached to this column.
    #[serde(default)]
    pub check: Option<String>,
}
