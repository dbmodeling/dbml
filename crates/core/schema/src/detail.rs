//! How much of each table card the canvas shows. A view setting kept in the layout sidecar:
//! it never changes the DBML.

use crate::{Column, Schema, Table};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, HashSet};

/// Detail level of a table card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DetailLevel {
    /// Every column.
    #[default]
    Full,
    /// Only key columns (PK, FK, unique, composite PK/unique index member, or Ref endpoint).
    #[serde(rename = "keys_only", alias = "keys")]
    Keys,
    /// Only the card header.
    #[serde(rename = "collapsed", alias = "header")]
    Header,
}

const LEVEL_FULL: &str = "full";
const LEVEL_KEYS_ONLY: &str = "keys_only";
const LEVEL_KEYS_LEGACY: &str = "keys";
const LEVEL_COLLAPSED: &str = "collapsed";
const LEVEL_HEADER_LEGACY: &str = "header";
const FIELD_DEFAULT: &str = "default";
const FIELD_TABLES: &str = "tables";

impl DetailLevel {
    /// Canonical sidecar/CRDT string identifier for this level.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Full => LEVEL_FULL,
            Self::Keys => LEVEL_KEYS_ONLY,
            Self::Header => LEVEL_COLLAPSED,
        }
    }

    /// Parses a sidecar or CRDT string (`full`, `keys_only`/`keys`, `collapsed`/`header`).
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            LEVEL_FULL => Some(Self::Full),
            LEVEL_KEYS_ONLY | LEVEL_KEYS_LEGACY => Some(Self::Keys),
            LEVEL_COLLAPSED | LEVEL_HEADER_LEGACY => Some(Self::Header),
            _ => None,
        }
    }

    /// Returns `true` when this level is [`Self::Full`].
    #[must_use]
    pub const fn is_full(self) -> bool {
        matches!(self, Self::Full)
    }

    /// Next level when cycling: `full`, `keys_only`, `collapsed` and back to `full`.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Full => Self::Keys,
            Self::Keys => Self::Header,
            Self::Header => Self::Full,
        }
    }
}

/// Detail level by qualified table name; a missing table inherits the diagram default.
pub type DetailLevels = BTreeMap<String, DetailLevel>;

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde skip_serializing_if requires fn(&T) -> bool"
)]
fn is_full_ref(level: &DetailLevel) -> bool {
    level.is_full()
}

/// Diagram-wide detail level plus per-table overrides (`detail` in `.layout.json`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct DetailConfig {
    /// Default level applied to every table without an explicit override.
    #[serde(default, skip_serializing_if = "is_full_ref")]
    pub default: DetailLevel,
    /// Per-table overrides keyed by qualified table name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tables: DetailLevels,
}

impl DetailConfig {
    /// Returns `true` when every table is shown in [`DetailLevel::Full`].
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.default.is_full() && self.tables.is_empty()
    }

    /// Effective level for `qualified_table` (table override or diagram default).
    #[must_use]
    pub fn effective(&self, qualified_table: &str) -> DetailLevel {
        self.tables
            .get(qualified_table)
            .copied()
            .unwrap_or(self.default)
    }

    /// Returns `true` when `qualified_table` has an explicit per-table override.
    #[must_use]
    pub fn has_override(&self, qualified_table: &str) -> bool {
        self.tables.contains_key(qualified_table)
    }

    /// Drops redundant overrides that already match [`Self::default`].
    pub fn normalize(&mut self) {
        let default = self.default;
        self.tables.retain(|_, level| *level != default);
    }

    /// Sets the diagram-wide default level and drops redundant overrides.
    pub fn set_default(&mut self, level: DetailLevel) -> bool {
        let prev = self.clone();
        self.default = level;
        self.normalize();
        *self != prev
    }

    /// Sets an explicit level for `table` (or removes the override when equal to `default`).
    pub fn set_table(&mut self, table: String, level: DetailLevel) -> bool {
        let prev = self.tables.get(&table).copied();
        if level == self.default {
            self.tables.remove(&table).is_some()
        } else if prev == Some(level) {
            false
        } else {
            self.tables.insert(table, level);
            true
        }
    }

    /// Removes any per-table override for `table` so it follows [`Self::default`].
    pub fn clear_table(&mut self, table: &str) -> bool {
        self.tables.remove(table).is_some()
    }

    /// Clears all per-table overrides so every table follows [`Self::default`].
    pub fn clear_overrides(&mut self) -> bool {
        if self.tables.is_empty() {
            return false;
        }
        self.tables.clear();
        true
    }

    /// Migrates a table override when a table is renamed (`old` → `new`).
    pub fn rename_table(&mut self, old: &str, new: &str) -> bool {
        if old == new {
            return false;
        }
        let Some(level) = self.tables.remove(old) else {
            return false;
        };
        if level != self.default {
            self.tables.insert(new.to_owned(), level);
        }
        true
    }

    /// Sets `level` for `targets` (or for the whole diagram when `targets` is empty).
    pub fn set_for(&mut self, targets: &[String], level: DetailLevel) -> bool {
        if targets.is_empty() {
            return self.set_default(level);
        }
        let mut changed = false;
        for table in targets {
            changed |= self.set_table(table.clone(), level);
        }
        changed
    }

    /// Cycles the detail level for `targets` (or the whole diagram when `targets` is empty).
    ///
    /// When multiple selected tables have mixed effective levels, the first toggle normalizes
    /// all of them to [`DetailLevel::Full`]; subsequent toggles follow the regular cycle.
    pub fn cycle_for(&mut self, targets: &[String]) -> bool {
        if targets.is_empty() {
            return self.set_default(self.default.next());
        }
        let first = self.effective(&targets[0]);
        let mixed = targets.iter().skip(1).any(|t| self.effective(t) != first);
        let next = if mixed {
            DetailLevel::Full
        } else {
            first.next()
        };
        self.set_for(targets, next)
    }
}

impl<'de> Deserialize<'de> for DetailConfig {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum FieldValue {
            Str(String),
            Map(BTreeMap<String, String>),
            Other(serde::de::IgnoredAny),
        }

        let entries = BTreeMap::<String, FieldValue>::deserialize(deserializer).unwrap_or_default();
        let has_canonical_tables = matches!(entries.get(FIELD_TABLES), Some(FieldValue::Map(_)));
        let has_canonical_default = entries.contains_key(FIELD_DEFAULT)
            && entries
                .keys()
                .all(|k| k == FIELD_DEFAULT || k == FIELD_TABLES)
            && matches!(entries.get(FIELD_DEFAULT), Some(FieldValue::Str(_)));
        let is_canonical = has_canonical_tables || has_canonical_default;

        let mut cfg = Self::default();
        if is_canonical {
            if let Some(FieldValue::Str(s)) = entries.get(FIELD_DEFAULT)
                && let Some(level) = DetailLevel::parse(s)
            {
                cfg.default = level;
            }
            if let Some(FieldValue::Map(tables)) = entries.get(FIELD_TABLES) {
                for (name, raw) in tables {
                    if let Some(level) = DetailLevel::parse(raw) {
                        cfg.tables.insert(name.clone(), level);
                    }
                }
            }
        } else {
            for (name, val) in entries {
                if let FieldValue::Str(raw) = val
                    && let Some(level) = DetailLevel::parse(&raw)
                {
                    cfg.tables.insert(name, level);
                }
            }
        }
        cfg.normalize();
        Ok(cfg)
    }
}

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
    /// Column-level key flag (`pk`, `fk`, or `unique`).
    fn is_key_flag(&self) -> bool {
        self.pk || self.fk || self.unique
    }
}

impl Schema {
    /// View of the schema for drawing: the columns each level hides move from
    /// [`Table::columns`] to [`Table::hidden_columns`].
    #[must_use]
    pub fn with_detail(&self, levels: &DetailLevels) -> Schema {
        self.with_detail_config(&DetailConfig {
            default: DetailLevel::Full,
            tables: levels.clone(),
        })
    }

    /// View of the schema for drawing using a [`DetailConfig`] (diagram default + overrides).
    ///
    /// In [`DetailLevel::Keys`], a column is kept when it has `pk`/`fk`/`unique`, belongs to a
    /// `pk`/`unique` index (including composite indexes), or is an endpoint of any [`crate::Ref`].
    #[must_use]
    pub fn with_detail_config(&self, config: &DetailConfig) -> Schema {
        if config.is_empty() {
            return self.clone();
        }
        let ref_endpoints = self.collect_ref_endpoints();
        let mut view = self.clone();
        for t in &mut view.tables {
            let qname = t.qualified_name();
            let level = config.effective(&qname);
            if level == DetailLevel::Full {
                continue;
            }
            let indexes = &t.indexes;
            let (shown, hidden) = std::mem::take(&mut t.columns).into_iter().partition(|c| {
                if level != DetailLevel::Keys {
                    return false;
                }
                if c.is_key_flag() {
                    return true;
                }
                if indexes
                    .iter()
                    .any(|idx| (idx.pk || idx.unique) && idx.references_column(&c.name))
                {
                    return true;
                }
                ref_endpoints.contains(&(qname.clone(), c.name.clone()))
            });
            t.columns = shown;
            t.hidden_columns = hidden;
        }
        view
    }

    fn collect_ref_endpoints(&self) -> HashSet<(String, String)> {
        let mut out = HashSet::new();
        for r in &self.refs {
            for ep in [&r.from, &r.to] {
                let table_qname = self
                    .table_by(ep.schema.as_deref(), &ep.table)
                    .map_or_else(|| ep.qualified_table(), Table::qualified_name);
                for col in ep.cols() {
                    out.insert((table_qname.clone(), col.to_owned()));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Endpoint, IndexColumn, IndexDef, Ref, RefKind};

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
    fn keys_includes_composite_index_and_ref_endpoints() {
        let col = |name: &str| Column {
            name: name.into(),
            ..Column::default()
        };
        let s = Schema {
            tables: vec![
                Table {
                    schema: Some("public".into()),
                    name: "memberships".into(),
                    columns: vec![
                        col("org_id"),
                        col("user_id"),
                        col("role"),
                        col("ref_target"),
                    ],
                    indexes: vec![IndexDef {
                        columns: vec![
                            IndexColumn::Column("org_id".into()),
                            IndexColumn::Column("user_id".into()),
                        ],
                        pk: true,
                        ..IndexDef::default()
                    }],
                    ..Table::default()
                },
                Table {
                    schema: Some("public".into()),
                    name: "audits".into(),
                    columns: vec![col("id"), col("membership_ref"), col("note")],
                    ..Table::default()
                },
            ],
            refs: vec![Ref {
                from: Endpoint {
                    schema: Some("public".into()),
                    table: "audits".into(),
                    column: "membership_ref".into(),
                    columns: vec!["membership_ref".into()],
                },
                to: Endpoint {
                    schema: Some("public".into()),
                    table: "memberships".into(),
                    column: "ref_target".into(),
                    columns: vec!["ref_target".into()],
                },
                kind: RefKind::ManyToOne,
                ..Ref::default()
            }],
            ..Schema::default()
        };

        let cfg = DetailConfig {
            default: DetailLevel::Keys,
            tables: DetailLevels::new(),
        };
        let view = s.with_detail_config(&cfg);
        let m_cols: Vec<&str> = view.tables[0]
            .columns
            .iter()
            .map(|c| c.name.as_str())
            .collect();
        let a_cols: Vec<&str> = view.tables[1]
            .columns
            .iter()
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(m_cols, vec!["org_id", "user_id", "ref_target"]);
        assert_eq!(a_cols, vec!["membership_ref"]);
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

    #[test]
    fn mixed_selection_resets_to_full_first() {
        let mut cfg = DetailConfig {
            default: DetailLevel::Full,
            tables: DetailLevels::from([("a".into(), DetailLevel::Keys)]),
        };
        let targets = vec!["a".into(), "b".into()];
        assert!(cfg.cycle_for(&targets));
        assert_eq!(cfg.effective("a"), DetailLevel::Full);
        assert_eq!(cfg.effective("b"), DetailLevel::Full);
        assert!(cfg.cycle_for(&targets));
        assert_eq!(cfg.effective("a"), DetailLevel::Keys);
        assert_eq!(cfg.effective("b"), DetailLevel::Keys);
    }

    #[test]
    fn config_deserializes_canonical_and_legacy_formats() {
        let canonical: DetailConfig = serde_json::from_str(
            r#"{"default":"keys_only","tables":{"public.users":"full","audit":"collapsed"}}"#,
        )
        .expect("canonical");
        assert_eq!(canonical.default, DetailLevel::Keys);
        assert_eq!(canonical.effective("public.users"), DetailLevel::Full);
        assert_eq!(canonical.effective("audit"), DetailLevel::Header);
        assert_eq!(canonical.effective("other"), DetailLevel::Keys);

        let legacy: DetailConfig =
            serde_json::from_str(r#"{"public.users":"keys","audit":"header","tables":"keys"}"#)
                .expect("legacy");
        assert_eq!(legacy.default, DetailLevel::Full);
        assert_eq!(legacy.effective("public.users"), DetailLevel::Keys);
        assert_eq!(legacy.effective("audit"), DetailLevel::Header);
        assert_eq!(legacy.effective("tables"), DetailLevel::Keys);
    }
}
