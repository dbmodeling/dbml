//! Formatação dos detalhes do diff (rótulos, chaves de relação e geometria dos cartões fantasma).
//! Textos só com símbolos e palavras-chave DBML, iguais em qualquer idioma.

use schema::{Column, IndexColumn, IndexDef, Ref, RefAction, RefKind, Table, TablePropsChange};

use super::DiffView;

/// Placeholder de valor ausente nos detalhes (`∅`).
const EMPTY_VALUE: &str = "∅";

fn show(value: Option<&str>) -> &str {
    value.filter(|v| !v.is_empty()).unwrap_or(EMPTY_VALUE)
}

fn show_action(value: Option<RefAction>) -> &'static str {
    value.map_or(EMPTY_VALUE, RefAction::as_dbml_str)
}

/// Rótulo de cardinalidade (`N:1`, `1:N`, `1:1`, `N:N`).
pub const fn ref_kind_label(kind: RefKind) -> &'static str {
    match kind {
        RefKind::ManyToOne => "N:1",
        RefKind::OneToMany => "1:N",
        RefKind::OneToOne => "1:1",
        RefKind::ManyToMany => "N:N",
    }
}

/// Chave estável de uma relação (endpoints qualificados + colunas), igual nos dois lados do diff.
pub fn ref_key(r: &Ref) -> String {
    format!(
        "{}.({})>{}.({})",
        r.from.qualified_table(),
        r.from.cols().join(","),
        r.to.qualified_table(),
        r.to.cols().join(",")
    )
}

/// `a.x → b.y` (identificadores técnicos).
pub fn ref_label(r: &Ref) -> String {
    format!(
        "{}.{} → {}.{}",
        r.from.qualified_table(),
        r.from.primary_column(),
        r.to.qualified_table(),
        r.to.primary_column()
    )
}

/// Nome do índice, ou a lista de colunas entre parênteses quando anônimo.
pub fn index_label(ix: &IndexDef) -> String {
    if let Some(name) = ix.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        return name.to_owned();
    }
    let cols: Vec<String> = ix.columns.iter().map(IndexColumn::as_dbml_str).collect();
    format!("({})", cols.join(", "))
}

/// `int → bigint, +not null, −unique, default 1 → 2, note` (vocabulário DBML; `fk` fica de fora,
/// pois é derivado das relações).
pub fn column_change_detail(before: &Column, after: &Column) -> String {
    let mut parts: Vec<String> = Vec::new();
    if before.ty != after.ty {
        parts.push(format!(
            "{} → {}",
            show(Some(&before.ty)),
            show(Some(&after.ty))
        ));
    }
    for (word, b, a) in [
        ("pk", before.pk, after.pk),
        ("not null", before.not_null, after.not_null),
        ("unique", before.unique, after.unique),
    ] {
        if b != a {
            let sign = if a { "+" } else { "−" };
            parts.push(format!("{sign}{word}"));
        }
    }
    if before.default_value != after.default_value {
        parts.push(format!(
            "default {} → {}",
            show(before.default_value.as_deref()),
            show(after.default_value.as_deref())
        ));
    }
    if before.check != after.check {
        parts.push(format!(
            "check {} → {}",
            show(before.check.as_deref()),
            show(after.check.as_deref())
        ));
    }
    if before.note != after.note {
        parts.push("note".to_owned());
    }
    parts.join(", ")
}

pub(super) fn table_props_detail(change: &TablePropsChange) -> String {
    let (b, a) = (&change.before, &change.after);
    let mut parts: Vec<String> = Vec::new();
    if b.color != a.color {
        parts.push(format!(
            "color {} → {}",
            show(b.color.as_deref()),
            show(a.color.as_deref())
        ));
    }
    if b.alias != a.alias {
        parts.push(format!(
            "alias {} → {}",
            show(b.alias.as_deref()),
            show(a.alias.as_deref())
        ));
    }
    if b.note != a.note {
        parts.push("note".to_owned());
    }
    parts.join(", ")
}

pub(super) fn ref_detail(before: &Ref, after: &Ref) -> String {
    let mut parts: Vec<String> = Vec::new();
    if before.kind != after.kind {
        parts.push(format!(
            "{} → {}",
            ref_kind_label(before.kind),
            ref_kind_label(after.kind)
        ));
    }
    if before.on_delete != after.on_delete {
        parts.push(format!(
            "on delete {} → {}",
            show_action(before.on_delete),
            show_action(after.on_delete)
        ));
    }
    if before.on_update != after.on_update {
        parts.push(format!(
            "on update {} → {}",
            show_action(before.on_update),
            show_action(after.on_update)
        ));
    }
    parts.join(", ")
}

/// Posiciona os cartões fantasma (`(largura, altura)` por slot, na ordem) sem sobrepor
/// `occupied`: fileiras abaixo do diagrama, alinhadas à esquerda do conteúdo existente, com no
/// máximo `row_max_w` de largura. Retorna a posição de cada slot na mesma ordem.
pub fn place_ghosts(
    occupied: &[layout::Rect],
    slots: &[(f32, f32)],
    gap: f32,
    row_max_w: f32,
) -> Vec<(f32, f32)> {
    let left = occupied.iter().map(|r| r.x).reduce(f32::min).unwrap_or(0.);
    let bottom = occupied.iter().map(|r| r.y + r.h).reduce(f32::max);
    let (mut x, mut y) = (left, bottom.map_or(0., |b| b + 2. * gap));
    let mut row_h: f32 = 0.;
    let mut out = Vec::with_capacity(slots.len());
    for &(w, h) in slots {
        if x > left && x + w > left + row_max_w {
            x = left;
            y += row_h + gap;
            row_h = 0.;
        }
        out.push((x, y));
        x += w + gap;
        row_h = row_h.max(h);
    }
    out
}

/// Índice de linha da coluna no cartão desenhado: colunas do head primeiro, depois as removidas
/// (fantasma) e, para tabelas removidas, as colunas da base. `None` se a coluna não existe.
pub fn column_row(qname: &str, column: &str, head: &[Table], view: &DiffView) -> Option<usize> {
    if let Some(t) = head.iter().find(|t| t.qualified_name() == qname) {
        if let Some(i) = t.columns.iter().position(|c| c.name == column) {
            return Some(i);
        }
        let ghost = view.tables.get(qname)?;
        let g = ghost.ghost_columns.iter().position(|c| c.name == column)?;
        return Some(t.columns.len() + g);
    }
    view.removed_tables
        .iter()
        .find(|t| t.qualified_name() == qname)?
        .columns
        .iter()
        .position(|c| c.name == column)
}

/// Quantas linhas o cartão da tabela do head tem no modo Comparar (colunas + fantasmas).
pub fn diff_row_count(t: &Table, view: &DiffView) -> usize {
    t.columns.len()
        + view
            .tables
            .get(&t.qualified_name())
            .map_or(0, |d| d.ghost_columns.len())
}
