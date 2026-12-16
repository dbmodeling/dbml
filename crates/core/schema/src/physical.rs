//! Projeção física: o que um [`Schema`] representa dentro de um banco de dados.
//!
//! Diff de migração, drift e avisos destrutivos comparam só projeções físicas. Sem ela, mudar uma
//! nota ou uma cor contaria como mudança de banco.

use std::collections::BTreeMap;

use crate::{
    Column, EnumDef, EnumValue, IndexColumn, IndexDef, Nullability, Ref, RefAction, RefKind,
    Schema, Table, naming,
};

/// Projeta `schema` para o que existe no banco.
///
/// Remove nota, cor, alias, propriedades customizadas, origem de partial, records, grupos, deps e
/// relações N:N (que não viram FK). Deixa equivalências numa forma só:
/// - PK, simples ou composta, vira um índice `[pk]`, e as colunas dela são `not null`;
/// - coluna `[unique]` vira um índice único;
/// - índices e FKs recebem o nome efetivo (ver [`naming`]);
/// - refs vão sempre do filho para o pai, e `no action` é a ausência de ação.
#[must_use]
pub fn physical(schema: &Schema) -> Schema {
    Schema {
        tables: schema.tables.iter().map(physical_table).collect(),
        refs: schema
            .refs
            .iter()
            .filter(|r| r.kind != RefKind::ManyToMany)
            .map(physical_ref)
            .collect(),
        enums: schema.enums.iter().map(physical_enum).collect(),
        ..Schema::default()
    }
}

fn physical_enum(e: &EnumDef) -> EnumDef {
    EnumDef {
        schema: named(e.schema.as_deref()),
        name: e.name.clone(),
        values: e
            .values
            .iter()
            .map(|v| EnumValue {
                name: v.name.clone(),
                note: None,
            })
            .collect(),
    }
}

fn named(s: Option<&str>) -> Option<String> {
    s.filter(|s| !s.is_empty()).map(str::to_owned)
}

fn trimmed(s: Option<&str>) -> Option<String> {
    s.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Colunas da PK: a do índice `[pk]`, que define a ordem, ou as colunas marcadas `[pk]`.
fn primary_key(table: &Table) -> Option<IndexDef> {
    if let Some(ix) = table.indexes.iter().find(|ix| ix.pk) {
        return Some(IndexDef {
            columns: ix.columns.clone(),
            pk: true,
            name: trimmed(ix.name.as_deref()),
            ..IndexDef::default()
        });
    }
    let columns: Vec<IndexColumn> = table
        .columns
        .iter()
        .filter(|c| c.pk)
        .map(|c| IndexColumn::Column(c.name.clone()))
        .collect();
    (!columns.is_empty()).then(|| IndexDef {
        columns,
        pk: true,
        ..IndexDef::default()
    })
}

fn physical_table(table: &Table) -> Table {
    let pk = primary_key(table);
    let in_pk = |name: &str| pk.as_ref().is_some_and(|ix| ix.references_column(name));
    let columns: Vec<Column> = table
        .columns
        .iter()
        .map(|c| physical_column(c, in_pk(&c.name)))
        .collect();

    let mut indexes: Vec<IndexDef> = pk.iter().cloned().collect();
    indexes.extend(table.indexes.iter().filter(|ix| !ix.pk).map(|ix| IndexDef {
        name: trimmed(ix.name.as_deref()),
        ..ix.clone()
    }));
    for c in table.columns.iter().filter(|c| c.unique) {
        let only_this = |ix: &IndexDef| {
            (ix.unique || ix.pk)
                && matches!(ix.columns.as_slice(), [IndexColumn::Column(n)] if *n == c.name)
        };
        if !indexes.iter().any(only_this) {
            indexes.push(IndexDef {
                columns: vec![IndexColumn::Column(c.name.clone())],
                unique: true,
                name: Some(naming::unique_name(&table.name, &c.name)),
                ..IndexDef::default()
            });
        }
    }

    let mut out = Table {
        name: table.name.clone(),
        schema: named(table.schema.as_deref()),
        columns,
        indexes,
        ..Table::default()
    };
    // O nome da PK fica como declarado: o padrão depende do dialeto.
    let names = naming::index_names(&out);
    for (ix, name) in out.indexes.iter_mut().zip(names) {
        if !ix.pk {
            ix.name = Some(name);
        }
    }
    out
}

fn physical_column(c: &Column, in_pk: bool) -> Column {
    let not_null = c.not_null || c.nullability == Nullability::NotNull || in_pk;
    Column {
        name: c.name.clone(),
        ty: c.ty.trim().to_owned(),
        not_null,
        nullability: if not_null {
            Nullability::NotNull
        } else {
            Nullability::Unspecified
        },
        default_value: trimmed(c.default_value.as_deref())
            .filter(|d| !d.eq_ignore_ascii_case("null")),
        increment: c.increment,
        check: trimmed(c.check.as_deref()),
        pk: false,
        fk: false,
        unique: false,
        note: None,
        origin: None,
        properties: BTreeMap::new(),
    }
}

fn physical_ref(r: &Ref) -> Ref {
    let (child, parent) = r.child_parent();
    let action = |a: Option<RefAction>| a.filter(|a| *a != RefAction::NoAction);
    Ref {
        name: Some(naming::foreign_key_name(r)),
        from: child.clone(),
        to: parent.clone(),
        kind: RefKind::ManyToOne,
        from_optional: r.from_optional,
        to_optional: r.to_optional,
        on_delete: action(r.on_delete),
        on_update: action(r.on_update),
        properties: BTreeMap::new(),
    }
}
