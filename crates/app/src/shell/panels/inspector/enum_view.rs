//! Inspector de um `enum` selecionado: valores (lista, reordenar, adicionar, excluir) e onde é usado.

use super::*;

impl Shell {
    /// Enum selecionado.
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI inspector builder; splitting obscures enum editor hierarchy."
    )]
    pub(super) fn inspector_enum(
        &self,
        g: &Glass,
        en: &schema::EnumDef,
        refs_by: &[(String, String)],
        cx: &mut Context<Self>,
    ) -> (Div, Option<Div>) {
        let block = |label: &'static str, count: Option<usize>| {
            div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(8.))
                .pt(px(4.))
                .pb(px(14.))
                .px(px(14.))
                .border_t_1()
                .border_color(g.edge_soft)
                .child(sec_header(g, label, count, None))
        };
        let editing = self
            .editing
            .as_ref()
            .map(|(t, st, _)| (t.clone(), st.clone()));
        let enum_field = |target: EditTarget, text: String, cx: &mut Context<Self>| -> AnyElement {
            match &editing {
                Some((t, st)) if *t == target => edit_box(g, st),
                _ => {
                    let id = SharedString::from(format!("enum-edit-{target:?}"));
                    let value = text.clone();
                    div()
                        .id(id)
                        .role(Role::Button)
                        .aria_label(crate::i18n::t("Editar {}").replace("{}", &text))
                        .w_full()
                        .px(px(4.))
                        .rounded(px(4.))
                        .truncate()
                        .text_color(g.text)
                        .cursor_text()
                        .hover({
                            let h = g.hover;
                            move |st| st.bg(h)
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.start_edit(target.clone(), value.clone(), window, cx);
                        }))
                        .child(text)
                        .into_any_element()
                }
            }
        };
        let title_el = enum_field(EditTarget::Enum(en.name.clone()), en.name.clone(), cx);
        let mut values_list = div().flex().flex_col().gap(px(2.));
        for (idx, val) in en.values.iter().enumerate() {
            let en_up = en.name.clone();
            let v_up = val.name.clone();
            let en_dn = en.name.clone();
            let v_dn = val.name.clone();
            let en_del = en.name.clone();
            let v_del = val.name.clone();
            let val_el = enum_field(
                EditTarget::EnumVal(en.name.clone(), val.name.clone()),
                val.name.clone(),
                cx,
            );
            values_list = values_list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .h(px(26.))
                    .child(div().flex_1().min_w_0().child(val_el))
                    .when(idx > 0, |d| {
                        d.child(
                            Button::new(SharedString::from(format!("enum-up-{idx}")))
                                .ghost()
                                .xsmall()
                                .icon(IconName::ArrowUp)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.edit_text(false, window, cx, |t| {
                                        dbml_edit::reorder_enum_value(t, &en_up, &v_up, true)
                                    });
                                })),
                        )
                    })
                    .when(idx + 1 < en.values.len(), |d| {
                        d.child(
                            Button::new(SharedString::from(format!("enum-dn-{idx}")))
                                .ghost()
                                .xsmall()
                                .icon(IconName::ArrowDown)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.edit_text(false, window, cx, |t| {
                                        dbml_edit::reorder_enum_value(t, &en_dn, &v_dn, false)
                                    });
                                })),
                        )
                    })
                    .child(
                        trash(
                            g,
                            SharedString::from(format!("enum-del-{idx}")),
                            crate::i18n::t("Excluir valor"),
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.edit_text(false, window, cx, |t| {
                                    dbml_edit::delete_enum_value(t, &en_del, &v_del)
                                });
                            },
                        )),
                    ),
            );
        }
        if let Some((EditTarget::NewEnumVal(target_en), st)) = &editing
            && target_en == &en.name
        {
            values_list = values_list.child(div().py(px(2.)).child(edit_box(g, st)));
        }
        let en_add = en.name.clone();
        values_list = values_list.child(
            div().pt(px(4.)).child(
                Button::new("insp-add-enum-val")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Plus)
                    .label(crate::i18n::t("Adicionar valor"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.start_edit(
                            EditTarget::NewEnumVal(en_add.clone()),
                            String::new(),
                            window,
                            cx,
                        );
                    })),
            ),
        );
        let mut refs_list = div().flex().flex_col().gap(px(2.));
        if refs_by.is_empty() {
            refs_list = refs_list.child(
                div()
                    .px(px(6.))
                    .text_size(TEXT_XS)
                    .text_color(g.text_faint)
                    .child(crate::i18n::t("Nenhuma coluna referencia este enum")),
            );
        } else {
            for (i, (tbl, col)) in refs_by.iter().enumerate() {
                let tbl_click = tbl.clone();
                refs_list = refs_list.child(
                    Self::row(g, SharedString::from(format!("enum-ref-{i}")), false)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.with_diagram(cx, |d| d.focus_table(&tbl_click));
                        }))
                        .child(
                            div()
                                .truncate()
                                .font_family(FONT_MONO)
                                .text_size(px(12.))
                                .text_color(g.text_muted)
                                .child(format!("{tbl}.{col}")),
                        ),
                );
            }
        }
        let n_vals = en.values.len();
        let sub = if n_vals == 1 {
            crate::i18n::t("Enum · 1 valor").to_string()
        } else {
            crate::i18n::t("Enum · {} valores").replace("{}", &n_vals.to_string())
        };
        (
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(14.))
                        .py(px(12.))
                        .border_t_1()
                        .border_color(g.edge_soft)
                        .child(
                            div()
                                .size(px(30.))
                                .rounded(px(8.))
                                .bg(g.link.opacity(0.16))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(IconName::Tag).size(px(15.)).text_color(g.link)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(title_el)
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(g.text_faint)
                                        .child(sub),
                                ),
                        ),
                )
                .child(block(crate::i18n::t("VALORES"), Some(n_vals)).child(values_list))
                .child(
                    block(crate::i18n::t("REFERENCIADO POR"), Some(refs_by.len())).child(refs_list),
                ),
            Some(footer_danger(
                g,
                "insp-del-enum",
                crate::i18n::t("Excluir enum").to_string(),
                crate::i18n::t("Excluir enum"),
                false,
            )),
        )
    }
}
