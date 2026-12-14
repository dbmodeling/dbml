//! Edição básica no canvas: seleção total, setas, alinhar/distribuir, posição das cópias e nível
//! de detalhe dos cartões.

use std::collections::HashMap;

use gpui_kit::*;
use layout::{Arrange, CARD_W, HEADER_H, Pos, ROW_H, Rect, card_h};
use schema::{ColumnSlot, DetailLevel, DetailLevels, Schema};

use super::{CtxOn, Diagram, DiagramEvent};
use crate::constants::{ALIGN_MIN, CARD_ROWS_TOP_PAD, KEYBOARD_MENU_OFFSET_PX};

type Positions = HashMap<String, (f32, f32)>;

/// Distância do topo do cartão até a âncora de uma coluna; coluna escondida ancora no cabeçalho.
pub(super) fn slot_offset_y(slot: ColumnSlot) -> f32 {
    match slot {
        ColumnSlot::Row(i) => HEADER_H + CARD_ROWS_TOP_PAD + ROW_H * (i as f32 + 0.5),
        ColumnSlot::Hidden => HEADER_H / 2.,
    }
}

impl Diagram {
    // ---- nível de detalhe ----

    /// Esquema como é desenhado: as colunas que o nível de detalhe esconde ficam em
    /// `hidden_columns`. O modo Comparar mostra tudo.
    pub fn drawn_schema(&self) -> &Schema {
        match &self.detail_view {
            Some(view) if self.diff.is_none() => view,
            _ => &self.schema,
        }
    }

    /// Refaz a visão desenhada depois de trocar o esquema ou os níveis (nunca por quadro) e
    /// invalida as rotas.
    pub(super) fn refresh_detail_view(&mut self) {
        self.detail_view = self
            .schema
            .tables
            .iter()
            .any(|t| self.detail.contains_key(&t.qualified_name()))
            .then(|| self.schema.with_detail(&self.detail));
        self.schema_rev += 1;
    }

    pub fn detail(&self) -> &DetailLevels {
        &self.detail
    }

    pub fn set_detail(&mut self, mut detail: DetailLevels) {
        detail.retain(|_, level| *level != DetailLevel::Full);
        if detail != self.detail {
            self.detail = detail;
            self.refresh_detail_view();
        }
    }

    /// Passa a seleção (ou todas as tabelas) para o nível seguinte ao da primeira afetada.
    /// Devolve `false` se nada mudou.
    pub fn cycle_detail(&mut self, all: bool) -> bool {
        if self.diff.is_some() {
            return false;
        }
        let names = if all {
            self.schema
                .tables
                .iter()
                .map(schema::Table::qualified_name)
                .collect()
        } else {
            self.selection()
        };
        let Some(first) = names.first() else {
            return false;
        };
        let next = self.detail.get(first).copied().unwrap_or_default().next();
        let mut detail = self.detail.clone();
        detail.extend(names.into_iter().map(|n| (n, next)));
        self.set_detail(detail);
        true
    }

    /// Retângulo de cada tabela (nome qualificado, altura desenhada) em coordenadas de mundo.
    pub(super) fn table_rects(&self) -> Vec<(String, Rect)> {
        self.drawn_schema()
            .tables
            .iter()
            .filter_map(|t| {
                let name = t.qualified_name();
                let &(x, y) = self.pos.get(&name)?;
                let h = card_h(t.columns.len());
                Some((name, Rect { x, y, w: CARD_W, h }))
            })
            .collect()
    }

    // ---- seleção e posições ----

    /// Seleciona todas as tabelas, mantendo a principal atual.
    pub fn select_all_tables(&mut self) {
        if self.diff.is_some() {
            return;
        }
        let mut names: Vec<String> = self
            .schema
            .tables
            .iter()
            .map(schema::Table::qualified_name)
            .collect();
        if let Some(i) = names.iter().position(|n| Some(n) == self.selected.as_ref()) {
            names.swap(0, i);
        }
        self.select_tables(names);
    }

    fn select_tables(&mut self, names: Vec<String>) {
        let mut names = names.into_iter();
        self.selected = names.next();
        self.multi = names.collect();
        self.selected_enum = None;
        self.selected_ref = None;
    }

    /// Conclui já a animação de auto-layout, para editar as posições finais.
    fn settle_layout(&mut self) {
        if let Some(motion) = self.layout_motion.take() {
            self.pos = motion.to;
        }
    }

    /// Aplica `edit` às posições se o layout puder mudar; devolve as de antes quando algo mudou.
    fn edit_positions(&mut self, edit: impl FnOnce(&mut Self)) -> Option<Positions> {
        if self.layout_locked() || self.diff.is_some() || self.drag.is_some() {
            return None;
        }
        self.settle_layout();
        let before = self.pos.clone();
        edit(self);
        (before != self.pos).then_some(before)
    }

    /// Move as tabelas selecionadas; devolve as posições anteriores (um passo de desfazer).
    pub(super) fn nudge_selection(&mut self, dx: f32, dy: f32) -> Option<Positions> {
        let names = self.selection();
        self.edit_positions(|d| {
            for name in &names {
                if let Some(p) = d.pos.get_mut(name) {
                    p.0 += dx;
                    p.1 += dy;
                }
            }
        })
    }

    /// Alinha ou distribui a seleção como um passo de desfazer. `false` = seleção pequena demais.
    pub fn arrange_selection(&mut self, how: Arrange, cx: &mut Context<Self>) -> bool {
        self.settle_layout();
        let cards: Vec<(String, Rect)> = self
            .table_rects()
            .into_iter()
            .filter(|(name, _)| self.is_selected(name))
            .collect();
        if cards.len() < arrange_min(how) {
            return false;
        }
        let rects: Vec<Rect> = cards.iter().map(|(_, r)| *r).collect();
        let before = self.edit_positions(|d| {
            for ((name, _), p) in cards.into_iter().zip(layout::arrange(&rects, how)) {
                d.pos.insert(name, (p.x, p.y));
            }
        });
        if let Some(before) = before {
            cx.emit(DiagramEvent::PositionsChanged {
                before,
                same_step: false,
            });
            cx.notify();
        }
        true
    }

    /// Posiciona e seleciona as tabelas coladas ou duplicadas. `created` traz (origem, nova) e
    /// `before`, as posições de antes da edição: a cópia de uma tabela do documento fica deslocada
    /// da origem; as demais usam a colocação automática, sem cair sobre as cópias.
    pub fn place_copies(&mut self, created: &[(String, String)], before: &Positions) {
        let at = |&(x, y): &(f32, f32)| Pos { x, y };
        let sources: Vec<Pos> = created
            .iter()
            .filter_map(|(source, _)| before.get(source).map(at))
            .collect();
        let taken: Vec<Pos> = before.values().map(at).collect();
        let offset = layout::copy_offset(&sources, &taken);
        self.settle_layout();
        for (source, new) in created {
            match before.get(source) {
                Some(&(x, y)) => {
                    self.pos.insert(new.clone(), (x + offset, y + offset));
                }
                None => {
                    self.pos.remove(new);
                }
            }
        }
        let schema = std::mem::take(&mut self.schema);
        self.set_schema(schema);
        self.select_tables(created.iter().map(|(_, new)| new.clone()).collect());
        self.top.clone_from(&self.selected);
    }

    // ---- menu de contexto pelo teclado ----

    /// Abre o menu de contexto da seleção (tecla Menu ou Shift+F10): no cartão, na relação ou no
    /// centro da vista.
    pub fn open_keyboard_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.diff.is_some() {
            return;
        }
        self.interrupt_motion();
        let card = self
            .selected
            .as_ref()
            .and_then(|name| self.pos.get(name))
            .copied();
        let anchor = if card.is_some() {
            self.ctx_on = CtxOn::Table;
            card
        } else if let Some((_, _, _, mid)) = self.selected_edge() {
            self.ctx_on = CtxOn::Edge;
            Some((mid.x, mid.y))
        } else {
            self.ctx_on = CtxOn::Background;
            None
        };
        let (w, h) = (f32::from(self.size.width), f32::from(self.size.height));
        let (x, y) = anchor.map_or((w / 2., h / 2.), |(x, y)| {
            (
                (x * self.zoom + self.pan.0 + KEYBOARD_MENU_OFFSET_PX).clamp(0., w.max(0.)),
                (y * self.zoom + self.pan.1 + KEYBOARD_MENU_OFFSET_PX).clamp(0., h.max(0.)),
            )
        });
        self.open_context_menu(self.origin + point(px(x), px(y)), window, cx);
        cx.notify();
    }
}

/// Menor seleção em que a ação tem efeito.
pub fn arrange_min(how: Arrange) -> usize {
    match how {
        Arrange::DistributeX | Arrange::DistributeY => layout::DISTRIBUTE_MIN,
        _ => ALIGN_MIN,
    }
}

#[cfg(all(test, target_os = "linux"))]
impl Focusable for Diagram {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

#[cfg(all(test, target_os = "linux"))]
impl Diagram {
    pub fn merge_positions_for_test(&mut self, positions: &[(&str, f32, f32)]) {
        for &(name, x, y) in positions {
            self.pos.insert(name.to_owned(), (x, y));
        }
    }

    pub fn select_for_test(&mut self, names: &[&str]) {
        self.select_tables(names.iter().map(|n| (*n).to_owned()).collect());
    }

    pub fn context_menu_open(&self) -> bool {
        self.context_menu.is_some()
    }
}
