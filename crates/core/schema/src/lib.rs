#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Pure semantic database schema model (tables, columns, relationships, and groups),
//! derived as a projection from the lossless DBML CST.

mod dep;
mod detail;
pub mod diff;
mod index;
mod model;
pub mod naming;
mod physical;
mod props;
mod records;
mod refs;

pub use dep::{Dep, DepEdge, DepEndpoint};
pub use detail::{ColumnSlot, DetailConfig, DetailLevel, DetailLevels};
pub use diff::{
    Change, DestructiveChange, DestructiveKind, DiffSummary, EnumChange, EnumModified,
    RecordsChange, SchemaDiff, TableChange, TableModified, TableProps, TablePropsChange,
    destructive_changes, diff_schemas,
};
pub use index::{IndexColumn, IndexDef, IndexType};
pub use model::{
    Column, DiagramView, EnumDef, EnumValue, Group, Nullability, Table, TablePartialDef,
};
pub use physical::physical;
pub use props::{
    COLUMN_NATIVE_KEYS, CustomProperty, CustomPropertyKind, GROUP_NATIVE_KEYS, TABLE_NATIVE_KEYS,
};
pub use records::{RecordValue, RecordValueKind, RecordsPage, TableRecords};
pub use refs::{Endpoint, Ref, RefAction, RefKind};

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Subgraph returned by [`Schema::neighborhood`]: tables and connecting refs within `depth` hops.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FocusSubgraph {
    /// Qualified names of the seed tables and all tables reachable within `depth` FK hops.
    pub tables: HashSet<String>,
    /// Indices into [`Schema::refs`] of relationships traversed within `depth` hops.
    pub ref_indices: HashSet<usize>,
}

/// Semantic representation of a DBML schema.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Schema {
    /// Tables defined in the schema.
    pub tables: Vec<Table>,
    /// Foreign-key relationships between columns.
    pub refs: Vec<Ref>,
    /// Named `TableGroup` containers grouping related tables.
    pub groups: Vec<Group>,
    /// Named `Enum` definitions declared in the schema.
    #[serde(default)]
    pub enums: Vec<EnumDef>,
    /// Reusable `TablePartial` definitions declared in the schema.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partials: Vec<TablePartialDef>,
    /// Data lineage dependencies (`Dep`) declared in the schema.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deps: Vec<Dep>,
    /// Named `DiagramView` definitions declared in the schema (DBML April 2026).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<DiagramView>,
    /// Optional project-level `Note`.
    #[serde(default)]
    pub project_note: Option<String>,
}

impl Schema {
    /// Clears full `TableRecords` payloads from every table while preserving `record_count`.
    ///
    /// Used before sending `Schema` to the canvas or across the Wasm boundary (D6).
    pub fn strip_records(&mut self) {
        for t in &mut self.tables {
            t.records = None;
        }
    }
    /// Returns a reference to the table matching `(schema, name)`.
    ///
    /// When `schema` is `Some(s)`, matches `t.schema.as_deref() == Some(s) && t.name == name`.
    /// When `schema` is `None`, prefers an unqualified table (`t.schema.is_none()`) and falls
    /// back to any table with `t.name == name` when unambiguous.
    #[must_use]
    pub fn table_by(&self, schema: Option<&str>, name: &str) -> Option<&Table> {
        if let Some(s) = schema {
            return self
                .tables
                .iter()
                .find(|t| t.schema.as_deref() == Some(s) && t.name == name);
        }
        self.tables
            .iter()
            .find(|t| t.schema.is_none() && t.name == name)
            .or_else(|| self.tables.iter().find(|t| t.name == name))
    }

    /// Returns a reference to the table with the given `name` (qualified `schema.table` or bare),
    /// if present.
    #[must_use]
    pub fn table(&self, name: &str) -> Option<&Table> {
        match name.split_once('.') {
            Some((s, tbl)) => self.table_by(Some(s), tbl),
            None => self.table_by(None, name),
        }
    }

    /// Returns a reference to the [`Group`] containing `table` (qualified or bare), if any.
    #[must_use]
    pub fn group_of(&self, table: &str) -> Option<&Group> {
        let bare = table.split_once('.').map(|(_, n)| n);
        self.groups
            .iter()
            .find(|g| g.tables.iter().any(|t| t == table))
            .or_else(|| {
                let n = bare?;
                self.groups.iter().find(|g| g.tables.iter().any(|t| t == n))
            })
    }

    /// Computes the `depth`-hop FK neighborhood subgraph starting from `seeds` (qualified or bare
    /// table names), traversing both incoming and outgoing relationships (including self-refs).
    #[must_use]
    pub fn neighborhood(&self, seeds: &HashSet<String>, depth: usize) -> FocusSubgraph {
        let resolve = |name: &str| -> String {
            self.table(name)
                .map_or_else(|| name.to_owned(), Table::qualified_name)
        };
        let mut visited: HashSet<String> = seeds.iter().map(|s| resolve(s)).collect();
        let mut frontier = visited.clone();
        let mut ref_indices = HashSet::new();

        for _ in 0..depth {
            if frontier.is_empty() {
                break;
            }
            let mut next_frontier = HashSet::new();
            for (idx, r) in self.refs.iter().enumerate() {
                let from_q = resolve(&r.from.qualified_table());
                let to_q = resolve(&r.to.qualified_table());
                let touches_from = frontier.contains(&from_q);
                let touches_to = frontier.contains(&to_q);
                if touches_from || touches_to {
                    ref_indices.insert(idx);
                    if !visited.contains(&from_q) {
                        next_frontier.insert(from_q);
                    }
                    if !visited.contains(&to_q) {
                        next_frontier.insert(to_q);
                    }
                }
            }
            visited.extend(next_frontier.iter().cloned());
            frontier = next_frontier;
        }

        FocusSubgraph {
            tables: visited,
            ref_indices,
        }
    }
}

#[cfg(test)]
mod tests;
