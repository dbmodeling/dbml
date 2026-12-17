//! Painel do editor DBML, tela inicial (sem arquivo) e barra de status.

use super::*;

impl Shell {
    pub(in crate::shell) fn editor_panel(&self, g: &Glass, cx: &App) -> Div {
        let Some(doc) = self.doc() else { return div() };
        let selected_table = doc
            .diagram
            .read(cx)
            .selected()
            .map(schema::Table::qualified_name)
            .filter(|t| crate::ide::table_block(&doc.last_text, t).is_some());
        let errors = doc.counts().0;
        let (state_icon, state_color, state) = if errors > 0 {
            (
                IconName::CircleX,
                g.danger,
                if errors == 1 {
                    crate::i18n::t("1 erro").to_string()
                } else {
                    crate::i18n::t("{} erros").replace("{}", &errors.to_string())
                },
            )
        } else {
            (
                IconName::RefreshCw,
                g.ok,
                crate::i18n::t("sincronizado").to_string(),
            )
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(g.editor)
            .map(|d| {
                if self.bars.rail_side.is_right() {
                    d.border_l_1()
                } else {
                    d.border_r_1()
                }
            })
            .border_color(g.edge_soft)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(PANEL_HEADER_H)
                    .flex_none()
                    .pl(px(12.))
                    .pr(px(8.))
                    .border_b_1()
                    .border_color(g.edge_soft)
                    .font_family(FONT_MONO)
                    .text_size(px(12.))
                    .text_color(g.text_faint)
                    .child(
                        Icon::new(IconName::FileCode)
                            .size(px(14.))
                            .text_color(g.accent),
                    )
                    .child(div().min_w_0().truncate().child(doc.title.clone()))
                    .children(selected_table.map(|name| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(Icon::new(IconName::ChevronRight).size(px(12.)))
                            .child(
                                div()
                                    .text_color(g.text)
                                    .child(crate::i18n::t("Tabela {}").replace("{}", &name)),
                            )
                    }))
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .font_family(FONT)
                            .text_size(px(12.))
                            .text_color(state_color)
                            .child(Icon::new(state_icon).size(px(12.)))
                            .child(state),
                    )
                    .child(Self::pane_icon_btn(
                        g,
                        "editor-format",
                        IconName::WandSparkles,
                        crate::i18n::t("Formatar documento"),
                        Box::new(FormatDocument),
                    ))
                    .child(Self::pane_icon_btn(
                        g,
                        "editor-close",
                        IconName::X,
                        crate::i18n::t("Fechar editor"),
                        Box::new(ToggleEditor),
                    )),
            )
            .child(
                div().flex_1().min_h_0().py(px(10.)).child(
                    // Viewer: digitação recusada pelo próprio editor (seleção e cópia continuam)
                    Editor::new(&doc.editor)
                        .readonly(self.collab_viewer_lock())
                        .appearance(false)
                        .bordered(false)
                        .text_size(px(12.5))
                        .line_height(px(22.))
                        .h_full(),
                ),
            )
    }

    /// Tela inicial (sem arquivo aberto): hero `dbmodeling` + colunas `INICIAR` e `RECENTES`.
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI empty-state builder; splitting obscures hierarchy."
    )]
    pub(in crate::shell) fn empty_state(&self, g: &Glass, cx: &mut Context<Self>) -> Div {
        let item = |id: &'static str,
                    icon: IconName,
                    label: &'static str,
                    keys: &'static str,
                    primary: bool,
                    action: Box<dyn Action>| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(label)
                .px(px(10.))
                .py(px(9.))
                .rounded(px(8.))
                .flex()
                .items_center()
                .gap(px(10.))
                .text_size(px(13.5))
                .cursor_pointer()
                .when(primary, |d| d.bg(g.hover))
                .when(!primary, |d| {
                    let h = g.hover;
                    d.hover(move |s| s.bg(h))
                })
                .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
                .child(Icon::new(icon).size(px(16.)).text_color(g.accent))
                .child(label)
                .child(div().flex_1())
                .when(!keys.is_empty(), |d| {
                    d.child(
                        div()
                            .font_family(FONT_MONO)
                            .text_size(px(11.))
                            .text_color(g.text_faint)
                            .child(keys),
                    )
                })
        };
        let start = div()
            .w(px(260.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(Self::empty_label(g, crate::i18n::t("INICIAR")).px(px(10.)))
            .child(item(
                "empty-folder",
                IconName::FolderOpen,
                crate::i18n::t("Abrir pasta"),
                "Ctrl Shift O",
                true,
                Box::new(OpenFolder),
            ))
            .child(item(
                "empty-new",
                IconName::FilePlus,
                crate::i18n::t("Novo arquivo"),
                "Ctrl N",
                false,
                Box::new(NewFile),
            ))
            .child(item(
                "empty-open",
                IconName::FileCode,
                crate::i18n::t("Abrir arquivo .dbml"),
                "Ctrl O",
                false,
                Box::new(OpenFile),
            ))
            .child(item(
                "empty-import",
                IconName::FileInput,
                crate::i18n::t("Importar SQL DDL"),
                "",
                false,
                Box::new(ImportSqlDdl),
            ))
            .child(item(
                "empty-connect",
                IconName::Database,
                crate::i18n::t("Conectar ao banco"),
                "",
                false,
                Box::new(ConnectDatabase),
            ))
            .child(item(
                "empty-sample",
                IconName::FileCode,
                crate::i18n::t("Ver exemplo"),
                "",
                false,
                Box::new(OpenSample),
            ));
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from);
        let now = crate::session::now_secs();
        let mut recent = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(Self::empty_label(g, crate::i18n::t("RECENTES")).px(px(12.)));
        let recent_hues = [0usize, 2, 5, 7, 4];
        for (i, r) in self.recent.iter().take(5).enumerate() {
            let name = file_title(&r.path);
            let dir = r
                .path
                .parent()
                .map(|d| crate::session::short_dir(d, home.as_deref()))
                .unwrap_or_default();
            let path = r.path.clone();
            let icon_color = TABLE_COLORS
                .get(recent_hues[i % recent_hues.len()])
                .and_then(|(_, h)| hex(h))
                .unwrap_or(g.accent);
            recent = recent.child(
                div()
                    .id(("recent", i))
                    .role(Role::Button)
                    .aria_label(crate::i18n::t("Abrir {}").replace("{}", &name))
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(9.))
                    .border_b_1()
                    .border_color(g.edge_soft)
                    .text_size(px(13.5))
                    .text_color(g.text)
                    .cursor_pointer()
                    .hover({
                        let h = g.hover;
                        move |s| s.bg(h)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_path(path.clone(), window, cx);
                    }))
                    .child(
                        Icon::new(IconName::FileCode)
                            .size(px(15.))
                            .flex_none()
                            .text_color(icon_color),
                    )
                    .child(div().w(px(160.)).flex_none().truncate().child(name))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(FONT_MONO)
                            .text_size(px(12.))
                            .text_color(g.text_faint)
                            .child(dir),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(g.text_muted)
                            .child(if r.tables == 1 {
                                crate::i18n::t("1 tabela").to_string()
                            } else {
                                crate::i18n::t("{} tabelas").replace("{}", &r.tables.to_string())
                            }),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w(px(70.))
                            .flex()
                            .justify_end()
                            .text_size(px(12.))
                            .text_color(g.text_faint)
                            .child(crate::session::ago(r.at, now)),
                    ),
            );
        }
        let hero_shadow = BoxShadow {
            color: g.accent.opacity(0.35),
            offset: point(px(0.), px(12.)),
            blur_radius: px(30.),
            spread_radius: px(0.),
            inset: false,
        };
        div()
            .size_full()
            .bg(g.surface)
            .flex()
            .flex_col()
            .gap(px(40.))
            .px(px(80.))
            .py(px(72.))
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(18.))
                    .child(
                        div()
                            .size(px(60.))
                            .rounded(px(17.))
                            .shadow(vec![hero_shadow])
                            .child(img("brand/icon-64.png").size(px(60.)).rounded(px(17.))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(30.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(crate::APP_DISPLAY_NAME),
                            )
                            .child(
                                div().text_size(px(14.)).text_color(g.text_muted).child(
                                    crate::i18n::t("Nenhum arquivo aberto · abra uma pasta de projeto ou inicie um novo esquema"),
                                ),
                            ),
                    ),
            )
            .child(div().flex().gap(px(56.)).min_w_0().child(start).child(recent))
    }

    fn empty_label(g: &Glass, text: &'static str) -> Div {
        div()
            .pb(px(8.))
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(g.text_faint)
            .child(text)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI statusbar builder; splitting obscures hierarchy."
    )]
    pub(in crate::shell) fn statusbar(
        &self,
        g: &Glass,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut bar = div()
            .h(STATUSBAR_H)
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(16.))
            .px(SP_MD)
            .font_family(FONT_MONO)
            .bg(g.rail)
            .border_t_1()
            .border_color(g.edge_soft)
            .text_size(px(11.5))
            .text_color(g.text_faint);
        if let Some(doc) = self.doc() {
            let d = doc.diagram.read(cx);
            let s = d.schema();
            let problems = doc.diags.len();
            bar = bar
                .child(
                    div()
                        .id("status-problems")
                        .role(Role::Button)
                        .aria_label(crate::i18n::t("Problemas"))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .cursor_pointer()
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(ShowProblems), cx);
                        })
                        .child(
                            Icon::new(if problems == 0 {
                                IconName::CircleCheck
                            } else {
                                IconName::CircleX
                            })
                            .size(px(12.))
                            .text_color(if problems == 0 {
                                g.ok
                            } else {
                                g.danger
                            }),
                        )
                        .child(format!(
                            "{} {}",
                            problems,
                            crate::i18n::t(if problems == 1 {
                                "problema"
                            } else {
                                "problemas"
                            })
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(Icon::new(IconName::Table2).size(px(12.)))
                        .child(
                            crate::i18n::t("{} tabelas · {} relações")
                                .replacen("{}", &s.tables.len().to_string(), 1)
                                .replacen("{}", &s.refs.len().to_string(), 1),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .justify_center()
                        .font_family(FONT)
                        .truncate()
                        .when(!compact, |e| e.child(d.hint())),
                )
                .when(!d.diff_active(), |bar| {
                    let default_level = d.detail().default;
                    let levels = [
                        (schema::DetailLevel::Full, "Todas", "status-detail-full"),
                        (schema::DetailLevel::Keys, "Chaves", "status-detail-keys"),
                        (
                            schema::DetailLevel::Header,
                            "Cabeçalho",
                            "status-detail-header",
                        ),
                    ];
                    let mut seg = div()
                        .id("status-detail-seg")
                        .role(Role::Group)
                        .aria_label(crate::i18n::t("Nível de detalhe do diagrama"))
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .px(px(2.))
                        .h(px(18.))
                        .rounded(px(4.))
                        .bg(g.input)
                        .border_1()
                        .border_color(g.edge_soft);
                    for (level, label, id) in levels {
                        let active = default_level == level;
                        seg = seg.child(
                            div()
                                .id(id)
                                .role(Role::Button)
                                .h(px(14.))
                                .px(px(5.))
                                .rounded(px(3.))
                                .flex()
                                .items_center()
                                .text_size(px(10.))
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
                                    this.set_diagram_detail(level, window, cx);
                                })),
                        );
                    }
                    bar.child(seg)
                })
                .when(!d.diff_active(), |bar| {
                    let on = d.grid_snap();
                    bar.child(
                        div()
                            .id("status-grid-snap")
                            .role(Role::Button)
                            .aria_label(crate::i18n::t("Alinhar à grade"))
                            .h(px(18.))
                            .px(px(6.))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(if on { g.accent } else { g.edge_soft })
                            .bg(if on { g.accent } else { g.input })
                            .flex()
                            .items_center()
                            .text_size(px(10.))
                            .text_color(if on { gpui::white() } else { g.text_muted })
                            .cursor_pointer()
                            .when(!on, |el| el.hover(|s| s.bg(g.hover).text_color(g.text)))
                            .child(crate::i18n::t("Grade"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_grid_snap(&ToggleGridSnap, window, cx);
                            })),
                    )
                })
                .child(
                    div()
                        .font_family(FONT_MONO)
                        .child(format!("{}%", (d.zoom() * 100.).round() as i32)),
                );
        } else {
            bar = bar.child(div().flex_1());
        }
        if self.loading > 0 {
            bar = bar.child(
                div()
                    .id("status-loading")
                    .role(Role::Status)
                    .aria_label(crate::i18n::t("Abrindo…"))
                    .text_color(g.text_muted)
                    .child(crate::i18n::t("Abrindo…")),
            );
        }
        if let Some(branch) = &self.git_branch.1 {
            bar = bar.child(
                div()
                    .id("status-branch")
                    .role(Role::Status)
                    .aria_label(crate::i18n::t("Branch Git {}").replace("{}", branch))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(Icon::new(IconName::GitBranch).size(px(12.)))
                    .child(branch.clone()),
            );
        }
        if let Some(chip) = self.collab_status_chip(g) {
            bar = bar.child(chip);
        }
        let theme_icon = if self.mode == Mode::Dark {
            IconName::Moon
        } else {
            IconName::Sun
        };
        let theme_name = crate::i18n::t(g.theme_name());
        bar.child("DBML")
            .child(
                div()
                    .id("status-version")
                    .role(Role::Button)
                    .aria_label(crate::i18n::t("Ver novidades desta versão"))
                    .px(px(5.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(g.hover).text_color(g.text))
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(ShowWhatsNew), cx))
                    .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
            )
            .child(
                div()
                    .id("status-theme")
                    .role(Role::Button)
                    .aria_label(crate::i18n::t("Alternar tema"))
                    .text_color(g.text_muted)
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .cursor_pointer()
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleTheme), cx))
                    .child(Icon::new(theme_icon).size(px(12.)))
                    .child(theme_name),
            )
    }
}
