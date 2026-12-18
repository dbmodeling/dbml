//! Subcomponentes da barra de título: faixa de abas, seletor de visão e botões de janela.

use super::*;

impl Shell {
    pub(super) fn render_tabs(&self, g: &Glass, cx: &mut Context<Self>) -> Div {
        let mut tabs = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .min_w_0()
            .flex_shrink(1.0)
            .overflow_x_hidden();
        for (i, doc) in self.docs.iter().enumerate() {
            let on = i == self.active;
            tabs = tabs.child(
                div()
                    .id(("tab", i))
                    .role(Role::Tab)
                    .aria_label(doc.title.clone())
                    .group("tab")
                    .h(px(30.))
                    .max_w(px(220.))
                    .min_w(px(70.))
                    .flex_shrink(1.0)
                    .pl(px(10.))
                    .pr(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(8.))
                    .text_size(px(12.5))
                    .text_color(if on { g.text } else { g.text_faint })
                    .when(on, |d| d.bg(g.sel).shadow(sel_shadow(g.mode)))
                    .when(!on, |d| {
                        let h = g.hover;
                        d.hover(move |s| s.bg(h))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.active = i;
                        this.fk_pick = None;
                        this.save_session(cx);
                        cx.notify();
                    }))
                    // clique do meio fecha a aba (como em navegadores e no Zed)
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _, window, cx| this.close_tab_at(i, window, cx)),
                    )
                    .child(
                        Icon::new(IconName::FileCode)
                            .size(px(14.))
                            .text_color(if on { g.accent } else { g.text_faint }),
                    )
                    .child(div().truncate().child(doc.title.clone()))
                    .child(
                        div()
                            .id(("tab-close", i))
                            .role(Role::Button)
                            .aria_label(crate::i18n::t("Fechar aba"))
                            .size(px(16.))
                            .rounded(px(4.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover({
                                let h = g.hover;
                                move |s| s.bg(h)
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_tab_at(i, window, cx);
                            }))
                            // alterado: ponto; senão o X (visível na aba ativa ou no hover)
                            .child(if doc.dirty {
                                div()
                                    .size(px(7.))
                                    .rounded_full()
                                    .bg(g.accent)
                                    .into_any_element()
                            } else {
                                div()
                                    .when(!on, |d| {
                                        d.invisible().group_hover("tab", gpui_kit::Styled::visible)
                                    })
                                    .child(
                                        Icon::new(IconName::X)
                                            .size(px(12.))
                                            .text_color(g.text_faint),
                                    )
                                    .into_any_element()
                            }),
                    ),
            );
        }
        tabs = tabs.child(
            div()
                .id("tab-new")
                .role(Role::Button)
                .aria_label(crate::i18n::t("Novo arquivo"))
                .size(px(28.))
                .rounded(px(7.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(g.text_faint)
                .hover({
                    let (h, t) = (g.hover, g.text);
                    move |s| s.bg(h).text_color(t)
                })
                .tooltip(|window, cx| {
                    Tooltip::new(crate::i18n::t("Novo arquivo"))
                        .action(&NewFile, Some(actions::CTX))
                        .build(window, cx)
                })
                .on_click(|_, window, cx| window.dispatch_action(Box::new(NewFile), cx))
                .child(Icon::new(IconName::Plus).size(px(14.))),
        );
        tabs
    }

    /// Alternador de vista (Diagrama / Dividido).
    pub(super) fn render_view_switcher(
        g: &Glass,
        diag_active: bool,
        split_active: bool,
        tour_bounds: crate::shell::guide_ui::TourBoundsMap,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .relative()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(8.))
            .bg(g.input)
            .child(
                div()
                    .id("view-diagram")
                    .role(Role::Button)
                    .aria_label(crate::i18n::t("Diagrama"))
                    .w(px(30.))
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(diag_active, |d| d.bg(g.sel).shadow(sel_shadow(g.mode)))
                    .text_color(if diag_active { g.text } else { g.text_faint })
                    .hover({
                        let t = g.text;
                        move |s| s.text_color(t)
                    })
                    .tooltip(|window, cx| {
                        Tooltip::new(crate::i18n::t("Diagrama"))
                            .action(&ShowDiagramView, Some(actions::CTX))
                            .build(window, cx)
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.set_view(View::Diagram, cx)))
                    .child(Icon::new(IconName::Workflow).size(px(14.))),
            )
            .child(
                div()
                    .id("view-split")
                    .role(Role::Button)
                    .aria_label(crate::i18n::t("Dividido · DBML"))
                    .w(px(30.))
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(split_active, |d| d.bg(g.sel).shadow(sel_shadow(g.mode)))
                    .text_color(if split_active { g.text } else { g.text_faint })
                    .hover({
                        let t = g.text;
                        move |s| s.text_color(t)
                    })
                    .tooltip(|window, cx| {
                        Tooltip::new(crate::i18n::t("Dividido · DBML"))
                            .action(&ToggleEditor, Some(actions::CTX))
                            .build(window, cx)
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.set_view(View::Split, cx)))
                    .child(Icon::new(IconName::Columns2).size(px(14.))),
            )
            .child(crate::shell::guide_ui::track_tour_anchor(
                crate::guide::TourTarget::ViewSwitcher,
                tour_bounds,
            ))
    }

    /// Botões de janela (minimizar, maximizar/restaurar, fechar) no fim da barra.
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI caption builder; splitting obscures platform controls."
    )]
    pub(super) fn render_window_captions(g: &Glass, maximized: bool, mut bar: Div) -> Div {
        #[cfg(windows)]
        {
            // botões nativos do Windows: glifos da fonte do sistema, 46 px, fechar vermelho
            let font = crate::platform::caption_font();
            let caption = |id: &'static str,
                           label: &'static str,
                           area: WindowControlArea,
                           glyph: &'static str,
                           close: bool| {
                let (hover, ink) = (if close { CAPTION_CLOSE } else { g.hover }, g.text_muted);
                let hover_ink = if close { gpui_kit::white() } else { g.text };
                div()
                    .id(id)
                    .role(Role::Button)
                    .aria_label(label)
                    .window_control_area(area)
                    .occlude()
                    .w(px(46.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_family(font)
                    .text_size(px(10.))
                    .text_color(ink)
                    .hover(move |s| s.bg(hover).text_color(hover_ink))
                    .active(move |s| s.bg(hover.opacity(0.8)))
                    .child(glyph)
            };
            let (max_label, max_glyph) = if maximized {
                (crate::i18n::t("Restaurar"), "\u{e923}")
            } else {
                (crate::i18n::t("Maximizar"), "\u{e922}")
            };
            bar = bar.child(
                div()
                    .h_full()
                    .flex_none()
                    .flex()
                    .child(caption(
                        "cap-min",
                        crate::i18n::t("Minimizar"),
                        WindowControlArea::Min,
                        "\u{e921}",
                        false,
                    ))
                    .child(caption(
                        "cap-max",
                        max_label,
                        WindowControlArea::Max,
                        max_glyph,
                        false,
                    ))
                    .child(caption(
                        "cap-close",
                        crate::i18n::t("Fechar"),
                        WindowControlArea::Close,
                        "\u{e8bb}",
                        true,
                    )),
            );
        }
        #[cfg(not(windows))]
        {
            let (max_label, max_icon) = if maximized {
                (crate::i18n::t("Restaurar"), IconName::WindowRestore)
            } else {
                (crate::i18n::t("Maximizar"), IconName::WindowMaximize)
            };

            bar = bar.child(
                div()
                    .h_full()
                    .flex_none()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .id("cap-min")
                            .role(Role::Button)
                            .aria_label(crate::i18n::t("Minimizar"))
                            .occlude()
                            .w(px(44.))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(g.text_muted)
                            .hover({
                                let h = g.hover;
                                let ink = g.text;
                                move |s| s.bg(h).text_color(ink)
                            })
                            .active({
                                let h = g.hover;
                                move |s| s.bg(h.opacity(0.8))
                            })
                            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                            })
                            .on_click(|_, window, cx| {
                                cx.stop_propagation();
                                window.minimize_window();
                            })
                            .child(Icon::new(IconName::WindowMinimize).small()),
                    )
                    .child(
                        div()
                            .id("cap-max")
                            .role(Role::Button)
                            .aria_label(max_label)
                            .occlude()
                            .w(px(44.))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(g.text_muted)
                            .hover({
                                let h = g.hover;
                                let ink = g.text;
                                move |s| s.bg(h).text_color(ink)
                            })
                            .active({
                                let h = g.hover;
                                move |s| s.bg(h.opacity(0.8))
                            })
                            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                            })
                            .on_click(|_, window, cx| {
                                cx.stop_propagation();
                                window.zoom_window();
                            })
                            .child(Icon::new(max_icon).small()),
                    )
                    .child(
                        div()
                            .id("cap-close")
                            .role(Role::Button)
                            .aria_label(crate::i18n::t("Fechar"))
                            .occlude()
                            .w(px(46.))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(g.text_muted)
                            .hover(move |s| s.bg(CAPTION_CLOSE).text_color(gpui_kit::white()))
                            .active(move |s| s.bg(CAPTION_CLOSE.opacity(0.8)))
                            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                            })
                            .on_click(|_, window, cx| {
                                cx.stop_propagation();
                                window.dispatch_action(Box::new(Quit), cx);
                            })
                            .child(Icon::new(IconName::WindowClose).small()),
                    ),
            );
        }
        bar
    }
}
