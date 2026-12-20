//! DTOs de comandos semânticos e do patch textual resultante.

use crate::line_index::Range;
use serde::{Deserialize, Serialize};

/// Minimal textual patch resulting from a semantic edit command plus UI metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextPatch {
    /// Line/column range to replace in the editor.
    pub range: Range,
    /// Start UTF-8 byte offset.
    pub byte_start: usize,
    /// End UTF-8 byte offset.
    pub byte_end: usize,
    /// Replacement text for the byte range.
    pub new_text: String,
    /// Full updated source text for immediate client sync.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_source: Option<String>,
    /// Newly created table name, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_table: Option<String>,
    /// `(name in the copied text, name in the document)` of each pasted or duplicated table.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub created_tables: Vec<(String, String)>,
    /// Newly created `(table, column)` pair, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_column: Option<(String, String)>,
    /// `(old_name, new_name)` pair when a table is renamed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renamed_table: Option<(String, String)>,
    /// Newly created enum name, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_enum: Option<String>,
    /// `(old_name, new_name)` pair when an enum is renamed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renamed_enum: Option<(String, String)>,
    /// Whether the operation requires an immediate relayout.
    #[serde(default)]
    pub should_relayout: bool,
}

/// Semantic editing commands emitted by the Canvas or Inspector UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", content = "payload", rename_all = "snake_case")]
pub enum Command {
    /// Add a new table (auto-naming if `name` is `None`).
    AddTable {
        /// Optional explicit table name.
        name: Option<String>,
    },
    /// Delete a single table by name.
    DeleteTable {
        /// Table name to delete.
        name: String,
    },
    /// Delete multiple tables by name.
    DeleteTables {
        /// Table names to delete.
        names: Vec<String>,
    },
    /// Duplicate tables; relations among them are kept between the copies.
    DuplicateTables {
        /// Table names to duplicate.
        names: Vec<String>,
    },
    /// Paste the tables found in a DBML text, renaming those whose name is taken.
    PasteTables {
        /// Clipboard text.
        dbml: String,
    },
    /// Move a column among the columns of its table.
    MoveColumn {
        /// Target table name.
        table: String,
        /// Column name to move.
        column: String,
        /// Positions to move (negative = up).
        delta: i32,
    },
    /// Rename an existing table and cascade references.
    RenameTable {
        /// Current table name.
        old_name: String,
        /// New table name.
        new_name: String,
    },
    /// Add a column to an existing table.
    AddColumn {
        /// Target table name.
        table: String,
        /// Optional column name.
        name: Option<String>,
        /// Optional column type.
        ty: Option<String>,
    },
    /// Add the missing columns of a preset (`uuid_pk`, `bigint_pk`, `timestamps`, `soft_delete`).
    AddColumnPreset {
        /// Target table name.
        table: String,
        /// Preset identifier.
        preset: String,
    },
    /// Delete a column from a table.
    DeleteColumn {
        /// Target table name.
        table: String,
        /// Column name to delete.
        column: String,
    },
    /// Rename a column and update references.
    RenameColumn {
        /// Target table name.
        table: String,
        /// Current column name.
        old_name: String,
        /// New column name.
        new_name: String,
    },
    /// Change the data type of a column.
    SetColumnType {
        /// Target table name.
        table: String,
        /// Target column name.
        column: String,
        /// New data type.
        ty: String,
    },
    /// Toggle a column constraint flag (`pk`, `not null`, `unique`, `fk`).
    SetColumnFlag {
        /// Target table name.
        table: String,
        /// Target column name.
        column: String,
        /// Flag name.
        flag: String,
        /// Desired boolean state.
        value: bool,
    },
    /// Turn `table.column` into an FK pointing at `to_table`'s primary key, chosen by the user
    /// when the column name does not reveal the target (#239).
    AddFkRef {
        /// Source table name.
        table: String,
        /// Source column name.
        column: String,
        /// Chosen target table name.
        to_table: String,
    },
    /// Create a foreign-key relationship between two tables/columns.
    AddRef {
        /// Source table name.
        from_table: String,
        /// Source column name; empty = "link table" (creates the FK column in the target).
        #[serde(default)]
        from_col: String,
        /// Target table name.
        to_table: String,
        /// Target column name; empty = the target single-column primary key (#307).
        #[serde(default)]
        to_col: String,
    },
    /// Delete a foreign-key relationship.
    DeleteRef {
        /// Source table name.
        from_table: String,
        /// Source column name.
        from_col: String,
        /// Target table name.
        to_table: String,
        /// Target column name.
        to_col: String,
    },
    /// Create a junction table for a many-to-many relationship between two tables.
    CreateJunctionTable {
        /// First source table name.
        left_table: String,
        /// Second source table name.
        right_table: String,
        /// Optional desired junction table name (auto-suggested if omitted or blank).
        #[serde(default)]
        junction_name: Option<String>,
    },
    /// Update cardinality and referential actions on an existing relationship.
    UpdateRef {
        /// Source table name.
        from_table: String,
        /// Source column name.
        from_col: String,
        /// Target table name.
        to_table: String,
        /// Target column name.
        to_col: String,
        /// Target cardinality.
        kind: schema::RefKind,
        /// Optional `ON DELETE` referential action.
        #[serde(default)]
        on_delete: Option<schema::RefAction>,
        /// Optional `ON UPDATE` referential action.
        #[serde(default)]
        on_update: Option<schema::RefAction>,
    },
    /// Group tables into a `TableGroup`.
    GroupTables {
        /// Optional group name.
        name: Option<String>,
        /// Tables to include in the group.
        tables: Vec<String>,
    },
    /// Remove a single table from its group.
    UngroupTable {
        /// Table name to ungroup.
        table: String,
    },
    /// Remove multiple tables from their groups.
    UngroupTables {
        /// Table names to ungroup.
        tables: Vec<String>,
    },
    /// Set or clear the `[headercolor: #hex]` of a table.
    SetTableColor {
        /// Target table name.
        table: String,
        /// Optional hex color (`None` removes `headercolor`).
        color: Option<String>,
    },
    /// Set or clear the `Note` of a table.
    SetTableNote {
        /// Target table name.
        table: String,
        /// Desired note text (`None` or empty clears the note).
        #[serde(default)]
        note: Option<String>,
    },
    /// Set or clear the `[note: '...']` attribute of a column.
    SetColumnNote {
        /// Target table name.
        table: String,
        /// Target column name.
        column: String,
        /// Desired note text (`None` or empty clears the note).
        #[serde(default)]
        note: Option<String>,
    },
    /// Add a new `Enum` block (auto-naming if `name` is `None`).
    AddEnum {
        /// Optional explicit enum name.
        name: Option<String>,
    },
    /// Delete an `Enum` block by name.
    DeleteEnum {
        /// Enum name to delete.
        name: String,
    },
    /// Rename an `Enum` block and cascade column types.
    RenameEnum {
        /// Current enum name.
        old_name: String,
        /// New enum name.
        new_name: String,
    },
    /// Add a new value to an `Enum` block.
    AddEnumValue {
        /// Target enum name.
        enum_name: String,
        /// Optional value name (auto-generated if `None`).
        value: Option<String>,
    },
    /// Delete a value from an `Enum` block.
    DeleteEnumValue {
        /// Target enum name.
        enum_name: String,
        /// Value to remove.
        value: String,
    },
    /// Rename a value inside an `Enum` block.
    RenameEnumValue {
        /// Target enum name.
        enum_name: String,
        /// Current value name.
        old_value: String,
        /// New value name.
        new_value: String,
    },
    /// Move an enum value up or down inside its `Enum` block.
    ReorderEnumValue {
        /// Target enum name.
        enum_name: String,
        /// Value to move.
        value: String,
        /// `true` to move up, `false` to move down.
        up: bool,
    },
    /// Set or clear the `default: ...` value of a column.
    SetColumnDefault {
        /// Target table name.
        table: String,
        /// Target column name.
        column: String,
        /// Desired default expression (`None` clears `default:`).
        #[serde(default)]
        default_value: Option<String>,
    },
    /// Set or clear the ``check: `...` `` constraint of a column.
    SetColumnCheck {
        /// Target table name.
        table: String,
        /// Target column name.
        column: String,
        /// Desired check expression (`None` clears `check:`).
        #[serde(default)]
        check: Option<String>,
    },
    /// Append a new index definition to a table's `indexes { ... }` block.
    AddIndex {
        /// Target table name.
        table: String,
        /// Index definition to append.
        index: schema::IndexDef,
    },
    /// Update an existing index at `index_idx` in a table's `indexes { ... }` block.
    UpdateIndex {
        /// Target table name.
        table: String,
        /// 0-based index position inside `indexes { ... }`.
        index_idx: usize,
        /// Updated index definition.
        index: schema::IndexDef,
    },
    /// Delete an index at `index_idx` from a table's `indexes { ... }` block.
    DeleteIndex {
        /// Target table name.
        table: String,
        /// 0-based index position inside `indexes { ... }`.
        index_idx: usize,
    },
    /// Delete an inherited column either from its `TablePartial` (`from_partial = true`)
    /// or locally in `table` by expanding the remaining partial columns (`from_partial = false`).
    DeleteInheritedColumn {
        /// Target table name.
        table: String,
        /// Column name to delete.
        column: String,
        /// Whether to remove from the `TablePartial` (`true`) or override locally (`false`).
        from_partial: bool,
    },
    /// Append a row to the `Records` block of `table`.
    AddRecordRow {
        /// Target table name.
        table: String,
        /// Column list (used only when creating a new `Records` block).
        #[serde(default)]
        columns: Vec<String>,
        /// Formatted DBML literal values for the new row.
        values: Vec<String>,
    },
    /// Update the `row_index`-th row in `table`'s `Records` block.
    UpdateRecordRow {
        /// Target table name.
        table: String,
        /// 0-based row index.
        row_index: usize,
        /// Formatted DBML literal values for the updated row.
        values: Vec<String>,
    },
    /// Replace one cell in `table`'s `Records` block with what the user typed.
    UpdateRecordCell {
        /// Target table name.
        table: String,
        /// 0-based row index.
        row_index: usize,
        /// 0-based position in the block's column list.
        column_index: usize,
        /// Text typed by the user; quoted when it is not a DBML literal.
        input: String,
    },
    /// Add a custom property with a placeholder value under a key not in use yet.
    AddCustomProperty {
        /// Target kind: `"table"`, `"column"`, or `"group"`.
        target_kind: String,
        /// Table name (for `"table"` / `"column"`) or group name (for `"group"`).
        target: String,
        /// Column name (required when `target_kind == "column"`).
        #[serde(default)]
        column: Option<String>,
    },
    /// Rename a custom property everywhere it is defined on the target.
    RenameCustomProperty {
        /// Target kind: `"table"`, `"column"`, or `"group"`.
        target_kind: String,
        /// Table name (for `"table"` / `"column"`) or group name (for `"group"`).
        target: String,
        /// Column name (required when `target_kind == "column"`).
        #[serde(default)]
        column: Option<String>,
        /// Current property key.
        old_key: String,
        /// New property key.
        new_key: String,
    },
    /// Delete the `row_index`-th row in `table`'s `Records` block.
    DeleteRecordRow {
        /// Target table name.
        table: String,
        /// 0-based row index.
        row_index: usize,
    },
    /// Set (`Some(value_literal)`) or remove (`None`) a custom property on a table, column, or group.
    SetCustomProperty {
        /// Target kind: `"table"`, `"column"`, or `"group"`.
        target_kind: String,
        /// Table name (for `"table"` / `"column"`) or group name (for `"group"`).
        target: String,
        /// Column name (required when `target_kind == "column"`).
        #[serde(default)]
        column: Option<String>,
        /// Property key.
        key: String,
        /// Value typed by the user, quoted when it is not a DBML literal (`None` removes the property).
        #[serde(default)]
        value: Option<String>,
    },
}

/// Destino de uma FK ligada pelo botão do inspetor; espelha [`dbml_edit::FkTarget`] (#239).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FkTargetDto {
    /// O nome da coluna indica o destino.
    Inferred {
        /// Tabela de destino.
        table: String,
        /// Coluna PK de destino.
        column: String,
    },
    /// O usuário precisa escolher entre `candidates`.
    Ambiguous {
        /// Tabelas candidatas, na ordem do documento.
        candidates: Vec<String>,
    },
    /// Nada a oferecer: a UI mostra a dica de arrastar.
    Unavailable,
}

impl From<dbml_edit::FkTarget> for FkTargetDto {
    fn from(t: dbml_edit::FkTarget) -> Self {
        match t {
            dbml_edit::FkTarget::Inferred { table, column } => Self::Inferred { table, column },
            dbml_edit::FkTarget::Ambiguous(candidates) => Self::Ambiguous { candidates },
            dbml_edit::FkTarget::Unavailable => Self::Unavailable,
        }
    }
}
