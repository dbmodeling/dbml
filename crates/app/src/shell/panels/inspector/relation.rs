//! Inspector de uma relação (`Ref`) selecionada: cardinalidade, ON DELETE/UPDATE e tabela associativa M:N.

use super::*;

impl Shell {
    /// Relação selecionada.
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI inspector builder; splitting obscures relation editor hierarchy."
    )]
    pub(super) fn inspector_relation(
        &self,
        g: &Glass,
        r: &schema::Ref,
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
        let mut card_row = div().flex().flex_wrap().gap(px(6.));
        for &kind in schema::RefKind::ALL {
            let active = r.kind == kind;
            let label = match kind {
                schema::RefKind::ManyToOne => "N:1 (>)",
                schema::RefKind::OneToMany => "1:N (<)",
                schema::RefKind::OneToOne => "1:1 (-)",
                schema::RefKind::ManyToMany => "N:N (<>)",
            };
            let rf = r.clone();
            let btn = Button::new(SharedString::from(format!("ref-kind-{label}")))
                .xsmall()
                .label(label);
            let btn = if active { btn.primary() } else { btn.ghost() };
            card_row = card_row.child(btn.on_click(cx.listener(move |this, _, window, cx| {
                let ft = rf.from.qualified_table();
                let fc = rf.from.column.clone();
                let tt = rf.to.qualified_table();
                let tc = rf.to.column.clone();
                let update = dbml_edit::RefUpdate {
                    kind,
                    on_delete: rf.on_delete,
                    on_update: rf.on_update,
                };
                this.edit_text(false, window, cx, |t| {
                    Some(dbml_edit::update_ref(t, (&ft, &fc), (&tt, &tc), update))
                });
            })));
        }

        let build_action_row =
            |is_delete: bool, current: Option<schema::RefAction>, cx: &mut Context<Self>| {
                let mut row = div().flex().flex_wrap().gap(px(6.));
                let choices: [Option<schema::RefAction>; 6] = [
                    None,
                    Some(schema::RefAction::NoAction),
                    Some(schema::RefAction::Restrict),
                    Some(schema::RefAction::Cascade),
                    Some(schema::RefAction::SetNull),
                    Some(schema::RefAction::SetDefault),
                ];
                for action in choices {
                    let active = current == action;
                    let label = action.map_or("None", schema::RefAction::as_dbml_str);
                    let id = SharedString::from(format!(
                        "ref-{}-{label}",
                        if is_delete { "del" } else { "upd" }
                    ));
                    let rf = r.clone();
                    let btn = Button::new(id).xsmall().label(label);
                    let btn = if active { btn.primary() } else { btn.ghost() };
                    row = row.child(btn.on_click(cx.listener(move |this, _, window, cx| {
                        let ft = rf.from.qualified_table();
                        let fc = rf.from.column.clone();
                        let tt = rf.to.qualified_table();
                        let tc = rf.to.column.clone();
                        let update = dbml_edit::RefUpdate {
                            kind: rf.kind,
                            on_delete: if is_delete { action } else { rf.on_delete },
                            on_update: if is_delete { rf.on_update } else { action },
                        };
                        this.edit_text(false, window, cx, |t| {
                            Some(dbml_edit::update_ref(t, (&ft, &fc), (&tt, &tc), update))
                        });
                    })));
                }
                row
            };

        let del_row = build_action_row(true, r.on_delete, cx);
        let upd_row = build_action_row(false, r.on_update, cx);

        let junction_sec = (r.kind == schema::RefKind::ManyToMany).then(|| {
            let left = r.from.qualified_table();
            let right = r.to.qualified_table();
            let editing_junc = self.editing.as_ref().and_then(|(t, st, _)| {
                (*t == EditTarget::NewJunction(left.clone(), right.clone())).then(|| st.clone())
            });
            let body: AnyElement = if let Some(st) = editing_junc {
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
                Button::new(crate::constants::ID_CREATE_JUNCTION_BTN)
                    .xsmall()
                    .primary()
                    .label(crate::i18n::t("Criar tabela associativa"))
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
                    .into_any_element()
            };
            block(crate::i18n::t("TABELA ASSOCIATIVA"), None).child(body)
        });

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
                                .bg(g.accent.opacity(0.16))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    Icon::new(IconName::Link2)
                                        .size(px(15.))
                                        .text_color(g.accent),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .font_family(FONT_MONO)
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(g.text)
                                        .truncate()
                                        .child(format!(
                                            "{}.{}",
                                            r.from.qualified_table(),
                                            r.from.column
                                        )),
                                )
                                .child(
                                    div()
                                        .font_family(FONT_MONO)
                                        .text_size(px(11.5))
                                        .text_color(g.text_faint)
                                        .truncate()
                                        .child(format!(
                                            "→ {}.{}",
                                            r.to.qualified_table(),
                                            r.to.column
                                        )),
                                ),
                        ),
                )
                .child(block(crate::i18n::t("CARDINALIDADE"), None).child(card_row))
                .when_some(junction_sec, gpui_kit::ParentElement::child)
                .child(block(crate::i18n::t("AO EXCLUIR"), None).child(del_row))
                .child(block(crate::i18n::t("AO ATUALIZAR"), None).child(upd_row)),
            Some(footer_danger(
                g,
                "insp-del-ref",
                crate::i18n::t("Excluir relação e coluna FK").to_string(),
                crate::i18n::t("Excluir relação e coluna FK"),
                false,
            )),
        )
    }
}
