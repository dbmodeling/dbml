//! Inspector de uma tabela: identidade, seção GERAL (grupo, cor, nota) e RELAÇÕES.

use super::*;

impl Shell {
    /// Uma tabela selecionada: identidade, GERAL, COLUNAS, ÍNDICES e RELAÇÕES.
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI inspector builder; splitting obscures table editor hierarchy."
    )]
    pub(super) fn inspector_table(
        &self,
        g: &Glass,
        t: &schema::Table,
        refs: &[schema::Ref],
        groups: GroupInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Div, Option<Div>) {
        let GroupInfo {
            group,
            tint: group_tint,
            all: all_groups,
        } = groups;
        let editing = self
            .editing
            .as_ref()
            .map(|(t, st, _)| (t.clone(), st.clone()));
        let is_editing = |target: &EditTarget| matches!(&editing, Some((t, _)) if t == target);
        let t_qname = t.qualified_name();

        let open_col_name: Option<String> = match &editing {
            Some((
                EditTarget::ColName(tb, col)
                | EditTarget::ColType(tb, col)
                | EditTarget::ColDefault(tb, col)
                | EditTarget::ColCheck(tb, col)
                | EditTarget::ColNote(tb, col)
                | EditTarget::PropKey(PropOwner::Column(tb, col), _)
                | EditTarget::PropValue(PropOwner::Column(tb, col), _, _),
                _,
            )) if tb == &t_qname => Some(col.clone()),
            _ => {
                if let Some((tb, col_opt)) = &self.open_col
                    && tb == &t_qname
                    && col_opt
                        .as_ref()
                        .is_none_or(|cn| t.columns.iter().any(|c| &c.name == cn))
                {
                    col_opt.clone()
                } else if is_editing(&EditTarget::Table(t_qname.clone())) && t.columns.len() <= 1 {
                    None
                } else {
                    t.columns
                        .get(1)
                        .or_else(|| t.columns.first())
                        .map(|c| c.name.clone())
                }
            }
        };

        let tile_color = t
            .color
            .as_deref()
            .and_then(hex)
            .or(group_tint)
            .unwrap_or(g.accent);
        let table_target = EditTarget::Table(t_qname.clone());
        let title_el: AnyElement = match &editing {
            Some((tg, st)) if *tg == table_target => div()
                .h(px(26.))
                .px(px(8.))
                .ml(px(-8.))
                .rounded(px(7.))
                .bg(g.input_solid)
                .border_1()
                .border_color(g.accent)
                .shadow(vec![ring(g)])
                .flex()
                .items_center()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(Input::new(st).small().appearance(false))
                .into_any_element(),
            _ => {
                let val = t_qname.clone();
                div()
                    .id("insp-table-name")
                    .role(Role::Button)
                    .aria_label(crate::i18n::t("Renomear tabela {}").replace("{}", &val))
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(g.text)
                    .truncate()
                    .cursor_text()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.start_edit(table_target.clone(), val.clone(), window, cx);
                    }))
                    .child(t_qname.clone())
                    .into_any_element()
            }
        };
        let group_sub = group.as_ref().map_or_else(
            || crate::i18n::t("sem grupo").to_string(),
            |gr| gr.name.clone(),
        );
        let ident = div()
            .flex_none()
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
                    .bg(tile_color.opacity(0.16))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(IconName::Table2)
                            .size(px(15.))
                            .text_color(tile_color),
                    ),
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
                            .truncate()
                            .child(
                                crate::i18n::t("Tabela · {} · F2 para renomear")
                                    .replace("{}", &group_sub),
                            ),
                    ),
            );

        let group_el: AnyElement = {
            let has_group = group.is_some();
            let gr_name = group.as_ref().map_or_else(
                || crate::i18n::t("Sem grupo").to_string(),
                |gr| gr.name.clone(),
            );
            let gc = group_tint.unwrap_or(g.accent);
            let tbl = t_qname.clone();
            let groups_for_menu = all_groups;
            let shell_weak = cx.entity().downgrade();
            let g_menu = *g;
            let epoch = self.popover_epoch;
            let on_open = shell_weak.clone();
            Popover::new("insp-group-popover")
                .anchor(Anchor::TopLeft)
                .offset(px(4.))
                .appearance(false)
                .on_open_change(move |open, _, cx| {
                    if *open {
                        _ = on_open.update(cx, |s, cx| {
                            s.popover_epoch = s.popover_epoch.wrapping_add(1);
                            cx.notify();
                        });
                    }
                })
                .trigger(
                    Button::new("insp-group-sel")
                        .ghost()
                        .small()
                        .w_full()
                        .h(px(28.))
                        .px(px(10.))
                        .rounded(px(7.))
                        .when(has_group, |b| b.bg(g.input))
                        .border_1()
                        .when(!has_group, Styled::border_dashed)
                        .border_color(if has_group {
                            g.edge_soft
                        } else {
                            g.edge_strong
                        })
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .when(has_group, |d| {
                                    d.child(
                                        Icon::new(IconName::Layers).size(px(13.)).text_color(gc),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(13.))
                                        .text_color(g.text)
                                        .child(gr_name),
                                )
                                .child(
                                    Icon::new(IconName::ChevronsUpDown)
                                        .size(px(12.))
                                        .text_color(g.text_faint),
                                ),
                        ),
                )
                .content(move |_, _, _| {
                    let mut col = div().flex().flex_col().gap(px(2.));
                    for (gname, gcol) in &groups_for_menu {
                        let gname_click = gname.clone();
                        let tbl_click = tbl.clone();
                        let shell = shell_weak.clone();
                        let h = g_menu.hover;
                        col = col.child(
                            div()
                                .id(SharedString::from(format!("grp-opt-{gname}")))
                                .role(Role::MenuItem)
                                .h(px(30.))
                                .px(px(10.))
                                .rounded(px(7.))
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .text_size(px(13.))
                                .text_color(g_menu.text)
                                .cursor_pointer()
                                .hover(move |s| s.bg(h))
                                .on_click(move |_, window, cx| {
                                    let _ = shell.update(cx, |s, cx| {
                                        s.assign_group(&tbl_click, &gname_click, window, cx);
                                    });
                                })
                                .child(Icon::new(IconName::Layers).size(px(14.)).text_color(*gcol))
                                .child(gname.clone()),
                        );
                    }
                    if !groups_for_menu.is_empty() {
                        col = col.child(div().h(px(1.)).my(px(4.)).mx(px(6.)).bg(g_menu.edge_soft));
                    }
                    let h = g_menu.hover;
                    motion::enter(
                        ("group-menu-enter", epoch),
                        col.relative()
                            .p(px(5.))
                            .w(px(200.))
                            .rounded(px(11.))
                            .bg(g_menu.modal.alpha(1.))
                            .border_1()
                            .border_color(g_menu.edge_strong)
                            .shadow(elevation(g_menu.mode))
                            .child(
                                div()
                                    .id("grp-opt-none")
                                    .role(Role::MenuItem)
                                    .h(px(30.))
                                    .px(px(10.))
                                    .rounded(px(7.))
                                    .flex()
                                    .items_center()
                                    .gap(px(10.))
                                    .text_size(px(13.))
                                    .text_color(g_menu.text)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(h))
                                    .on_click(move |_, window, cx| {
                                        window.dispatch_action(
                                            if has_group {
                                                Box::new(UngroupSelection)
                                            } else {
                                                Box::new(GroupSelection)
                                            },
                                            cx,
                                        );
                                    })
                                    .child(
                                        Icon::new(if has_group {
                                            IconName::X
                                        } else {
                                            IconName::Plus
                                        })
                                        .size(px(14.))
                                        .text_color(g_menu.text_faint),
                                    )
                                    .child(if has_group {
                                        crate::i18n::t("Sem grupo")
                                    } else {
                                        crate::i18n::t("Criar grupo")
                                    })
                                    .child(div().flex_1())
                                    .child(
                                        div()
                                            .font_family(FONT_MONO)
                                            .text_size(px(11.))
                                            .text_color(g_menu.text_faint)
                                            .child(if has_group {
                                                "Ctrl Shift G"
                                            } else {
                                                "Ctrl G"
                                            }),
                                    ),
                            ),
                    )
                })
                .into_any_element()
        };

        let current_color = t.color.clone().unwrap_or_default().to_ascii_lowercase();
        let mut swatches = div().flex().items_center().gap(px(6.));
        for (i, (label, hexv)) in TABLE_COLORS.iter().enumerate() {
            let on = current_color == *hexv;
            let table = t_qname.clone();
            let color = hex(hexv).unwrap_or_default();
            let shadow = |c: Hsla, spread: f32| BoxShadow {
                color: c,
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(spread),
                inset: false,
            };
            swatches = swatches.child(
                div()
                    .id(("swatch", i))
                    .role(Role::Button)
                    .aria_label(crate::i18n::t("Cor {}").replace("{}", label))
                    .tooltip(move |window, cx| Tooltip::new(*label).build(window, cx))
                    .size(px(18.))
                    .flex_none()
                    .rounded(px(6.))
                    .bg(color)
                    .cursor_pointer()
                    .when(on, |d| {
                        d.shadow(vec![shadow(color, 3.5), shadow(g.swatch_ring, 2.)])
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_color(&table, Some(hexv), window, cx);
                    })),
            );
        }
        let table_for_none = t_qname.clone();
        swatches = swatches.child(
            div()
                .id("swatch-none")
                .role(Role::Button)
                .aria_label(crate::i18n::t("Sem cor"))
                .tooltip(|window, cx| Tooltip::new(crate::i18n::t("Sem cor")).build(window, cx))
                .size(px(18.))
                .flex_none()
                .rounded(px(6.))
                .border_1()
                .border_dashed()
                .border_color(g.edge_strong)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_color(&table_for_none, None, window, cx);
                })),
        );

        let note_target = EditTarget::TableNote(t_qname.clone());
        let show_note =
            t.note.as_deref().is_some_and(|n| !n.is_empty()) || is_editing(&note_target);
        let mut general_sec = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pt(px(4.))
            .pb(px(14.))
            .px(px(14.))
            .border_t_1()
            .border_color(g.edge_soft)
            .child(sec_header(g, crate::i18n::t("GERAL"), None, None))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .w(px(64.))
                            .flex_none()
                            .text_color(g.text_faint)
                            .child(crate::i18n::t("Grupo")),
                    )
                    .child(div().flex_1().min_w_0().child(group_el)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .w(px(64.))
                            .flex_none()
                            .text_color(g.text_faint)
                            .child(crate::i18n::t("Cor")),
                    )
                    .child(swatches),
            );
        if show_note {
            let note_el: AnyElement = match &editing {
                Some((tg, st)) if *tg == note_target => edit_box(g, st),
                _ => {
                    let note = t.note.clone().unwrap_or_default();
                    div()
                        .id("insp-table-note")
                        .role(Role::Button)
                        .aria_label(crate::i18n::t("Editar nota da tabela"))
                        .w_full()
                        .h(px(26.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .bg(g.input)
                        .border_1()
                        .border_color(g.edge_soft)
                        .flex()
                        .items_center()
                        .text_size(px(12.))
                        .text_color(g.text_muted)
                        .cursor_text()
                        .child(div().truncate().child(note.clone()))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.start_edit(note_target.clone(), note.clone(), window, cx);
                        }))
                        .into_any_element()
                }
            };
            general_sec = general_sec.child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .w(px(64.))
                            .flex_none()
                            .text_color(g.text_faint)
                            .child(crate::i18n::t("Nota")),
                    )
                    .child(div().flex_1().min_w_0().child(note_el)),
            );
        }

        if let Some(doc) = self.doc() {
            let d = doc.diagram.read(cx);
            if !d.diff_active() {
                let detail_cfg = d.detail().clone();
                let effective = detail_cfg.effective(&t_qname);
                let overridden = detail_cfg.has_override(&t_qname);
                let levels = [
                    (schema::DetailLevel::Full, "Todas", "insp-detail-full"),
                    (schema::DetailLevel::Keys, "Chaves", "insp-detail-keys"),
                    (
                        schema::DetailLevel::Header,
                        "Cabeçalho",
                        "insp-detail-header",
                    ),
                ];
                let mut seg = div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .p(px(2.))
                    .rounded(px(6.))
                    .bg(g.input)
                    .border_1()
                    .border_color(g.edge_soft);
                for (level, label, id) in levels {
                    let active = effective == level;
                    let tbl_click = t_qname.clone();
                    seg = seg.child(
                        div()
                            .id(id)
                            .role(Role::Button)
                            .flex_1()
                            .h(px(22.))
                            .px(px(6.))
                            .rounded(px(4.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(11.))
                            .cursor_pointer()
                            .when(active, |el| {
                                el.bg(g.accent)
                                    .text_color(gpui::white())
                                    .font_weight(FontWeight::SEMIBOLD)
                            })
                            .when(!active, |el| {
                                el.text_color(g.text_muted).hover(|s| s.bg(g.hover))
                            })
                            .child(crate::i18n::t(label))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.set_table_detail(&tbl_click, level, window, cx);
                            })),
                    );
                }
                let mut detail_row = div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(div().flex_1().min_w_0().child(seg));
                if overridden {
                    let tbl_reset = t_qname.clone();
                    detail_row = detail_row.child(
                        div()
                            .id("insp-detail-reset")
                            .role(Role::Button)
                            .aria_label(crate::i18n::t("Voltar ao padrão do diagrama"))
                            .h(px(24.))
                            .px(px(6.))
                            .rounded(px(5.))
                            .border_1()
                            .border_color(g.edge_soft)
                            .flex()
                            .items_center()
                            .text_size(px(10.5))
                            .text_color(g.text_muted)
                            .cursor_pointer()
                            .hover(|s| s.bg(g.hover).text_color(g.text))
                            .child(crate::i18n::t("Padrão"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.clear_table_detail(&tbl_reset, window, cx);
                            })),
                    );
                }
                general_sec = general_sec.child(
                    div()
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .w(px(64.))
                                .flex_none()
                                .text_color(g.text_faint)
                                .child(crate::i18n::t("Detalhe")),
                        )
                        .child(div().flex_1().min_w_0().child(detail_row)),
                );
            }
        }

        let view = TableView {
            t,
            refs,
            t_qname: &t_qname,
            editing: &editing,
            open_col_name: &open_col_name,
        };
        let cols_sec = self.inspector_columns(g, view, window, cx);
        let indexes_sec = Self::inspector_indexes(g, view, cx);

        // ── RELAÇÕES ───────────────────────────────────────────────
        let rels_el = if refs.is_empty() {
            div()
                .text_size(px(11.5))
                .line_height(px(17.))
                .text_color(g.text_faint)
                .child(crate::i18n::t(
                    "Sem relações · arraste de uma coluna para outra tabela",
                ))
        } else {
            let mut rel_rows = div().flex().flex_col().gap(px(4.));
            for (ri, r) in refs.iter().enumerate() {
                let is_out = r.from.qualified_table() == t_qname;
                let card = match r.kind {
                    schema::RefKind::ManyToOne => "n:1",
                    schema::RefKind::OneToMany => "1:n",
                    schema::RefKind::OneToOne => "1:1",
                    schema::RefKind::ManyToMany => "n:n",
                };
                let (ft, fc) = (r.from.qualified_table(), r.from.column.clone());
                let (tt, tc) = (r.to.qualified_table(), r.to.column.clone());
                let left_txt = if is_out {
                    format!(".{}", r.from.column)
                } else {
                    format!(".{}", r.to.column)
                };
                let right_txt = if is_out {
                    format!("{tt}.{}", r.to.column)
                } else {
                    format!("{ft}.{}", r.from.column)
                };
                rel_rows = rel_rows.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .h(px(30.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(g.edge_soft)
                        .font_family(FONT_MONO)
                        .text_size(px(11.5))
                        .child(
                            Icon::new(if is_out {
                                IconName::ArrowUpRight
                            } else {
                                IconName::ArrowDownLeft
                            })
                            .size(px(12.))
                            .text_color(g.accent),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .overflow_hidden()
                                .child(div().text_color(g.text).child(left_txt))
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(g.text_faint)
                                        .child(card),
                                )
                                .child(div().truncate().text_color(g.text_muted).child(right_txt)),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("del-rel-{ri}")))
                                .role(Role::Button)
                                .aria_label(crate::i18n::t("Excluir relação e coluna FK"))
                                .p(px(3.))
                                .rounded(px(4.))
                                .cursor_pointer()
                                .text_color(g.text_faint)
                                .hover({
                                    let d = g.danger;
                                    move |s| s.text_color(d)
                                })
                                .tooltip(|window, cx| {
                                    Tooltip::new(crate::i18n::t("Excluir relação e coluna FK"))
                                        .build(window, cx)
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let (f, t) =
                                        ((ft.clone(), fc.clone()), (tt.clone(), tc.clone()));
                                    this.edit_text(false, window, cx, |text| {
                                        Some(dbml_edit::delete_ref(
                                            text,
                                            (&f.0, &f.1),
                                            (&t.0, &t.1),
                                        ))
                                    });
                                }))
                                .text_size(px(10.5))
                                .child(crate::i18n::t("Excluir FK")),
                        ),
                );
            }
            rel_rows
        };
        let rels_sec = div()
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
                crate::i18n::t("RELAÇÕES"),
                Some(refs.len()),
                None,
            ))
            .child(rels_el);

        // Seção PROPRIEDADES CUSTOMIZADAS (D13)
        let owner = PropOwner::Table(t_qname.clone());
        let mut props_list = if t.properties.is_empty() {
            div()
                .text_size(px(11.5))
                .text_color(g.text_faint)
                .child(crate::i18n::t("Sem propriedades customizadas"))
        } else {
            super::extras::properties_list(g, &owner, &t.properties, &editing, cx)
        };
        if let Some(gr) = &group {
            let owner = PropOwner::Group(gr.name.clone());
            props_list = div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(props_list)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(px(11.5))
                        .text_color(g.text_faint)
                        .child(format!("{} · {}", crate::i18n::t("Grupo"), gr.name))
                        .child(super::extras::add_property_button(g, &owner, cx)),
                )
                .child(super::extras::properties_list(
                    g,
                    &owner,
                    &gr.properties,
                    &editing,
                    cx,
                ));
        }
        let add_prop_btn = super::extras::add_property_button(g, &owner, cx);
        let props_sec = div()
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
                crate::i18n::t("PROPRIEDADES"),
                Some(t.properties.len()),
                Some(add_prop_btn),
            ))
            .child(props_list);

        // Seção DADOS / RECORDS (paginada sob demanda, D6 & D9)
        let records_page = self.docs.get(self.active).and_then(|doc| {
            dbml_analysis::query_records(
                &doc.last_text,
                &t_qname,
                0,
                crate::constants::RECORDS_PAGE_SIZE,
            )
        });
        let mut records_list = div().flex().flex_col().gap(px(4.));
        if let Some(page) = &records_page {
            if page.total_rows > page.rows.len() {
                records_list = records_list.child(
                    div()
                        .id("insp-records-open-editor")
                        .cursor_pointer()
                        .text_size(px(11.))
                        .text_color(g.accent)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_view(View::Split, cx);
                        }))
                        .child(crate::i18n::t("Muitas linhas — abrir no editor de texto")),
                );
            }
            for (ri, literals) in page.literals.iter().enumerate() {
                records_list = records_list.child(super::extras::record_row(
                    g,
                    &t_qname,
                    &page.columns,
                    ri,
                    literals,
                    &editing,
                    cx,
                ));
            }
        } else {
            records_list = records_list.child(
                div()
                    .text_size(px(11.5))
                    .text_color(g.text_faint)
                    .child(crate::i18n::t("Sem dados de exemplo (Records)")),
            );
        }
        let add_rec_tbl = t_qname.clone();
        let add_rec_cols: Vec<String> = t.columns.iter().map(|c| c.name.clone()).collect();
        let add_rec_btn = div()
            .id("insp-add-rec")
            .cursor_pointer()
            .px(px(6.))
            .py(px(2.))
            .rounded(px(4.))
            .text_size(px(11.))
            .text_color(g.accent)
            .on_click(cx.listener(move |this, _, window, cx| {
                let tbl = add_rec_tbl.clone();
                let cols = add_rec_cols.clone();
                let col_refs: Vec<&str> = cols.iter().map(String::as_str).collect();
                let vals: Vec<&str> = vec!["null"; cols.len().max(1)];
                this.edit_text(false, window, cx, |text| {
                    dbml_edit::add_record_row(text, &tbl, &col_refs, &vals)
                });
            }))
            .child("+")
            .into_any_element();
        let records_sec = div()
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
                crate::i18n::t("DADOS"),
                Some(t.record_count),
                Some(add_rec_btn),
            ))
            .child(records_list);

        let del_lbl = crate::i18n::t("Excluir tabela");
        let body = div().flex().flex_col().children([
            ident,
            general_sec,
            cols_sec,
            indexes_sec,
            rels_sec,
            props_sec,
            records_sec,
        ]);
        (
            body,
            Some(footer_danger(
                g,
                "insp-del-table",
                del_lbl.to_string(),
                del_lbl,
                true,
            )),
        )
    }
}
