//! Cartões de tabela no canvas (virtualizados pela vista; o último tocado fica por cima).

use crate::constants::{CARD_ROWS_TOP_PAD, DIFF_MARK_W_PX, DIFF_ROW_TINT};
use crate::diff_view::DiffStatus;
use crate::glass::{FONT_MONO, Glass, TABLE_COLORS, card_shadow, hex};
use crate::motion;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use layout::{CARD_W, HEADER_H, ROW_H, card_h};

use super::cards::{CARD_R, badge, diff_halo, ghost_row, sel_ring};
use super::diff_mode::diff_color;
use super::layout_routing::group_color;
use super::render::{FOCUS_DIM, Frame};
use super::{Diagram, DiagramEvent, Drag, Tool};

impl Diagram {
    /// Cartões de tabela (os fora da vista não são montados); o último tocado fica por cima.
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI card builder; splitting obscures the table hierarchy."
    )]
    pub(super) fn table_cards(
        &self,
        g: &Glass,
        f: &Frame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let (z, pan_x, pan_y, in_diff, now) = (f.z, f.pan_x, f.pan_y, f.in_diff, f.now);
        // Viewer da sala ao vivo: sem alça de ligação, sem "+ coluna" e sem cursor de mover
        let locked = self.layout_locked();
        let (dv, focus_sub) = (&f.dv, &f.focus_sub);
        let diff_dim = |status: Option<DiffStatus>| f.diff_dim(status);
        let schema = self.drawn_schema();
        let mut out = Vec::new();
        // colunas que são origem de alguma relação (FK)
        let fks: std::collections::HashSet<(String, &str)> = schema
            .refs
            .iter()
            .map(|r| (r.from.qualified_table(), r.from.column.as_str()))
            .collect();
        // selo IDX: ciano da paleta (hue 200 do protótipo)
        let idx_color = hex(TABLE_COLORS[1].1).unwrap_or(g.link);
        let mut order: Vec<_> = schema.tables.iter().collect();
        order.sort_by_key(|t| self.top.as_deref() == Some(t.qualified_name().as_str()));
        let (vw, vh) = (f32::from(self.size.width), f32::from(self.size.height));
        // tabelas escondidas em blocos (grupos recolhidos) não são montadas
        let graph = (!self.shown_collapsed().is_empty()).then(|| self.visible());
        for t in order {
            let qname = t.qualified_name();
            if graph
                .as_ref()
                .is_some_and(|g| matches!(g.node_of_table(&qname), layout::NodeId::GroupBlock(_)))
            {
                continue;
            }
            let (x, y) = self
                .pos
                .get(&qname)
                .copied()
                .unwrap_or(crate::constants::DEFAULT_CARD_POS);
            // fora da vista (com margem): não monta o cartão
            let (sx, sy) = (x * z + pan_x, y * z + pan_y);
            if vw > 0.
                && (sx > vw + 80.
                    || sy > vh + 80.
                    || sx + CARD_W * z < -80.
                    || sy + card_h(t.columns.len()) * z < -80.)
            {
                continue;
            }
            let hidden = t.hidden_columns.len();
            let hidden_label = match hidden {
                0 => None,
                1 => Some(crate::i18n::t("+1 coluna").to_owned()),
                n => Some(crate::i18n::t("+{} colunas").replace("{}", &n.to_string())),
            };
            let name = qname.clone();
            let on = motion::value(
                SharedString::from(format!("table-selection:{qname}")),
                f32::from(self.is_selected(&qname)),
                motion::BASE,
                window,
                cx,
            );
            let dragging = match &self.drag {
                Some(Drag::Cards { .. }) => self.is_selected(&qname),
                Some(Drag::Group { name, .. }) => schema
                    .groups
                    .iter()
                    .any(|g| &g.name == name && g.tables.contains(&qname)),
                _ => false,
            };
            let lift = motion::value(
                SharedString::from(format!("table-lift:{qname}")),
                f32::from(dragging),
                motion::FAST,
                window,
                cx,
            );
            let appear = self.appearing.get(&qname).map_or(1., |t| t.sample(now)[0]);
            let scale = 0.96 + 0.04 * appear;
            let s = |v: f32| px(v * z * scale);
            // cor: a da tabela (headercolor) ou a do grupo
            let grp = schema.group_of(&qname);
            let tint = t
                .color
                .as_deref()
                .or_else(|| grp.and_then(|gr| gr.color.as_deref()))
                .and_then(hex)
                .or_else(|| grp.map(|gr| group_color(schema, &gr.name)));
            let table_status = dv.as_ref().and_then(|v| v.table_status(&qname));
            let mark = |status: DiffStatus, k: f32| {
                div()
                    .flex_none()
                    .w(px(DIFF_MARK_W_PX * k))
                    .text_center()
                    .font_family(FONT_MONO)
                    .font_weight(FontWeight::BOLD)
                    .text_color(diff_color(g, status))
                    .child(status.mark())
            };
            let mut rows: Vec<AnyElement> = Vec::new();
            for (i, c) in t.columns.iter().enumerate() {
                let col_status = dv.as_ref().and_then(|v| v.column_status(&qname, &c.name));
                let fk = c.fk || fks.contains(&(qname.clone(), c.name.as_str()));
                let has_idx = t
                    .indexes
                    .iter()
                    .any(|ix| !ix.pk && ix.references_column(c.name.as_str()));
                let has_def = c.default_value.is_some();
                let has_chk = c.check.is_some();
                let col_note = c
                    .note
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                let is_hi_col = self
                    .highlighted_column
                    .as_ref()
                    .is_some_and(|(tb, cl)| tb == &qname && cl == &c.name);
                let icon = if c.pk {
                    Some(Icon::new(IconName::KeyRound).text_color(g.accent))
                } else if fk {
                    Some(Icon::new(IconName::Link).text_color(g.link))
                } else {
                    Some(Icon::new(IconName::Dot).text_color(g.text_faint))
                };
                let k = z;
                let neutral = |label| badge(label, gpui_kit::transparent_black(), g.text_faint, k);
                let from = (qname.clone(), c.name.clone());
                let note_col_id = SharedString::from(format!("col-note-{qname}-{}", c.name));
                rows.push(
                    div()
                        .id(("col", i))
                        .group("col")
                        .relative()
                        .h(s(ROW_H))
                        .px(s(12.))
                        .flex()
                        .items_center()
                        .gap(s(8.))
                        .text_size(s(13.))
                        .when(is_hi_col, |d| d.bg(g.accent.opacity(0.14)))
                        .when_some(col_status, |d, st| {
                            d.bg(diff_color(g, st).opacity(DIFF_ROW_TINT))
                        })
                        .when(!in_diff, |d| {
                            d.hover({
                                let h = g.hover;
                                move |st| st.bg(h)
                            })
                        })
                        // trilho fixo do ícone: nomes alinhados com ou sem ícone
                        .child(
                            div()
                                .w(s(14.))
                                .flex()
                                .justify_center()
                                .children(icon.map(|i| i.size(s(12.)))),
                        )
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .text_size(s(12.5))
                                .text_color(g.text)
                                .when(c.pk, |d| d.font_weight(FontWeight::MEDIUM))
                                .child(c.name.clone()),
                        )
                        .when_some(col_note, |d, note_text| {
                            d.child(
                                div()
                                    .id(note_col_id)
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .tooltip(move |window, cx| {
                                        Tooltip::new(note_text.clone()).build(window, cx)
                                    })
                                    .child(
                                        Icon::new(IconName::Info)
                                            .size(s(11.))
                                            .text_color(g.text_muted),
                                    ),
                            )
                        })
                        .when_some(c.origin.clone(), |d, partial_name| {
                            d.child(
                                div()
                                    .flex_none()
                                    .px(px(4. * k))
                                    .py(px(1. * k))
                                    .rounded(px(3. * k))
                                    .border_1()
                                    .border_color(g.edge_soft)
                                    .text_size(px(9. * k))
                                    .font_family(FONT_MONO)
                                    .text_color(g.text_muted)
                                    .child(format!("~{partial_name}")),
                            )
                        })
                        .when(has_idx, |d| {
                            d.child(badge("IDX", gpui_kit::transparent_black(), idx_color, k))
                        })
                        .when(c.not_null, |d| d.child(neutral("NN")))
                        .when(c.unique, |d| d.child(neutral("UQ")))
                        .when(has_def, |d| d.child(neutral("DEF")))
                        .when(has_chk, |d| d.child(neutral("CHK")))
                        .child(
                            div()
                                .text_size(s(11.))
                                .font_family(FONT_MONO)
                                .text_color(g.text_faint)
                                .child(c.ty.clone()),
                        )
                        .when_some(col_status, |d, st| d.child(mark(st, k)))
                        // porta: arraste até outra coluna para criar a relação
                        .child(
                            div()
                                .id(("port", i))
                                .absolute()
                                .right(s(-6.))
                                .top(s(ROW_H / 2. - 6.))
                                .size(s(12.))
                                .rounded_full()
                                .border_2()
                                .border_color(g.accent)
                                .bg(g.card)
                                .invisible()
                                .when(!in_diff && !locked, |d| {
                                    d.group_hover("col", gpui_kit::Styled::visible)
                                        .cursor_crosshair()
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                                        if this.diff.is_some() {
                                            return;
                                        }
                                        this.interrupt_motion();
                                        window.focus(&this.focus, cx);
                                        let now = this.to_world(e.position);
                                        this.begin_drag(Drag::Link {
                                            from: from.clone(),
                                            now,
                                        });
                                        cx.stop_propagation();
                                        cx.notify();
                                    }),
                                ),
                        )
                        .into_any_element(),
                );
            }
            // modo Comparar: colunas removidas no fim do cartão (não deslocam as arestas)
            let ghost_cols = dv
                .as_ref()
                .and_then(|v| v.tables.get(&qname))
                .map(|d| d.ghost_columns.as_slice())
                .unwrap_or_default();
            for c in ghost_cols {
                rows.push(
                    ghost_row(g, &c.name, &c.ty, z * scale)
                        .child(mark(DiffStatus::Removed, z))
                        .into_any_element(),
                );
            }
            let n_rows = t.columns.len() + ghost_cols.len();
            let table_dim = match &focus_sub {
                Some(sub) if !sub.tables.contains(&qname) => FOCUS_DIM,
                _ => 1.0,
            } * diff_dim(table_status);
            let table_note = t
                .note
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let table_note_id = SharedString::from(format!("tbl-note-{qname}"));
            out.push(
                div()
                    .id(SharedString::from(format!("table-{qname}")))
                    .role(Role::Group)
                    .aria_label({
                        let label = crate::i18n::t("Tabela {}").replace("{}", &qname);
                        match &hidden_label {
                            Some(hidden) => format!("{label}, {hidden}"),
                            None => label,
                        }
                    })
                    .absolute()
                    .left(px(sx + CARD_W * z * (1. - scale) / 2.))
                    .top(px(sy + card_h(n_rows) * z * (1. - scale) / 2. - 3. * lift))
                    .w(s(CARD_W))
                    .h(s(card_h(n_rows)))
                    .rounded(s(CARD_R))
                    .group("card")
                    .border_1()
                    .border_color(table_status.map_or_else(
                        || motion::color(g.edge_soft, g.accent, on),
                        |st| diff_color(g, st),
                    ))
                    .opacity(appear * table_dim)
                    // sombra suave sempre; selecionado ganha o anel do destaque
                    .shadow({
                        let mut shadow = card_shadow(g.mode);
                        shadow.offset.y += px(4. * lift);
                        shadow.blur_radius += px(8. * lift);
                        shadow.color = shadow.color.opacity(appear.powi(3));
                        let mut sh = vec![shadow];
                        if on > 0. {
                            let mut halo = sel_ring(g);
                            halo.color = halo.color.opacity(on * appear.powi(3));
                            sh.push(halo);
                        }
                        if let Some(st) = table_status {
                            sh.push(diff_halo(diff_color(g, st)));
                        }
                        sh
                    })
                    .bg(g.card)
                    .when(
                        self.tool == Tool::Select && !in_diff && !locked,
                        gpui_kit::Styled::cursor_move,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                            // modo Comparar: sem seleção/arrasto; o fundo move a vista
                            if this.tool == Tool::Hand || this.space || this.diff.is_some() {
                                return;
                            }
                            this.interrupt_motion();
                            window.focus(&this.focus, cx);
                            if e.click_count >= 2 && !this.layout_locked() {
                                // duplo clique: renomear (o inspector abre o campo de nome)
                                this.selected = Some(name.clone());
                                this.multi.clear();
                                cx.emit(DiagramEvent::Rename(name.clone()));
                                cx.stop_propagation();
                                cx.notify();
                                return;
                            }
                            let (lx, ly) = this.to_local(e.position);
                            let (px_, py_) = this
                                .pos
                                .get(&name)
                                .copied()
                                .unwrap_or(crate::constants::DEFAULT_CARD_POS);
                            let grab = (
                                (lx - this.pan.0) / this.zoom - px_,
                                (ly - this.pan.1) / this.zoom - py_,
                            );
                            this.top = Some(name.clone());
                            if e.modifiers.shift {
                                // Shift+clique: adiciona/remove da seleção
                                if this.selected.is_none() {
                                    this.selected = Some(name.clone());
                                } else if this.selected.as_deref() == Some(name.as_str()) {
                                    this.selected = this.multi.pop();
                                } else if let Some(i) = this.multi.iter().position(|m| *m == name) {
                                    this.multi.remove(i);
                                } else {
                                    this.multi.push(name.clone());
                                }
                            } else if !this.is_selected(&name) {
                                this.selected = Some(name.clone());
                                this.multi.clear();
                                this.selected_blocks.clear();
                            }
                            this.selected_enum = None;
                            this.selected_ref = None;
                            cx.emit(DiagramEvent::Select(name.clone()));
                            let _ = grab;
                            let start = this.pos.clone();
                            if this.begin_drag(Drag::Cards {
                                last: this.to_world(e.position),
                            }) {
                                this.drag_start_pos = Some(start);
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    // Cabeçalho na geometria compartilhada do layout.
                    .child(
                        div()
                            .relative()
                            .h(s(HEADER_H))
                            .px(s(12.))
                            .flex()
                            .items_center()
                            .gap(s(9.))
                            .border_b_1()
                            .border_color(g.edge_soft)
                            .child(
                                Icon::new(IconName::Table2)
                                    .size(s(14.))
                                    .text_color(tint.unwrap_or(g.accent)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .truncate()
                                    .text_size(s(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(g.text)
                                    .child(t.name.clone()),
                            )
                            .when_some(t.schema.as_ref(), |d, sch| {
                                d.child(
                                    div()
                                        .px(s(5.))
                                        .rounded(s(4.))
                                        .bg(g.selected)
                                        .text_size(s(10.))
                                        .text_color(g.text_muted)
                                        .child(sch.clone()),
                                )
                            })
                            .when_some(table_note, |d, note_text| {
                                d.child(
                                    div()
                                        .id(table_note_id)
                                        .flex_none()
                                        .flex()
                                        .items_center()
                                        .tooltip(move |window, cx| {
                                            Tooltip::new(note_text.clone()).build(window, cx)
                                        })
                                        .child(
                                            Icon::new(IconName::Info)
                                                .size(s(12.))
                                                .text_color(g.text_muted),
                                        ),
                                )
                            })
                            .when(t.record_count > 0, |d| {
                                d.child(
                                    div()
                                        .flex_none()
                                        .px(s(4.))
                                        .py(s(1.))
                                        .rounded(s(3.))
                                        .border_1()
                                        .border_color(idx_color.opacity(0.4))
                                        .text_size(s(9.5))
                                        .font_family(FONT_MONO)
                                        .text_color(idx_color)
                                        .child(format!("{} rows", t.record_count)),
                                )
                            })
                            .child(
                                div()
                                    .id(SharedString::from(format!("col-count-{qname}")))
                                    .min_w(s(18.))
                                    .h(s(18.))
                                    .px(s(4.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(s(10.5))
                                    .font_family(FONT_MONO)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(g.text_faint)
                                    .when_some(hidden_label, |d, label| {
                                        d.tooltip(move |window, cx| {
                                            Tooltip::new(label.clone()).build(window, cx)
                                        })
                                    })
                                    // total de colunas, também com o cartão recolhido
                                    .child((t.columns.len() + hidden).to_string()),
                            )
                            .when_some(table_status, |d, st| d.child(mark(st, z))),
                    )
                    .child(div().pt(s(CARD_ROWS_TOP_PAD)).children(rows))
                    .when(!in_diff && !locked, |d| {
                        d.child({
                            let table = qname.clone();
                            div()
                                .id(SharedString::from(format!("addcol-{qname}")))
                                .role(Role::Button)
                                .aria_label(crate::i18n::t("Adicionar coluna"))
                                .absolute()
                                .bottom(s(-11.))
                                .left(s(CARD_W / 2. - 11.))
                                .size(s(22.))
                                .rounded_full()
                                .border_1()
                                .border_color(g.edge)
                                .bg(g.card)
                                .flex()
                                .items_center()
                                .justify_center()
                                .invisible()
                                .group_hover("card", gpui_kit::Styled::visible)
                                .hover({
                                    let a = g.accent;
                                    move |st| st.border_color(a)
                                })
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(DiagramEvent::AddColumn(table.clone()));
                                }))
                                .child(
                                    Icon::new(IconName::Plus)
                                        .size(s(12.))
                                        .text_color(g.text_muted),
                                )
                        })
                    }),
            );
        }
        out
    }
}
