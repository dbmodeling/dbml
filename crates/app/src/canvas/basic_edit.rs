//! Edição básica no canvas: seleção total, setas, alinhar/distribuir, posição das cópias e nível
//! de detalhe dos cartões.

use std::collections::HashMap;

use gpui_kit::*;
use layout::{Arrange, CARD_W, HEADER_H, Pos, ROW_H, Rect, card_h};
use schema::{ColumnSlot, DetailConfig, DetailLevel, Schema};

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
        self.detail_view =
            (!self.detail.is_empty()).then(|| self.schema.with_detail_config(&self.detail));
        self.schema_rev += 1;
    }

    pub fn detail(&self) -> &DetailConfig {
        &self.detail
    }

    pub fn set_detail(&mut self, mut detail: DetailConfig) {
        detail.normalize();
        if detail != self.detail {
            self.detail = detail;
            self.refresh_detail_view();
        }
    }

    /// Grupos recolhidos que valem agora: só os que o esquema tem e que têm alguma tabela
    /// (grupo inexistente ou vazio não gera bloco).
    pub fn collapsed_groups(&self) -> std::collections::BTreeSet<String> {
        self.schema
            .groups
            .iter()
            .filter(|g| !g.tables.is_empty() && self.collapsed_groups.contains(&g.name))
            .map(|g| g.name.clone())
            .collect()
    }

    /// Nomes recolhidos como estão no sidecar, inclusive os que o esquema ainda não tem. É o que
    /// o sidecar grava, para não perder o estado enquanto o texto está sendo editado.
    pub fn collapsed_group_names(&self) -> &std::collections::BTreeSet<String> {
        &self.collapsed_groups
    }

    /// Troca o conjunto de grupos recolhidos (leitura do sidecar ou estado vindo da sala).
    /// Não altera posições nem o texto.
    pub fn set_collapsed_groups(&mut self, groups: std::collections::BTreeSet<String>) {
        if self.collapsed_groups != groups {
            self.collapsed_groups = groups;
            self.collapse_rev = self.collapse_rev.wrapping_add(1);
        }
        self.sync_selection_with_blocks();
    }

    /// Recolhe ou expande um grupo. Recolher grupo inexistente ou vazio é ignorado. Devolve
    /// `true` se o conjunto mudou.
    pub fn set_group_collapsed(&mut self, name: &str, collapsed: bool) -> bool {
        let changed = if collapsed {
            let exists = self
                .schema
                .groups
                .iter()
                .any(|g| g.name == name && !g.tables.is_empty());
            exists && self.collapsed_groups.insert(name.to_string())
        } else {
            self.collapsed_groups.remove(name)
        };
        if changed {
            self.collapse_rev = self.collapse_rev.wrapping_add(1);
        }
        changed
    }

    /// Leva o recolhimento junto quando o grupo é renomeado (mesmo cuidado das tabelas). Devolve
    /// `true` se o grupo `old` estava recolhido.
    pub fn rename_group(&mut self, old: &str, new: &str) -> bool {
        if old == new || !self.collapsed_groups.remove(old) {
            return false;
        }
        self.collapsed_groups.insert(new.to_string());
        self.collapse_rev = self.collapse_rev.wrapping_add(1);
        for block in &mut self.selected_blocks {
            if block == old {
                *block = new.to_string();
            }
        }
        true
    }

    /// Passa a seleção (ou o padrão do diagrama quando `all` é `true`) para o próximo nível.
    /// Devolve `false` se nada mudou.
    pub fn cycle_detail(&mut self, all: bool) -> bool {
        if self.diff.is_some() {
            return false;
        }
        let mut detail = self.detail.clone();
        let changed = if all {
            if self.schema.tables.is_empty() {
                return false;
            }
            detail.cycle_for(&[])
        } else {
            let names = self.selection();
            if names.is_empty() {
                return false;
            }
            detail.cycle_for(&names)
        };
        if changed {
            self.set_detail(detail);
        }
        changed
    }

    /// Define o nível padrão de detalhe do diagrama.
    pub fn set_diagram_detail(&mut self, level: DetailLevel) -> bool {
        if self.diff.is_some() {
            return false;
        }
        let mut detail = self.detail.clone();
        let changed = detail.set_default(level);
        if changed {
            self.set_detail(detail);
        }
        changed
    }

    /// Define o nível de detalhe de uma tabela específica.
    pub fn set_table_detail(&mut self, table: &str, level: DetailLevel) -> bool {
        if self.diff.is_some() {
            return false;
        }
        let mut detail = self.detail.clone();
        let changed = detail.set_table(table.to_owned(), level);
        if changed {
            self.set_detail(detail);
        }
        changed
    }

    /// Remove o override explícito de uma tabela, voltando ao padrão do diagrama.
    pub fn clear_table_detail(&mut self, table: &str) -> bool {
        if self.diff.is_some() {
            return false;
        }
        let mut detail = self.detail.clone();
        let changed = detail.clear_table(table);
        if changed {
            self.set_detail(detail);
        }
        changed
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

    /// Aplica o deslocamento acumulado do arrasto de cartões com smart guides e grid snap opcional.
    pub(super) fn apply_card_drag_snap(&mut self, alt_bypass: bool) {
        let Some(start_pos) = self.drag_start_pos.as_ref() else {
            self.snap_guides.clear();
            return;
        };
        let dragged: Vec<(String, (f32, f32))> = self
            .selected
            .iter()
            .chain(&self.multi)
            .filter_map(|name| start_pos.get(name).copied().map(|bp| (name.clone(), bp)))
            .collect();
        if dragged.is_empty() {
            self.snap_guides.clear();
            return;
        }
        let raw = self.drag_raw_delta;

        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut others = Vec::new();

        for t in &self.drawn_schema().tables {
            let name = t.qualified_name();
            let h = card_h(t.columns.len());
            if let Some((_, (bx, by))) = dragged.iter().find(|(d, _)| d == &name) {
                let rx = bx + raw.0;
                let ry = by + raw.1;
                min_x = min_x.min(rx);
                min_y = min_y.min(ry);
                max_x = max_x.max(rx + CARD_W);
                max_y = max_y.max(ry + h);
            } else if let Some(&(ox, oy)) = self.pos.get(&name) {
                others.push(Rect {
                    x: ox,
                    y: oy,
                    w: CARD_W,
                    h,
                });
            }
        }

        if !min_x.is_finite() {
            self.snap_guides.clear();
            return;
        }

        let moving = Rect {
            x: min_x,
            y: min_y,
            w: max_x - min_x,
            h: max_y - min_y,
        };
        let opts = if alt_bypass {
            layout::SnapOptions {
                smart_guides: false,
                grid_snap: false,
                ..layout::SnapOptions::default()
            }
        } else {
            layout::SnapOptions {
                smart_guides: true,
                grid_snap: self.grid_snap,
                ..layout::SnapOptions::default()
            }
        };
        let res = layout::snap_rect(moving, &others, opts);
        let snap_offset = (res.x - moving.x, res.y - moving.y);
        self.snap_guides = res.guides;

        for (name, (bx, by)) in &dragged {
            if let Some(p) = self.pos.get_mut(name) {
                p.0 = bx + raw.0 + snap_offset.0;
                p.1 = by + raw.1 + snap_offset.1;
            }
        }
    }

    // ---- seleção e posições ----

    /// Seleciona todas as tabelas, mantendo a principal atual.
    pub fn select_all_tables(&mut self) {
        if self.diff.is_some() {
            return;
        }
        // tabelas escondidas ficam de fora: o bloco entra no lugar delas
        let mut names: Vec<String> = self
            .schema
            .tables
            .iter()
            .map(schema::Table::qualified_name)
            .filter(|n| !self.is_hidden(n))
            .collect();
        if let Some(i) = names.iter().position(|n| Some(n) == self.selected.as_ref()) {
            names.swap(0, i);
        }
        self.select_tables(names);
        self.selected_blocks = self.block_rects().into_iter().map(|(g, _)| g).collect();
    }

    fn select_tables(&mut self, names: Vec<String>) {
        let mut names = names.into_iter();
        self.selected = names.next();
        self.multi = names.collect();
        self.selected_blocks.clear();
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
        let blocks = self.selected_blocks.clone();
        self.edit_positions(|d| {
            for name in &names {
                if let Some(p) = d.pos.get_mut(name) {
                    p.0 += dx;
                    p.1 += dy;
                }
            }
            // bloco selecionado anda com as tabelas que esconde (D4)
            for group in &blocks {
                d.translate_group(group, dx, dy);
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
        let block = self
            .selected_blocks
            .first()
            .and_then(|group| self.block_rect(group));
        let anchor = if card.is_none()
            && let Some(rect) = block
        {
            self.ctx_on = CtxOn::Block;
            Some((rect.x, rect.y))
        } else if card.is_some() {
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

/// O shell devolve o foco ao canvas (ex.: Esc numa edição inline, #264).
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
