//! Relacionamentos (`Ref`) entre colunas: endpoints, cardinalidade e ações referenciais.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::format_qualified;
use crate::props::CustomProperty;

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde skip_serializing_if passes field references"
)]
fn is_false(b: &bool) -> bool {
    !*b
}

/// Directed relationship edge between two columns.
///
/// `kind` follows the DBML arrow operator (`>` many-to-one, `<` one-to-many, etc.).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Ref {
    /// Optional relationship name (`Ref user_posts: ...`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Source endpoint of the relationship.
    pub from: Endpoint,
    /// Target endpoint of the relationship.
    pub to: Endpoint,
    /// Relationship cardinality.
    pub kind: RefKind,
    /// Whether the `from` side is marked optional (`?`) in DBML (e.g. `?>`, `?-?`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub from_optional: bool,
    /// Whether the `to` side is marked optional (`?`) in DBML (e.g. `>?`, `?-?`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub to_optional: bool,
    /// Optional `ON DELETE` referential action.
    #[serde(default)]
    pub on_delete: Option<RefAction>,
    /// Optional `ON UPDATE` referential action.
    #[serde(default)]
    pub on_update: Option<RefAction>,
    /// Custom properties attached to this relationship (inline and `Metadata Ref`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, CustomProperty>,
}

impl Ref {
    /// Returns the `(child, parent)` endpoints: the child holds the foreign key.
    ///
    /// `<` is written from the parent; every other cardinality from the child. For many-to-many
    /// there is no foreign key and the declared order is kept.
    #[must_use]
    pub fn child_parent(&self) -> (&Endpoint, &Endpoint) {
        if self.kind == RefKind::OneToMany {
            (&self.to, &self.from)
        } else {
            (&self.from, &self.to)
        }
    }
}

/// Referential integrity action for `ON DELETE` / `ON UPDATE` on a [`Ref`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefAction {
    /// `no action`
    NoAction,
    /// `restrict`
    Restrict,
    /// `cascade`
    Cascade,
    /// `set null`
    SetNull,
    /// `set default`
    SetDefault,
}

impl RefAction {
    /// All supported referential actions in canonical UI order.
    pub const ALL: &[Self] = &[
        Self::NoAction,
        Self::Restrict,
        Self::Cascade,
        Self::SetNull,
        Self::SetDefault,
    ];

    /// Returns the canonical DBML keyword string for this action.
    #[must_use]
    pub const fn as_dbml_str(self) -> &'static str {
        match self {
            Self::NoAction => "no action",
            Self::Restrict => "restrict",
            Self::Cascade => "cascade",
            Self::SetNull => "set null",
            Self::SetDefault => "set default",
        }
    }

    /// Parses a DBML referential action string (case-insensitive, trimmed).
    #[must_use]
    pub fn from_dbml_str(s: &str) -> Option<Self> {
        let normalized = s.trim();
        if normalized.eq_ignore_ascii_case("no action") {
            Some(Self::NoAction)
        } else if normalized.eq_ignore_ascii_case("restrict") {
            Some(Self::Restrict)
        } else if normalized.eq_ignore_ascii_case("cascade") {
            Some(Self::Cascade)
        } else if normalized.eq_ignore_ascii_case("set null") {
            Some(Self::SetNull)
        } else if normalized.eq_ignore_ascii_case("set default") {
            Some(Self::SetDefault)
        } else {
            None
        }
    }
}

/// Column reference endpoint (`[schema.]table.column` or composite `table.(a, b)`) used in a [`Ref`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Endpoint {
    /// Optional schema qualifier (`schema.table`).
    #[serde(default)]
    pub schema: Option<String>,
    /// Referenced table name (canonicalized when resolved via alias).
    pub table: String,
    /// Primary referenced column name (for single-column refs and backwards compatibility).
    pub column: String,
    /// Full list of referenced columns (populated for both single and composite FKs).
    #[serde(default)]
    pub columns: Vec<String>,
}

impl Endpoint {
    /// Returns all referenced column names, falling back to `column` when `columns` is empty.
    #[must_use]
    pub fn cols(&self) -> Vec<&str> {
        if self.columns.is_empty() {
            if self.column.is_empty() {
                Vec::new()
            } else {
                vec![self.column.as_str()]
            }
        } else {
            self.columns.iter().map(String::as_str).collect()
        }
    }

    /// Returns the first referenced column name, or `""` if none.
    #[must_use]
    pub fn primary_column(&self) -> &str {
        self.columns
            .first()
            .map_or(self.column.as_str(), String::as_str)
    }

    /// Returns `schema.table` when qualified, or `table` otherwise.
    #[must_use]
    pub fn qualified_table(&self) -> String {
        format_qualified(self.schema.as_deref(), &self.table)
    }
}

/// Cardinality of a DBML [`Ref`] relationship.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum RefKind {
    /// Many-to-one (`>`).
    #[default]
    ManyToOne,
    /// One-to-many (`<`).
    OneToMany,
    /// One-to-one (`-`).
    OneToOne,
    /// Many-to-many (`<>`).
    ManyToMany,
}

impl RefKind {
    /// All supported cardinalities in canonical UI order.
    pub const ALL: &[Self] = &[
        Self::ManyToOne,
        Self::OneToMany,
        Self::OneToOne,
        Self::ManyToMany,
    ];

    /// Returns the canonical DBML operator string (`>`, `<`, `-`, `<>`).
    #[must_use]
    pub const fn as_dbml_op(self) -> &'static str {
        match self {
            Self::ManyToOne => ">",
            Self::OneToMany => "<",
            Self::OneToOne => "-",
            Self::ManyToMany => "<>",
        }
    }

    /// Parses a DBML cardinality operator string.
    #[must_use]
    pub fn from_dbml_op(s: &str) -> Option<Self> {
        match s.trim() {
            ">" => Some(Self::ManyToOne),
            "<" => Some(Self::OneToMany),
            "-" => Some(Self::OneToOne),
            "<>" => Some(Self::ManyToMany),
            _ => None,
        }
    }

    /// Parses a DBML relationship operator, including optional `?` markers on either or both sides
    /// (e.g. `?>`, `>?`, `?<`, `<?`, `?-?`, `?<>?`).
    ///
    /// Returns `(kind, from_optional, to_optional)`.
    #[must_use]
    pub fn parse_dbml_op(s: &str) -> Option<(Self, bool, bool)> {
        let s = s.trim();
        let (from_optional, rest) = match s.strip_prefix('?') {
            Some(r) => (true, r),
            None => (false, s),
        };
        let (to_optional, core) = match rest.strip_suffix('?') {
            Some(r) => (true, r),
            None => (false, rest),
        };
        let kind = Self::from_dbml_op(core)?;
        Some((kind, from_optional, to_optional))
    }

    /// Returns `true` if `token` can be part of a DBML relationship operator (`<`, `>`, `-`, `?`).
    #[must_use]
    pub fn is_op_token(token: &str) -> bool {
        matches!(token, "<" | ">" | "-" | "?" | "<>")
    }
}
