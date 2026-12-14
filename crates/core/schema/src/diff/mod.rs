//! Diff estrutural puro entre dois [`Schema`] (base vs. head).
//!
//! O casamento é feito estritamente por nome/identidade, sem heurística de rename:
//! renomear uma tabela, coluna, enum ou índice aparece como `Removed` + `Added`.
//! A saída é determinística: itens da base na ordem original, depois itens só do head
//! na ordem original.

use serde::{Deserialize, Serialize};

use crate::{
    Column, Endpoint, EnumDef, EnumValue, IndexColumn, IndexDef, Ref, RefKind, Schema, Table,
};

mod destructive;

pub use destructive::{DestructiveChange, DestructiveKind, destructive_changes};

/// Mudança em um item identificado por chave (coluna, índice, valor de enum, ref).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Change<T> {
    /// Item existe apenas no head.
    Added(T),
    /// Item existe apenas na base.
    Removed(T),
    /// Item existe nos dois lados, mas com conteúdo diferente.
    Modified {
        /// Versão na base.
        before: T,
        /// Versão no head.
        after: T,
    },
}

/// Propriedades de nível de tabela (fora colunas e índices).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TableProps {
    /// Cor do cabeçalho (`[headercolor: #hex]`).
    pub color: Option<String>,
    /// Alias DBML (`Table users as u`).
    pub alias: Option<String>,
    /// Nota da tabela.
    pub note: Option<String>,
}

impl TableProps {
    fn of(table: &Table) -> Self {
        Self {
            color: table.color.clone(),
            alias: table.alias.clone(),
            note: table.note.clone(),
        }
    }
}

/// Alteração de propriedades de nível de tabela.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TablePropsChange {
    /// Propriedades na base.
    pub before: TableProps,
    /// Propriedades no head.
    pub after: TableProps,
}

/// Detalhe de uma tabela presente nos dois lados e alterada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableModified {
    /// Qualificador de schema da tabela.
    pub schema: Option<String>,
    /// Nome da tabela.
    pub name: String,
    /// Mudança de cor/alias/nota, quando houver.
    pub props: Option<TablePropsChange>,
    /// Mudanças de colunas (casadas por nome).
    pub columns: Vec<Change<Column>>,
    /// Mudanças de índices (casados por nome, ou pela lista de colunas quando sem nome).
    pub indexes: Vec<Change<IndexDef>>,
}

/// Mudança em uma tabela (casada por `schema` + `name`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum TableChange {
    /// Tabela existe apenas no head.
    Added(Table),
    /// Tabela existe apenas na base.
    Removed(Table),
    /// Tabela existe nos dois lados com diferenças internas.
    Modified(TableModified),
}

/// Detalhe de um enum presente nos dois lados e alterado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnumModified {
    /// Qualificador de schema do enum.
    pub schema: Option<String>,
    /// Nome do enum.
    pub name: String,
    /// Mudanças de valores (casados por nome).
    pub values: Vec<Change<EnumValue>>,
}

/// Mudança em um enum (casado por `schema` + `name`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum EnumChange {
    /// Enum existe apenas no head.
    Added(EnumDef),
    /// Enum existe apenas na base.
    Removed(EnumDef),
    /// Enum existe nos dois lados com valores diferentes.
    Modified(EnumModified),
}

/// Contagem agregada de mudanças atômicas de um [`SchemaDiff`].
///
/// Cada tabela/coluna/índice/enum/valor/ref adicionado, removido ou modificado conta uma vez.
/// Uma tabela `Modified` só conta como modificada se suas próprias propriedades
/// (cor/alias/nota) mudaram; as mudanças de colunas e índices são contadas à parte.
/// O mesmo vale para enums `Modified`, que apenas agrupam mudanças de valores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DiffSummary {
    /// Itens adicionados.
    pub added: usize,
    /// Itens removidos.
    pub removed: usize,
    /// Itens modificados.
    pub modified: usize,
}

impl DiffSummary {
    /// Total de mudanças.
    #[must_use]
    pub const fn total(&self) -> usize {
        self.added + self.removed + self.modified
    }

    fn count<T>(&mut self, changes: &[Change<T>]) {
        for change in changes {
            match change {
                Change::Added(_) => self.added += 1,
                Change::Removed(_) => self.removed += 1,
                Change::Modified { .. } => self.modified += 1,
            }
        }
    }
}

/// Dados de exemplo (`Records`) alterados numa tabela presente nos dois lados.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordsChange {
    /// Qualificador de schema da tabela.
    pub schema: Option<String>,
    /// Nome da tabela.
    pub name: String,
    /// Linhas na base (`0` sem bloco `Records`).
    pub before_rows: usize,
    /// Linhas no head (`0` sem bloco `Records`).
    pub after_rows: usize,
}

/// Diferença estrutural entre dois [`Schema`].
///
/// Cobre tabelas (com colunas e índices aninhados), enums (com valores) e refs.
/// [`Self::records`] é informativo: dados não são estrutura e não entram em
/// [`Self::is_empty`] nem em [`Self::summary`].
/// Grupos e nota do projeto ficam fora desta fatia.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SchemaDiff {
    /// Mudanças de tabelas.
    pub tables: Vec<TableChange>,
    /// Mudanças de enums.
    pub enums: Vec<EnumChange>,
    /// Mudanças de refs (casadas pelos endpoints `from` e `to`).
    pub refs: Vec<Change<Ref>>,
    /// Tabelas com dados de exemplo alterados.
    #[serde(default)]
    pub records: Vec<RecordsChange>,
}

impl SchemaDiff {
    /// `true` quando os dois schemas são estruturalmente equivalentes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tables.is_empty() && self.enums.is_empty() && self.refs.is_empty()
    }

    /// O mesmo diff no sentido contrário, de head para base.
    #[must_use]
    pub fn inverted(self) -> Self {
        fn flip<T>(changes: Vec<Change<T>>) -> Vec<Change<T>> {
            changes
                .into_iter()
                .map(|c| match c {
                    Change::Added(v) => Change::Removed(v),
                    Change::Removed(v) => Change::Added(v),
                    Change::Modified { before, after } => Change::Modified {
                        before: after,
                        after: before,
                    },
                })
                .collect()
        }
        Self {
            tables: self
                .tables
                .into_iter()
                .map(|t| match t {
                    TableChange::Added(t) => TableChange::Removed(t),
                    TableChange::Removed(t) => TableChange::Added(t),
                    TableChange::Modified(m) => TableChange::Modified(TableModified {
                        props: m.props.map(|p| TablePropsChange {
                            before: p.after,
                            after: p.before,
                        }),
                        columns: flip(m.columns),
                        indexes: flip(m.indexes),
                        ..m
                    }),
                })
                .collect(),
            enums: self
                .enums
                .into_iter()
                .map(|e| match e {
                    EnumChange::Added(e) => EnumChange::Removed(e),
                    EnumChange::Removed(e) => EnumChange::Added(e),
                    EnumChange::Modified(m) => EnumChange::Modified(EnumModified {
                        values: flip(m.values),
                        ..m
                    }),
                })
                .collect(),
            refs: flip(self.refs),
            records: self
                .records
                .into_iter()
                .map(|r| RecordsChange {
                    before_rows: r.after_rows,
                    after_rows: r.before_rows,
                    ..r
                })
                .collect(),
        }
    }

    /// Conta mudanças atômicas (ver [`DiffSummary`]).
    #[must_use]
    pub fn summary(&self) -> DiffSummary {
        let mut s = DiffSummary::default();
        for t in &self.tables {
            match t {
                TableChange::Added(_) => s.added += 1,
                TableChange::Removed(_) => s.removed += 1,
                TableChange::Modified(m) => {
                    if m.props.is_some() {
                        s.modified += 1;
                    }
                    s.count(&m.columns);
                    s.count(&m.indexes);
                }
            }
        }
        for e in &self.enums {
            match e {
                EnumChange::Added(_) => s.added += 1,
                EnumChange::Removed(_) => s.removed += 1,
                EnumChange::Modified(m) => s.count(&m.values),
            }
        }
        s.count(&self.refs);
        s
    }
}

/// Resultado do pareamento por chave entre base e head.
enum Pair<'a, T> {
    Both(&'a T, &'a T),
    BaseOnly(&'a T),
    HeadOnly(&'a T),
}

/// Pareia itens por chave. Ordem: itens da base (casados ou removidos), depois os só do head.
/// Chaves duplicadas casam em ordem de aparição (1º com 1º, 2º com 2º).
fn pair_by_key<'a, T, K: Eq>(
    base: &'a [T],
    head: &'a [T],
    key: impl Fn(&T) -> K,
) -> Vec<Pair<'a, T>> {
    let base_keys: Vec<K> = base.iter().map(&key).collect();
    let head_keys: Vec<K> = head.iter().map(&key).collect();
    let mut head_used = vec![false; head.len()];
    let mut out = Vec::with_capacity(base.len().max(head.len()));

    for (b, bk) in base.iter().zip(&base_keys) {
        let found = head_keys
            .iter()
            .enumerate()
            .find(|(i, hk)| !head_used[*i] && *hk == bk);
        match found {
            Some((i, _)) => {
                head_used[i] = true;
                if let Some(h) = head.get(i) {
                    out.push(Pair::Both(b, h));
                }
            }
            None => out.push(Pair::BaseOnly(b)),
        }
    }
    for (h, used) in head.iter().zip(&head_used) {
        if !used {
            out.push(Pair::HeadOnly(h));
        }
    }
    out
}

fn diff_items<T: Clone, K: Eq>(
    base: &[T],
    head: &[T],
    key: impl Fn(&T) -> K,
    differs: impl Fn(&T, &T) -> bool,
) -> Vec<Change<T>> {
    pair_by_key(base, head, key)
        .into_iter()
        .filter_map(|pair| match pair {
            Pair::BaseOnly(b) => Some(Change::Removed(b.clone())),
            Pair::HeadOnly(h) => Some(Change::Added(h.clone())),
            Pair::Both(b, h) if differs(b, h) => Some(Change::Modified {
                before: b.clone(),
                after: h.clone(),
            }),
            Pair::Both(..) => None,
        })
        .collect()
}

/// `fk` é projeção derivada das refs (já reportadas em `refs`); `origin` (`TablePartial`) e
/// `properties` (Custom Properties) não alteram a estrutura física do banco (D7).
fn column_differs(base: &Column, head: &Column) -> bool {
    let mut normalized = base.clone();
    normalized.fk = head.fk;
    normalized.origin.clone_from(&head.origin);
    normalized.properties.clone_from(&head.properties);
    normalized != *head
}

/// Identidade de índice: a PK é única na tabela; os demais usam o nome explícito (não vazio) ou, na
/// falta, a lista de colunas/expressões.
fn index_key(index: &IndexDef) -> String {
    if index.pk {
        return "pk".to_owned();
    }
    if let Some(name) = index
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
    {
        return format!("name:{name}");
    }
    let cols: Vec<String> = index.columns.iter().map(IndexColumn::as_dbml_str).collect();
    format!("cols:{}", cols.join(","))
}

type EndpointKey = (Option<String>, String, Vec<String>);

fn endpoint_key(e: &Endpoint) -> EndpointKey {
    (
        e.schema.clone(),
        e.table.clone(),
        e.cols().into_iter().map(str::to_owned).collect(),
    )
}

/// Identidade de ref: `(filho, pai)`, para que `users.id < posts.user_id` e
/// `posts.user_id > users.id` sejam a mesma. N:N não tem filho, então a ordem não importa.
fn ref_key(r: &Ref) -> (EndpointKey, EndpointKey) {
    let (child, parent) = r.child_parent();
    let (a, b) = (endpoint_key(child), endpoint_key(parent));
    if r.kind == RefKind::ManyToMany && b < a {
        (b, a)
    } else {
        (a, b)
    }
}

/// `<` e `>` são a mesma cardinalidade vista de lados opostos.
fn cardinality(kind: RefKind) -> RefKind {
    if kind == RefKind::OneToMany {
        RefKind::ManyToOne
    } else {
        kind
    }
}

/// Endpoints já fazem parte da chave (comparados por `cols()`, imune à forma legada de
/// `Endpoint`); só nome, cardinalidade e ações referenciais contam como modificação.
fn ref_differs(base: &Ref, head: &Ref) -> bool {
    base.name != head.name
        || cardinality(base.kind) != cardinality(head.kind)
        || base.on_delete != head.on_delete
        || base.on_update != head.on_update
}

fn diff_table(base: &Table, head: &Table) -> Option<TableModified> {
    let before = TableProps::of(base);
    let after = TableProps::of(head);
    let props = (before != after).then_some(TablePropsChange { before, after });
    let columns = diff_items(
        &base.columns,
        &head.columns,
        |c| c.name.clone(),
        column_differs,
    );
    let indexes = diff_items(&base.indexes, &head.indexes, index_key, |a, b| a != b);
    if props.is_none() && columns.is_empty() && indexes.is_empty() {
        return None;
    }
    Some(TableModified {
        schema: head.schema.clone(),
        name: head.name.clone(),
        props,
        columns,
        indexes,
    })
}

fn diff_enum(base: &EnumDef, head: &EnumDef) -> Option<EnumModified> {
    let values = diff_items(
        &base.values,
        &head.values,
        |v| v.name.clone(),
        |a, b| a != b,
    );
    if values.is_empty() {
        return None;
    }
    Some(EnumModified {
        schema: head.schema.clone(),
        name: head.name.clone(),
        values,
    })
}

/// Calcula o diff estrutural de `base` para `head`.
///
/// Casamento estritamente por nome: tabelas e enums por `(schema, name)`, colunas e valores
/// de enum por nome, índices por nome (ou colunas, se anônimos) e refs pelos endpoints.
/// Não há detecção de rename (vira `Removed` + `Added`).
#[must_use]
pub fn diff_schemas(base: &Schema, head: &Schema) -> SchemaDiff {
    let tables = pair_by_key(&base.tables, &head.tables, |t| {
        (t.schema.clone(), t.name.clone())
    })
    .into_iter()
    .filter_map(|pair| match pair {
        Pair::BaseOnly(b) => Some(TableChange::Removed(b.clone())),
        Pair::HeadOnly(h) => Some(TableChange::Added(h.clone())),
        Pair::Both(b, h) => diff_table(b, h).map(TableChange::Modified),
    })
    .collect();

    let enums = pair_by_key(&base.enums, &head.enums, |e| {
        (e.schema.clone(), e.name.clone())
    })
    .into_iter()
    .filter_map(|pair| match pair {
        Pair::BaseOnly(b) => Some(EnumChange::Removed(b.clone())),
        Pair::HeadOnly(h) => Some(EnumChange::Added(h.clone())),
        Pair::Both(b, h) => diff_enum(b, h).map(EnumChange::Modified),
    })
    .collect();

    let refs = diff_items(&base.refs, &head.refs, ref_key, ref_differs);

    let records = pair_by_key(&base.tables, &head.tables, |t| {
        (t.schema.clone(), t.name.clone())
    })
    .into_iter()
    .filter_map(|pair| match pair {
        Pair::Both(b, h) if b.records != h.records => Some(RecordsChange {
            schema: h.schema.clone(),
            name: h.name.clone(),
            before_rows: b.record_count,
            after_rows: h.record_count,
        }),
        _ => None,
    })
    .collect();

    SchemaDiff {
        tables,
        enums,
        refs,
        records,
    }
}

#[cfg(test)]
mod tests;
