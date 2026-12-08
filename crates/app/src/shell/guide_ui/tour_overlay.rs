//! Overlay do Tour Guiado (*Spotlight Tour*): fundo spotlight, seta e card do passo.

use super::super::Shell;
use super::{ArrowSide, compute_card_layout};
use crate::constants::{
    TOUR_ARROW_BADGE_SIZE_PX, TOUR_ARROW_HALF_PX, TOUR_ARROW_INSET_PX, TOUR_ARROW_OVERHANG_PX,
    TOUR_CARD_H_PX, TOUR_CARD_W_PX, TOUR_HOLE_PAD_PX, TOUR_MIN_VIEWPORT_H_PX,
    TOUR_MIN_VIEWPORT_W_PX,
};
use crate::glass::Glass;
use crate::guide::{TourPlacement, product_guide};
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::*;

impl Shell {
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI tour builder; splitting obscures overlay hierarchy."
    )]
    pub(in crate::shell) fn render_tour_overlay(
        &self,
        g: &Glass,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let idx = self.tour_step?;
        let guide = product_guide();
        let step = guide.tour.get(idx)?;
        let total = guide.tour.len();
        let is_last = idx + 1 >= total;
        let lang = crate::i18n::current();

        let vp = window.viewport_size();
        let vp_w = f32::from(vp.width).max(TOUR_MIN_VIEWPORT_W_PX);
        let vp_h = f32::from(vp.height).max(TOUR_MIN_VIEWPORT_H_PX);

        let rect = if step.placement == TourPlacement::Center {
            None
        } else {
            self.tour_bounds.borrow().rects.get(&step.target).copied()
        };
        let card_pos = compute_card_layout(rect, step.placement, vp_w, vp_h);

        let mut layer = div()
            .id("tour-overlay")
            .absolute()
            .inset_0()
            .on_key_down(cx.listener(
                |this, e: &KeyDownEvent, _, cx| match e.keystroke.key.as_str() {
                    "escape" => this.finish_tour(cx),
                    "right" | "enter" => this.step_tour(1, cx),
                    "left" => this.step_tour(-1, cx),
                    _ => {}
                },
            ));

        // Fundo escurecido: 4 retângulos ao redor do alvo (efeito spotlight) ou scrim único.
        if let Some(r) = rect {
            let hx = (r.x - TOUR_HOLE_PAD_PX).max(0.0);
            let hy = (r.y - TOUR_HOLE_PAD_PX).max(0.0);
            let hw = (r.w + TOUR_HOLE_PAD_PX * 2.0).min(vp_w - hx).max(0.0);
            let hh = (r.h + TOUR_HOLE_PAD_PX * 2.0).min(vp_h - hy).max(0.0);
            let right_x = (hx + hw).min(vp_w);
            let bottom_y = (hy + hh).min(vp_h);

            layer = layer
                .child(
                    div()
                        .absolute()
                        .left(px(0.))
                        .top(px(0.))
                        .w(px(vp_w))
                        .h(px(hy))
                        .bg(g.scrim),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(0.))
                        .top(px(bottom_y))
                        .w(px(vp_w))
                        .h(px((vp_h - bottom_y).max(0.)))
                        .bg(g.scrim),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(0.))
                        .top(px(hy))
                        .w(px(hx))
                        .h(px(hh))
                        .bg(g.scrim),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(right_x))
                        .top(px(hy))
                        .w(px((vp_w - right_x).max(0.)))
                        .h(px(hh))
                        .bg(g.scrim),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(hx))
                        .top(px(hy))
                        .w(px(hw))
                        .h(px(hh))
                        .rounded(px(10.))
                        .border_2()
                        .border_color(g.accent),
                );
        } else {
            layer = layer.child(div().absolute().inset_0().bg(g.scrim));
        }

        // Indicador visual da seta apontando do card para o alvo
        let arrow_icon = match card_pos.arrow {
            ArrowSide::Top => Some((
                IconName::ChevronUp,
                card_pos.x + card_pos.arrow_offset - TOUR_ARROW_HALF_PX,
                card_pos.y - TOUR_ARROW_OVERHANG_PX,
            )),
            ArrowSide::Bottom => Some((
                IconName::ChevronDown,
                card_pos.x + card_pos.arrow_offset - TOUR_ARROW_HALF_PX,
                card_pos.y + TOUR_CARD_H_PX - TOUR_ARROW_INSET_PX,
            )),
            ArrowSide::Left => Some((
                IconName::ChevronLeft,
                card_pos.x - TOUR_ARROW_OVERHANG_PX,
                card_pos.y + card_pos.arrow_offset - TOUR_ARROW_HALF_PX,
            )),
            ArrowSide::Right => Some((
                IconName::ChevronRight,
                card_pos.x + TOUR_CARD_W_PX - TOUR_ARROW_INSET_PX,
                card_pos.y + card_pos.arrow_offset - TOUR_ARROW_HALF_PX,
            )),
            ArrowSide::None => None,
        };
        if let Some((ic, ax, ay)) = arrow_icon {
            layer = layer.child(
                div()
                    .absolute()
                    .left(px(ax))
                    .top(px(ay))
                    .size(px(TOUR_ARROW_BADGE_SIZE_PX))
                    .rounded(px(99.))
                    .bg(g.accent)
                    .text_color(gpui_kit::white())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(ic).size(px(12.))),
            );
        }

        let progress = crate::i18n::t("Passo {} de {}")
            .replacen("{}", &(idx + 1).to_string(), 1)
            .replacen("{}", &total.to_string(), 1);

        let mut dots = div().flex().items_center().gap(px(5.));
        for i in 0..total {
            dots = dots.child(
                div()
                    .h(px(6.))
                    .w(px(if i == idx { 16. } else { 6. }))
                    .rounded(px(99.))
                    .bg(if i == idx { g.accent } else { g.edge_strong }),
            );
        }

        let g_hover = g.hover;
        let g_text = g.text;
        let g_muted = g.text_muted;
        let g_edge_strong = g.edge_strong;

        let mut btns = div().flex().items_center().gap(px(6.)).child(
            div()
                .id("tour-skip")
                .px(px(9.))
                .py(px(5.))
                .rounded(px(7.))
                .text_size(px(12.))
                .text_color(g_muted)
                .cursor_pointer()
                .hover(move |s| s.bg(g_hover).text_color(g_text))
                .on_click(cx.listener(|this, _, _, cx| this.finish_tour(cx)))
                .child(crate::i18n::t("Pular")),
        );
        if idx > 0 {
            btns = btns.child(
                div()
                    .id("tour-prev")
                    .px(px(9.))
                    .py(px(5.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(g_edge_strong)
                    .text_size(px(12.))
                    .text_color(g_text)
                    .cursor_pointer()
                    .hover(move |s| s.bg(g_hover))
                    .on_click(cx.listener(|this, _, _, cx| this.step_tour(-1, cx)))
                    .child(crate::i18n::t("Anterior")),
            );
        }
        btns = btns.child(
            div()
                .id("tour-next")
                .px(px(12.))
                .py(px(5.))
                .rounded(px(7.))
                .bg(g.accent)
                .text_color(gpui_kit::white())
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| this.step_tour(1, cx)))
                .child(crate::i18n::t(if is_last {
                    "Concluir"
                } else {
                    "Próximo"
                })),
        );

        let card = div()
            .id("tour-card")
            .absolute()
            .left(px(card_pos.x))
            .top(px(card_pos.y))
            .w(px(TOUR_CARD_W_PX))
            .p(px(16.))
            .rounded(px(12.))
            .bg(g.modal.alpha(1.))
            .border_1()
            .border_color(g.edge_strong)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(g.accent)
                            .child(progress.to_uppercase()),
                    )
                    .child(
                        div()
                            .id("tour-x")
                            .size(px(22.))
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(g_muted)
                            .hover(move |s| s.bg(g_hover))
                            .on_click(cx.listener(|this, _, _, cx| this.finish_tour(cx)))
                            .child(Icon::new(IconName::X).size(px(13.))),
                    ),
            )
            .child(
                div()
                    .text_size(px(14.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(g.text)
                    .child(step.title.pick(lang).to_string()),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(g.text_muted)
                    .child(step.body.pick(lang).to_string()),
            )
            .child(
                div()
                    .pt(px(6.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(dots)
                    .child(btns),
            );

        Some(layer.child(card).into_any_element())
    }
}
