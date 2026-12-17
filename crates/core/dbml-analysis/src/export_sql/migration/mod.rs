//! Script de migração (up e down) entre dois estados de um schema.
//!
//! `prepare` deixa os dois lados comparáveis no dialeto, `rename` aplica as dicas do usuário,
//! `plan` e `sqlite` geram as instruções. O texto só é montado na borda, em [`render`].

mod plan;
mod prepare;
mod rename;
mod sqlite;

#[cfg(test)]
mod tests;

use std::fmt;
use std::fmt::Write as _;

use schema::{
    Change, DestructiveChange, DestructiveKind, Schema, SchemaDiff, TableChange, diff_schemas,
};
use serde::{Deserialize, Serialize};

use super::dialect::SqlDialect;
use prepare::Matching;
pub use rename::RenameHint;

/// Versão mínima do SQLite para os scripts gerados (`ALTER TABLE ... DROP COLUMN`).
pub const SQLITE_MIN_VERSION: &str = "3.35";

/// Motivo de um aviso.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WarningCode {
    /// A tabela e as linhas dela somem.
    TableDropped,
    /// A coluna e os dados dela somem.
    ColumnDropped,
    /// O tipo novo não comporta todos os valores do antigo.
    TypeNarrowed,
    /// `not null` sem default: falha se houver linhas sem valor.
    NotNullWithoutDefault,
    /// Linhas com o valor removido ficam inválidas.
    EnumValueRemoved,
    /// Uma remoção e uma criação que parecem uma renomeação; o alvo é a dica a declarar.
    PossibleRename,
    /// O dialeto não faz essa alteração numa coluna existente: precisa ser manual.
    Unsupported,
    /// A tabela é recriada: os triggers e os índices que o DBML não descreve se perdem.
    TableRebuilt,
    /// O Oracle só faz esta mudança de tipo se a coluna estiver vazia.
    NeedsEmptyColumn,
    /// `MySQL` e SQL Server não renomeiam uma coluna citada por um check, e a introspecção não lê
    /// os checks deles.
    CheckBlocksRename,
}

impl WarningCode {
    /// `true` quando a operação pode perder dados ou falhar numa tabela com linhas.
    #[must_use]
    pub const fn is_destructive(self) -> bool {
        matches!(
            self,
            Self::TableDropped
                | Self::ColumnDropped
                | Self::TypeNarrowed
                | Self::NotNullWithoutDefault
                | Self::EnumValueRemoved
                | Self::NeedsEmptyColumn
        )
    }
}

impl From<DestructiveKind> for WarningCode {
    fn from(kind: DestructiveKind) -> Self {
        match kind {
            DestructiveKind::TableDropped => Self::TableDropped,
            DestructiveKind::ColumnDropped => Self::ColumnDropped,
            DestructiveKind::TypeNarrowed => Self::TypeNarrowed,
            DestructiveKind::NotNullWithoutDefault => Self::NotNullWithoutDefault,
            DestructiveKind::EnumValueRemoved => Self::EnumValueRemoved,
        }
    }
}

/// Aviso de risco de uma migração.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Warning {
    /// Motivo do aviso.
    pub code: WarningCode,
    /// Objeto atingido (`tabela`, `tabela.coluna`, `enum.valor`) ou, em
    /// [`WarningCode::PossibleRename`], a dica `antigo=novo`.
    pub target: String,
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let t = one_line(&self.target);
        match self.code {
            WarningCode::TableDropped => write!(f, "drops table {t} and all its rows"),
            WarningCode::ColumnDropped => write!(f, "drops column {t} and its data"),
            WarningCode::TypeNarrowed => {
                write!(f, "narrows the type of {t}: existing values may not fit")
            }
            WarningCode::NotNullWithoutDefault => {
                write!(
                    f,
                    "{t} becomes NOT NULL without a default: fails if rows have no value"
                )
            }
            WarningCode::EnumValueRemoved => {
                write!(f, "removes enum value {t}: rows using it become invalid")
            }
            WarningCode::NeedsEmptyColumn => {
                write!(
                    f,
                    "changes the type of {t}: Oracle refuses it unless the column is empty"
                )
            }
            WarningCode::CheckBlocksRename => {
                write!(
                    f,
                    "renaming {t} fails if a check constraint uses the column: drop it first"
                )
            }
            WarningCode::PossibleRename => {
                write!(f, "looks like a rename; to keep the data, declare it: {t}")
            }
            WarningCode::Unsupported => {
                write!(
                    f,
                    "{t}: auto-increment cannot be changed on an existing column here; do it manually"
                )
            }
            WarningCode::TableRebuilt => {
                write!(
                    f,
                    "rebuilds table {t}: recreate its triggers and partial indexes, if any"
                )
            }
        }
    }
}

/// Uma instrução do script.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stmt {
    /// SQL completo, com o terminador do dialeto.
    pub sql: String,
    /// Avisos escritos como comentário logo antes da instrução.
    pub warnings: Vec<Warning>,
    /// `false` para o que não pode rodar dentro da transação do script.
    pub transactional: bool,
}

/// Script de migração nos dois sentidos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationScript {
    /// Dialeto das instruções.
    pub dialect: SqlDialect,
    /// Leva o banco de base a head.
    pub up: Vec<Stmt>,
    /// Leva o banco de head de volta a base.
    pub down: Vec<Stmt>,
    /// Avisos do up.
    pub warnings: Vec<Warning>,
    /// Avisos do down.
    pub down_warnings: Vec<Warning>,
}

impl MigrationScript {
    /// `true` quando não há nada a migrar.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.up.is_empty()
    }

    /// Texto do script up; vazio quando não há mudanças.
    #[must_use]
    pub fn render_up(&self) -> String {
        render(&self.up, self.dialect, "up")
    }

    /// Texto do script down; vazio quando não há mudanças.
    #[must_use]
    pub fn render_down(&self) -> String {
        render(&self.down, self.dialect, "down")
    }
}

/// Falha ao gerar uma migração.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MigrationError {
    /// Uma dica de renomeação é inválida para estes schemas.
    Rename(String),
    /// O SQLite não tem schemas, e o modelo usa um.
    SqliteSchema(String),
}

impl fmt::Display for MigrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rename(why) => write!(f, "invalid rename {why}"),
            Self::SqliteSchema(s) => write!(f, "SQLite does not support schema `{s}`"),
        }
    }
}

impl std::error::Error for MigrationError {}

/// Gera a migração de `base` para `head`, dois documentos DBML já analisados.
///
/// # Errors
///
/// Falha se uma dica de `renames` não corresponder aos schemas ou se o modelo usar schemas de banco
/// num dialeto que não os tem.
pub fn migrate(
    base: &Schema,
    head: &Schema,
    dialect: SqlDialect,
    renames: &[RenameHint],
) -> Result<MigrationScript, MigrationError> {
    migrate_matching(base, head, dialect, renames, Matching::Documents)
}

/// Gera a migração que leva um banco ao estado do modelo. `database` é o catálogo lido do banco.
///
/// # Errors
///
/// As mesmas de [`migrate`].
pub fn migrate_database(
    database: &Schema,
    model: &Schema,
    dialect: SqlDialect,
    renames: &[RenameHint],
) -> Result<MigrationScript, MigrationError> {
    migrate_matching(database, model, dialect, renames, Matching::Catalog)
}

/// Diferença de `base` para `head` como o `dialect` a enxerga, tolerante a sinônimos.
#[must_use]
pub fn diff_for_database(model: &Schema, database: &Schema, dialect: SqlDialect) -> SchemaDiff {
    let mut base = prepare::for_dialect(model, dialect);
    let mut head = prepare::for_dialect(database, dialect);
    prepare::align(&mut base, &mut head, dialect, Matching::Catalog);
    diff_schemas(&base, &head)
}

fn migrate_matching(
    base: &Schema,
    head: &Schema,
    dialect: SqlDialect,
    renames: &[RenameHint],
    matching: Matching,
) -> Result<MigrationScript, MigrationError> {
    let (up, warnings) = one_way(base, head, dialect, renames, matching)?;
    let inverted: Vec<RenameHint> = renames.iter().map(RenameHint::inverted).collect();
    let (down, down_warnings) = one_way(head, base, dialect, &inverted, matching)?;
    Ok(MigrationScript {
        dialect,
        up,
        down,
        warnings,
        down_warnings,
    })
}

fn one_way(
    base: &Schema,
    head: &Schema,
    dialect: SqlDialect,
    renames: &[RenameHint],
    matching: Matching,
) -> Result<(Vec<Stmt>, Vec<Warning>), MigrationError> {
    let (mut b, base_checks) = prepare::for_dialect_named(base, dialect);
    let (mut h, head_checks) = prepare::for_dialect_named(head, dialect);
    if dialect == SqlDialect::Sqlite
        && let Some(s) = [&b, &h]
            .into_iter()
            .flat_map(|s| &s.tables)
            .find_map(|t| t.schema.clone())
    {
        return Err(MigrationError::SqliteSchema(s));
    }
    // Os nomes dos checks são os de antes das renomeações: é como estão no banco.
    let old_checks = plan::check_names(&b, &base_checks);
    let renames = rename::apply(&mut b, &h, renames)?;
    let removed_values = removed_enum_values((base, &b), (head, &h), dialect);
    let old_checks = plan::follow_renames(old_checks, &renames);
    // As notas só existem no schema declarado; os nomes dos índices, só no preparado.
    let prepared = h.clone();
    let source = if dialect == SqlDialect::Sqlite {
        &prepared
    } else {
        head
    };
    prepare::align(&mut b, &mut h, dialect, matching);
    let diff = diff_schemas(&b, &h);

    let input = plan::Input {
        base: &b,
        head: &h,
        source,
        diff: &diff,
        dialect,
        catalog: matching == Matching::Catalog,
        renames: &renames,
        destructive: destructive(&diff, removed_values),
        old_checks: &old_checks,
        head_checks: &head_checks,
    };
    let stmts = if dialect == SqlDialect::Sqlite {
        sqlite::plan(&input)
    } else {
        plan::plan(&input)
    };

    let mut warnings: Vec<Warning> = Vec::new();
    for w in stmts.iter().flat_map(|s| &s.warnings) {
        if !warnings.contains(w) {
            warnings.push(w.clone());
        }
    }
    warnings.extend(possible_renames(&diff, dialect));
    Ok((stmts, warnings))
}

/// Valores que somem dos enums usados por colunas, nos dialetos em que o enum vive na coluna (no
/// Postgres o próprio diff de enums os traz). Cada item é `(tabela, coluna, aviso)`.
///
/// Cada lado chega como declarado e como preparado (com as renomeações aplicadas): o preparado diz
/// quais colunas se correspondem, e o declarado, de que enum elas são.
fn removed_enum_values(
    (base, prepared_base): (&Schema, &Schema),
    (head, prepared_head): (&Schema, &Schema),
    dialect: SqlDialect,
) -> Vec<(String, String, DestructiveChange)> {
    if dialect == SqlDialect::Postgres {
        return Vec::new();
    }
    let (old, new) = (
        super::types::EnumLookup::new(base),
        super::types::EnumLookup::new(head),
    );
    let mut out = Vec::new();
    for (declared, table) in base.tables.iter().zip(&prepared_base.tables) {
        let Some((declared_head, head_table)) = head
            .tables
            .iter()
            .zip(&prepared_head.tables)
            .find(|(_, h)| plan::key(h) == plan::key(table))
        else {
            continue;
        };
        for (c, renamed) in declared.columns.iter().zip(&table.columns) {
            let Some((head_column, _)) = declared_head
                .columns
                .iter()
                .zip(&head_table.columns)
                .find(|(_, h)| h.name == renamed.name)
            else {
                continue;
            };
            let (Some(before), Some(after)) = (old.get(&c.ty), new.get(&head_column.ty)) else {
                continue;
            };
            for v in &before.values {
                if !after.values.iter().any(|a| a.name == v.name) {
                    out.push((
                        table.qualified_name(),
                        renamed.name.clone(),
                        DestructiveChange {
                            kind: DestructiveKind::EnumValueRemoved,
                            target: format!("{}.{}", after.qualified_name(), v.name),
                        },
                    ));
                }
            }
        }
    }
    out
}

/// Avisos destrutivos indexados pelo objeto que a instrução altera.
fn destructive(
    diff: &SchemaDiff,
    removed_values: Vec<(String, String, DestructiveChange)>,
) -> Vec<(String, Warning)> {
    let is_inline_enum = |target: &str| {
        diff.tables.iter().any(|t| {
            matches!(t, TableChange::Modified(m) if m.columns.iter().any(|c| {
                matches!(c, Change::Modified { before, after }
                    if before.ty.starts_with(INLINE_ENUM) && after.ty.starts_with(INLINE_ENUM)
                        && format!("{}.{}", table_name(m.schema.as_deref(), &m.name), after.name) == target)
            }))
        })
    };
    let mut out: Vec<(String, Warning)> = schema::destructive_changes(diff)
        .into_iter()
        // Num `ENUM(...)` só a remoção de valores perde dados, e ela já vem à parte.
        .filter(|d| !(d.kind == DestructiveKind::TypeNarrowed && is_inline_enum(&d.target)))
        .map(|d| {
            (
                d.target.clone(),
                Warning {
                    code: d.kind.into(),
                    target: d.target,
                },
            )
        })
        .collect();
    out.extend(removed_values.into_iter().map(|(table, column, d)| {
        (
            format!("{table}.{column}"),
            Warning {
                code: d.kind.into(),
                target: d.target,
            },
        )
    }));
    out
}

/// Início do tipo de uma coluna enum no MySQL.
const INLINE_ENUM: &str = "ENUM(";

fn table_name(schema: Option<&str>, name: &str) -> String {
    schema.map_or_else(|| name.to_owned(), |s| format!("{s}.{name}"))
}

/// Remoção e criação com a mesma forma: provavelmente uma renomeação que o usuário pode declarar.
fn possible_renames(diff: &SchemaDiff, dialect: SqlDialect) -> Vec<Warning> {
    let mut out = Vec::new();
    let mut suggest = |from: String, to: String| {
        out.push(Warning {
            code: WarningCode::PossibleRename,
            target: RenameHint { from, to }.to_string(),
        });
    };
    let shape = |t: &schema::Table| -> Vec<(String, String)> {
        t.columns
            .iter()
            .map(|c| (c.name.clone(), prepare::type_key(&c.ty, dialect)))
            .collect()
    };
    let mut used: Vec<&str> = Vec::new();
    for change in &diff.tables {
        let TableChange::Removed(old) = change else {
            continue;
        };
        let twin = diff.tables.iter().find_map(|c| match c {
            TableChange::Added(new)
                if new.schema == old.schema
                    && !old.columns.is_empty()
                    && !used.contains(&new.name.as_str())
                    && shape(new) == shape(old) =>
            {
                Some(new)
            }
            _ => None,
        });
        if let Some(new) = twin {
            used.push(&new.name);
            suggest(old.qualified_name(), new.qualified_name());
        }
    }
    for change in &diff.tables {
        let TableChange::Modified(m) = change else {
            continue;
        };
        let table = table_name(m.schema.as_deref(), &m.name);
        let mut used: Vec<&str> = Vec::new();
        for change in &m.columns {
            let Change::Removed(old) = change else {
                continue;
            };
            let key = prepare::type_key(&old.ty, dialect);
            let twin = m.columns.iter().find_map(|c| match c {
                Change::Added(new)
                    if !used.contains(&new.name.as_str())
                        && prepare::type_key(&new.ty, dialect) == key =>
                {
                    Some(new)
                }
                _ => None,
            });
            if let Some(new) = twin {
                used.push(&new.name);
                suggest(
                    format!("{table}.{}", old.name),
                    format!("{table}.{}", new.name),
                );
            }
        }
    }
    out
}

/// Nomes do modelo entram em comentários `--`: uma quebra de linha sairia do comentário.
fn one_line(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// Monta o texto do script: cabeçalho, o que fica fora da transação e a transação do dialeto.
fn render(stmts: &[Stmt], dialect: SqlDialect, direction: &str) -> String {
    if stmts.is_empty() {
        return String::new();
    }
    let mut out = format!("-- Generated by DB Modeling ({dialect}): migration {direction}\n");
    let (open, close) = match dialect {
        SqlDialect::Postgres => ("BEGIN;\n", "COMMIT;\n"),
        SqlDialect::SqlServer => (
            "SET XACT_ABORT ON;\nBEGIN TRANSACTION;\n",
            "COMMIT TRANSACTION;\n",
        ),
        SqlDialect::Sqlite => {
            let _ = writeln!(
                out,
                "-- Requires SQLite {SQLITE_MIN_VERSION} or newer; with the sqlite3 shell, use -bail"
            );
            (
                "PRAGMA foreign_keys = OFF;\nBEGIN;\n",
                "-- Must return no rows; otherwise, run ROLLBACK\nPRAGMA foreign_key_check;\nCOMMIT;\nPRAGMA foreign_keys = ON;\n",
            )
        }
        SqlDialect::Mysql | SqlDialect::Oracle => {
            out.push_str("-- Each DDL statement commits on its own: there is no rollback\n");
            ("", "")
        }
    };
    let write = |out: &mut String, s: &Stmt| {
        out.push('\n');
        for w in &s.warnings {
            let _ = writeln!(out, "-- WARNING: {w}");
        }
        out.push_str(&s.sql);
        out.push('\n');
    };
    let (inside, outside): (Vec<&Stmt>, Vec<&Stmt>) = stmts.iter().partition(|s| s.transactional);
    for s in outside {
        write(&mut out, s);
    }
    if !inside.is_empty() {
        if !open.is_empty() {
            out.push('\n');
            out.push_str(open);
        }
        for s in inside {
            write(&mut out, s);
        }
        if !close.is_empty() {
            out.push('\n');
            out.push_str(close);
        }
    }
    out
}
