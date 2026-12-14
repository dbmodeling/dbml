//! Sample data (`Records`) associated with a DBML table.

use serde::{Deserialize, Serialize};

/// Semantic kind of a cell value inside a DBML `Records` row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordValueKind {
    /// Numeric literal (stored as exact source text; never `f64`).
    Number,
    /// Quoted string literal (unescaped value in `raw`, or raw text).
    String,
    /// Boolean literal (`true` / `false`).
    Bool,
    /// Explicit `null` literal.
    #[default]
    Null,
    /// Raw SQL expression inside backticks (`` `now()` ``).
    Expr,
    /// Qualified enum constant (`Status.active`).
    Enum,
    /// Omitted empty cell between commas (`, ,`).
    Empty,
}

/// A single cell value inside a [`TableRecords`] row, preserving exact text and kind.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RecordValue {
    /// Literal or unescaped text representation of the cell.
    pub raw: String,
    /// Parsed value kind.
    pub kind: RecordValueKind,
}

/// Sample data block (`Records`) associated with a single [`crate::Table`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TableRecords {
    /// Column names in the order values appear in each row.
    pub columns: Vec<String>,
    /// Data rows; each row has values corresponding to [`Self::columns`].
    pub rows: Vec<Vec<RecordValue>>,
    /// Whether `[example]` was set (excluded from SQL `INSERT` export).
    #[serde(default)]
    pub example: bool,
}

/// Paginated slice of a table's [`TableRecords`] for on-demand inspector rendering.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RecordsPage {
    /// Column names for the table's records block.
    pub columns: Vec<String>,
    /// Rows in the requested `[offset .. offset + rows.len()]` window.
    pub rows: Vec<Vec<RecordValue>>,
    /// Exact DBML source of each cell in [`Self::rows`] (`''` for an empty cell), for editing.
    #[serde(default)]
    pub literals: Vec<Vec<String>>,
    /// Total number of rows in the table's records block.
    pub total_rows: usize,
    /// Starting row offset of this page.
    pub offset: usize,
    /// Whether `[example]` is set on this records block.
    #[serde(default)]
    pub example: bool,
}
