//! Modo Comparar (#18): sessão de diff contra o `HEAD` do git ou um banco (#191), fantasmas e
//! painel de resumo.

use crate::actions::{self, *};
use crate::constants::{
    DIFF_FOCUS_MIN_ZOOM, DIFF_GHOST_GAP, DIFF_GHOST_PER_ROW, DIFF_ITEM_H_PX, DIFF_MARK_W_PX,
    DIFF_PANEL_MARGIN_PX, DIFF_PANEL_MAX_H_PX, DIFF_PANEL_PAD_PX, DIFF_PANEL_W_PX,
    ID_DIFF_BRING_PREFIX, ID_DIFF_EXIT, ID_DIFF_ITEM_PREFIX, ID_DIFF_LIST, ID_DIFF_PANEL,
    MIGRATION_PANEL_W_PX,
};
use crate::diff_view::{DiffGroup, DiffStatus, DiffTarget, DiffView};
use crate::git_base::BaseState;
use crate::glass::{FONT_MONO, Glass, TEXT_SM, TEXT_XS, elevation};
use gpui_kit::component::{Icon, IconName, tooltip::Tooltip};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use schema::Schema;
use std::collections::HashMap;
use std::rc::Rc;

use layout::{CARD_W, card_h};

use super::layout_routing::{ENUM_W, enum_h, enum_key};
use super::migration_panel::{DatabaseSource, MigrationState, session_diff};
use super::{Diagram, RefPair};

/// Estado do canvas salvo ao entrar no modo Comparar; restaurado na saída.
pub(super) struct DiffSaved {
    pub(super) pan: (f32, f32),
    pub(super) zoom: f32,
    pub(super) selected: Option<String>,
    pub(super) selected_enum: Option<String>,
    pub(super) multi: Vec<String>,
    pub(super) selected_blocks: Vec<String>,
    pub(super) selected_ref: Option<RefPair>,
    pub(super) focus_mode: bool,
    pub(super) highlighted_column: Option<(String, String)>,
}

/// Modo Comparar (#18): canvas somente leitura com o diff contra o `HEAD` do git ou um banco.
pub(super) struct DiffSession {
    /// Esquema da base: carregando (git em segundo plano), lido, ou a chave pt-BR do erro.
    pub(super) base: BaseState<Schema>,
    /// Presente quando a base é o catálogo de um banco.
    pub(super) database: Option<DatabaseSource>,
    /// Preview da migração aberto no painel.
    pub(super) migration: Option<MigrationState>,
    pub(super) view: Rc<DiffView>,
    pub(super) ghost_tables: HashMap<String, (f32, f32)>,
    pub(super) ghost_enums: HashMap<String, (f32, f32)>,
    /// Item do resumo em foco (navegação por teclado).
    pub(super) cursor: Option<usize>,
    pub(super) saved: DiffSaved,
}

impl DiffSession {
    /// Retângulos de mundo dos cartões fantasma (tabelas e enums removidos desde o `HEAD`).
    pub(super) fn ghost_rects(&self) -> Vec<layout::Rect> {
        let tables = self.view.removed_tables.iter().filter_map(|t| {
            let &(x, y) = self.ghost_tables.get(&t.qualified_name())?;
            Some(layout::Rect {
                x,
                y,
                w: CARD_W,
                h: card_h(t.columns.len()),
            })
        });
        let enums = self.view.removed_enums.iter().filter_map(|e| {
            let &(x, y) = self.ghost_enums.get(&e.name)?;
            Some(layout::Rect {
                x,
                y,
                w: ENUM_W,
                h: enum_h(e),
            })
        });
        tables.chain(enums).collect()
    }
}

/// Cor do status no modo Comparar: verde = adicionado, âmbar = modificado, vermelho = removido.
pub(super) fn diff_color(g: &Glass, status: DiffStatus) -> Hsla {
    match status {
        DiffStatus::Added => g.ok,
        DiffStatus::Modified => g.warning,
        DiffStatus::Removed => g.danger,
    }
}

/// Rótulo (pt-BR, traduzido na exibição) de um grupo do resumo.
pub(super) const fn diff_group_label(group: DiffGroup) -> &'static str {
    match group {
        DiffGroup::Tables => "Tabelas",
        DiffGroup::Columns => "Colunas",
        DiffGroup::Indexes => "Índices",
        DiffGroup::Enums => "Enums",
        DiffGroup::Refs => "Relações",
        DiffGroup::Data => "Dados alterados",
    }
}

impl Diagram {
    /// `true` com o modo Comparar ativo (canvas somente leitura).
    pub fn diff_active(&self) -> bool {
        self.diff.is_some()
    }

    /// Entra no modo Comparar com a base ainda carregando; devolve o ticket que
    /// [`Self::finish_diff`] exige. Guarda vista e seleção para restaurar na saída; não altera
    /// texto, posições nem histórico.
    pub fn begin_diff(&mut self) -> u64 {
        self.diff_ticket += 1;
        self.enter_diff(BaseState::Loading(self.diff_ticket), None);
        self.diff_ticket
    }

    /// `true` se o modo Comparar ainda espera a base do pedido `ticket`.
    pub fn diff_waiting_for(&self, ticket: u64) -> bool {
        self.diff
            .as_ref()
            .is_some_and(|s| matches!(s.base, BaseState::Loading(t) if t == ticket))
    }

    /// Aplica a base lida em segundo plano. Descarta (`false`) se o modo foi desligado ou
    /// religado (outro ticket) desde o pedido.
    pub fn finish_diff(&mut self, ticket: u64, base: Result<Schema, &'static str>) -> bool {
        let Some(session) = &mut self.diff else {
            return false;
        };
        if !session.base.resolve(ticket, base) {
            return false;
        }
        self.refresh_diff();
        if self.migration_pending {
            self.open_migration();
        }
        true
    }

    pub(super) fn enter_diff(&mut self, base: BaseState<Schema>, database: Option<DatabaseSource>) {
        let saved = self.diff.take().map_or_else(
            || DiffSaved {
                pan: self.pan,
                zoom: self.zoom,
                selected: self.selected.take(),
                selected_enum: self.selected_enum.take(),
                multi: std::mem::take(&mut self.multi),
                selected_blocks: std::mem::take(&mut self.selected_blocks),
                selected_ref: self.selected_ref.take(),
                focus_mode: std::mem::replace(&mut self.focus_mode, false),
                highlighted_column: self.highlighted_column.take(),
            },
            |old| old.saved,
        );
        self.selected_blocks.clear();
        self.drag = None;
        self.snap_guides.clear();
        self.drag_raw_delta = (0., 0.);
        self.context_menu = None;
        self.diff = Some(DiffSession {
            base,
            database,
            migration: None,
            view: Rc::default(),
            ghost_tables: HashMap::new(),
            ghost_enums: HashMap::new(),
            cursor: None,
            saved,
        });
        self.refresh_diff();
    }

    /// Sai do modo Comparar restaurando vista e seleção de antes.
    pub fn exit_diff(&mut self) {
        let Some(session) = self.diff.take() else {
            return;
        };
        self.migration_pending = false;
        let s = session.saved;
        let keep = |name: &Option<String>, ok: bool| name.clone().filter(|_| ok);
        self.selected = keep(
            &s.selected,
            s.selected
                .as_deref()
                .is_some_and(|n| self.schema.table(n).is_some()),
        );
        self.selected_enum = keep(
            &s.selected_enum,
            s.selected_enum
                .as_deref()
                .is_some_and(|n| self.schema.enums.iter().any(|e| e.name == n)),
        );
        self.multi = s
            .multi
            .into_iter()
            .filter(|n| self.schema.table(n).is_some())
            .collect();
        self.selected_blocks = s.selected_blocks;
        self.selected_ref = s.selected_ref;
        self.focus_mode = s.focus_mode;
        self.highlighted_column = s.highlighted_column;
        self.sync_selection_with_blocks();
        self.animate_viewport([s.pan.0, s.pan.1, s.zoom]);
    }

    /// Recalcula o diff e os cartões fantasma (o head é o esquema atual do canvas).
    pub(super) fn refresh_diff(&mut self) {
        let Some(session) = &self.diff else { return };
        let Some(base) = session.base.ready() else {
            return;
        };
        let view = crate::diff_view::build_diff_view(&session_diff(
            base,
            &self.schema,
            session.database.as_ref(),
        ));
        let pos = self.positions();
        let mut occupied: Vec<layout::Rect> = Vec::new();
        for t in &self.schema.tables {
            if let Some(&(x, y)) = pos.get(&t.qualified_name()) {
                let h = card_h(crate::diff_view::diff_row_count(t, &view));
                occupied.push(layout::Rect { x, y, w: CARD_W, h });
            }
        }
        for en in &self.schema.enums {
            if let Some(&(x, y)) = pos.get(&enum_key(en)) {
                occupied.push(layout::Rect {
                    x,
                    y,
                    w: ENUM_W,
                    h: enum_h(en),
                });
            }
        }
        let slots: Vec<(f32, f32)> = view
            .removed_tables
            .iter()
            .map(|t| (CARD_W, card_h(t.columns.len())))
            .chain(view.removed_enums.iter().map(|e| (ENUM_W, enum_h(e))))
            .collect();
        let row_max_w = DIFF_GHOST_PER_ROW * (CARD_W + DIFF_GHOST_GAP);
        let mut placed =
            crate::diff_view::place_ghosts(&occupied, &slots, DIFF_GHOST_GAP, row_max_w)
                .into_iter();
        let ghost_tables = view
            .removed_tables
            .iter()
            .zip(placed.by_ref())
            .map(|(t, p)| (t.qualified_name(), p))
            .collect();
        let ghost_enums = view
            .removed_enums
            .iter()
            .zip(placed)
            .map(|(e, p)| (e.name.clone(), p))
            .collect();
        if let Some(session) = &mut self.diff {
            session.cursor = session.cursor.filter(|&i| i < view.items.len());
            session.view = Rc::new(view);
            session.ghost_tables = ghost_tables;
            session.ghost_enums = ghost_enums;
        }
        self.refresh_migration();
    }

    /// Retângulo de mundo de um alvo do resumo (tabela/enum do head ou fantasma, relação).
    pub(super) fn diff_target_rect(&self, target: &DiffTarget) -> Option<(f32, f32, f32, f32)> {
        let session = self.diff.as_ref()?;
        let table_rect = |name: &str| -> Option<(f32, f32, f32, f32)> {
            if let Some(t) = self.schema.table(name) {
                let (x, y) = *self.positions().get(&t.qualified_name())?;
                let rows = crate::diff_view::diff_row_count(t, &session.view);
                return Some((x, y, CARD_W, card_h(rows)));
            }
            let t = session
                .view
                .removed_tables
                .iter()
                .find(|t| t.qualified_name() == name)?;
            let (x, y) = *session.ghost_tables.get(name)?;
            Some((x, y, CARD_W, card_h(t.columns.len())))
        };
        match target {
            DiffTarget::Table { name, .. } => table_rect(name),
            DiffTarget::Enum { name, removed } => {
                if *removed {
                    let en = session
                        .view
                        .removed_enums
                        .iter()
                        .find(|e| &e.name == name)?;
                    let (x, y) = *session.ghost_enums.get(name)?;
                    Some((x, y, ENUM_W, enum_h(en)))
                } else {
                    let en = self.schema.enums.iter().find(|e| &e.name == name)?;
                    let (x, y) = *self.positions().get(&enum_key(en))?;
                    Some((x, y, ENUM_W, enum_h(en)))
                }
            }
            DiffTarget::Ref { key, .. } => {
                let r = &session.view.refs.get(key)?.r;
                let a = table_rect(&r.from.qualified_table())?;
                let b = table_rect(&r.to.qualified_table())?;
                let (x0, y0) = (a.0.min(b.0), a.1.min(b.1));
                let (x1, y1) = ((a.0 + a.2).max(b.0 + b.2), (a.1 + a.3).max(b.1 + b.3));
                Some((x0, y0, x1 - x0, y1 - y0))
            }
        }
    }

    /// Centraliza a vista no item `ix` do resumo (clique ou teclado); não mexe na seleção.
    pub fn focus_diff_item(&mut self, ix: usize) {
        let Some(target) = self
            .diff
            .as_ref()
            .and_then(|s| s.view.items.get(ix))
            .map(|i| i.target.clone())
        else {
            return;
        };
        if let Some(session) = &mut self.diff {
            session.cursor = Some(ix);
        }
        let Some((x, y, w, h)) = self.diff_target_rect(&target) else {
            return;
        };
        let (vw, vh) = (f32::from(self.size.width), f32::from(self.size.height));
        let z = if self.zoom < DIFF_FOCUS_MIN_ZOOM {
            1.0
        } else {
            self.zoom
        };
        let (cx_, cy_) = (x + w / 2., y + h / 2.);
        self.animate_viewport([vw / 2. - cx_ * z, vh / 2. - cy_ * z, z]);
    }

    /// Vai ao próximo (`forward`) ou anterior item do resumo, em ciclo.
    pub fn step_diff(&mut self, forward: bool) {
        let Some(session) = &self.diff else { return };
        let n = session.view.items.len();
        if n == 0 {
            return;
        }
        let next = match (session.cursor, forward) {
            (None, true) => 0,
            (None, false) => n - 1,
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
        };
        self.focus_diff_item(next);
    }

    /// Painel de resumo do modo Comparar: contagens, itens agrupados (clique centraliza a vista),
    /// estado vazio ("sem diferenças") e de erro (sem base no git).
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI panel builder; splitting obscures the diff hierarchy."
    )]
    pub(super) fn diff_panel(d: &DiffSession, g: &Glass, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = crate::i18n::t;
        let summary = d.view.summary;
        let title = t(if d.database.is_some() {
            "Comparar com o banco"
        } else {
            "Comparar com HEAD"
        });
        let counts = [
            (DiffStatus::Added, summary.added),
            (DiffStatus::Modified, summary.modified),
            (DiffStatus::Removed, summary.removed),
        ];
        let header = div()
            .flex()
            .items_center()
            .gap(px(DIFF_PANEL_PAD_PX))
            .child(
                div()
                    .flex_1()
                    .text_size(TEXT_SM)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(g.text)
                    .child(title),
            )
            .when(d.base.ready().is_some(), |h| {
                h.children(counts.map(|(st, n)| {
                    div()
                        .font_family(FONT_MONO)
                        .text_size(TEXT_XS)
                        .text_color(diff_color(g, st))
                        .child(format!("{}{n}", st.mark()))
                }))
            })
            .child(
                div()
                    .id(ID_DIFF_EXIT)
                    .role(Role::Button)
                    .aria_label(t("Sair do modo Comparar"))
                    .px(px(DIFF_PANEL_PAD_PX / 2.))
                    .rounded(px(DIFF_PANEL_PAD_PX / 2.))
                    .text_size(TEXT_XS)
                    .text_color(g.text_muted)
                    .cursor_pointer()
                    .hover(|s| s.bg(g.hover))
                    .tooltip(|window, cx| {
                        Tooltip::new(crate::i18n::t("Sair do modo Comparar"))
                            .action(&ToggleDiffMode, Some(actions::CTX))
                            .build(window, cx)
                    })
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(ToggleDiffMode), cx);
                    })
                    .child("Esc"),
            );
        let message = |text: &'static str, color: Hsla| {
            div()
                .py(px(DIFF_PANEL_PAD_PX))
                .text_size(TEXT_SM)
                .text_color(color)
                .child(t(text))
        };
        let body = match &d.base {
            BaseState::Loading(_) => {
                message("Lendo o arquivo no HEAD do git…", g.text_muted).into_any_element()
            }
            BaseState::Failed(msg) => message(msg, g.danger).into_any_element(),
            BaseState::Ready(_) if d.migration.is_some() => div()
                .children(
                    d.migration
                        .as_ref()
                        .map(|m| Self::migration_body(m, d.database.is_some(), g, cx)),
                )
                .into_any_element(),
            BaseState::Ready(_) if d.view.is_empty() => message(
                if d.database.is_some() {
                    "Banco em dia com o modelo."
                } else {
                    "Sem diferenças em relação ao HEAD"
                },
                g.text_muted,
            )
            .into_any_element(),
            BaseState::Ready(_) => {
                let mut list = div()
                    .id(ID_DIFF_LIST)
                    .flex()
                    .flex_col()
                    .max_h(px(DIFF_PANEL_MAX_H_PX))
                    .overflow_y_scroll();
                for group in DiffGroup::ALL {
                    let n = d.view.group_count(group);
                    if n == 0 {
                        continue;
                    }
                    list = list.child(
                        div()
                            .pt(px(DIFF_PANEL_PAD_PX))
                            .text_size(TEXT_XS)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(g.text_faint)
                            .child(format!("{} · {n}", t(diff_group_label(group)))),
                    );
                    for (ix, item) in d
                        .view
                        .items
                        .iter()
                        .enumerate()
                        .filter(|(_, i)| i.group == group)
                    {
                        let color = diff_color(g, item.status);
                        let current = d.cursor == Some(ix);
                        list = list.child(
                            div()
                                .id((ID_DIFF_ITEM_PREFIX, ix))
                                .role(Role::Button)
                                .aria_label(format!("{} {}", item.status.mark(), item.label))
                                .h(px(DIFF_ITEM_H_PX))
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(DIFF_PANEL_PAD_PX / 2.))
                                .px(px(DIFF_PANEL_PAD_PX / 2.))
                                .rounded(px(DIFF_PANEL_PAD_PX / 2.))
                                .cursor_pointer()
                                .when(current, |r| r.bg(g.selected))
                                .hover(|s| s.bg(g.hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.focus_diff_item(ix);
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .flex_none()
                                        .w(px(DIFF_MARK_W_PX))
                                        .text_center()
                                        .font_family(FONT_MONO)
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(color)
                                        .child(item.status.mark()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .font_family(FONT_MONO)
                                        .text_size(TEXT_XS)
                                        .text_color(g.text)
                                        .child(item.label.clone()),
                                )
                                .when(!item.detail.is_empty(), |r| {
                                    r.child(
                                        div()
                                            .flex_none()
                                            .max_w(px(DIFF_PANEL_W_PX / 2.))
                                            .truncate()
                                            .font_family(FONT_MONO)
                                            .text_size(TEXT_XS)
                                            .text_color(g.text_faint)
                                            .child(item.detail.clone()),
                                    )
                                })
                                .when(d.database.is_some(), |r| {
                                    r.child(
                                        div()
                                            .id((ID_DIFF_BRING_PREFIX, ix))
                                            .role(Role::Button)
                                            .aria_label(
                                                t(bring_hint(item.status))
                                                    .replace("{}", &item.label),
                                            )
                                            .focusable()
                                            .tab_stop(true)
                                            .flex_none()
                                            .px(px(DIFF_PANEL_PAD_PX / 2.))
                                            .rounded(px(DIFF_PANEL_PAD_PX / 2.))
                                            .text_color(g.text_muted)
                                            .hover(|s| s.bg(g.selected))
                                            .tooltip({
                                                let hint = t(bring_hint(item.status))
                                                    .replace("{}", &item.label);
                                                move |window, cx| {
                                                    Tooltip::new(hint.clone()).build(window, cx)
                                                }
                                            })
                                            .on_click(cx.listener(move |_, _, _, cx| {
                                                cx.stop_propagation();
                                                Self::request_bring(ix, cx);
                                            }))
                                            .child(
                                                Icon::new(IconName::ArrowDown)
                                                    .size(px(DIFF_MARK_W_PX)),
                                            ),
                                    )
                                }),
                        );
                    }
                }
                div()
                    .children(d.database.as_ref().map(|db| {
                        div()
                            .pt(px(DIFF_PANEL_PAD_PX / 2.))
                            .text_size(TEXT_XS)
                            .text_color(g.text_faint)
                            .child(
                                div()
                                    .truncate()
                                    .font_family(FONT_MONO)
                                    .child(db.label.clone()),
                            )
                            .child(t("+ falta no banco · − falta no modelo"))
                    }))
                    .child(Self::diff_actions(d, g))
                    .child(list)
                    .into_any_element()
            }
        };
        div()
            .id(ID_DIFF_PANEL)
            .role(Role::Region)
            .aria_label(title)
            .absolute()
            .top(px(DIFF_PANEL_MARGIN_PX))
            .right(px(DIFF_PANEL_MARGIN_PX))
            .w(px(if d.migration.is_some() {
                MIGRATION_PANEL_W_PX
            } else {
                DIFF_PANEL_W_PX
            }))
            .p(px(DIFF_PANEL_PAD_PX))
            .flex()
            .flex_col()
            .rounded(px(DIFF_PANEL_MARGIN_PX))
            .border_1()
            .border_color(g.edge_soft)
            .bg(g.island)
            .shadow(elevation(g.mode))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .child(header)
            .child(body)
    }
}

/// O que "trazer" faz com o item no DBML, pelo lado em que ele falta (chave i18n; `{}` = item).
const fn bring_hint(status: crate::diff_view::DiffStatus) -> &'static str {
    match status {
        // só no modelo: trazer o banco remove do DBML
        crate::diff_view::DiffStatus::Added => "Remover {} do modelo (não existe no banco)",
        crate::diff_view::DiffStatus::Removed => "Trazer {} do banco para o modelo",
        crate::diff_view::DiffStatus::Modified => "Igualar {} no modelo ao banco",
    }
}
