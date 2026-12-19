//! Painel lateral: moldura (`sidebar`), aba Arquivos e aba Problemas.

use super::*;

impl Shell {
    pub(in crate::shell) fn sidebar(
        &self,
        g: &Glass,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let content = match self.pane {
            Pane::Files => self.files_pane(g, window, cx).into_any_element(),
            Pane::Schema => self.schema_pane(g, cx).into_any_element(),
            Pane::Problems => self.problems_pane(g, cx).into_any_element(),
            Pane::Connections => self.connections_pane(g, window, cx).into_any_element(),
        };
        div()
            .id("sidebar")
            .role(Role::Region)
            .aria_label(crate::i18n::t("Barra lateral"))
            .size_full()
            .flex()
            .flex_col()
            .bg(g.sidebar)
            // borda do lado do canvas (troca com o rail à direita)
            .map(|d| {
                if self.bars.rail_side.is_right() {
                    d.border_l_1()
                } else {
                    d.border_r_1()
                }
            })
            .border_color(g.edge_soft)
            .child(content)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI pane builder; splitting obscures file-pane hierarchy."
    )]
    fn files_pane(&self, g: &Glass, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let active_path = self.doc().and_then(|d| d.path.clone());
        let root_dir = self.project.clone().or_else(|| {
            self.doc()
                .and_then(|d| d.path.as_ref()?.parent().map(Path::to_path_buf))
        });
        let folder_files: Vec<PathBuf> = if !self.files.is_empty() {
            self.files.clone()
        } else if root_dir
            .as_ref()
            .is_some_and(|dir| *dir == self.loose_files.0)
        {
            self.loose_files.1.clone()
        } else {
            Vec::new()
        };
        let folder_title = self.project_name().to_uppercase();
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from);
        let folder_path = root_dir
            .as_deref()
            .and_then(|d| d.parent().or(Some(d)))
            .map(|d| crate::session::short_dir(d, home.as_deref()))
            .unwrap_or_default();

        let count = if folder_files.is_empty() {
            self.docs.len()
        } else {
            folder_files.len()
        };

        let header = div()
            .h(PANEL_HEADER_H)
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(14.))
            .pr(px(8.))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(g.text)
            .child(crate::i18n::t("Projeto"))
            .child(div().flex_1())
            .child(Self::pane_icon_btn(
                g,
                "pane-new-file",
                IconName::FilePlus,
                crate::i18n::t("Novo arquivo"),
                Box::new(NewFile),
            ))
            .child(Self::pane_icon_btn(
                g,
                "pane-open-folder",
                IconName::FolderInput,
                crate::i18n::t("Abrir pasta"),
                Box::new(OpenFolder),
            ))
            .child(Self::pane_icon_btn(
                g,
                crate::constants::ID_PANE_OPEN_SAMPLE,
                IconName::FileCode,
                crate::i18n::t("Ver exemplo"),
                Box::new(OpenSample),
            ))
            .child(Self::pane_icon_btn(
                g,
                "pane-close-files",
                IconName::ChevronsLeft,
                crate::i18n::t("Fechar painel"),
                Box::new(ToggleSidebar),
            ));

        let collapsed = self.collapsed.contains("files:root");
        let open_progress = motion::value(
            "files-progress",
            f32::from(!collapsed),
            motion::BASE,
            window,
            cx,
        );
        let sub_header =
            Self::list_section(g, "files-sec-header", folder_title, Some(count), collapsed)
                .on_click(cx.listener(|this, _, _, cx| {
                    if !this.collapsed.remove("files:root") {
                        this.collapsed.insert("files:root".to_string());
                    }
                    cx.notify();
                }))
                .child(div().flex_1())
                .when(!folder_path.is_empty(), |d| {
                    d.child(
                        div()
                            .font_family(FONT_MONO)
                            .text_size(px(11.))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(g.text_faint)
                            .child(folder_path),
                    )
                });

        let mut sec = div()
            .flex_none()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(g.edge_soft)
            .pb(px(6.))
            .child(sub_header);

        let mut items = div().flex().flex_col();
        if !collapsed || open_progress > 0. {
            if folder_files.is_empty() {
                for (i, d) in self.docs.iter().enumerate() {
                    let on = i == self.active;
                    let tables = d.diagram.read(cx).schema().tables.len();
                    items = items.child(
                        Self::file_row(g, ("open", i), d.title.clone(), tables, on, d.dirty)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.active = i;
                                this.fk_pick = None;
                                cx.notify();
                            })),
                    );
                }
            } else {
                for (i, f) in folder_files.iter().enumerate() {
                    let on = active_path.as_ref() == Some(f);
                    let path = f.clone();
                    let open_doc = self.docs.iter().find(|d| d.path.as_ref() == Some(f));
                    let is_dirty = open_doc.is_some_and(|d| d.dirty);
                    let tables = open_doc.map_or_else(
                        || {
                            std::fs::read_to_string(f)
                                .ok()
                                .map_or(0, |t| dbml_analysis::analyze(&t).tables.len())
                        },
                        |d| d.diagram.read(cx).schema().tables.len(),
                    );
                    items = items.child(
                        Self::file_row(g, ("file", i), file_title(f), tables, on, is_dirty)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_path(path.clone(), window, cx);
                            })),
                    );
                }
            }
        }

        sec = sec.child(motion::reveal_at("files-reveal", open_progress, items, cx));

        div().size_full().flex().flex_col().child(header).child(
            div()
                .id("sidebar-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .child(sec)
                .child(div().flex_1().border_t_1().border_color(g.edge_soft)),
        )
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI pane builder; splitting obscures problems-pane hierarchy."
    )]
    fn problems_pane(&self, g: &Glass, cx: &mut Context<Self>) -> Div {
        let Some(doc) = self.doc() else { return div() };
        let text = doc.editor.read(cx).value().to_string();
        let mut list = div().w_full().min_w_0().flex().flex_col();
        for (i, d) in doc.diags.iter().enumerate() {
            let (icon, color) = match d.severity {
                Severity::Error => (IconName::CircleX, g.danger),
                Severity::Warning => (IconName::TriangleAlert, g.warning),
                Severity::Info => (IconName::Info, g.text_faint),
            };
            let mut line_end = d.range.start.min(text.len());
            while !text.is_char_boundary(line_end) {
                line_end -= 1;
            }
            let line = text[..line_end].matches('\n').count() + 1;
            let at = d.range.start;
            let message = crate::i18n::diagnostic(&d.message);
            list = list.child(
                Self::row(g, ("problem", i), false)
                    .h_auto()
                    .min_w_0()
                    .pl(px(10.))
                    .pr(px(8.))
                    .py(px(7.))
                    .gap(px(10.))
                    .rounded(px(7.))
                    .items_start()
                    .aria_label(message.clone())
                    .on_click(cx.listener(move |this, _, window, cx| this.reveal(at, window, cx)))
                    .child(
                        div()
                            .mt(px(1.))
                            .flex_shrink_0()
                            .child(Icon::new(icon).size(px(14.)).text_color(color)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .text_size(px(12.5))
                                    .line_height(relative(1.35))
                                    .text_color(g.text)
                                    .child(message),
                            )
                            .child(
                                div()
                                    .font_family(FONT_MONO)
                                    .text_size(px(11.))
                                    .text_color(g.text_faint)
                                    .child(
                                        crate::i18n::t("{} · linha {}")
                                            .replacen("{}", &doc.title, 1)
                                            .replacen("{}", &line.to_string(), 1),
                                    ),
                            ),
                    ),
            );
        }
        let body = if doc.diags.is_empty() {
            div()
                .px(px(16.))
                .py(px(6.))
                .flex()
                .items_center()
                .gap(SP_SM)
                .text_size(px(12.5))
                .text_color(g.text_muted)
                .child(
                    Icon::new(IconName::CircleCheck)
                        .size(px(14.))
                        .text_color(g.ok),
                )
                .child(crate::i18n::t("Nenhum problema neste arquivo"))
        } else {
            list
        };
        let n_probs = doc.diags.len();
        let has_probs = n_probs > 0;
        div()
            .size_full()
            .min_w_0()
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
                    .text_color(g.text)
                    .child(crate::i18n::t("Problemas"))
                    .child(
                        div()
                            .px(px(6.))
                            .rounded(px(9.))
                            .bg(if has_probs {
                                g.danger.opacity(0.10)
                            } else {
                                g.input
                            })
                            .font_family(FONT_MONO)
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if has_probs { g.danger } else { g.text_faint })
                            .child(n_probs.to_string()),
                    )
                    .child(div().flex_1())
                    .child(Self::pane_icon_btn(
                        g,
                        "problems-close",
                        IconName::ChevronsLeft,
                        crate::i18n::t("Fechar painel"),
                        Box::new(ToggleSidebar),
                    )),
            )
            .child(
                div()
                    .id("sidebar-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_col()
                            .border_t_1()
                            .border_color(g.edge_soft)
                            .py(px(6.))
                            .child(
                                div()
                                    .h(px(30.))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .pl(px(10.))
                                    .pr(px(12.))
                                    .child(
                                        Icon::new(IconName::ChevronDown)
                                            .size(px(13.))
                                            .text_color(g.text_faint),
                                    )
                                    .child(
                                        div()
                                            .font_family(FONT_MONO)
                                            .text_size(px(11.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(g.text_muted)
                                            .child(doc.title.clone()),
                                    ),
                            )
                            .child(body),
                    )
                    .child(div().flex_1().border_t_1().border_color(g.edge_soft)),
            )
    }
}
