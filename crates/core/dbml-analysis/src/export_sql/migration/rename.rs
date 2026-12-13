//! Renomeações declaradas pelo usuário. Sem dica, um nome que muda é remoção mais criação.

use std::fmt;
use std::str::FromStr;

use schema::{IndexColumn, Schema, Table};
use serde::{Deserialize, Serialize};

use super::MigrationError;

/// "Isto foi renomeado": `tabela=tabela_nova` ou `tabela.coluna=tabela.coluna_nova`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenameHint {
    /// Nome no schema base.
    pub from: String,
    /// Nome no schema head.
    pub to: String,
}

impl RenameHint {
    /// A mesma renomeação, de volta.
    #[must_use]
    pub fn inverted(&self) -> Self {
        Self {
            from: self.to.clone(),
            to: self.from.clone(),
        }
    }
}

impl fmt::Display for RenameHint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}={}", self.from, self.to)
    }
}

impl FromStr for RenameHint {
    type Err = MigrationError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.split_once('=').map(|(a, b)| (a.trim(), b.trim())) {
            Some((from, to)) if !from.is_empty() && !to.is_empty() => Ok(Self {
                from: from.to_owned(),
                to: to.to_owned(),
            }),
            _ => Err(MigrationError::Rename(format!(
                "`{s}`: expected `old=new` (`table=table` or `table.column=table.column`)"
            ))),
        }
    }
}

/// Uma renomeação resolvida contra os dois schemas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Rename {
    Table {
        schema: Option<String>,
        from: String,
        to: String,
    },
    Column {
        schema: Option<String>,
        /// Nome da tabela no head: as tabelas são renomeadas antes das colunas.
        table: String,
        from: String,
        to: String,
    },
}

fn find_table<'a>(schema: &'a Schema, qualified: &str) -> Option<&'a Table> {
    schema
        .tables
        .iter()
        .find(|t| t.qualified_name() == qualified)
}

fn find_column<'a>(schema: &'a Schema, path: &str) -> Option<(&'a Table, &'a str)> {
    schema.tables.iter().find_map(|t| {
        let rest = path.strip_prefix(&t.qualified_name())?.strip_prefix('.')?;
        let column = t.columns.iter().find(|c| c.name == rest)?;
        Some((t, column.name.as_str()))
    })
}

/// Aplica as dicas a `base`, que passa a usar os nomes de `head`, e devolve as renomeações a
/// emitir: tabelas primeiro, colunas depois.
pub(super) fn apply(
    base: &mut Schema,
    head: &Schema,
    hints: &[RenameHint],
) -> Result<Vec<Rename>, MigrationError> {
    let fail =
        |hint: &RenameHint, why: &str| Err(MigrationError::Rename(format!("`{hint}`: {why}")));
    let original = base.clone();
    let mut tables = Vec::new();
    let mut columns = Vec::new();

    for hint in hints {
        if let Some(old) = find_table(&original, &hint.from) {
            let Some(new) = find_table(head, &hint.to) else {
                return fail(hint, "the new table does not exist in the target schema");
            };
            if old.schema != new.schema {
                return fail(hint, "moving a table to another schema is not supported");
            }
            if find_table(&original, &hint.to).is_some() {
                return fail(hint, "the new name already exists in the base schema");
            }
            if find_table(head, &hint.from).is_some() {
                return fail(hint, "the old table still exists in the target schema");
            }
            tables.push(Rename::Table {
                schema: old.schema.clone(),
                from: old.name.clone(),
                to: new.name.clone(),
            });
        } else if find_column(&original, &hint.from).is_none() {
            return fail(hint, "the old name does not exist in the base schema");
        }
    }
    for r in &tables {
        rename_table(base, r);
    }

    for hint in hints {
        if find_table(&original, &hint.from).is_some() {
            continue;
        }
        let Some((old_table, old)) = find_column(&original, &hint.from) else {
            continue;
        };
        let Some((new_table, new)) = find_column(head, &hint.to) else {
            return fail(hint, "the new column does not exist in the target schema");
        };
        let renamed_to = tables.iter().find_map(|r| match r {
            Rename::Table { schema, from, to }
                if *schema == old_table.schema && *from == old_table.name =>
            {
                Some(to.as_str())
            }
            _ => None,
        });
        if old_table.schema != new_table.schema
            || renamed_to.unwrap_or(&old_table.name) != new_table.name
        {
            return fail(hint, "a column cannot move to another table");
        }
        if old_table.columns.iter().any(|c| c.name == new) {
            return fail(hint, "the new name already exists in the base table");
        }
        if new_table.columns.iter().any(|c| c.name == old) {
            return fail(hint, "the old column still exists in the target table");
        }
        let rename = Rename::Column {
            schema: new_table.schema.clone(),
            table: new_table.name.clone(),
            from: old.to_owned(),
            to: new.to_owned(),
        };
        rename_column(base, &rename);
        columns.push(rename);
    }
    tables.extend(columns);
    Ok(tables)
}

fn rename_table(base: &mut Schema, rename: &Rename) {
    let Rename::Table { schema, from, to } = rename else {
        return;
    };
    for t in &mut base.tables {
        if t.schema == *schema && t.name == *from {
            t.name.clone_from(to);
        }
    }
    for e in base.refs.iter_mut().flat_map(|r| [&mut r.from, &mut r.to]) {
        if e.schema == *schema && e.table == *from {
            e.table.clone_from(to);
        }
    }
}

fn rename_column(base: &mut Schema, rename: &Rename) {
    let Rename::Column {
        schema,
        table,
        from,
        to,
    } = rename
    else {
        return;
    };
    for t in &mut base.tables {
        if t.schema != *schema || t.name != *table {
            continue;
        }
        for c in t.columns.iter_mut().filter(|c| c.name == *from) {
            c.name.clone_from(to);
        }
        for col in t.indexes.iter_mut().flat_map(|ix| &mut ix.columns) {
            if let IndexColumn::Column(name) = col
                && name == from
            {
                name.clone_from(to);
            }
        }
    }
    for e in base.refs.iter_mut().flat_map(|r| [&mut r.from, &mut r.to]) {
        if e.schema == *schema && e.table == *table {
            if e.column == *from {
                e.column.clone_from(to);
            }
            for c in e.columns.iter_mut().filter(|c| *c == from) {
                c.clone_from(to);
            }
        }
    }
}
