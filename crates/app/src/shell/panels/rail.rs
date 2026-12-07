//! Barra de atividades (rail) à esquerda.

use super::*;

impl Shell {
    /// Barra de atividades (ícones à esquerda), como no VS Code / GitHub Desktop.
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI rail builder; splitting obscures navigation hierarchy."
    )]
    pub(in crate::shell) fn rail(&self, g: &Glass, cx: &mut Context<Self>) -> Div {
        let errors = self.doc().map_or(0, |d| d.counts().0);
        let item = |id: &'static str,
                    icon: IconName,
                    tip: &'static str,
                    action: Box<dyn Action>,
                    is_active: bool,
                    badge: usize| {
            let on = is_active;
            let tip_action = action.boxed_clone();
            // wrapper do tamanho do rail: a barrinha de ativo encosta na borda esquerda
            div()
                .relative()
                .w_full()
                .h(px(34.))
                .flex()
                .justify_center()
                .when(on, |d| {
                    d.child(
                        div()
                            .absolute()
                            .left_0()
                            .top(px(9.))
                            .w(px(2.))
                            .h(px(16.))
                            .rounded(px(2.))
                            .bg(g.accent),
                    )
                })
                .child(
                    div()
                        .id(id)
                        .role(Role::Tab)
                        .aria_label(tip)
                        .relative()
                        .size(px(34.))
                        .rounded(px(9.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(if on { g.text } else { g.text_faint })
                        .when(on, |d| d.bg(g.hover))
                        .hover({
                            let (h, t) = (g.hover, g.text);
                            move |s| s.bg(h).text_color(t)
                        })
                        .active({
                            let a = g.active;
                            move |s| s.bg(a)
                        })
                        .tooltip(move |window, cx| {
                            Tooltip::new(tip)
                                .action(tip_action.as_ref(), Some(actions::CTX))
                                .build(window, cx)
                        })
                        .on_click(move |_, window, cx| {
                            window.dispatch_action(action.boxed_clone(), cx);
                        })
                        .child(Icon::new(icon).size(px(17.)))
                        .when(badge > 0, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .top(px(2.))
                                    .right(px(2.))
                                    .min_w(px(14.))
                                    .h(px(14.))
                                    .px(px(3.))
                                    .rounded_full()
                                    .bg(g.danger)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .font_family(FONT_MONO)
                                    .text_size(px(9.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(gpui_kit::white())
                                    .child(badge.to_string()),
                            )
                        }),
                )
        };
        div()
            .w(RAIL_W)
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.))
            .py(px(8.))
            .bg(g.rail)
            .border_r_1()
            .border_color(g.edge_soft)
            .child(item(
                "rail-files",
                IconName::Folder,
                crate::i18n::t("Arquivos do projeto"),
                Box::new(ShowFiles),
                self.sidebar_open && !self.editor_open && self.pane == Pane::Files,
                0,
            ))
            .child(item(
                "rail-schema",
                IconName::Table2,
                crate::i18n::t("Tabelas"),
                Box::new(ShowSchema),
                self.sidebar_open && !self.editor_open && self.pane == Pane::Schema,
                0,
            ))
            .child(item(
                "rail-problems",
                IconName::TriangleAlert,
                crate::i18n::t("Problemas"),
                Box::new(ShowProblems),
                self.sidebar_open && !self.editor_open && self.pane == Pane::Problems,
                errors,
            ))
            .child(item(
                "rail-editor",
                IconName::Braces,
                "Editor DBML",
                Box::new(ToggleEditor),
                self.editor_open,
                0,
            ))
            .child(item(
                "rail-connect",
                IconName::Database,
                crate::i18n::t("Conectar ao banco"),
                Box::new(ConnectDatabase),
                false,
                0,
            ))
            .child(item(
                "rail-import",
                IconName::FileInput,
                crate::i18n::t("Importar SQL DDL"),
                Box::new(ImportSqlDdl),
                false,
                0,
            ))
            .child(item(
                crate::constants::ID_ACP_RAIL_BTN,
                IconName::WandSparkles,
                crate::i18n::t("Agente ACP"),
                Box::new(ToggleAgentPanel),
                self.agent_open,
                0,
            ))
            .child(div().flex_1())
            .child(self.appearance_popover(g, cx))
            .child(item(
                "rail-keys",
                IconName::Keyboard,
                crate::i18n::t("Atalhos de teclado"),
                Box::new(ShowShortcuts),
                false,
                0,
            ))
            .child(item(
                "rail-palette",
                IconName::Command,
                crate::i18n::t("Paleta de comandos"),
                Box::new(OpenPalette),
                false,
                0,
            ))
    }
}
