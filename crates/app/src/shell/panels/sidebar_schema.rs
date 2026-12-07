//! Aba Esquema do painel lateral: grupos, tabelas soltas, enums, relações, filtro e validação.

use super::*;

impl Shell {
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI pane builder; splitting obscures schema-pane hierarchy."
    )]
    pub(super) fn schema_pane(&self, g: &Glass, cx: &mut Context<Self>) -> Div {
        let Some(doc) = self.doc() else { return div() };
        // filtro do explorador: substring sem diferenciar maiúsculas; vazio = tudo
        let filter_open = self.filter.is_some();
        let query = self
            .filter
            .as_ref()
            .map(|(i, _)| i.read(cx).value().trim().to_lowercase())
            .filter(|q| !q.is_empty());
        let hit = |text: &str| {
            query
                .as_ref()
                .is_none_or(|q| text.to_lowercase().contains(q))
        };
        let d = doc.diagram.read(cx);
        let sel = d.selection();
        let sel_enum = d.selected_enum().map(|e| e.name.clone());
        let schema = d.schema().clone();
        let row = |t: &schema::Table, tint: Option<Hsla>, cx: &mut Context<Self>| {
            let qname = t.qualified_name();
            let on = sel.contains(&qname);
            let name = qname.clone();
            Self::row(g, SharedString::from(format!("side-{qname}")), on)
                .aria_label(crate::i18n::t("Tabela {}").replace("{}", &qname))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let n = name.clone();
                    this.with_diagram(cx, |d| d.focus_table(&n));
                    this.inspector_open = true;
                    this.save_prefs();
                    cx.notify();
                }))
                .child(
                    Icon::new(IconName::Table2)
                        .size(px(14.))
                        .text_color(tint.unwrap_or(g.accent)),
                )
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .font_family(FONT_MONO)
                        .text_size(px(12.5))
                        .child(qname),
                )
                .child(
                    div()
                        .font_family(FONT_MONO)
                        .text_size(px(11.))
                        .text_color(g.text_faint)
                        .child(t.columns.len().to_string()),
                )
        };
        let mut body = div().flex().flex_col();
        let mut shown_tables = 0;
        for gr in &schema.groups {
            let members: Vec<_> = gr
                .tables
                .iter()
                .filter_map(|n| schema.table(n))
                .filter(|t| hit(&t.qualified_name()) || hit(&gr.name))
                .collect();
            if query.is_some() && members.is_empty() {
                continue;
            }
            shown_tables += members.len();
            let c = gr
                .color
                .as_deref()
                .and_then(hex)
                .unwrap_or_else(|| crate::canvas::group_color(&schema, &gr.name));
            body = body.child(
                Self::plain_row(g)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(g.text)
                    .child(Icon::new(IconName::Layers).size(px(14.)).text_color(c))
                    .child(div().flex_1().truncate().child(gr.name.clone()))
                    .child(
                        div()
                            .font_family(FONT_MONO)
                            .text_size(px(11.))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(g.text_faint)
                            .child(gr.tables.len().to_string()),
                    ),
            );
            for t in members {
                body = body.child(row(t, Some(c), cx).pl(px(26.)));
            }
        }
        let loose: Vec<_> = schema
            .tables
            .iter()
            .filter(|t| schema.group_of(&t.qualified_name()).is_none())
            .filter(|t| hit(&t.qualified_name()))
            .collect();
        let loose_count = loose.len();
        shown_tables += loose_count;
        let mut loose_rows = div().flex().flex_col();
        for t in loose {
            loose_rows = loose_rows.child(row(t, t.color.as_deref().and_then(hex), cx).pl(px(8.)));
        }
        let mut enums_list = div().flex().flex_col();
        let enums: Vec<_> = schema.enums.iter().filter(|e| hit(&e.name)).collect();
        for en in &enums {
            let name = en.name.clone();
            let on = sel_enum.as_deref() == Some(name.as_str());
            enums_list = enums_list.child(
                Self::row(g, SharedString::from(format!("schema-enum-{name}")), on)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.with_diagram(cx, |d| d.focus_enum(&name));
                        this.inspector_open = true;
                        this.save_prefs();
                        cx.notify();
                    }))
                    .child(Icon::new(IconName::List).size(px(14.)).text_color(g.accent))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .font_family(FONT_MONO)
                            .text_size(px(12.5))
                            .child(en.name.clone()),
                    )
                    .child(
                        div()
                            .font_family(FONT_MONO)
                            .text_size(px(11.))
                            .text_color(g.text_faint)
                            .child(en.values.len().to_string()),
                    ),
            );
        }
        let mut refs = div().flex().flex_col();
        let ref_label =
            |r: &schema::Ref| format!("{} → {}", r.from.qualified_table(), r.to.qualified_table());
        let shown_refs: Vec<_> = schema.refs.iter().filter(|r| hit(&ref_label(r))).collect();
        for r in &shown_refs {
            refs = refs.child(
                Self::plain_row(g)
                    .h(px(28.))
                    .child(
                        Icon::new(IconName::ArrowUpRight)
                            .size(px(14.))
                            .text_color(g.text_faint),
                    )
                    .child(
                        div()
                            .truncate()
                            .font_family(FONT_MONO)
                            .text_size(px(12.5))
                            .child(ref_label(r)),
                    ),
            );
        }
        // com filtro, grupos sem itens visíveis somem
        let filtering = query.is_some();
        let mut out = div().flex().flex_col();
        let make_sec = |id: &'static str,
                        key: &'static str,
                        title: &'static str,
                        n: usize,
                        force_collapsed: bool,
                        items: Div,
                        this_collapsed: &std::collections::HashSet<String>,
                        cx: &mut Context<Self>| {
            let user_toggled = this_collapsed.contains(key);
            let is_collapsed = if force_collapsed {
                !user_toggled
            } else {
                user_toggled || n == 0
            };
            let k = key.to_string();
            div()
                .flex_none()
                .flex()
                .flex_col()
                .border_t_1()
                .border_color(g.edge_soft)
                .pb(px(6.))
                .child(
                    Self::list_section(g, id, title, Some(n), is_collapsed).on_click(cx.listener(
                        move |this, _, _, cx| {
                            if !this.collapsed.remove(&k) {
                                this.collapsed.insert(k.clone());
                            }
                            cx.notify();
                        },
                    )),
                )
                .child(motion::reveal(
                    (ElementId::from(id), "body"),
                    !is_collapsed,
                    items,
                ))
        };
        if !filtering || shown_tables > 0 {
            if !schema.groups.is_empty() {
                out = out.child(make_sec(
                    "sec-groups",
                    "schema:groups",
                    crate::i18n::t("GRUPOS"),
                    schema.groups.len(),
                    false,
                    body,
                    &self.collapsed,
                    cx,
                ));
            }
            out = out.child(make_sec(
                "sec-tables",
                "schema:tables",
                if schema.groups.is_empty() {
                    crate::i18n::t("TABELAS")
                } else {
                    crate::i18n::t("SEM GRUPO")
                },
                loose_count,
                false,
                loose_rows,
                &self.collapsed,
                cx,
            ));
        }
        if !filtering || !enums.is_empty() {
            out = out.child(make_sec(
                "sec-enums",
                "schema:enums",
                "ENUMS",
                enums.len(),
                enums.is_empty(),
                enums_list,
                &self.collapsed,
                cx,
            ));
        }
        if !filtering || !shown_refs.is_empty() {
            let auto_collapse_refs = shown_refs.len() > 3 && !sel.is_empty();
            out = out.child(make_sec(
                "sec-refs",
                "schema:refs",
                crate::i18n::t("RELAÇÕES"),
                shown_refs.len(),
                auto_collapse_refs,
                refs,
                &self.collapsed,
                cx,
            ));
        }
        let filter_field = self.filter.as_ref().map(|(input, _)| {
            div().flex_none().px(px(10.)).pb(px(8.)).child(
                div()
                    .id("explorer-filter")
                    .role(Role::SearchInput)
                    .aria_label(crate::i18n::t("Filtrar tabelas"))
                    .h(px(26.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .bg(g.input)
                    .border_1()
                    .border_color(g.edge_soft)
                    .flex()
                    .items_center()
                    .on_action(cx.listener(|this, _: &Escape, window, cx| {
                        this.close_filter(window, cx);
                    }))
                    .child(Input::new(input).small().appearance(false)),
            )
        });
        let n_probs = doc.diags.len();
        let (errors, warnings) = doc.counts();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(PANEL_HEADER_H)
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pl(px(14.))
                    .pr(px(8.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(crate::i18n::t("Esquema"))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("schema-filter")
                            .role(Role::Button)
                            .aria_label(crate::i18n::t("Filtrar tabelas"))
                            .p(px(4.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .text_color(if filter_open { g.text } else { g.text_faint })
                            .when(filter_open, |d| d.bg(g.hover))
                            .hover({
                                let (h, t) = (g.hover, g.text);
                                move |s| s.bg(h).text_color(t)
                            })
                            .tooltip(|window, cx| {
                                Tooltip::new(crate::i18n::t("Filtrar tabelas"))
                                    .action(&FilterExplorer, Some(actions::CTX))
                                    .build(window, cx)
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_filter_explorer(window, cx);
                            }))
                            .child(Icon::new(IconName::ListFilter).size(px(14.))),
                    )
                    .child(Self::pane_icon_btn(
                        g,
                        "schema-new",
                        IconName::Plus,
                        crate::i18n::t("Nova tabela"),
                        Box::new(NewTable),
                    ))
                    .child(Self::pane_icon_btn(
                        g,
                        "schema-close",
                        IconName::ChevronsLeft,
                        crate::i18n::t("Fechar painel"),
                        Box::new(ToggleSidebar),
                    )),
            )
            .children(filter_field)
            .child(
                div()
                    .id("sidebar-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .child(out)
                    .child(div().flex_1().border_t_1().border_color(g.edge_soft)),
            )
            .child(
                div()
                    .id("schema-validation")
                    .role(Role::Button)
                    .aria_label(crate::i18n::t("Mostrar problemas"))
                    .flex_none()
                    .border_t_1()
                    .border_color(g.edge_soft)
                    .px(px(14.))
                    .py(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .text_color(g.text_muted)
                    .cursor_pointer()
                    .hover({
                        let h = g.hover;
                        move |s| s.bg(h)
                    })
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(ShowProblems), cx))
                    .child(
                        Icon::new(if n_probs == 0 {
                            IconName::CircleCheck
                        } else {
                            IconName::CircleX
                        })
                        .size(px(14.))
                        .text_color(if n_probs == 0 {
                            g.ok
                        } else {
                            g.danger
                        }),
                    )
                    .child(if errors == 0 && warnings > 0 {
                        format!(
                            "{warnings} {}",
                            crate::i18n::t(if warnings == 1 { "aviso" } else { "avisos" })
                        )
                    } else if n_probs == 0 {
                        crate::i18n::t("Modelo válido").to_string()
                    } else if n_probs == 1 {
                        crate::i18n::t("1 problema").to_string()
                    } else {
                        crate::i18n::t("{} problemas").replace("{}", &n_probs.to_string())
                    })
                    .child(div().flex_1())
                    .child(
                        div()
                            .font_family(FONT_MONO)
                            .text_size(px(11.))
                            .text_color(g.text_faint)
                            .child(format!(
                                "{} · {} · {}",
                                schema.tables.len(),
                                schema.tables.iter().map(|t| t.columns.len()).sum::<usize>(),
                                schema.refs.len()
                            )),
                    ),
            )
    }
}
