//! Tipos do modelo semântico: tabelas, colunas, grupos e enums.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::index::IndexDef;
use crate::props::CustomProperty;
use crate::records::TableRecords;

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
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Group {
    /// Group identifier.
    pub name: String,
    /// Names of tables belonging to this group.
    pub tables: Vec<String>,
    /// Optional hex header/group color (`[color: #hex]`).
    pub color: Option<String>,
    /// Optional group-level note (`[note: '...']` or `Note`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Custom properties attached to this group.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, CustomProperty>,
}

/// A named `DiagramView <name> { Tables { ... } }` subset view (DBML April 2026).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DiagramView {
    /// View identifier.
    pub name: String,
    /// Names of tables listed inside the `Tables { ... }` block.
    #[serde(default)]
    pub tables: Vec<String>,
    /// Optional view-level note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A reusable `TablePartial name [settings] { ... }` definition.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TablePartialDef {
    /// Partial identifier.
    pub name: String,
    /// Columns declared inside the partial.
    pub columns: Vec<Column>,
    /// Optional hex header color (`[headerColor: #hex]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Optional partial-level note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Indexes declared inside the partial's `indexes { ... }` block.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub indexes: Vec<IndexDef>,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde skip_serializing_if requires fn(&T) -> bool"
)]
fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// A database table definition.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Table {
    /// Table name.
    pub name: String,
    /// Ordered list of columns in this table (with injected `TablePartial` columns resolved).
    pub columns: Vec<Column>,
    /// Columns hidden by the card detail level; empty outside `Schema::with_detail` views.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_columns: Vec<Column>,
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
    /// Indexes declared inside `indexes { ... }` (including those inherited from partials).
    #[serde(default)]
    pub indexes: Vec<IndexDef>,
    /// Names of `TablePartial` blocks injected into this table (`~name`), in source order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partials: Vec<String>,
    /// Custom properties attached to this table (inline and `Metadata Table`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, CustomProperty>,
    /// Number of rows in the table's `Records` block (always kept even when `records` is stripped).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub record_count: usize,
    /// Sample data rows for this table (omitted from canvas/Wasm scene payloads via `strip_records`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub records: Option<TableRecords>,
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
    /// Name of the `TablePartial` this column was inherited from, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// Custom properties attached to this column (inline and `Metadata Column`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, CustomProperty>,
}
