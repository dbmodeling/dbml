//! Barra de título: nome do projeto, abas, alternador de vista e botões de janela.

use super::menus::{export_dropdown, main_menu_items};
use super::*;

impl Shell {
    // ---- partes da tela ----

    pub(in crate::shell) fn project_name(&self) -> String {
        self.project
            .as_deref()
            .or_else(|| self.doc().and_then(|d| d.path.as_deref()?.parent()))
            .and_then(|p| p.file_name())
            .map_or_else(
                || "dbm-proj".to_string(),
                |n| n.to_string_lossy().into_owned(),
            )
    }

    pub(in crate::shell) fn titlebar(
        &self,
        g: &Glass,
        maximized: bool,
        compact: bool,
        inspector: (bool, bool),
        cx: &mut Context<Self>,
    ) -> Div {
        let (inspector_shown, has_selection) = inspector;
        let has_file = !self.docs.is_empty();
        let left_open = self.sidebar_open || self.editor_open;
        let tabs = self.render_tabs(g, cx);

        let proj_name = self.project_name();
        let main_menu = div().mr(px(10.)).flex_none().child(
            Button::new("main-menu")
                .ghost()
                .small()
                .h(px(30.))
                .pl(px(5.))
                .pr(px(8.))
                .rounded(px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .child(img("brand/icon-64.png").size(px(20.)).rounded(px(6.)))
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(g.text)
                                .child(proj_name),
                        )
                        .child(
                            Icon::new(IconName::ChevronDown)
                                .size(px(12.))
                                .text_color(g.text_faint),
                        ),
                )
                .tooltip(crate::i18n::t("Menu do projeto"))
                .map(|button| {
                    motion::dropdown(
                        "project-menu-motion",
                        button,
                        Anchor::TopLeft,
                        self.focus.clone(),
                        main_menu_items,
                    )
                }),
        );
        let theme_icon = if self.mode == Mode::Dark {
            IconName::Moon
        } else {
            IconName::Sun
        };
        let divider = || div().flex_none().w(px(1.)).h(px(18.)).bg(g.edge_soft);
        let diag_active = has_file && !self.editor_open;
        let split_active = self.editor_open && !self.code_only;
        let bar = div()
            .h(TITLEBAR_H)
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(16.))
            .pr(px(10.))
            // translúcido: a raiz já pinta `chrome`; repetir aqui dobraria o alfa
            .when(!g.translucent, |d| d.bg(g.chrome))
            .border_b_1()
            .border_color(g.edge_soft)
            .child(
                div()
                    .id("title-sidebar")
                    .role(Role::Button)
                    .aria_label(crate::i18n::t("Alternar painel lateral"))
                    .size(px(28.))
                    .rounded(px(7.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_color(if left_open { g.text } else { g.text_faint })
                    .when(left_open, |d| d.bg(g.hover))
                    .hover({
                        let (h, t) = (g.hover, g.text);
                        move |s| s.bg(h).text_color(t)
                    })
                    .tooltip(|window, cx| {
                        Tooltip::new(crate::i18n::t("Alternar painel lateral"))
                            .action(&ToggleSidebar, Some(actions::CTX))
                            .build(window, cx)
                    })
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleSidebar), cx))
                    .child(Icon::new(IconName::PanelLeft).size(px(16.))),
            )
            .child(divider().mx(px(6.)))
            .child(main_menu)
            .child(tabs)
            .child(
                div()
                    .id("titlebar-drag")
                    .window_control_area(WindowControlArea::Drag)
                    .flex_1()
                    .h_full()
                    .when(cfg!(not(windows)), |d| {
                        d.on_double_click(|_, window, _| window.zoom_window())
                            .on_mouse_down_out(cx.listener(|this, _, _, _| {
                                this.dragging_window = false;
                            }))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, _| {
                                    this.dragging_window = true;
                                }),
                            )
                            .on_mouse_down(MouseButton::Right, |ev, window, _| {
                                window.show_window_menu(ev.position);
                            })
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|this, _, _, _| {
                                    this.dragging_window = false;
                                }),
                            )
                            .on_mouse_move(cx.listener(|this, _, window, _| {
                                if this.dragging_window {
                                    this.dragging_window = false;
                                    window.start_window_move();
                                }
                            }))
                    }),
            )
            .children(self.update_control(g, compact, cx))
            .child(
                div()
                    .id("palette-pill")
                    .role(Role::Button)
                    .aria_label(crate::i18n::t("Buscar tabelas, colunas, comandos (Ctrl+K)"))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(SP_SM)
                    .h(px(28.))
                    .w(if compact { px(28.) } else { px(250.) })
                    .rounded(if compact { px(7.) } else { px(8.) })
                    .when(compact, |d| {
                        d.justify_center().tooltip(|window, cx| {
                            Tooltip::new(crate::i18n::t("Buscar tabelas, colunas, comandos"))
                                .action(&OpenPalette, Some(actions::CTX))
                                .build(window, cx)
                        })
                    })
                    .when(!compact, |d| {
                        d.px(px(10.))
                            .border_1()
                            .border_color(g.edge_soft)
                            .bg(g.input)
                    })
                    .text_size(px(12.5))
                    .text_color(g.text_faint)
                    .cursor_pointer()
                    .hover({
                        let (h, t) = (g.hover, g.text);
                        move |s| s.bg(h).text_color(t)
                    })
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenPalette), cx))
                    .child(Icon::new(IconName::Search).size(if compact {
                        px(15.)
                    } else {
                        px(14.)
                    }))
                    .when(!compact, |d| {
                        d.child(
                            div()
                                .flex_1()
                                .truncate()
                                .child(crate::i18n::t("Buscar tabelas, colunas, comandos…")),
                        )
                        .child(
                            div()
                                .px(px(5.))
                                .py(px(1.))
                                .rounded(px(4.))
                                .border_1()
                                .border_color(g.edge_soft)
                                .font_family(FONT_MONO)
                                .text_size(px(10.5))
                                .child("Ctrl K"),
                        )
                    }),
            )
            .child(divider().mx(px(6.)))
            .child(Self::render_view_switcher(g, diag_active, split_active, cx))
            // quatro ações: DBML, código, imagem, tema
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .ml(px(4.))
                    .child(
                        div()
                            .relative()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .child(
                                Button::new("save-dbml-btn")
                                    .ghost()
                                    .small()
                                    .w(px(28.))
                                    .h(px(28.))
                                    .rounded(px(7.))
                                    .icon(
                                        Icon::new(IconName::FileDown)
                                            .size(px(15.))
                                            .text_color(g.text_faint),
                                    )
                                    .tooltip_with_action(
                                        crate::i18n::t("Exportar DBML"),
                                        &SaveFile,
                                        Some(actions::CTX),
                                    )
                                    .on_click(|_, window, cx| {
                                        window.dispatch_action(Box::new(SaveFile), cx);
                                    }),
                            )
                            .child(export_dropdown(
                                g,
                                &self.focus,
                                "export-code-btn",
                                IconName::DatabaseZap,
                                crate::i18n::t("Exportar código (SQL / Mermaid)…"),
                                actions::GROUP_EXPORT_CODE,
                            ))
                            .child(export_dropdown(
                                g,
                                &self.focus,
                                "export-image-btn",
                                IconName::ImageDown,
                                crate::i18n::t("Exportar imagem (PNG / JPEG / SVG)…"),
                                actions::GROUP_EXPORT_IMAGE,
                            ))
                            .child(crate::shell::guide_ui::track_tour_anchor(
                                crate::guide::TourTarget::ExportBtn,
                                self.tour_bounds.clone(),
                            )),
                    )
                    .child(
                        Button::new("theme-toggle")
                            .ghost()
                            .small()
                            .w(px(28.))
                            .h(px(28.))
                            .rounded(px(7.))
                            .icon(Icon::new(theme_icon).size(px(15.)).text_color(g.text_faint))
                            .tooltip_with_action(
                                crate::i18n::t("Alternar tema"),
                                &ToggleTheme,
                                Some(actions::CTX),
                            )
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(ToggleTheme), cx);
                            }),
                    ),
            )
            .child(
                div()
                    .id("title-inspector")
                    .role(Role::Button)
                    .aria_label(crate::i18n::t("Alternar inspector"))
                    .relative()
                    .ml(px(2.))
                    .size(px(28.))
                    .rounded(px(7.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_color(if inspector_shown {
                        g.text
                    } else {
                        g.text_faint
                    })
                    .when(inspector_shown, |d| d.bg(g.hover))
                    .hover({
                        let (h, t) = (g.hover, g.text);
                        move |s| s.bg(h).text_color(t)
                    })
                    .tooltip(|window, cx| {
                        Tooltip::new(crate::i18n::t("Alternar inspector"))
                            .action(&ToggleInspector, Some(actions::CTX))
                            .build(window, cx)
                    })
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(ToggleInspector), cx);
                    })
                    .child(Icon::new(IconName::PanelRight).size(px(16.)))
                    .when(has_selection && !inspector_shown && has_file, |d| {
                        d.child(
                            div()
                                .absolute()
                                .right(px(3.))
                                .top(px(3.))
                                .size(px(6.))
                                .rounded_full()
                                .bg(g.accent),
                        )
                    }),
            )
            .child(divider().ml(px(6.)).mr(px(4.)));
        Self::render_window_captions(g, maximized, bar)
    }

    /// Abas dos arquivos abertos + botão de novo arquivo.
    fn render_tabs(&self, g: &Glass, cx: &mut Context<Self>) -> Div {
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
    fn render_view_switcher(
        g: &Glass,
        diag_active: bool,
        split_active: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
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
    }

    /// Botões de janela (minimizar, maximizar/restaurar, fechar) no fim da barra.
    fn render_window_captions(g: &Glass, maximized: bool, mut bar: Div) -> Div {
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
