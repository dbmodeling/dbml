//! Modal de Novidades (*What's New*) do Desktop GPUI.

use super::super::{Shell, dialog_bare};
use crate::actions::{CheckForUpdates, QuickSearch, ShowTour, ToggleMinimap};
use crate::constants::{
    GUIDE_ACTION_CHECK_FOR_UPDATES, GUIDE_ACTION_QUICK_SEARCH, GUIDE_ACTION_SHOW_TOUR,
    GUIDE_ACTION_TOGGLE_MINIMAP, WHATS_NEW_DIALOG_MAX_H_PX, WHATS_NEW_DIALOG_W_PX,
};
use crate::glass::Glass;
use crate::guide::{HighlightKind, product_guide};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, WindowExt};
use gpui_kit::*;

/// Resolve o nome de ação do JSON do guia para a ação do Desktop. `None` = ação desconhecida
/// nesta modalidade: o botão "Experimentar" não é exibido.
fn named_action(name: &str) -> Option<Box<dyn Action>> {
    match name {
        GUIDE_ACTION_TOGGLE_MINIMAP => Some(Box::new(ToggleMinimap)),
        GUIDE_ACTION_QUICK_SEARCH => Some(Box::new(QuickSearch)),
        GUIDE_ACTION_SHOW_TOUR => Some(Box::new(ShowTour)),
        GUIDE_ACTION_CHECK_FOR_UPDATES => Some(Box::new(CheckForUpdates)),
        _ => None,
    }
}

impl Shell {
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI modal builder; splitting obscures dialog hierarchy."
    )]
    pub(super) fn open_whats_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tour_step = None;
        self.last_seen_version = Some(env!("CARGO_PKG_VERSION").to_string());
        self.save_prefs();

        let g = Glass::of_scaled(self.mode, self.translucent, self.ui_scale);
        let lang = crate::i18n::current();
        let guide = product_guide();
        let version = env!("CARGO_PKG_VERSION");

        window.open_dialog(cx, move |dialog, _, _| {
            dialog_bare(dialog, &g, WHATS_NEW_DIALOG_W_PX).content(move |content, _, _| {
                let mut list = div().flex().flex_col().gap(px(14.)).px(px(18.)).py(px(12.));
                for rel in &guide.releases {
                    let mut section = div().flex().flex_col().gap(px(8.)).child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .px(px(7.))
                                    .py(px(2.))
                                    .rounded(px(6.))
                                    .bg(g.accent.opacity(0.16))
                                    .text_color(g.accent)
                                    .font_family(crate::glass::FONT_MONO)
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("v{}", rel.version)),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(g.text_faint)
                                    .child(rel.date.clone()),
                            ),
                    );
                    for (hi, h) in rel.highlights.iter().enumerate() {
                        let (badge_txt, badge_color) = match h.kind {
                            HighlightKind::Added => (crate::i18n::t("Novo"), g.ok),
                            HighlightKind::Improved => (crate::i18n::t("Melhorado"), g.accent),
                            HighlightKind::Fixed => (crate::i18n::t("Corrigido"), g.warning),
                        };
                        let mut row = div()
                            .flex()
                            .items_start()
                            .gap(px(10.))
                            .p(px(10.))
                            .rounded(px(9.))
                            .bg(g.input)
                            .border_1()
                            .border_color(g.edge_soft)
                            .child(
                                div()
                                    .px(px(7.))
                                    .py(px(2.))
                                    .rounded(px(99.))
                                    .bg(badge_color.opacity(0.18))
                                    .text_color(badge_color)
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(badge_txt),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.))
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(g.text)
                                            .child(h.title.pick(lang).to_string()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(g.text_muted)
                                            .child(h.detail.pick(lang).to_string()),
                                    ),
                            );
                        if let Some(action) = h.action.as_deref().and_then(named_action) {
                            row = row.child(
                                div()
                                    .id(("wn-try", hi))
                                    .px(px(9.))
                                    .py(px(4.))
                                    .rounded(px(7.))
                                    .border_1()
                                    .border_color(g.edge_strong)
                                    .text_size(px(11.5))
                                    .text_color(g.text)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(g.hover))
                                    .on_click(move |_, window, cx| {
                                        window.close_dialog(cx);
                                        window.dispatch_action(action.boxed_clone(), cx);
                                    })
                                    .child(crate::i18n::t("Experimentar")),
                            );
                        }
                        section = section.child(row);
                    }
                    list = list.child(section);
                }

                content
                    .flex()
                    .flex_col()
                    .max_h(px(WHATS_NEW_DIALOG_MAX_H_PX))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(18.))
                            .pt(px(16.))
                            .pb(px(10.))
                            .border_b_1()
                            .border_color(g.edge_soft)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .text_size(px(15.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(g.text)
                                            .child(
                                                crate::i18n::t("Novidades da versão {}")
                                                    .replace("{}", version),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(g.text_muted)
                                            .child(crate::i18n::t("Histórico de atualizações")),
                                    ),
                            )
                            .child(
                                div()
                                    .id("wn-close")
                                    .size(px(26.))
                                    .rounded(px(6.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(g.text_muted)
                                    .hover(move |s| s.bg(g.hover))
                                    .on_click(|_, window, cx| window.close_dialog(cx))
                                    .child(Icon::new(IconName::X).size(px(14.))),
                            ),
                    )
                    .child(
                        div()
                            .id("wn-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(list),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(18.))
                            .py(px(12.))
                            .border_t_1()
                            .border_color(g.edge_soft)
                            .child(
                                div()
                                    .id("wn-tour")
                                    .px(px(10.))
                                    .py(px(6.))
                                    .rounded(px(7.))
                                    .text_size(px(12.))
                                    .text_color(g.text_muted)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(g.hover).text_color(g.text))
                                    .on_click(|_, window, cx| {
                                        window.close_dialog(cx);
                                        window.dispatch_action(Box::new(ShowTour), cx);
                                    })
                                    .child(crate::i18n::t("Tour guiado")),
                            )
                            .child(
                                div()
                                    .id("wn-ok")
                                    .px(px(14.))
                                    .py(px(6.))
                                    .rounded(px(7.))
                                    .bg(g.accent)
                                    .text_color(gpui_kit::white())
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .on_click(|_, window, cx| window.close_dialog(cx))
                                    .child(crate::i18n::t("Entendi")),
                            ),
                    )
            })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{named_action, product_guide};

    #[test]
    fn acao_desconhecida_nao_resolve_e_todas_do_json_resolvem() {
        assert!(named_action("acao-que-nao-existe").is_none());
        for release in &product_guide().releases {
            for h in &release.highlights {
                if let Some(name) = &h.action {
                    assert!(
                        named_action(name).is_some(),
                        "ação '{name}' do product-guide.json sem handler no Desktop"
                    );
                }
            }
        }
    }
}
