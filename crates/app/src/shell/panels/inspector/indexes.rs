//! Seção ÍNDICES do inspector: lista, adicionar/excluir, chips de coluna, tipo e unique/pk.

use super::*;

impl Shell {
    /// Seção ÍNDICES da tabela selecionada.
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI inspector builder; splitting obscures index editor hierarchy."
    )]
    pub(super) fn inspector_indexes(g: &Glass, view: TableView, cx: &mut Context<Self>) -> Div {
        let TableView {
            t,
            t_qname,
            editing,
            ..
        } = view;
        // ── ÍNDICES ────────────────────────────────────────────────
        let n_idx = t.indexes.len();
        let add_idx_table = t_qname.clone();
        let add_idx_col = t.columns.first().map(|c| c.name.clone());
        let add_idx_btn = div()
            .id("insp-add-index")
            .role(Role::Button)
            .aria_label(crate::i18n::t("Adicionar índice"))
            .p(px(4.))
            .rounded(px(5.))
            .cursor_pointer()
            .text_color(g.text_faint)
            .hover({
                let (h, t) = (g.hover, g.text);
                move |s| s.bg(h).text_color(t)
            })
            .tooltip(|window, cx| {
                Tooltip::new(crate::i18n::t("Adicionar índice")).build(window, cx)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                let Some(first_col) = add_idx_col.clone() else {
                    return;
                };
                let tbl = add_idx_table.clone();
                let new_ix = schema::IndexDef {
                    columns: vec![schema::IndexColumn::Column(first_col)],
                    unique: false,
                    pk: false,
                    name: None,
                    index_type: None,
                };
                this.edit_text(false, window, cx, |text| {
                    dbml_edit::add_index(text, &tbl, &new_ix)
                });
            }))
            .child(Icon::new(IconName::Plus).size(px(14.)))
            .into_any_element();

        let mut indexes_el = div().flex().flex_col().gap(px(6.));
        if t.indexes.is_empty() {
            indexes_el = indexes_el.child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(17.))
                    .text_color(g.text_faint)
                    .child(crate::i18n::t(
                        "Sem índices · a chave primária é indexada automaticamente",
                    )),
            );
        } else {
            for (idx, ix) in t.indexes.iter().enumerate() {
                let idx_target = EditTarget::IndexName(t_qname.clone(), idx);
                let default_name = ix.name.clone().unwrap_or_else(|| {
                    let cols_str = ix
                        .columns
                        .iter()
                        .filter_map(schema::IndexColumn::column_name)
                        .collect::<Vec<_>>()
                        .join("_");
                    if cols_str.is_empty() {
                        format!("idx_{}_{idx}", t.name)
                    } else {
                        format!("idx_{}_{cols_str}", t.name)
                    }
                });
                let name_el = match &editing {
                    Some((tg, st)) if *tg == idx_target => div()
                        .flex_1()
                        .min_w_0()
                        .child(edit_box(g, st))
                        .into_any_element(),
                    _ => {
                        let val = ix.name.clone().unwrap_or_default();
                        div()
                            .id(SharedString::from(format!("idx-name-{idx}")))
                            .role(Role::Button)
                            .aria_label(crate::i18n::t("Nome do índice"))
                            .flex_1()
                            .min_w_0()
                            .h(px(26.))
                            .px(px(8.))
                            .rounded(px(6.))
                            .bg(g.input)
                            .border_1()
                            .border_color(g.edge_soft)
                            .flex()
                            .items_center()
                            .font_family(FONT_MONO)
                            .text_size(px(11.5))
                            .text_color(g.text)
                            .cursor_text()
                            .child(div().truncate().child(default_name))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.start_edit(idx_target.clone(), val.clone(), window, cx);
                            }))
                            .into_any_element()
                    }
                };
                let tbl_del = t_qname.clone();
                let top_row = div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(name_el)
                    .child(
                        trash(
                            g,
                            SharedString::from(format!("del-idx-{idx}")),
                            crate::i18n::t("Excluir índice"),
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                let tbl = tbl_del.clone();
                                this.edit_text(false, window, cx, |text| {
                                    dbml_edit::delete_index(text, &tbl, idx)
                                });
                            },
                        )),
                    );

                let chip_row_lbl = |text: &'static str| {
                    div()
                        .w(px(40.))
                        .flex_none()
                        .text_size(px(11.))
                        .text_color(g.text_muted)
                        .child(crate::i18n::t(text))
                };

                let mut cols_chips = div().flex_1().min_w_0().flex().flex_wrap().gap(px(4.));
                for col_def in &t.columns {
                    let active = ix.references_column(&col_def.name);
                    let (tbl_col, col_name, ix_col) =
                        (t_qname.clone(), col_def.name.clone(), ix.clone());
                    cols_chips = cols_chips.child(
                        chip_btn(
                            g,
                            SharedString::from(format!("idx-col-{idx}-{}", col_def.name)),
                            col_def.name.clone().into(),
                            active,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                let mut next = ix_col.clone();
                                if let Some(pos) = next
                                    .columns
                                    .iter()
                                    .position(|ic| ic.column_name() == Some(col_name.as_str()))
                                {
                                    if next.columns.len() > 1 {
                                        next.columns.remove(pos);
                                    }
                                } else {
                                    next.columns
                                        .push(schema::IndexColumn::Column(col_name.clone()));
                                }
                                let tbl = tbl_col.clone();
                                this.edit_text(false, window, cx, |text| {
                                    dbml_edit::update_index(text, &tbl, idx, &next)
                                });
                            },
                        )),
                    );
                }
                let cols_row = div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(chip_row_lbl("Cols"))
                    .child(cols_chips);

                let mut type_chips = div().flex_1().min_w_0().flex().flex_wrap().gap(px(4.));
                let type_choices: [(Option<schema::IndexType>, &'static str); 5] = [
                    (None, "default"),
                    (Some(schema::IndexType::BTree), "btree"),
                    (Some(schema::IndexType::Hash), "hash"),
                    (Some(schema::IndexType::Gin), "gin"),
                    (Some(schema::IndexType::Gist), "gist"),
                ];
                for (opt_ty, name) in type_choices {
                    let active = ix.index_type == opt_ty;
                    let (tbl_ty, ix_ty) = (t_qname.clone(), ix.clone());
                    type_chips = type_chips.child(
                        chip_btn(
                            g,
                            SharedString::from(format!("idx-ty-{idx}-{name}")),
                            name.into(),
                            active,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                let mut next = ix_ty.clone();
                                next.index_type = opt_ty;
                                let tbl = tbl_ty.clone();
                                this.edit_text(false, window, cx, |text| {
                                    dbml_edit::update_index(text, &tbl, idx, &next)
                                });
                            },
                        )),
                    );
                }
                let type_row = div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(chip_row_lbl(crate::i18n::t("Tipo")))
                    .child(type_chips);

                let (tbl_uq, ix_uq) = (t_qname.clone(), ix.clone());
                let uq_chip = chip_btn(
                    g,
                    SharedString::from(format!("idx-uq-{idx}")),
                    crate::i18n::t("único").into(),
                    ix.unique,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    let mut next = ix_uq.clone();
                    next.unique = !next.unique;
                    let tbl = tbl_uq.clone();
                    this.edit_text(false, window, cx, |text| {
                        dbml_edit::update_index(text, &tbl, idx, &next)
                    });
                }));
                let (tbl_pk, ix_pk) = (t_qname.clone(), ix.clone());
                let pk_chip = chip_btn(
                    g,
                    SharedString::from(format!("idx-pk-{idx}")),
                    crate::i18n::t("primário").into(),
                    ix.pk,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    let mut next = ix_pk.clone();
                    next.pk = !next.pk;
                    let tbl = tbl_pk.clone();
                    this.edit_text(false, window, cx, |text| {
                        dbml_edit::update_index(text, &tbl, idx, &next)
                    });
                }));
                let mode_row = div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(chip_row_lbl(crate::i18n::t("Modo")))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_wrap()
                            .gap(px(4.))
                            .child(uq_chip)
                            .child(pk_chip),
                    );

                indexes_el = indexes_el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .p(px(10.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(g.edge_soft)
                        .bg(g.hover)
                        .child(top_row)
                        .child(cols_row)
                        .child(type_row)
                        .child(mode_row),
                );
            }
        }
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
            .child(sec_header(
                g,
                crate::i18n::t("ÍNDICES"),
                Some(n_idx),
                Some(add_idx_btn),
            ))
            .child(indexes_el)
    }
}
