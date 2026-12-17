//! Importação de SQL DDL (modal com conflitos).

use super::*;

impl Shell {
    pub(super) fn import_conflicts(&self, incoming: &str, cx: &App) -> String {
        let Some(doc) = self.doc().filter(|_| !incoming.is_empty()) else {
            return String::new();
        };
        let conflicts = dbml_analysis::import_conflicts(&doc.editor.read(cx).value(), incoming);
        if conflicts.is_empty() {
            String::new()
        } else {
            crate::i18n::t("Já existem no modelo: {}.").replace("{}", &conflicts.join(", "))
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI dialog builder; splitting obscures dialog hierarchy."
    )]
    pub(super) fn import_sql_ddl(
        &mut self,
        _: &ImportSqlDdl,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use sql_import::SqlDialect;
        let existing_text = self
            .doc()
            .map(|d| d.editor.read(cx).value().to_string())
            .unwrap_or_default();
        let model = cx.new(|_| {
            crate::import_sql::ImportSqlModel::with_existing(self.import_dialect, &existing_text)
        });
        let sql_editor = cx.new(|cx| EditorState::new(window, cx).line_number(true));
        let shell_entity = cx.entity();
        let has_existing = self
            .doc()
            .is_some_and(|d| !d.editor.read(cx).value().trim().is_empty());

        let sub = cx.subscribe_in(&sql_editor, window, {
            let model = model.clone();
            move |_, ed, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    let sql = ed.read(cx).value().to_string();
                    model.update(cx, |m, cx| {
                        m.set_sql(sql);
                        cx.notify();
                    });
                }
            }
        });
        self.subs.push(sub);

        let g = Glass::of_scaled(self.mode, self.translucent, self.ui_scale);
        window.open_dialog(cx, move |dialog, _, _| {
            let model = model.clone();
            let sql_editor = sql_editor.clone();
            let shell_entity = shell_entity.clone();
            dialog_bare(dialog, &g, 820.)
                .margin_top(px(76.))
                .content(move |content, _, cx| {
                    let st = model.read(cx).clone();
                    let can_apply = st.can_apply();
                    let conflicts = shell_entity.read(cx).import_conflicts(&st.dbml, cx);
                    // conflitos de nome só importam ao inserir; Replace descarta o documento
                    let shown_conflicts = if st.confirm_replace {
                        String::new()
                    } else {
                        conflicts.clone()
                    };
                    let (n_tables, n_refs) = st.counts();
                    let preview_text = if st.preview_dbml().is_empty() {
                        crate::i18n::t("// A prévia em DBML aparece aqui…").to_string()
                    } else {
                        st.preview_dbml().to_string()
                    };

                    let pick_btn = {
                        let sql_editor = sql_editor.clone();
                        let model = model.clone();
                        dialog_btn(&g, "imp-pick-file", crate::i18n::t("Escolher arquivo .sql…"), Some(IconName::FileUp), false, true, true)
                            .h(px(30.))
                            .px(px(12.))
                            .text_size(px(12.5))
                            .text_color(g.text)
                            .on_click(move |_, window, cx| {
                                let rx = cx.prompt_for_paths(PathPromptOptions {
                                    files: true,
                                    directories: false,
                                    multiple: false,
                                    prompt: Some(crate::i18n::t("Selecione o arquivo SQL").into()),
                                });
                                let sql_editor = sql_editor.clone();
                                let model = model.clone();
                                window.spawn(cx, async move |cx| {
                                    let Ok(Ok(Some(paths))) = rx.await else { return };
                                    let Some(path) = paths.into_iter().next() else { return };
                                    let Ok(bytes) = std::fs::read(&path) else { return };
                                    let content = String::from_utf8_lossy(&bytes).into_owned();
                                    cx.update(|window, cx| {
                                        if content.len() <= crate::import_sql::MAX_IMPORT_BYTES {
                                            sql_editor.update(cx, |e, cx| {
                                                e.replace_all(content.clone(), window, cx);
                                            });
                                        }
                                        model.update(cx, |m, cx| {
                                            m.set_sql(content);
                                            cx.notify();
                                        });
                                    })
                                    .ok();
                                })
                                .detach();
                            })
                    };

                    let apply_btn = |id: &'static str, label: String, replace: bool, primary: bool| {
                        let model = model.clone();
                        let shell_entity = shell_entity.clone();
                        let enabled = can_apply && (replace || conflicts.is_empty());
                        let b = dialog_btn(&g, id, label, None, primary, !primary, enabled);
                        if !enabled {
                            return b;
                        }
                        b.on_click(move |_, window, cx| {
                            if replace && has_existing && !model.read(cx).confirm_replace {
                                model.update(cx, |m, cx| {
                                    m.confirm_replace = true;
                                    cx.notify();
                                });
                                return;
                            }
                            let current = model.read(cx).clone();
                            shell_entity.update(cx, |s, cx| {
                                // replace refaz o layout; append mantém os cartões existentes
                                // e o canvas coloca os novos em área livre
                                s.ensure_doc_for_import(window, cx);
                                s.edit_text(replace, window, cx, move |existing| {
                                    Some(current.build_merged_source(existing, replace))
                                });
                                if let Some(doc) = s.doc() {
                                    doc.diagram.update(cx, |d, cx| {
                                        d.fit();
                                        cx.notify();
                                    });
                                }
                            });
                            window.close_dialog(cx);
                        })
                    };

                    let replace_label = if st.confirm_replace {
                        crate::i18n::t("Confirmar substituição?").to_string()
                    } else {
                        crate::i18n::t("Substituir").to_string()
                    };

                    // painel de 300px: cabeçalho de 30px (ícone, título, meta) + corpo
                    let pane = |icon: IconName, title: &'static str, meta: &'static str, body: AnyElement| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(px(300.))
                            .flex()
                            .flex_col()
                            .rounded(px(10.))
                            .border_1()
                            .border_color(g.edge_strong)
                            .bg(g.surface)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h(px(30.))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(px(7.))
                                    .px(px(10.))
                                    .border_b_1()
                                    .border_color(g.edge_soft)
                                    .text_size(px(11.5))
                                    .text_color(g.text_faint)
                                    .child(Icon::new(icon).size(px(12.)))
                                    .child(title)
                                    .child(div().flex_1())
                                    .child(meta),
                            )
                            .child(div().flex_1().min_h_0().child(body))
                    };

                    content
                        .child(dialog_header(
                            &g,
                            crate::i18n::t("Importar SQL DDL"),
                            crate::i18n::t("Cole instruções CREATE TABLE. A prévia em DBML atualiza enquanto você digita."),
                        ))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .px(px(18.))
                                .py(px(14.))
                                .child(segmented(
                                    &g,
                                    &[
                                        ("imp-pg", "PostgreSQL", st.dialect == SqlDialect::Postgres, true),
                                        ("imp-my", "MySQL", st.dialect == SqlDialect::Mysql, true),
                                        ("imp-sq", "SQLite", st.dialect == SqlDialect::Sqlite, true),
                                        ("imp-ms", "SQL Server", st.dialect == SqlDialect::SqlServer, true),
                                        ("imp-or", "Oracle", st.dialect == SqlDialect::Oracle, true),
                                    ],
                                    {
                                        let (model, shell_entity) = (model.clone(), shell_entity.clone());
                                        move |i, cx| {
                                            let d = [
                                                SqlDialect::Postgres,
                                                SqlDialect::Mysql,
                                                SqlDialect::Sqlite,
                                                SqlDialect::SqlServer,
                                                SqlDialect::Oracle,
                                            ][i];
                                            shell_entity.update(cx, |s, _| s.import_dialect = d);
                                            model.update(cx, |m, cx| {
                                                m.set_dialect(d);
                                                cx.notify();
                                            });
                                        }
                                    },
                                ))
                                .child(div().flex_1())
                                .child(pick_btn),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(10.))
                                .px(px(18.))
                                .child(pane(
                                    IconName::FileCode,
                                    "SQL",
                                    "",
                                    Editor::new(&sql_editor).h_full().into_any_element(),
                                ))
                                .child(pane(
                                    IconName::Eye,
                                    crate::i18n::t("Prévia DBML"),
                                    crate::i18n::t("somente leitura"),
                                    div()
                                        .id("imp-preview-scroll")
                                        .size_full()
                                        .p(SP_SM)
                                        .overflow_y_scroll()
                                        .font_family(crate::glass::FONT_MONO)
                                        .text_size(TEXT_XS)
                                        .text_color(if st.preview_dbml().is_empty() { g.text_faint } else { g.text })
                                        .child(preview_text)
                                        .into_any_element(),
                                )),
                        )
                        .when(st.too_large, |d| {
                            d.child(
                                div()
                                    .px(px(18.))
                                    .pt(px(10.))
                                    .text_size(TEXT_XS)
                                    .text_color(rgb(crate::glass::DIAG_WARNING))
                                    .child(crate::i18n::t("A entrada excede o limite de 5 MB; divida o dump em arquivos menores.")),
                            )
                        })
                        .when(!shown_conflicts.is_empty(), |d| {
                            d.child(div().px(px(18.)).text_size(TEXT_XS)
                                .text_color(rgb(crate::glass::DIAG_WARNING))
                                .child(shown_conflicts.clone()))
                        })
                        .when(!st.too_large && !st.preview_warnings().is_empty(), |d| {
                            let mut list = div()
                                .id("imp-warn-scroll")
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .max_h(px(72.))
                                .overflow_y_scroll()
                                .px(px(18.))
                                .pt(px(10.))
                                .text_size(TEXT_XS)
                                .text_color(rgb(crate::glass::DIAG_WARNING));
                            for w in st.preview_warnings() {
                                list = list.child(format!("{}:{}: {}", w.line, w.column, w.message));
                            }
                            d.child(list)
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(SP_SM)
                                .px(px(18.))
                                .pt(px(14.))
                                .pb(px(16.))
                                .child(if can_apply {
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .text_size(px(12.5))
                                        .text_color(g.text_muted)
                                        .child(Icon::new(IconName::CircleCheck).size(px(13.)).text_color(g.ok))
                                        .child(crate::i18n::t(match (n_tables == 1, n_refs == 1) {
                                            (true, true) => "{} tabela · {} relação detectada",
                                            (true, false) => "{} tabela · {} relações detectadas",
                                            (false, true) => "{} tabelas · {} relação detectada",
                                            (false, false) => "{} tabelas · {} relações detectadas",
                                        }).replacen("{}", &n_tables.to_string(), 1).replacen("{}", &n_refs.to_string(), 1))
                                } else {
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(g.text_faint)
                                        .child(crate::i18n::t("Cole um SQL para ver a prévia"))
                                })
                                .child(div().flex_1())
                                .child(dialog_btn(&g, "imp-cancel", crate::i18n::t("Cancelar"), None, false, false, true)
                                    .on_click(|_, window, cx| window.close_dialog(cx)))
                                .child(apply_btn("imp-replace", replace_label, true, false))
                                .child(apply_btn("imp-insert", crate::i18n::t("Inserir").to_string(), false, true)),
                        )
                })
        });
    }
}
