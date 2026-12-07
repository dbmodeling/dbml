//! Inspector com várias tabelas selecionadas: resumo, lista, agrupar e tabela associativa.

use super::*;

impl Shell {
    /// Seleção múltipla.
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI inspector builder; splitting obscures multi-selection hierarchy."
    )]
    pub(super) fn inspector_multi(
        &self,
        g: &Glass,
        selection: &[String],
        multi: &[(String, Hsla, Option<String>)],
        cx: &mut Context<Self>,
    ) -> (Div, Option<Div>) {
        let n = selection.len();
        let mut list = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(2.))
            .pt(px(4.))
            .pb(px(12.))
            .px(px(8.))
            .border_t_1()
            .border_color(g.edge_soft)
            .child(
                div()
                    .px(px(6.))
                    .child(sec_header(g, crate::i18n::t("TABELAS"), Some(n), None)),
            );
        for (i, (name, color, grp)) in multi.iter().enumerate() {
            let tbl_click = name.clone();
            list = list.child(
                div()
                    .id(("multi-row", i))
                    .role(Role::Button)
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(30.))
                    .px(px(8.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .hover({
                        let h = g.hover;
                        move |s| s.bg(h)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.with_diagram(cx, |d| d.focus_table(&tbl_click));
                    }))
                    .child(Icon::new(IconName::Table2).size(px(13.)).text_color(*color))
                    .child(
                        div()
                            .font_family(FONT_MONO)
                            .text_size(px(12.5))
                            .text_color(g.text)
                            .child(name.clone()),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .font_family(FONT)
                            .text_size(px(11.5))
                            .text_color(g.text_faint)
                            .child(
                                grp.clone()
                                    .unwrap_or_else(|| crate::i18n::t("sem grupo").into()),
                            ),
                    ),
            );
        }
        let summary = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(14.))
            .py(px(12.))
            .border_t_1()
            .border_color(g.edge_soft)
            .child(
                div()
                    .relative()
                    .w(px(36.))
                    .h(px(30.))
                    .flex_none()
                    .child(
                        div()
                            .absolute()
                            .left(px(8.))
                            .top(px(0.))
                            .size(px(26.))
                            .rounded(px(8.))
                            .bg(g.input)
                            .border_1()
                            .border_color(g.edge_soft),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(0.))
                            .top(px(4.))
                            .size(px(26.))
                            .rounded(px(8.))
                            .bg(g.accent.opacity(0.16))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(IconName::Copy).size(px(13.)).text_color(g.accent)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(g.text)
                            .child(crate::i18n::t("{} tabelas").replace("{}", &n.to_string())),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(g.text_faint)
                            .child(crate::i18n::t("Shift+clique adiciona ou remove")),
                    ),
            );
        let mut acts = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(14.))
            .border_t_1()
            .border_color(g.edge_soft)
            .child(
                div()
                    .id("insp-group")
                    .role(Role::Button)
                    .aria_label(crate::i18n::t("Agrupar seleção"))
                    .h(px(32.))
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .bg(g.accent)
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(gpui_kit::white())
                    .cursor_pointer()
                    .hover({
                        let a = g.accent.opacity(0.88);
                        move |s| s.bg(a)
                    })
                    .tooltip(|window, cx| {
                        Tooltip::new(crate::i18n::t("Agrupar tabelas selecionadas"))
                            .action(&GroupSelection, Some(actions::CTX))
                            .build(window, cx)
                    })
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(GroupSelection), cx);
                    })
                    .child(Icon::new(IconName::Layers).size(px(14.)))
                    .child(crate::i18n::t("Agrupar seleção"))
                    .child(
                        div()
                            .font_family(FONT_MONO)
                            .text_size(px(10.5))
                            .opacity(0.75)
                            .child("Ctrl G"),
                    ),
            );
        if selection.len() == 2 {
            let left = selection[0].clone();
            let right = selection[1].clone();
            let editing_junc = self.editing.as_ref().and_then(|(t, st, _)| {
                (*t == EditTarget::NewJunction(left.clone(), right.clone())).then(|| st.clone())
            });
            let junc_el: AnyElement = if let Some(st) = editing_junc {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(edit_box(g, &st))
                    .child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .child(
                                Button::new(crate::constants::ID_JUNCTION_CONFIRM_BTN)
                                    .xsmall()
                                    .primary()
                                    .label(crate::i18n::t("Criar"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.commit_edit(window, cx);
                                    })),
                            )
                            .child(
                                Button::new(crate::constants::ID_JUNCTION_CANCEL_BTN)
                                    .xsmall()
                                    .ghost()
                                    .label(crate::i18n::t("Cancelar"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.editing = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .into_any_element()
            } else {
                div()
                    .id(crate::constants::ID_CREATE_JUNCTION_BTN)
                    .role(Role::Button)
                    .aria_label(crate::i18n::t("Criar tabela associativa"))
                    .h(px(crate::constants::JUNCTION_BTN_HEIGHT_PX))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(g.edge_soft)
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(g.text)
                    .cursor_pointer()
                    .hover({
                        let h = g.hover;
                        move |s| s.bg(h)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let text = this
                            .doc()
                            .map(|d| d.editor.read(cx).value().to_string())
                            .unwrap_or_default();
                        let suggested = dbml_edit::suggest_junction_name(&text, &left, &right);
                        this.start_edit(
                            EditTarget::NewJunction(left.clone(), right.clone()),
                            suggested,
                            window,
                            cx,
                        );
                    }))
                    .child(Icon::new(IconName::Link2).size(px(13.)))
                    .child(crate::i18n::t("Criar tabela associativa"))
                    .into_any_element()
            };
            acts = acts.child(junc_el);
        }
        (
            div()
                .flex()
                .flex_col()
                .child(summary)
                .child(list)
                .child(acts),
            Some(footer_danger(
                g,
                "insp-del-multi",
                crate::i18n::t("Excluir {} tabelas").replace("{}", &n.to_string()),
                crate::i18n::t("Excluir tabelas selecionadas"),
                false,
            )),
        )
    }
}
