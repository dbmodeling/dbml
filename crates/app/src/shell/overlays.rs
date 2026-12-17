//! Sobreposições: command palette, busca rápida, atalhos e ir para tabela.

use super::*;
use crate::constants::{NUDGE_SHORTCUT_GROUP, NUDGE_SHORTCUT_KEY, NUDGE_SHORTCUT_LABEL};

impl Shell {
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI palette builder; splitting obscures popup hierarchy."
    )]
    pub(super) fn open_palette(
        &mut self,
        _: &OpenPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.palette.clone();
        let connect_open = self.connect_dialog_open();
        let offers = actions::UpdateOffers {
            restart: self.updates.restart_ready().is_some(),
            install: self.updates.install_ready_version().is_some(),
        };
        let shell = cx.entity();
        // tabelas e colunas do documento ativo; só entram na lista quando há busca digitada
        let tables: Vec<(String, Vec<String>)> = self.doc().map_or_else(Vec::new, |d| {
            d.diagram
                .read(cx)
                .schema()
                .tables
                .iter()
                .map(|t| {
                    let cols = t.columns.iter().map(|c| c.name.clone()).collect();
                    (t.qualified_name(), cols)
                })
                .collect()
        });
        let g = Glass::of_scaled(self.mode, self.translucent, self.ui_scale);
        window.open_dialog(cx, move |dialog, _, _| {
            let (shell, tables) = (shell.clone(), tables.clone());
            let state = state.clone();
            // sem título/botão de fechar e sem padding: a própria paleta ocupa a moldura (Esc fecha)
            dialog_bare(dialog, &g, 600.)
                .margin_top(px(64.))
                .content(move |content, _, cx| {
                    let mut groups: Vec<(&str, Vec<CommandItem>)> = Vec::new();
                    // ação de cada item, por seção: despachada no `on_confirm`, depois de fechar a
                    // paleta (o `.action` do item a dispararia antes e o `close_dialog` fecharia o
                    // diálogo recém-aberto, p.ex. Atalhos, Importar SQL e Conectar ao banco)
                    let mut acts: Vec<Vec<Box<dyn Action>>> = Vec::new();
                    for e in actions::catalog() {
                        if e.action.partial_eq(&OpenPalette)
                            || !actions::palette_lists(&e, connect_open, offers)
                        {
                            continue;
                        }
                        // linha própria: ícone da ação, nome e atalho como chip mono à direita
                        let (label, ctx, icon) =
                            (e.label, e.context, action_icon(e.action.as_ref(), e.group));
                        let act = e.action.boxed_clone();
                        let item = CommandItem::new().label(label).child(move |window, _| {
                            div()
                                .flex_1()
                                .h(px(18.))
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_size(TEXT_SM)
                                .line_height(px(18.))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(10.))
                                        .child(
                                            Icon::new(icon).size(px(14.)).text_color(g.text_faint),
                                        )
                                        .child(label),
                                )
                                .children(
                                    Kbd::binding_for_action(act.as_ref(), Some(ctx), window)
                                        .map(|k| shortcut_chip(k, &g)),
                                )
                        });
                        if let Some(i) = groups.iter().position(|(g, _)| *g == e.group) {
                            groups[i].1.push(item);
                            acts[i].push(e.action);
                        } else {
                            groups.push((e.group, vec![item]));
                            acts.push(vec![e.action]);
                        }
                    }
                    // alvo (tabela) de cada item das seções de tabelas/colunas, por seção
                    let mut targets: Vec<Vec<String>> = vec![Vec::new(); groups.len()];
                    let query = state.read(cx).query(cx).trim().to_lowercase();
                    if !query.is_empty() {
                        let hit = |text: &str| text.to_lowercase().contains(&query);
                        let found_tables: Vec<&str> = tables
                            .iter()
                            .map(|(t, _)| t.as_str())
                            .filter(|t| hit(t))
                            .take(PALETTE_HITS)
                            .collect();
                        let found_cols: Vec<(&str, String)> = tables
                            .iter()
                            .flat_map(|(t, cols)| {
                                cols.iter().map(move |c| (t.as_str(), format!("{t}.{c}")))
                            })
                            .filter(|(_, label)| hit(label))
                            .take(PALETTE_HITS)
                            .collect();
                        let item = |icon: IconName, label: String| {
                            let shown = label.clone();
                            CommandItem::new().label(label).child(move |_, _| {
                                div()
                                    .flex_1()
                                    .h(px(18.))
                                    .flex()
                                    .items_center()
                                    .gap(SP_SM)
                                    .child(Icon::new(icon).size(px(14.)).text_color(g.text_faint))
                                    .child(
                                        div()
                                            .font_family(FONT_MONO)
                                            .text_size(px(12.5))
                                            .child(shown.clone()),
                                    )
                            })
                        };
                        if !found_tables.is_empty() {
                            targets.push(found_tables.iter().map(|t| (*t).to_string()).collect());
                            let items = found_tables
                                .iter()
                                .map(|t| item(IconName::Table2, (*t).to_string()));
                            groups.push(("Tabelas", items.collect()));
                        }
                        if !found_cols.is_empty() {
                            targets
                                .push(found_cols.iter().map(|(t, _)| (*t).to_string()).collect());
                            let items = found_cols
                                .iter()
                                .map(|(_, l)| item(IconName::Columns3, l.clone()));
                            groups.push(("Colunas", items.collect()));
                        }
                    }
                    let shell = shell.clone();
                    let mut cmd = Command::new(&state)
                        .placeholder(crate::i18n::t("Buscar tabelas, colunas, comandos…"))
                        .bordered(false)
                        .max_h(px(420.))
                        .footer(move |state, _, _| {
                            let n = state.matched_count();
                            div()
                                .h(px(34.))
                                .flex()
                                .items_center()
                                .gap(px(16.))
                                .px(px(14.))
                                .border_t_1()
                                .border_color(g.edge_soft)
                                .text_size(px(11.5))
                                .text_color(g.text_faint)
                                .child(crate::i18n::t("↑↓ navegar"))
                                .child(crate::i18n::t("↵ executar"))
                                .child(crate::i18n::t("Esc fechar"))
                                .child(div().flex_1())
                                .child(crate::i18n::t("{} comandos").replace("{}", &n.to_string()))
                        })
                        // raio do item = 11 - 4 (padding da lista) = 7
                        .rounded(px(11.))
                        .on_confirm(move |ix, window, cx| {
                            window.close_dialog(cx);
                            if let Some(a) = acts.get(ix.section).and_then(|v| v.get(ix.row)) {
                                window.dispatch_action(a.boxed_clone(), cx);
                            }
                            if let Some(table) = targets.get(ix.section).and_then(|v| v.get(ix.row))
                            {
                                let table = table.clone();
                                shell.update(cx, |this, cx| this.go_to_table(&table, window, cx));
                            }
                        });
                    for (g, items) in groups {
                        cmd = cmd.group(CommandGroup::new().label(crate::i18n::t(g)).items(items));
                    }
                    content.child(cmd)
                })
        });
        // o foco vai para o campo de busca (digitar filtra, setas navegam)
        let state = self.palette.clone();
        window.defer(cx, move |window, cx| {
            state.update(cx, |s, cx| s.focus(window, cx));
        });
    }

    /// Seleciona a tabela no canvas e, com o editor aberto, rola o editor até ela.
    pub(super) fn go_to_table(&mut self, table: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.with_diagram(cx, |d| d.focus_table(table));
        if !self.editor_open {
            return;
        }
        let Some(doc) = self.doc() else { return };
        let text = doc.editor.read(cx).value().to_string();
        if let Some(block) = crate::ide::table_block(&text, table) {
            self.reveal(block.start, window, cx);
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI search builder; splitting obscures popup hierarchy."
    )]
    pub(super) fn open_quick_search(
        &mut self,
        _: &QuickSearch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.doc() else { return };
        let schema = doc.diagram.read(cx).schema().clone();
        let state = self.quick_search.clone();
        let shell = cx.entity();
        let g = Glass::of_scaled(self.mode, self.translucent, self.ui_scale);
        window.open_dialog(cx, move |dialog, _, _| {
            let (shell, schema) = (shell.clone(), schema.clone());
            let state = state.clone();
            dialog_bare(dialog, &g, 560.)
                .margin_top(px(64.))
                .content(move |content, _, cx| {
                    let query = state.read(cx).query(cx);
                    let hits = dbml_analysis::search_schema(&schema, &query);
                    let mut items = Vec::with_capacity(hits.len().min(60));
                    let mut targets: Vec<dbml_analysis::SearchKind> = Vec::new();
                    for hit in hits.into_iter().take(60) {
                        let (badge_txt, icon) = match &hit.kind {
                            dbml_analysis::SearchKind::Table { .. } => ("TABLE", IconName::Table2),
                            dbml_analysis::SearchKind::Column { .. } => ("COL", IconName::Columns3),
                            dbml_analysis::SearchKind::Enum { .. } => ("ENUM", IconName::List),
                        };
                        let label = hit.label.clone();
                        let detail = hit.detail.clone();
                        targets.push(hit.kind);
                        items.push(CommandItem::new().label(format!("{label} {detail}")).child(
                            move |_, _| {
                                div()
                                    .flex_1()
                                    .h(px(20.))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(SP_SM)
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(SP_SM)
                                            .min_w_0()
                                            .child(
                                                Icon::new(icon)
                                                    .size(px(14.))
                                                    .text_color(g.text_faint),
                                            )
                                            .child(
                                                div()
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(12.5))
                                                    .truncate()
                                                    .child(label.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .flex_none()
                                            .child(
                                                div()
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(11.))
                                                    .text_color(g.text_faint)
                                                    .child(detail.clone()),
                                            )
                                            .child(
                                                div()
                                                    .px(px(5.))
                                                    .py(px(1.))
                                                    .rounded(px(4.))
                                                    .bg(g.selected)
                                                    .font_family(FONT_MONO)
                                                    .text_size(px(9.5))
                                                    .text_color(g.text_muted)
                                                    .child(badge_txt),
                                            ),
                                    )
                            },
                        ));
                    }
                    let shell = shell.clone();
                    let count = targets.len();
                    let cmd = Command::new(&state)
                        .placeholder(crate::i18n::t("Buscar tabelas, colunas, tipos, enums…"))
                        .bordered(false)
                        .max_h(px(400.))
                        .group(
                            CommandGroup::new()
                                .label(crate::i18n::t("Resultados"))
                                .items(items),
                        )
                        .footer(move |_, _, _| {
                            div()
                                .h(px(34.))
                                .flex()
                                .items_center()
                                .gap(px(16.))
                                .px(px(14.))
                                .border_t_1()
                                .border_color(g.edge_soft)
                                .text_size(px(11.5))
                                .text_color(g.text_faint)
                                .child(crate::i18n::t("↑↓ navegar"))
                                .child(crate::i18n::t("↵ ir para"))
                                .child(crate::i18n::t("Esc fechar"))
                                .child(div().flex_1())
                                .child(format!("{count}"))
                        })
                        .rounded(px(11.))
                        .on_confirm(move |ix, window, cx| {
                            window.close_dialog(cx);
                            if let Some(kind) = targets.get(ix.row).cloned() {
                                shell.update(cx, |this, cx| match kind {
                                    dbml_analysis::SearchKind::Table { table, .. } => {
                                        this.go_to_table(&table, window, cx);
                                    }
                                    dbml_analysis::SearchKind::Column { table, column, .. } => {
                                        this.with_diagram(cx, |d| {
                                            d.focus_column(&table, &column);
                                        });
                                        this.open_col = Some((table.clone(), Some(column)));
                                        this.fk_pick = None;
                                        if this.editor_open
                                            && let Some(doc) = this.doc()
                                        {
                                            let text = doc.editor.read(cx).value().to_string();
                                            if let Some(block) =
                                                crate::ide::table_block(&text, &table)
                                            {
                                                this.reveal(block.start, window, cx);
                                            }
                                        }
                                        cx.notify();
                                    }
                                    dbml_analysis::SearchKind::Enum { name, .. } => {
                                        this.with_diagram(cx, |d| d.focus_enum(&name));
                                        cx.notify();
                                    }
                                });
                            }
                        });
                    content.child(cmd)
                })
        });
        let state = self.quick_search.clone();
        window.defer(cx, move |window, cx| {
            state.update(cx, |s, cx| s.focus(window, cx));
        });
    }

    pub(super) fn show_shortcuts(
        &mut self,
        _: &ShowShortcuts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let g = Glass::of_scaled(self.mode, self.translucent, self.ui_scale);
        let filter =
            cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("Filtrar atalhos")));
        window.open_dialog(cx, move |dialog, _, _| {
            let filter = filter.clone();
            dialog_bare(dialog, &g, 800.).content(move |content, window, cx| {
                let query = filter.read(cx).value().trim().to_lowercase();
                // grupos na ordem do catálogo; só ações com atalho, filtradas pela busca
                let mut groups: Vec<(&str, Vec<(&str, Kbd)>)> = Vec::new();
                for e in actions::catalog() {
                    if e.binding.is_none() || !e.label.to_lowercase().contains(&query) {
                        continue;
                    }
                    let Some(k) =
                        Kbd::binding_for_action(e.action.as_ref(), Some(e.context), window)
                    else {
                        continue;
                    };
                    match groups.iter_mut().find(|(n, _)| *n == e.group) {
                        Some((_, v)) => v.push((e.label, k)),
                        None => groups.push((e.group, vec![(e.label, k)])),
                    }
                }
                push_nudge_row(&mut groups, &query);
                // duas colunas: cada grupo vai para a coluna com menos linhas
                let col = || div().flex_1().flex().flex_col();
                let (mut left, mut right, mut n_left, mut n_right) = (col(), col(), 0, 0);
                for (name, items) in groups {
                    let n = items.len() + 2;
                    let mut d = div().flex().flex_col().child(
                        div()
                            .pt(px(14.))
                            .pb(px(6.))
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(g.text_faint)
                            .child(crate::i18n::t(name).to_uppercase()),
                    );
                    for (label, k) in items {
                        d = d.child(
                            div()
                                .h(px(28.))
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .border_b_1()
                                .border_color(g.edge_soft)
                                .text_size(TEXT_SM)
                                .child(div().flex_1().child(label))
                                .child(shortcut_chip(k, &g)),
                        );
                    }
                    if n_left <= n_right {
                        (left, n_left) = (left.child(d), n_left + n);
                    } else {
                        (right, n_right) = (right.child(d), n_right + n);
                    }
                }
                content
                    .child(
                        div()
                            .h(px(52.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .pl(px(18.))
                            .pr(px(12.))
                            .border_b_1()
                            .border_color(g.edge_soft)
                            .child(
                                Icon::new(IconName::Keyboard)
                                    .size(px(16.))
                                    .text_color(g.accent),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(crate::i18n::t("Atalhos de teclado")),
                            )
                            .child(
                                div()
                                    .w(px(200.))
                                    .h(px(28.))
                                    .px(px(8.))
                                    .rounded(px(7.))
                                    .bg(g.input)
                                    .border_1()
                                    .border_color(g.edge_soft)
                                    .flex()
                                    .items_center()
                                    .child(
                                        Input::new(&filter).small().appearance(false).prefix(
                                            Icon::new(IconName::Search)
                                                .size(px(12.))
                                                .text_color(g.text_faint),
                                        ),
                                    ),
                            )
                            .child(dialog_close(&g)),
                    )
                    .child(
                        div()
                            .id("shortcuts-list")
                            .max_h(px(560.))
                            .overflow_y_scroll()
                            .flex()
                            .gap(px(28.))
                            .px(px(18.))
                            .pb(px(18.))
                            .child(left)
                            .child(right),
                    )
            })
        });
    }
}

/// Linha das setas no diálogo de atalhos: elas não passam pelo catálogo (o canvas as trata direto).
fn push_nudge_row<'a>(groups: &mut Vec<(&'a str, Vec<(&'a str, Kbd)>)>, query: &str) {
    let label = crate::i18n::t(NUDGE_SHORTCUT_LABEL);
    if !label.to_lowercase().contains(query) {
        return;
    }
    let Ok(key) = Keystroke::parse(NUDGE_SHORTCUT_KEY) else {
        return;
    };
    let group = crate::i18n::t(NUDGE_SHORTCUT_GROUP);
    match groups.iter_mut().find(|(name, _)| *name == group) {
        Some((_, rows)) => rows.push((label, Kbd::new(key))),
        None => groups.push((group, vec![(label, Kbd::new(key))])),
    }
}
