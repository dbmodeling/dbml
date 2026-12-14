//! Comandos estruturais (`Command`), presets de coluna e criação de tabela de junção.

use crate::{LineEnding, Patch, model, records, unique_table_name};
use dbml_syntax::{SyntaxKind, parse, unquote};
use rowan::TextRange;
use std::fmt::Write as _;

/// Preset de colunas de boilerplate inseridas de uma vez numa tabela.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnPreset {
    /// Coluna `id` do tipo `uuid` com `pk` e `default` `gen_random_uuid()`.
    UuidPk,
    /// `id bigserial [pk]`.
    BigIntPk,
    /// `created_at` e `updated_at` (`timestamp`, `not null`, `default: now()`).
    Timestamps,
    /// `deleted_at timestamp`.
    SoftDelete,
}

impl ColumnPreset {
    /// Todos os presets, na ordem de exibição.
    #[must_use]
    pub const fn all() -> [Self; 4] {
        [
            Self::UuidPk,
            Self::BigIntPk,
            Self::Timestamps,
            Self::SoftDelete,
        ]
    }

    /// Identificador estável usado na ponte Wasm.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::UuidPk => "uuid_pk",
            Self::BigIntPk => "bigint_pk",
            Self::Timestamps => "timestamps",
            Self::SoftDelete => "soft_delete",
        }
    }

    /// Rótulo exibido no Inspector e na command palette.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::UuidPk => "UUID PK",
            Self::BigIntPk => "BigInt PK",
            Self::Timestamps => "Timestamps",
            Self::SoftDelete => "Soft Delete",
        }
    }

    /// Procura um preset pelo [`ColumnPreset::id`].
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::all().into_iter().find(|p| p.id() == id)
    }

    /// Colunas do preset como `(nome, definição)`; a definição é o texto após o nome.
    #[must_use]
    pub const fn columns(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::UuidPk => &[("id", "uuid [pk, default: `gen_random_uuid()`]")],
            Self::BigIntPk => &[("id", "bigserial [pk]")],
            Self::Timestamps => &[
                ("created_at", "timestamp [not null, default: `now()`]"),
                ("updated_at", "timestamp [not null, default: `now()`]"),
            ],
            Self::SoftDelete => &[("deleted_at", "timestamp")],
        }
    }
}

/// High-level structural editing command over a DBML document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Inserts the columns of a [`ColumnPreset`] that are still missing from a table.
    AddColumnPreset {
        /// Target table name.
        table: String,
        /// Preset to apply.
        preset: ColumnPreset,
    },
    /// Inserts a new column at the end of an existing table.
    AddColumn {
        /// Target table name.
        table: String,
        /// New column name.
        name: String,
        /// New column data type.
        ty: String,
    },
    /// Atomically creates a junction table between `left_table` and `right_table`
    /// with FK columns matching their PK types, a composite `[pk]`, and both `Ref:` links.
    CreateJunctionTable {
        /// First source table name (bare or `schema.table`).
        left_table: String,
        /// Second source table name (bare or `schema.table`).
        right_table: String,
        /// Desired junction table name (auto-suggested if empty).
        junction_name: String,
    },
}

/// Error returned when a structural [`Command`] cannot be applied.
#[derive(Debug, PartialEq, Eq)]
pub enum EditError {
    /// Target table was not found in the DBML document.
    TableNotFound(String),
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TableNotFound(table) => write!(f, "table not found: {table}"),
        }
    }
}

impl std::error::Error for EditError {}

/// Suggests a unique junction table name for `left_table` and `right_table`
/// (e.g. `users` + `roles` -> `users_roles`, preserving a shared schema prefix).
#[must_use]
pub fn suggest_junction_name(text: &str, left_table: &str, right_table: &str) -> String {
    let left_bare = model::bare_table_name(left_table);
    let right_bare = model::bare_table_name(right_table);
    let left_schema = left_table.rsplit_once('.').map(|(s, _)| s);
    let right_schema = right_table.rsplit_once('.').map(|(s, _)| s);
    let base = match (left_schema, right_schema) {
        (Some(ls), Some(rs)) if ls == rs => format!("{ls}.{left_bare}_{right_bare}"),
        _ => format!("{left_bare}_{right_bare}"),
    };
    unique_table_name(text, &base)
}

/// Resolves the final unique name that [`Command::CreateJunctionTable`] will create.
#[must_use]
pub fn resolve_junction_name(
    text: &str,
    left_table: &str,
    right_table: &str,
    junction_name: &str,
) -> String {
    let trimmed = junction_name.trim();
    if trimmed.is_empty() {
        suggest_junction_name(text, left_table, right_table)
    } else {
        unique_table_name(text, trimmed)
    }
}

pub(crate) fn create_junction_table_patch(
    text: &str,
    left_table: &str,
    right_table: &str,
    junction_name: &str,
) -> Result<Patch, EditError> {
    let root = parse(text).syntax();
    let left_node = model::find_table(&root, left_table)
        .ok_or_else(|| EditError::TableNotFound(left_table.into()))?;
    let right_node = model::find_table(&root, right_table)
        .ok_or_else(|| EditError::TableNotFound(right_table.into()))?;

    let left_q = model::table_qualified_name(&left_node).unwrap_or_else(|| left_table.to_string());
    let right_q =
        model::table_qualified_name(&right_node).unwrap_or_else(|| right_table.to_string());

    let (left_pk_col, left_pk_ty) =
        model::primary_key_of(&root, &left_q).unwrap_or_else(|| ("id".into(), "int".into()));
    let (right_pk_col, right_pk_ty) =
        model::primary_key_of(&root, &right_q).unwrap_or_else(|| ("id".into(), "int".into()));

    let mut left_fk = format!("{}_id", model::bare_table_name(&left_q));
    let mut right_fk = format!("{}_id", model::bare_table_name(&right_q));
    if left_fk == right_fk {
        left_fk = format!("{left_fk}_1");
        right_fk = format!("{right_fk}_2");
    }

    let resolved_name = resolve_junction_name(text, &left_q, &right_q, junction_name);
    let nl = LineEnding::detect(text).as_str();
    let trim_end = text.trim_end_matches(['\r', '\n']).len();
    let mut new_text = String::new();
    if trim_end > 0 {
        new_text.push_str(nl);
        new_text.push_str(nl);
    }
    let _ = write!(
        new_text,
        "Table {resolved_name} {{{nl}  {left_fk} {left_pk_ty} [not null]{nl}  {right_fk} {right_pk_ty} [not null]{nl}{nl}  indexes {{{nl}    ({left_fk}, {right_fk}) [pk]{nl}  }}{nl}}}{nl}{nl}Ref: {resolved_name}.{left_fk} > {left_q}.{left_pk_col}{nl}Ref: {resolved_name}.{right_fk} > {right_q}.{right_pk_col}{nl}"
    );
    Ok(Patch {
        range: TextRange::new(
            rowan::TextSize::try_from(trim_end).unwrap_or_default(),
            rowan::TextSize::try_from(text.len()).unwrap_or_default(),
        ),
        new_text,
    })
}

pub(crate) fn add_column_preset(
    text: &str,
    table: &str,
    preset: ColumnPreset,
) -> Result<Patch, EditError> {
    let root = parse(text).syntax();
    let t =
        model::find_table(&root, table).ok_or_else(|| EditError::TableNotFound(table.into()))?;
    let existing = model::column_names(&t);
    let lines: Vec<String> = preset
        .columns()
        .iter()
        .filter(|(name, _)| !existing.iter().any(|e| e.eq_ignore_ascii_case(name)))
        .map(|(name, def)| format!("{name} {def}"))
        .collect();
    if lines.is_empty() {
        return Ok(Patch {
            range: TextRange::empty(0.into()),
            new_text: String::new(),
        });
    }
    insert_columns(text, table, &lines)
}

/// Insere as colunas `lines` em `table`. Num `Records` aninhado sem lista de colunas, cada linha
/// ganha um `null` na posição da coluna nova, senão o bloco ficaria inválido.
pub(crate) fn insert_columns(
    text: &str,
    table: &str,
    lines: &[String],
) -> Result<Patch, EditError> {
    let root = parse(text).syntax();
    let before: Vec<String> = model::find_table(&root, table)
        .map(|t| model::effective_columns(&root, &t))
        .unwrap_or_default()
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let patch = insert_column_lines(text, table, lines)?;
    let inserted = patch.apply(text);
    let filled = lines
        .iter()
        .filter_map(|line| line.split_whitespace().next())
        .map(unquote)
        .filter(|name| !before.iter().any(|b| b == name))
        .try_fold(inserted, |acc, name| {
            records::fill_implicit_column(&acc, table, name)
        });
    Ok(filled.map_or(patch, |new| Patch::between(text, &new)))
}

fn insert_column_lines(text: &str, table: &str, lines: &[String]) -> Result<Patch, EditError> {
    let root = parse(text).syntax();
    let t =
        model::find_table(&root, table).ok_or_else(|| EditError::TableNotFound(table.into()))?;
    let nl = LineEnding::detect(text).as_str();

    // Imita a indentação da última coluna; senão 2 espaços.
    let last_col = t
        .children()
        .filter(|n| n.kind() == SyntaxKind::Column)
        .last();
    let indent = last_col
        .as_ref()
        .and_then(rowan::SyntaxNode::prev_sibling_or_token)
        .and_then(rowan::NodeOrToken::into_token)
        .filter(|tok| tok.kind() == SyntaxKind::Whitespace)
        .map_or_else(|| "  ".into(), |tok| tok.text().to_string());

    // Insere logo após a última coluna (antes de comentário de fim de linha, depois dele).
    if let Some(c) = last_col {
        let mut end = c.text_range().end();
        // consome o comentário de fim de linha, que pertence à mesma linha
        let mut next = c.next_sibling_or_token();
        while let Some(e) = next {
            match e.kind() {
                SyntaxKind::Whitespace | SyntaxKind::Comment => {
                    end = e.text_range().end();
                    next = e.next_sibling_or_token();
                }
                _ => break,
            }
        }
        // O `\r` do CRLF é trivia colada ao fim da linha: a inserção vem antes dele.
        if text[..usize::from(end)].ends_with('\r') && text[usize::from(end)..].starts_with('\n') {
            end -= rowan::TextSize::from(1);
        }
        let new_text = lines.iter().fold(String::new(), |mut acc, l| {
            let _ = write!(acc, "{nl}{indent}{l}");
            acc
        });
        return Ok(Patch {
            range: TextRange::empty(end),
            new_text,
        });
    }

    // Tabela vazia (ou só com blocos): insere antes do `}` final.
    let close = t
        .children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .find(|k| k.kind() == SyntaxKind::RBrace);
    let at = close.map_or(t.text_range().end(), |k| k.text_range().start());
    let before_ws = text[..usize::from(at)].ends_with('\n');
    let body = lines.iter().fold(String::new(), |mut acc, l| {
        let _ = write!(acc, "{indent}{l}{nl}");
        acc
    });
    let new_text = if before_ws {
        body
    } else {
        format!("{nl}{body}")
    };
    Ok(Patch {
        range: TextRange::empty(at),
        new_text,
    })
}
