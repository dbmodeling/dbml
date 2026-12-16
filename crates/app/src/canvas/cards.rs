//! Cartões de tabela e de enum, cartões/linhas fantasma do modo Comparar e selos.

use crate::constants::{
    CARD_ROWS_TOP_PAD, DIFF_GHOST_OPACITY, DIFF_HALO_ALPHA, DIFF_HALO_SPREAD_PX, DIFF_ROW_TINT,
    GROUP_COLLAPSE_BUTTON_ARIA, ID_DIFF_GHOST_PREFIX, ID_GROUP_COLLAPSE_PREFIX,
};
use crate::diff_view::DiffStatus;
use crate::glass::{FONT_MONO, Glass, Mode, card_shadow, hex};
use crate::motion;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use layout::{CARD_W, GROUP_PAD, HEADER_H, ROW_H, card_h};

use super::diff_mode::diff_color;
use super::group_blocks::toggle_button;
use super::layout_routing::{ENUM_ROW_H, ENUM_W, enum_h, enum_key, group_color};
use super::render::{FOCUS_DIM, Frame};
use super::{CtxOn, Diagram, DiagramEvent, Drag, Tool};

impl Diagram {
    /// Cartões de enum: valores (até 6), fantasmas do diff e destaque pela tabela selecionada.
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI card builder; splitting obscures the enum hierarchy."
    )]
    pub(super) fn enum_cards(
        &self,
        g: &Glass,
        f: &Frame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let (z, pan_x, pan_y, in_diff, now) = (f.z, f.pan_x, f.pan_y, f.in_diff, f.now);
        let locked = self.layout_locked();
        let (dv, focus_sub) = (&f.dv, &f.focus_sub);
        let diff_dim = |status: Option<DiffStatus>| f.diff_dim(status);
        let schema = &self.schema;
        let mut out = Vec::new();
        let selected_table = self.selected().cloned();
        for en in &self.schema.enums {
            let key = enum_key(en);
            let Some(&(x, y)) = self.pos.get(&key) else {
                continue;
            };
            let is_sel = self.selected_enum.as_deref() == Some(en.name.as_str());
            let is_ref = selected_table.as_ref().is_some_and(|t| {
                t.columns
                    .iter()
                    .any(|c| c.ty.rsplit('.').next().is_some_and(|ty| ty == en.name))
            });
            let on = motion::value(
                SharedString::from(format!("enum-selection:{key}")),
                f32::from(is_sel || is_ref),
                motion::BASE,
                window,
                cx,
            );
            let selected = motion::value(
                SharedString::from(format!("enum-halo:{key}")),
                f32::from(is_sel),
                motion::BASE,
                window,
                cx,
            );
            let dragging = matches!(&self.drag, Some(Drag::Enum { name, .. }) if *name == en.name);
            let lift = motion::value(
                SharedString::from(format!("enum-lift:{key}")),
                f32::from(dragging),
                motion::FAST,
                window,
                cx,
            );
            let appear = self.appearing.get(&key).map_or(1., |t| t.sample(now)[0]);
            let scale = 0.96 + 0.04 * appear;
            let s = |v: f32| px(v * z * scale);
            let en_name = en.name.clone();
            let shown = en.values.iter().take(6);
            let overflow = en.values.len().saturating_sub(6);
            let enum_dim = match &focus_sub {
                Some(sub) => {
                    let used_in_sub = schema.tables.iter().any(|t| {
                        sub.tables.contains(&t.qualified_name())
                            && t.columns
                                .iter()
                                .any(|c| c.ty.rsplit('.').next().is_some_and(|ty| ty == en.name))
                    });
                    if used_in_sub { 1.0 } else { FOCUS_DIM }
                }
                None => 1.0,
            };
            let enum_diff = dv.as_ref().and_then(|v| v.enums.get(&en.name));
            let enum_status = enum_diff.map(|d| d.status);
            let enum_dim = enum_dim * diff_dim(enum_status);
            let value_status = |name: &str| enum_diff.and_then(|d| d.values.get(name).copied());
            let ghost_values = enum_diff
                .map(|d| d.ghost_values.as_slice())
                .unwrap_or_default();
            let card = div()
                .id(SharedString::from(format!("enum-card-{}", en.name)))
                .absolute()
                .left(px(x * z + pan_x + ENUM_W * z * (1. - scale) / 2.))
                .top(px(
                    y * z + pan_y + enum_h(en) * z * (1. - scale) / 2. - 3. * lift
                ))
                .w(s(ENUM_W))
                .rounded(s(CARD_R))
                .border_1()
                .border_color(enum_status.map_or_else(
                    || motion::color(g.edge, g.accent, on),
                    |st| diff_color(g, st),
                ))
                .opacity(appear * enum_dim)
                .shadow({
                    let mut shadow = card_shadow(g.mode);
                    shadow.offset.y += px(4. * lift);
                    shadow.blur_radius += px(8. * lift);
                    shadow.color = shadow.color.opacity(appear.powi(3));
                    let mut sh = vec![shadow];
                    if selected > 0. {
                        let mut halo = sel_ring(g);
                        halo.color = halo.color.opacity(selected * appear.powi(3));
                        sh.push(halo);
                    }
                    if let Some(st) = enum_status {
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
                        if this.tool == Tool::Hand || this.space || this.diff.is_some() {
                            return;
                        }
                        this.interrupt_motion();
                        window.focus(&this.focus, cx);
                        this.select_enum(&en_name);
                        cx.emit(DiagramEvent::SelectEnum(en_name.clone()));
                        let start = this.pos.clone();
                        if this.begin_drag(Drag::Enum {
                            name: en_name.clone(),
                            last: this.to_world(e.position),
                        }) {
                            this.drag_start_pos = Some(start);
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .h(s(HEADER_H))
                        .px(s(12.))
                        .flex()
                        .items_center()
                        .gap(s(9.))
                        .rounded_t(s(CARD_R - 1.))
                        .border_b_1()
                        .border_color(g.edge_soft)
                        .child(Icon::new(IconName::List).size(s(14.)).text_color(g.accent))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(s(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(g.text)
                                .child(en.name.clone()),
                        )
                        .child(badge(
                            "ENUM",
                            gpui_kit::transparent_black(),
                            g.text_faint,
                            z,
                        )),
                )
                .child(
                    div()
                        .py(s(6.))
                        .px(s(14.))
                        .flex()
                        .flex_col()
                        .font_family(FONT_MONO)
                        .text_size(s(12.5))
                        .text_color(g.text_muted)
                        .children(shown.map(|v| {
                            let st = value_status(&v.name);
                            div()
                                .h(s(ENUM_ROW_H))
                                .flex()
                                .items_center()
                                .gap(s(9.))
                                .when_some(st, |d, st| {
                                    d.bg(diff_color(g, st).opacity(DIFF_ROW_TINT))
                                })
                                .child(Icon::new(IconName::Dot).size(s(14.)).text_color(g.accent))
                                .child(div().flex_1().truncate().child(v.name.clone()))
                                .when_some(st, |d, st| {
                                    d.child(
                                        div()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(diff_color(g, st))
                                            .child(st.mark()),
                                    )
                                })
                        }))
                        .children(ghost_values.iter().map(|name| {
                            div()
                                .h(s(ENUM_ROW_H))
                                .flex()
                                .items_center()
                                .gap(s(9.))
                                .opacity(DIFF_GHOST_OPACITY)
                                .bg(g.danger.opacity(DIFF_ROW_TINT))
                                .child(Icon::new(IconName::Dot).size(s(14.)).text_color(g.danger))
                                .child(div().flex_1().truncate().line_through().child(name.clone()))
                                .child(
                                    div()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(g.danger)
                                        .child(DiffStatus::Removed.mark()),
                                )
                        }))
                        .when(en.values.is_empty(), |d| {
                            d.child(
                                div()
                                    .h(s(ENUM_ROW_H))
                                    .flex()
                                    .items_center()
                                    .text_color(g.text_faint)
                                    .child(crate::i18n::t("(sem valores)")),
                            )
                        })
                        .when(overflow > 0, |d| {
                            d.child(
                                div()
                                    .h(s(ENUM_ROW_H))
                                    .flex()
                                    .items_center()
                                    .text_color(g.text_faint)
                                    .child(
                                        crate::i18n::t("+{} a mais")
                                            .replace("{}", &overflow.to_string()),
                                    ),
                            )
                        }),
                );
            out.push(card);
        }
        out
    }

    /// Modo Comparar: cartões fantasma (translúcidos) do que só existe na base (HEAD ou banco).
    pub(super) fn ghost_cards(&self, g: &Glass, f: &Frame) -> Vec<Stateful<Div>> {
        let (z, pan_x, pan_y) = (f.z, f.pan_x, f.pan_y);
        let s = move |v: f32| px(v * z);
        let mut out = Vec::new();
        if let Some(d) = &self.diff {
            let ghost_label = crate::i18n::t(if d.database.is_some() {
                "Só existe no banco: {}"
            } else {
                "Removido desde o HEAD: {}"
            });
            let ghost_card = |id: String, (x, y): (f32, f32), icon: IconName, name: &str| {
                div()
                    .id(SharedString::from(id))
                    .role(Role::Group)
                    .aria_label(ghost_label.replace("{}", name))
                    .absolute()
                    .left(px(x * z + pan_x))
                    .top(px(y * z + pan_y))
                    .rounded(s(CARD_R))
                    .border_1()
                    .border_color(g.danger)
                    .bg(g.card)
                    .opacity(DIFF_GHOST_OPACITY)
                    .child(
                        div()
                            .h(s(HEADER_H))
                            .px(s(12.))
                            .flex()
                            .items_center()
                            .gap(s(9.))
                            .border_b_1()
                            .border_color(g.edge_soft)
                            .child(Icon::new(icon).size(s(14.)).text_color(g.danger))
                            .child(
                                div()
                                    .flex_1()
                                    .truncate()
                                    .text_size(s(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(g.text)
                                    .line_through()
                                    .child(name.to_owned()),
                            )
                            .child(
                                div()
                                    .font_family(FONT_MONO)
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(g.danger)
                                    .child(DiffStatus::Removed.mark()),
                            ),
                    )
            };
            for t in &d.view.removed_tables {
                let qname = t.qualified_name();
                let Some(&p) = d.ghost_tables.get(&qname) else {
                    continue;
                };
                out.push(
                    ghost_card(
                        format!("{ID_DIFF_GHOST_PREFIX}-table-{qname}"),
                        p,
                        IconName::Table2,
                        &qname,
                    )
                    .w(s(CARD_W))
                    .h(s(card_h(t.columns.len())))
                    .child(
                        div()
                            .pt(s(CARD_ROWS_TOP_PAD))
                            .children(t.columns.iter().map(|c| ghost_row(g, &c.name, &c.ty, z))),
                    ),
                );
            }
            for en in &d.view.removed_enums {
                let Some(&p) = d.ghost_enums.get(&en.name) else {
                    continue;
                };
                out.push(
                    ghost_card(
                        format!("{ID_DIFF_GHOST_PREFIX}-enum-{}", en.name),
                        p,
                        IconName::List,
                        &en.name,
                    )
                    .w(s(ENUM_W))
                    .child(
                        div()
                            .pt(s(CARD_ROWS_TOP_PAD))
                            .children(en.values.iter().map(|v| ghost_row(g, &v.name, "", z))),
                    ),
                );
            }
        }
        out
    }

    /// Molduras de grupo (abaixo dos cartões): caixa que envolve as tabelas do grupo.
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI group frame builder; splitting obscures the label hierarchy."
    )]
    pub(super) fn group_frames(
        &self,
        g: &Glass,
        f: &Frame,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let (z, pan_x, pan_y) = (f.z, f.pan_x, f.pan_y);
        let focus_sub = &f.focus_sub;
        let s = move |v: f32| px(v * z);
        let schema = self.drawn_schema();
        let mut out = Vec::new();
        let dark = g.mode == Mode::Dark;
        // grupo recolhido: o bloco substitui a moldura
        let collapsed = self.shown_collapsed();
        let locked = self.layout_locked();
        for gr in schema
            .groups
            .iter()
            .filter(|gr| !collapsed.contains(&gr.name))
        {
            let members: Vec<_> = gr
                .tables
                .iter()
                .filter_map(|t| Some((self.pos.get(t)?, schema.table(t)?)))
                .collect();
            if members.is_empty() {
                continue;
            }
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for ((x, y), t) in &members {
                x0 = x0.min(*x);
                y0 = y0.min(*y);
                x1 = x1.max(x + CARD_W);
                y1 = y1.max(y + card_h(t.columns.len()));
            }
            let pad = GROUP_PAD - 8.;
            let c = gr
                .color
                .as_deref()
                .and_then(hex)
                .unwrap_or_else(|| group_color(schema, &gr.name));
            let group_dim = match &focus_sub {
                Some(sub)
                    if !members
                        .iter()
                        .any(|(_, t)| sub.tables.contains(&t.qualified_name())) =>
                {
                    FOCUS_DIM
                }
                _ => 1.0,
            };
            let name = gr.name.clone();
            let (menu_name, collapse_name) = (gr.name.clone(), gr.name.clone());
            out.push(
                div()
                    .id(SharedString::from(format!("group-{}", gr.name)))
                    .role(Role::Group)
                    .aria_label(crate::i18n::t("Grupo {}").replace("{}", &gr.name))
                    .absolute()
                    .left(s(x0 - pad) + px(pan_x))
                    .top(s(y0 - pad - 8.) + px(pan_y))
                    .w(s(x1 - x0 + 2. * pad))
                    .h(s(y1 - y0 + 2. * pad + 8.))
                    .rounded(s(20.))
                    .border_1()
                    .border_color(c.opacity(if dark { 0.18 } else { 0.22 }))
                    .bg(c.opacity(if dark { 0.06 } else { 0.07 }))
                    .opacity(group_dim)
                    // etiqueta em pílula: ponto, nome, contagem
                    .child(
                        div()
                            .id(SharedString::from(format!("group-label-{}", gr.name)))
                            .absolute()
                            .top(s(12.))
                            .left(s(16.))
                            .h(s(20.))
                            .flex()
                            .items_center()
                            .gap(s(6.))
                            .text_size(s(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c)
                            .when(
                                self.tool == Tool::Select && !self.layout_locked(),
                                gpui_kit::Styled::cursor_move,
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                                    if this.tool == Tool::Hand || this.diff.is_some() {
                                        return;
                                    }
                                    this.interrupt_motion();
                                    window.focus(&this.focus, cx);
                                    let (lx, ly) = this.to_local(e.position);
                                    let at = (
                                        (lx - this.pan.0) / this.zoom,
                                        (ly - this.pan.1) / this.zoom,
                                    );
                                    let start = this.pos.clone();
                                    if this.begin_drag(Drag::Group {
                                        name: name.clone(),
                                        last: at,
                                    }) {
                                        this.drag_start_pos = Some(start);
                                    }
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            )
                            // menu de contexto do grupo: recolher/expandir (seleciona as tabelas)
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                                    if this.diff.is_some() {
                                        return;
                                    }
                                    this.interrupt_motion();
                                    window.focus(&this.focus, cx);
                                    this.select_group_tables(&menu_name);
                                    this.ctx_on = CtxOn::Group;
                                    this.open_context_menu(e.position, window, cx);
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            )
                            .child(Icon::new(IconName::Layers).size(s(13.)))
                            .child(gr.name.clone())
                            .child(
                                div()
                                    .font_family(FONT_MONO)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(s(10.5))
                                    .px(s(6.))
                                    .rounded(s(9.))
                                    .bg(c.opacity(0.14))
                                    .child(members.len().to_string()),
                            )
                            .when(!locked && !f.in_diff, |d| {
                                d.child(
                                    toggle_button(
                                        format!("{ID_GROUP_COLLAPSE_PREFIX}-{}", gr.name),
                                        crate::i18n::t(GROUP_COLLAPSE_BUTTON_ARIA)
                                            .replace("{}", &gr.name),
                                        IconName::ChevronDown,
                                        c,
                                        z,
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                                            this.toggle_group(&collapse_name);
                                            cx.stop_propagation();
                                            cx.notify();
                                        }),
                                    ),
                                )
                            }),
                    ),
            );
        }
        out
    }
}

pub(super) const CARD_R: f32 = 12.;

/// Anel do cartão selecionado.
pub(super) fn sel_ring(g: &Glass) -> BoxShadow {
    BoxShadow {
        color: g.accent.opacity(0.18),
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(3.),
        inset: false,
    }
}

/// Halo do cartão alterado no modo Comparar (cor do status).
pub(super) fn diff_halo(color: Hsla) -> BoxShadow {
    BoxShadow {
        color: color.opacity(DIFF_HALO_ALPHA),
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(DIFF_HALO_SPREAD_PX),
        inset: false,
    }
}

/// Linha fantasma (coluna/valor removido): nome riscado e tipo, sobre o tom de "removido".
pub(super) fn ghost_row(g: &Glass, name: &str, ty: &str, k: f32) -> Div {
    div()
        .h(px(ROW_H * k))
        .px(px(12. * k))
        .flex()
        .items_center()
        .gap(px(8. * k))
        .text_size(px(12.5 * k))
        .bg(g.danger.opacity(DIFF_ROW_TINT))
        .opacity(DIFF_GHOST_OPACITY)
        .child(
            div()
                .flex_1()
                .truncate()
                .line_through()
                .text_color(g.text_muted)
                .child(name.to_owned()),
        )
        .child(
            div()
                .text_size(px(11. * k))
                .font_family(FONT_MONO)
                .text_color(g.text_faint)
                .child(ty.to_owned()),
        )
}

/// Selo mono 600 9.5px (FK, NN, UQ, IDX, ENUM). `k` escala com o zoom (1 fora do mundo).
pub(super) fn badge(label: &'static str, bg: Hsla, fg: Hsla, k: f32) -> Div {
    div()
        .flex_none()
        .h(px(15. * k))
        .flex()
        .items_center()
        .rounded(px(4. * k))
        .bg(bg)
        .text_color(fg)
        .font_family(FONT_MONO)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(9. * k))
        .child(label)
}
