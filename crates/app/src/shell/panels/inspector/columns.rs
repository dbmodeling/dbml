//! Seção COLUNAS do inspector: cartões sanfonados, editores inline, sugestões de tipo, flags e presets.

use super::column_widgets::{column_presets_bar, inline_col_field, type_suggestions_box};
use super::*;
use crate::constants::{ID_FK_PICK_CANCEL_PREFIX, ID_FK_PICK_OPT_PREFIX};

impl Shell {
    /// Seção COLUNAS da tabela selecionada.
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI inspector builder; splitting obscures column editor hierarchy."
    )]
    pub(super) fn inspector_columns(
        &self,
        g: &Glass,
        view: TableView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let TableView {
            t,
            refs,
            t_qname,
            editing,
            open_col_name,
        } = view;
        let is_editing = |target: &EditTarget| matches!(editing, Some((t, _)) if t == target);
        let focus_bg = g.selected;
        let step = |id: SharedString, icon: IconName, tip: &'static str, enabled: bool| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(tip)
                // o id traz o nome da coluna: o foco fica no botão dela depois de mover
                .focusable()
                .tab_stop(true)
                .focus_visible(move |s| s.bg(focus_bg))
                .flex_none()
                .p(px(3.))
                .rounded(px(4.))
                .text_color(g.text_faint)
                .when(enabled, |d| {
                    let t = g.text;
                    d.cursor_pointer().hover(move |s| s.text_color(t))
                })
                .when(!enabled, |d| d.opacity(0.35))
                .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
                .child(Icon::new(icon).size(px(12.)))
        };
        // colunas herdadas de TablePartial não mudam de lugar nem servem de destino
        let movable = |ci: usize, target: Option<usize>| {
            [Some(ci), target].into_iter().all(|i| {
                i.and_then(|i| t.columns.get(i))
                    .is_some_and(|c| c.origin.is_none())
            })
        };
        let mut cols = div().flex().flex_col().gap(px(2.));
        for (ci, c) in t.columns.iter().enumerate() {
            let qname = t_qname.clone();
            let open = open_col_name.as_deref() == Some(c.name.as_str());
            let reveal_id = SharedString::from(format!("column-reveal:{qname}:{}", c.name));
            let open_progress =
                motion::value(reveal_id.clone(), f32::from(open), motion::BASE, window, cx);
            let is_fk = c.fk
                || refs
                    .iter()
                    .any(|r| r.from.qualified_table() == qname && r.from.column == c.name);
            let (col_icon, col_icon_color) = if c.pk {
                (IconName::KeyRound, g.accent)
            } else if is_fk {
                (IconName::Link, g.link)
            } else {
                (IconName::Dot, g.text_faint)
            };
            let marks = [c.not_null.then_some("NN"), c.unique.then_some("UQ")]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");

            let target_name = EditTarget::ColName(qname.clone(), c.name.clone());
            let target_type = EditTarget::ColType(qname.clone(), c.name.clone());
            let target_def = EditTarget::ColDefault(qname.clone(), c.name.clone());
            let target_chk = EditTarget::ColCheck(qname.clone(), c.name.clone());
            let target_note = EditTarget::ColNote(qname.clone(), c.name.clone());
            let (ed_name, ed_type, ed_def, ed_chk) = (
                is_editing(&target_name),
                is_editing(&target_type),
                is_editing(&target_def),
                is_editing(&target_chk),
            );

            let name_cell: AnyElement = if ed_name {
                if let Some((_, st)) = &editing {
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(edit_box(g, st))
                        .into_any_element()
                } else {
                    div().into_any_element()
                }
            } else if open {
                let cname = c.name.clone();
                let t_edit = target_name.clone();
                div()
                    .id(SharedString::from(format!("edit-col-name-{cname}")))
                    .role(Role::Button)
                    .aria_label(crate::i18n::t("Renomear coluna {}").replace("{}", &cname))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(FONT_MONO)
                    .text_size(px(12.5))
                    .text_color(g.text)
                    .cursor_text()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.start_edit(t_edit.clone(), cname.clone(), window, cx);
                    }))
                    .child(c.name.clone())
                    .into_any_element()
            } else {
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(FONT_MONO)
                    .text_size(px(12.5))
                    .text_color(g.text)
                    .child(c.name.clone())
                    .into_any_element()
            };

            let (tbl_tog, col_tog) = (qname.clone(), c.name.clone());
            let top_row = div()
                .id(SharedString::from(format!("col-top-{}", c.name)))
                .role(Role::Button)
                .h(px(30.))
                .px(px(8.))
                .rounded(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .when(!open, |d| {
                    let h = g.hover;
                    d.hover(move |s| s.bg(h))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_col = Some((
                        tbl_tog.clone(),
                        if open { None } else { Some(col_tog.clone()) },
                    ));
                    this.fk_pick = None;
                    cx.notify();
                }))
                .child(
                    Icon::new(IconName::GripVertical)
                        .size(px(12.))
                        .text_color(g.text_faint),
                )
                .child(
                    div()
                        .w(px(14.))
                        .flex_none()
                        .flex()
                        .justify_center()
                        .child(Icon::new(col_icon).size(px(12.)).text_color(col_icon_color)),
                )
                .child(name_cell)
                .when(!marks.is_empty(), |d| {
                    d.child(
                        div()
                            .flex_none()
                            .font_family(FONT_MONO)
                            .text_size(px(9.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(g.text_faint)
                            .child(marks),
                    )
                })
                .child(
                    div()
                        .flex_none()
                        .font_family(FONT_MONO)
                        .text_size(px(11.))
                        .text_color(g.text_muted)
                        .child(c.ty.clone()),
                );

            let mut card = div()
                .flex()
                .flex_col()
                .rounded(px(8.))
                .border_1()
                .border_color(g.edge_soft.opacity(open_progress))
                .bg(g.hover.opacity(open_progress))
                .child(top_row);

            if open || open_progress > 0. {
                let row_lbl = |txt: &'static str| {
                    div()
                        .w(px(48.))
                        .flex_none()
                        .text_size(px(12.))
                        .text_color(g.text_faint)
                        .child(txt)
                };

                let ty_box: AnyElement = match &editing {
                    Some((tg, st)) if *tg == target_type => div()
                        .flex_1()
                        .min_w_0()
                        .h(px(26.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .bg(g.input_solid)
                        .border_1()
                        .border_color(g.accent)
                        .shadow(vec![ring(g)])
                        .flex()
                        .items_center()
                        .font_family(FONT_MONO)
                        .text_size(px(12.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(st).small().appearance(false)),
                        )
                        .child(
                            Icon::new(IconName::ChevronDown)
                                .size(px(11.))
                                .text_color(g.text_faint),
                        )
                        .into_any_element(),
                    _ => {
                        let val = c.ty.clone();
                        let t_ty = target_type.clone();
                        div()
                            .id(SharedString::from(format!("col-ty-{}", c.name)))
                            .role(Role::Button)
                            .aria_label(crate::i18n::t("Editar tipo {}").replace("{}", &c.ty))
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
                            .text_size(px(12.))
                            .text_color(g.text)
                            .cursor_text()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.start_edit(t_ty.clone(), val.clone(), window, cx);
                            }))
                            .child(div().flex_1().min_w_0().truncate().child(c.ty.clone()))
                            .child(
                                Icon::new(IconName::ChevronDown)
                                    .size(px(11.))
                                    .text_color(g.text_faint),
                            )
                            .into_any_element()
                    }
                };

                let flag_seg = |id: String,
                                label: &'static str,
                                flag: &'static str,
                                on: bool,
                                cx: &mut Context<Self>| {
                    let (table, col) = (qname.clone(), c.name.clone());
                    let motion_id = SharedString::from(format!("flag:{qname}:{}:{flag}", c.name));
                    let g = *g;
                    div()
                        .id(SharedString::from(id))
                        .role(Role::Switch)
                        .aria_label(
                            crate::i18n::t("{} em {}")
                                .replacen("{}", label, 1)
                                .replacen("{}", &c.name, 1),
                        )
                        .flex_1()
                        .h(px(22.))
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(FONT_MONO)
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .cursor_pointer()
                        .when(!on, |d| {
                            let text = g.text;
                            d.hover(move |s| s.text_color(text))
                        })
                        .tooltip(move |window, cx| {
                            Tooltip::new(match flag {
                                "pk" => crate::i18n::t("Chave primária"),
                                "fk" => crate::i18n::t("Chave estrangeira (FK)"),
                                "not null" => crate::i18n::t("Obrigatório (not null)"),
                                _ => crate::i18n::t("Valor único"),
                            })
                            .build(window, cx)
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.toggle_flag(&table, &col, flag, !on, window, cx);
                        }))
                        .child(label)
                        .map(|el| {
                            motion::animate(motion_id, f32::from(on), el, move |el, t| {
                                el.bg(g.sel.opacity(t))
                                    .text_color(motion::color(g.text_faint, g.accent, t))
                                    .shadow(
                                        sel_shadow(g.mode)
                                            .into_iter()
                                            .map(|mut s| {
                                                s.color = s.color.opacity(t);
                                                s
                                            })
                                            .collect::<Vec<_>>(),
                                    )
                            })
                        })
                };
                let flags_track = div()
                    .flex_1()
                    .flex()
                    .gap(px(2.))
                    .p(px(2.))
                    .rounded(px(7.))
                    .bg(g.input)
                    .child(flag_seg(format!("pk-{}", c.name), "PK", "pk", c.pk, cx))
                    .child(flag_seg(format!("fk-{}", c.name), "FK", "fk", is_fk, cx))
                    .child(flag_seg(
                        format!("nn-{}", c.name),
                        "NN",
                        "not null",
                        c.not_null,
                        cx,
                    ))
                    .child(flag_seg(
                        format!("uq-{}", c.name),
                        "UQ",
                        "unique",
                        c.unique,
                        cx,
                    ));

                let def_box = inline_col_field(
                    g,
                    SharedString::from(format!("col-def-{}", c.name)),
                    crate::i18n::t("Editar valor padrão"),
                    crate::i18n::t("nenhum"),
                    c.default_value.as_deref(),
                    true,
                    target_def.clone(),
                    editing.as_ref(),
                    cx,
                );
                let chk_box = inline_col_field(
                    g,
                    SharedString::from(format!("col-chk-{}", c.name)),
                    crate::i18n::t("Editar expressão check"),
                    crate::i18n::t("expressão…"),
                    c.check.as_deref(),
                    true,
                    target_chk.clone(),
                    editing.as_ref(),
                    cx,
                );
                let col_note_box = inline_col_field(
                    g,
                    SharedString::from(format!("col-note-edit-{}", c.name)),
                    crate::i18n::t("Editar nota da coluna"),
                    crate::i18n::t("adicionar nota…"),
                    c.note.as_deref(),
                    false,
                    target_note.clone(),
                    editing.as_ref(),
                    cx,
                );

                let can_up = movable(ci, ci.checked_sub(1));
                let can_down = movable(ci, ci.checked_add(1));
                let (table_mv, col_mv) = (qname.clone(), c.name.clone());
                let mut up = step(
                    SharedString::from(format!("up-{}", c.name)),
                    IconName::ChevronUp,
                    crate::i18n::t("Mover coluna para cima"),
                    can_up,
                );
                let mut down = step(
                    SharedString::from(format!("down-{}", c.name)),
                    IconName::ChevronDown,
                    crate::i18n::t("Mover coluna para baixo"),
                    can_down,
                );
                if can_up {
                    let (t2, c2) = (table_mv.clone(), col_mv.clone());
                    up = up.on_click(cx.listener(move |this, _, window, cx| {
                        this.move_column(&t2, &c2, -1, window, cx);
                    }));
                }
                if can_down {
                    let (t2, c2) = (table_mv.clone(), col_mv.clone());
                    down = down.on_click(cx.listener(move |this, _, window, cx| {
                        this.move_column(&t2, &c2, 1, window, cx);
                    }));
                }
                let (t_del, c_del) = (table_mv, col_mv);
                let del_col_btn = trash(
                    g,
                    SharedString::from(format!("del-{}", c.name)),
                    crate::i18n::t("Excluir coluna"),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    let (t2, c2) = (t_del.clone(), c_del.clone());
                    this.edit_text(false, window, cx, |text| {
                        dbml_edit::delete_column(text, &t2, &c2)
                    });
                }));

                let mut open_body = div()
                    .pt(px(4.))
                    .pb(px(10.))
                    .pl(px(30.))
                    .pr(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(row_lbl(crate::i18n::t("Tipo")))
                            .child(ty_box),
                    );

                if ed_type {
                    let query = if let Some((_, st)) = &editing {
                        st.read(cx).value().trim().to_ascii_lowercase()
                    } else {
                        String::new()
                    };
                    let doc_text = self
                        .doc()
                        .map(|d| d.editor.read(cx).value().to_string())
                        .unwrap_or_default();
                    let enums = extract_enums_from_dbml(&doc_text);
                    let mut suggestions: Vec<(&str, &str)> = Vec::new();
                    for &(ty, desc) in STANDARD_TYPES {
                        if query.is_empty() || ty.to_ascii_lowercase().contains(&query) {
                            suggestions.push((ty, crate::i18n::t(desc)));
                        }
                    }
                    for en in &enums {
                        if query.is_empty() || en.to_ascii_lowercase().contains(&query) {
                            suggestions.push((en.as_str(), crate::i18n::t("enumeração")));
                        }
                    }
                    suggestions.truncate(4);
                    if !suggestions.is_empty() {
                        let sugg_box = type_suggestions_box(g, &qname, &c.name, suggestions, cx);
                        open_body = open_body.child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .child(div().w(px(48.)).flex_none())
                                .child(motion::enter(
                                    (ElementId::from(reveal_id.clone()), "suggestions"),
                                    sugg_box.relative(),
                                )),
                        );
                    }
                }

                let _ = (ed_def, ed_chk);
                let prop_owner = PropOwner::Column(qname.clone(), c.name.clone());
                open_body = open_body
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(row_lbl("Flags"))
                            .child(flags_track),
                    )
                    .when_some(
                        self.fk_target_picker(g, &qname, &c.name, cx),
                        |d, picker| {
                            d.child(
                                div()
                                    .flex()
                                    .gap(px(8.))
                                    .child(div().w(px(48.)).flex_none())
                                    .child(picker),
                            )
                        },
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(row_lbl(crate::i18n::t("Padrão")))
                            .child(def_box),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(row_lbl("Check"))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(2.))
                                    .child(chk_box)
                                    .child(up)
                                    .child(down)
                                    .child(del_col_btn),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(row_lbl(crate::i18n::t("Nota")))
                            .child(col_note_box),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(11.5))
                            .text_color(g.text_faint)
                            .child(crate::i18n::t("Propriedades"))
                            .child(super::extras::add_property_button(g, &prop_owner, cx)),
                    )
                    .when(!c.properties.is_empty(), |d| {
                        d.child(super::extras::properties_list(
                            g,
                            &prop_owner,
                            &c.properties,
                            editing,
                            cx,
                        ))
                    })
                    .when_some(c.origin.clone(), |d, origin_partial| {
                        let qt_partial = qname.clone();
                        let col_partial = c.name.clone();
                        let qt_local = qname.clone();
                        let col_local = c.name.clone();
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(6.))
                                .pt(px(4.))
                                .border_t_1()
                                .border_color(g.edge_soft)
                                .child(
                                    div()
                                        .font_family(FONT_MONO)
                                        .text_size(px(10.5))
                                        .text_color(g.text_muted)
                                        .child(format!("~{origin_partial}")),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "del-inh-partial-{ci}"
                                                )))
                                                .px(px(6.))
                                                .py(px(2.))
                                                .rounded(px(4.))
                                                .border_1()
                                                .border_color(g.edge_soft)
                                                .cursor_pointer()
                                                .text_size(px(10.5))
                                                .text_color(g.danger)
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        let (t, col) = (
                                                            qt_partial.clone(),
                                                            col_partial.clone(),
                                                        );
                                                        this.edit_text(false, window, cx, |text| {
                                                            dbml_edit::delete_inherited_column(
                                                                text, &t, &col, true,
                                                            )
                                                        });
                                                    },
                                                ))
                                                .child(crate::i18n::t("Remover do partial")),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "del-inh-local-{ci}"
                                                )))
                                                .px(px(6.))
                                                .py(px(2.))
                                                .rounded(px(4.))
                                                .border_1()
                                                .border_color(g.edge_soft)
                                                .cursor_pointer()
                                                .text_size(px(10.5))
                                                .text_color(g.text_muted)
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        let (t, col) =
                                                            (qt_local.clone(), col_local.clone());
                                                        this.edit_text(false, window, cx, |text| {
                                                            dbml_edit::delete_inherited_column(
                                                                text, &t, &col, false,
                                                            )
                                                        });
                                                    },
                                                ))
                                                .child(crate::i18n::t("Ocultar só aqui")),
                                        ),
                                ),
                        )
                    });
                card = card.child(motion::reveal_at(reveal_id, open_progress, open_body, cx));
            }
            cols = cols.child(card);
        }

        let presets_el = column_presets_bar(g, cx);

        let add_col_table = t_qname.clone();
        let add_col_btn = div()
            .id("insp-add-col")
            .role(Role::Button)
            .aria_label(crate::i18n::t("Adicionar coluna"))
            .p(px(4.))
            .rounded(px(5.))
            .cursor_pointer()
            .text_color(g.text_faint)
            .hover({
                let (h, t) = (g.hover, g.text);
                move |s| s.bg(h).text_color(t)
            })
            .tooltip(|window, cx| {
                Tooltip::new(crate::i18n::t("Adicionar coluna")).build(window, cx)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.add_column_to(add_col_table.clone(), window, cx);
            }))
            .child(Icon::new(IconName::Plus).size(px(14.)))
            .into_any_element();

        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(2.))
            .pt(px(4.))
            .pb(px(10.))
            .px(px(8.))
            .border_t_1()
            .border_color(g.edge_soft)
            .child(div().px(px(6.)).child(sec_header(
                g,
                crate::i18n::t("COLUNAS"),
                Some(t.columns.len()),
                Some(add_col_btn),
            )))
            .child(cols)
            .child(presets_el)
    }
}

impl Shell {
    /// Seletor não modal de destino da FK (#239): uma tabela por botão (Tab/Enter), `Cancelar`
    /// ou Esc fecham sem criar nada. `None` quando o seletor não é desta coluna.
    fn fk_target_picker(
        &self,
        g: &Glass,
        table: &str,
        col: &str,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let (_, _, candidates) = self
            .fk_pick
            .as_ref()
            .filter(|(t, c, _)| t == table && c == col)?;
        let mut list = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(4.))
            .rounded(px(9.))
            .bg(g.modal.alpha(1.))
            .border_1()
            .border_color(g.edge_strong)
            .child(
                div()
                    .h(px(22.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(6.))
                    .text_size(px(10.5))
                    .text_color(g.text_faint)
                    .child(crate::i18n::t("Tabela de destino"))
                    .child("Esc"),
            );
        for to in candidates {
            let (t, c, dest) = (table.to_owned(), col.to_owned(), to.clone());
            list = list.child(
                Button::new(SharedString::from(format!(
                    "{ID_FK_PICK_OPT_PREFIX}{table}-{col}-{to}"
                )))
                .ghost()
                .small()
                .w_full()
                .label(to.clone())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.pick_fk_target(&t, &c, &dest, window, cx);
                })),
            );
        }
        Some(
            list.child(
                Button::new(SharedString::from(format!(
                    "{ID_FK_PICK_CANCEL_PREFIX}{table}-{col}"
                )))
                .small()
                .w_full()
                .label(crate::i18n::t("Cancelar"))
                .on_click(cx.listener(|this, _, _, cx| this.cancel_fk_pick(cx))),
            ),
        )
    }
}
