//! Definições de índices (`indexes { ... }`).

use serde::{Deserialize, Serialize};

/// Index algorithm type in DBML (`[type: btree | hash | gin | gist]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IndexType {
    /// B-tree index (`btree`).
    BTree,
    /// Hash index (`hash`).
    Hash,
    /// Generalized inverted index (`gin`).
    Gin,
    /// Generalized search tree (`gist`).
    Gist,
}

impl IndexType {
    /// All supported index algorithms in canonical UI order.
    pub const ALL: &[Self] = &[Self::BTree, Self::Hash, Self::Gin, Self::Gist];

    /// Returns the canonical lowercase SQL index method name.
    #[must_use]
    pub const fn as_sql_str(self) -> &'static str {
        match self {
            Self::BTree => "btree",
            Self::Hash => "hash",
            Self::Gin => "gin",
            Self::Gist => "gist",
        }
    }

    /// Parses a DBML index type string (case-insensitive, trimmed).
    #[must_use]
    pub fn from_dbml_str(s: &str) -> Option<Self> {
        let normalized = s.trim();
        if normalized.eq_ignore_ascii_case("btree") {
            Some(Self::BTree)
        } else if normalized.eq_ignore_ascii_case("hash") {
            Some(Self::Hash)
        } else if normalized.eq_ignore_ascii_case("gin") {
            Some(Self::Gin)
        } else if normalized.eq_ignore_ascii_case("gist") {
            Some(Self::Gist)
        } else {
            None
        }
    }
}

/// Item inside an `indexes { ... }` entry (plain column or backtick expression).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum IndexColumn {
    /// Plain column identifier.
    Column(String),
    /// Backtick-quoted SQL expression (e.g. `` `lower(email)` ``).
    Expression(String),
}

impl IndexColumn {
    /// Formats this item for a DBML `indexes { ... }` line.
    #[must_use]
    pub fn as_dbml_str(&self) -> String {
        match self {
            Self::Column(c) => {
                if c.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') && !c.is_empty() {
                    c.clone()
                } else {
                    format!("\"{c}\"")
                }
            }
            Self::Expression(e) => format!("`{e}`"),
        }
    }

    /// Returns the column identifier when this item is [`Self::Column`].
    #[must_use]
    pub fn column_name(&self) -> Option<&str> {
        match self {
            Self::Column(c) => Some(c.as_str()),
            Self::Expression(_) => None,
        }
    }
}

/// Index or composite primary-key definition inside a `Table`'s `indexes { ... }` block.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct IndexDef {
    /// Indexed columns or expressions.
    pub columns: Vec<IndexColumn>,
    /// Whether `[unique]` is set.
    #[serde(default)]
    pub unique: bool,
    /// Whether `[pk]` is set (composite primary key).
    #[serde(default)]
    pub pk: bool,
    /// Optional explicit index name (`[name: '...']`).
    #[serde(default)]
    pub name: Option<String>,
    /// Optional index algorithm (`[type: ...]`).
    #[serde(default)]
    pub index_type: Option<IndexType>,
}

impl IndexDef {
    /// Returns `true` if this index references the plain column `col`.
    #[must_use]
    pub fn references_column(&self, col: &str) -> bool {
        self.columns.iter().any(|ic| ic.column_name() == Some(col))
    }

    /// Formats this index definition as a canonical single-line DBML entry inside `indexes { ... }`.
    #[must_use]
    pub fn to_dbml_line(&self) -> String {
        let cols_part = match self.columns.as_slice() {
            [] => String::new(),
            [single] => single.as_dbml_str(),
            many => {
                let joined: Vec<String> = many.iter().map(IndexColumn::as_dbml_str).collect();
                format!("({})", joined.join(", "))
            }
        };
        let mut settings: Vec<String> = Vec::new();
        if self.pk {
            settings.push("pk".to_string());
        }
        if self.unique {
            settings.push("unique".to_string());
        }
        if let Some(ty) = self.index_type {
            settings.push(format!("type: {}", ty.as_sql_str()));
        }
        if let Some(name) = self
            .name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
        {
            settings.push(format!("name: '{name}'"));
        }
        if settings.is_empty() {
            cols_part
        } else {
            format!("{cols_part} [{}]", settings.join(", "))
        }
    }
}
