//! How much of each table card the canvas shows. A view setting kept in the layout sidecar:
//! it never changes the DBML.

use crate::{Column, Schema, Table};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Detail level of a table card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DetailLevel {
    /// Every column.
    #[default]
    Full,
    /// Only primary key, foreign key and unique columns.
    Keys,
    /// Only the card header.
    Header,
}

impl DetailLevel {
    /// Next level when cycling: full, keys, header and back to full.
    #[must_use]
    pub fn next(self) -> Self {
        match self {
            Self::Full => Self::Keys,
            Self::Keys => Self::Header,
            Self::Header => Self::Full,
        }
    }
}

/// Detail level by qualified table name; a missing table is [`DetailLevel::Full`].
pub type DetailLevels = BTreeMap<String, DetailLevel>;

/// Where a column is drawn in its card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnSlot {
    /// Row index among the visible columns.
    Row(usize),
    /// Hidden by the detail level: relations attach to the card header.
    Hidden,
}

impl Table {
    /// Slot of `column` in the card, or `None` if the table has no such column.
    #[must_use]
    pub fn column_slot(&self, column: &str) -> Option<ColumnSlot> {
        if let Some(i) = self.columns.iter().position(|c| c.name == column) {
            return Some(ColumnSlot::Row(i));
        }
        self.hidden_columns
            .iter()
            .any(|c| c.name == column)
            .then_some(ColumnSlot::Hidden)
    }
}

impl Column {
    /// Shown at [`DetailLevel::Keys`].
    fn is_key(&self) -> bool {
        self.pk || self.fk || self.unique
    }
}

impl Schema {
    /// View of the schema for drawing: the columns each level hides move from
    /// [`Table::columns`] to [`Table::hidden_columns`].
    #[must_use]
    pub fn with_detail(&self, levels: &DetailLevels) -> Schema {
        let mut view = self.clone();
        for t in &mut view.tables {
            let level = levels.get(&t.qualified_name()).copied().unwrap_or_default();
            if level == DetailLevel::Full {
                continue;
            }
            let (shown, hidden) = std::mem::take(&mut t.columns)
                .into_iter()
                .partition(|c| level == DetailLevel::Keys && c.is_key());
            t.columns = shown;
            t.hidden_columns = hidden;
        }
        view
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema() -> Schema {
        let col = |name: &str, pk, fk| Column {
            name: name.into(),
            pk,
            fk,
            ..Column::default()
        };
        Schema {
            tables: vec![Table {
                name: "t".into(),
                columns: vec![
                    col("id", true, false),
                    col("title", false, false),
                    col("owner", false, true),
                ],
                ..Table::default()
            }],
            ..Schema::default()
        }
    }

    fn at(level: DetailLevel) -> Table {
        let view = schema().with_detail(&DetailLevels::from([("t".to_string(), level)]));
        view.tables[0].clone()
    }

    #[test]
    fn full_changes_nothing() {
        assert_eq!(at(DetailLevel::Full), schema().tables[0]);
        assert_eq!(schema().with_detail(&DetailLevels::new()), schema());
    }

    #[test]
    fn keys_keeps_key_rows_and_hides_the_rest() {
        let t = at(DetailLevel::Keys);
        assert_eq!(t.column_slot("owner"), Some(ColumnSlot::Row(1)));
        assert_eq!(t.column_slot("title"), Some(ColumnSlot::Hidden));
        assert_eq!(t.column_slot("ghost"), None);
    }

    #[test]
    fn header_hides_every_column() {
        let t = at(DetailLevel::Header);
        assert_eq!((t.columns.len(), t.hidden_columns.len()), (0, 3));
    }

    #[test]
    fn cycle_returns_to_full() {
        let l = DetailLevel::Full;
        assert_eq!(l.next().next().next(), l);
    }
}
