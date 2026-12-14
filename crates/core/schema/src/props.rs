//! Custom properties (key-value metadata) attached to DBML schema elements.

use serde::{Deserialize, Serialize};

/// Native bracket setting keys for `Table` (never custom properties).
pub const TABLE_NATIVE_KEYS: &[&str] = &["headercolor", "note", "dep"];
/// Native bracket setting keys for `Column`.
pub const COLUMN_NATIVE_KEYS: &[&str] = &[
    "pk",
    "primary",
    "fk",
    "null",
    "not",
    "unique",
    "increment",
    "default",
    "check",
    "note",
    "ref",
    "dep",
];
/// Native bracket setting keys for `TableGroup`.
pub const GROUP_NATIVE_KEYS: &[&str] = &["color", "note"];

/// Value type of a DBML custom property (`[key: val]` or `Metadata <Kind> <target> { key: val }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CustomPropertyKind {
    /// Quoted string literal (`'text'` or `"text"`).
    #[default]
    String,
    /// Numeric literal (integer, decimal, signed, or scientific notation).
    Number,
    /// Boolean literal (`true` or `false`).
    Bool,
    /// Hex color literal (`#rgb`, `#rrggbb`, `#rrggbbaa`).
    Color,
}

/// A typed key-value custom property attached to a table, column, group, ref, or dep.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CustomProperty {
    /// Property key.
    pub key: String,
    /// Value text (unescaped string for [`CustomPropertyKind::String`], raw literal otherwise).
    pub value: String,
    /// Type of the value.
    pub kind: CustomPropertyKind,
}

impl CustomProperty {
    /// Formats this property value back to a valid DBML literal.
    #[must_use]
    pub fn to_dbml_literal(&self) -> String {
        match self.kind {
            CustomPropertyKind::String => {
                let escaped = self
                    .value
                    .replace('\\', "\\\\")
                    .replace('\'', "\\'")
                    .replace('\n', "\\n")
                    .replace('\r', "\\r")
                    .replace('\t', "\\t");
                format!("'{escaped}'")
            }
            CustomPropertyKind::Number | CustomPropertyKind::Bool | CustomPropertyKind::Color => {
                self.value.clone()
            }
        }
    }
}
