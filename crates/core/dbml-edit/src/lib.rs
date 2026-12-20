#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Semantic editing operations producing minimal CST-preserving text patches.

mod adopt;
mod api;
mod clipboard;
mod command;
mod enums;
mod eol;
mod format;
mod groups;
mod indexes;
mod model;
mod props;
mod records;
mod table;

pub use api::{
    add_column_preset_text, add_column_text, add_custom_property, add_enum, add_enum_value,
    add_fk_ref, add_index, add_record_row, add_ref, add_table, apply_diff, delete_column,
    delete_enum, delete_enum_value, delete_index, delete_inherited_column, delete_record_row,
    delete_ref, delete_table, format, group_tables, link_columns, link_tables, rename_column,
    rename_custom_property, rename_enum, rename_enum_value, rename_table, reorder_enum_value,
    set_column_check, set_column_default, set_column_flag, set_column_note, set_column_type,
    set_custom_property, set_table_color, ungroup_table, update_index, update_record_cell,
    update_record_row, update_ref,
};
pub use clipboard::{PastedTables, copy_tables, duplicate_tables, paste_tables};
pub use command::{ColumnPreset, Command, EditError, resolve_junction_name, suggest_junction_name};
pub use enums::unique_enum_name;
pub use eol::LineEnding;
pub use format::swap_lines;
pub use groups::next_group_name;
pub use model::{FkTarget, LinkError, RefUpdate, fk_target, unique_column_name, unique_table_name};
pub use props::{PropertyTarget, property_literal};
pub use table::{duplicate_table, move_column, set_table_note, table_range};

use command::{add_column_preset, create_junction_table_patch, insert_columns};
use rowan::TextRange;

/// Byte-range text replacement; applying patches is the only way to mutate DBML text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch {
    /// Byte range in the original source text to replace.
    pub range: TextRange,
    /// Replacement text inserted at [`Patch::range`].
    pub new_text: String,
}

impl Patch {
    /// Smallest single patch that turns `old` into `new`.
    fn between(old: &str, new: &str) -> Self {
        let prefix: usize = old
            .chars()
            .zip(new.chars())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum();
        let suffix: usize = old[prefix..]
            .chars()
            .rev()
            .zip(new[prefix..].chars().rev())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum();
        Self {
            range: TextRange::new(
                rowan::TextSize::try_from(prefix).unwrap_or_default(),
                rowan::TextSize::try_from(old.len() - suffix).unwrap_or_default(),
            ),
            new_text: new[prefix..new.len() - suffix].to_string(),
        }
    }

    /// Applies this patch to `text` and returns the updated source string.
    #[must_use]
    pub fn apply(&self, text: &str) -> String {
        let mut s = usize::from(self.range.start()).min(text.len());
        let mut e = usize::from(self.range.end()).min(text.len());
        while !text.is_char_boundary(s) {
            s -= 1;
        }
        while !text.is_char_boundary(e) {
            e -= 1;
        }
        if s > e {
            std::mem::swap(&mut s, &mut e);
        }
        format!("{}{}{}", &text[..s], self.new_text, &text[e..])
    }
}

/// Computes a minimal [`Patch`] for `cmd` against `text`.
///
/// # Errors
///
/// Returns [`EditError::TableNotFound`] if the target table does not exist.
pub fn edit(text: &str, cmd: &Command) -> Result<Patch, EditError> {
    match cmd {
        Command::AddColumn { table, name, ty } => {
            insert_columns(text, table, &[format!("{name} {ty}")])
        }
        Command::AddColumnPreset { table, preset } => add_column_preset(text, table, *preset),
        Command::CreateJunctionTable {
            left_table,
            right_table,
            junction_name,
        } => create_junction_table_patch(text, left_table, right_table, junction_name),
    }
}

#[cfg(test)]
mod tests;
