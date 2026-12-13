//! Data lineage dependencies (`Dep`) between tables and columns.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::format_qualified;
use crate::props::CustomProperty;

/// Endpoint of a data lineage dependency (`[schema.]table[.column]`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct DepEndpoint {
    /// Optional schema qualifier (`schema.table`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    /// Table name.
    pub table: String,
    /// Optional column name (`None` for table-level lineage).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<String>,
}

impl DepEndpoint {
    /// Returns `schema.table` when qualified, or `table` otherwise.
    #[must_use]
    pub fn qualified_table(&self) -> String {
        format_qualified(self.schema.as_deref(), &self.table)
    }

    /// Returns `[schema.]table[.column]`.
    #[must_use]
    pub fn display_name(&self) -> String {
        let tbl = self.qualified_table();
        match &self.column {
            Some(c) if !c.is_empty() => format!("{tbl}.{c}"),
            _ => tbl,
        }
    }
}

/// A single directed lineage edge, always normalized from `upstream` (source) to `downstream` (target).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct DepEdge {
    /// Upstream source table or column.
    pub upstream: DepEndpoint,
    /// Downstream target table or column.
    pub downstream: DepEndpoint,
}

/// A DBML `Dep` declaration (short, inline, or block form) grouping one or more [`DepEdge`]s.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Dep {
    /// Optional block name (`Dep order_staging { ... }`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Directed edges, each normalized upstream → downstream.
    pub edges: Vec<DepEdge>,
    /// Optional `note: '...'` attached to the dependency.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Optional hex color (`color: #hex`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Custom properties attached to this dependency (inline, block body, or `Metadata Dep`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, CustomProperty>,
}
