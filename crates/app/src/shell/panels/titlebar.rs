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

    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI titlebar builder; splitting obscures titlebar hierarchy."
    )]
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
                                self.export_sql_records,
                            ))
                            .child(export_dropdown(
                                g,
                                &self.focus,
                                "export-image-btn",
                                IconName::ImageDown,
                                crate::i18n::t("Exportar imagem (PNG / JPEG / SVG)…"),
                                actions::GROUP_EXPORT_IMAGE,
                                self.export_sql_records,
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
}
