//! Sessão, abas (abrir/fechar/alternar), varredura de arquivos e leitura de branch Git.

use super::*;

impl Shell {
    pub(super) fn restore_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let session = crate::session::load();
        if crate::harness::var("DBM_PANE").is_none()
            && let Some(pane) = session.pane.as_deref()
        {
            self.pane = match pane {
                "files" => Pane::Files,
                "problems" => Pane::Problems,
                _ => Pane::Schema,
            };
        }
        if crate::harness::var("DBM_EDITOR").is_none()
            && let Some(ed) = session.editor_open
        {
            self.editor_open = ed;
            self.code_only = ed && session.code_view == Some(true);
        }
        let bg = cx.background_executor().clone();
        let (project, tabs) = (session.project_dir.clone(), session.open_tabs.clone());
        self.loading += 1;
        cx.spawn_in(window, async move |this, cx| {
            let loaded = bg
                .spawn(async move {
                    let project = project.filter(|d| d.is_dir());
                    let files = project.as_deref().map(scan).unwrap_or_default();
                    let mut docs = Vec::new();
                    for path in tabs {
                        if let Ok(text) = std::fs::read_to_string(&path) {
                            docs.push((path, text));
                        }
                    }
                    if docs.is_empty()
                        && let Some(first) = files.first()
                        && let Ok(text) = std::fs::read_to_string(first)
                    {
                        docs.push((first.clone(), text));
                    }
                    (project, files, docs)
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.loading = this.loading.saturating_sub(1);
                this.finish_restore(&session, loaded, window, cx);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn finish_restore(
        &mut self,
        session: &crate::session::SessionState,
        (project, files, docs): (Option<PathBuf>, Vec<PathBuf>, Vec<(PathBuf, String)>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.restoring_session = true;
        if project.is_some() && self.project.is_none() {
            self.files = files;
            self.project = project;
        }
        for (path, text) in docs {
            if self.docs.iter().any(|d| d.path.as_ref() == Some(&path)) {
                continue;
            }
            let title = file_title(&path);
            self.add_doc(text, Some(path.clone()), title, window, cx);
            if let Some(vp) = session.viewports.get(&path)
                && let Some(doc) = self.docs.last()
            {
                doc.diagram.update(cx, |d, _| {
                    d.set_viewport(vp.zoom, (vp.pan_x, vp.pan_y));
                });
            }
        }
        if let Some(active_path) = session.active_file.as_ref()
            && let Some(idx) = self
                .docs
                .iter()
                .position(|d| d.path.as_ref() == Some(active_path))
        {
            self.active = idx;
            self.fk_pick = None;
        }
        self.restoring_session = false;
        self.maybe_open_first_run_sample(window, cx);
        cx.notify();
    }

    /// Avalia uma única vez (na primeira abertura do app) se o `sample.dbml` deve abrir
    /// automaticamente. Só abre quando não há nenhum `.dbml` aberto nem encontrado no projeto;
    /// em qualquer caso marca `sample_shown = true` para nunca reabrir sozinho nas próximas vezes.
    pub(super) fn maybe_open_first_run_sample(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sample_shown {
            return;
        }
        let suppress = crate::harness::var(crate::constants::ENV_NO_GUIDE).is_some();
        if should_auto_open_sample(FirstRunSampleCheck {
            sample_shown: self.sample_shown,
            has_open_docs: !self.docs.is_empty(),
            has_project_files: !self.files.is_empty(),
            suppress_guide: suppress,
        }) {
            self.open_sample_doc(window, cx);
        }
        self.sample_shown = true;
        self.save_prefs();
    }

    /// Abre o `sample.dbml` numa aba virtual sem tocar nos arquivos do usuário (#227).
    /// Se a aba virtual do exemplo já estiver aberta, apenas foca nela.
    pub(super) fn open_sample_doc(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(idx) = self
            .docs
            .iter()
            .position(|d| d.path.is_none() && d.title == crate::constants::SAMPLE_DOC_NAME)
        {
            self.active = idx;
            self.fk_pick = None;
            cx.notify();
            return;
        }
        let text = include_str!("../../assets/sample.dbml").to_string();
        self.add_doc(
            text,
            None,
            crate::constants::SAMPLE_DOC_NAME.into(),
            window,
            cx,
        );
        if !self.sample_shown {
            self.sample_shown = true;
            self.save_prefs();
        }
        cx.notify();
    }

    /// Ação `OpenSample` ("Ver exemplo" / "Show sample").
    pub(super) fn open_sample(
        &mut self,
        _: &crate::actions::OpenSample,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_sample_doc(window, cx);
    }

    /// Ação `ReportIssue` ("Reportar problema"): abre o formulário de issue no navegador, só com
    /// versão, sistema e modalidade no link.
    #[expect(
        clippy::unused_self,
        reason = "GPUI cx.listener requires &mut self on action handlers"
    )]
    pub(super) fn report_issue(
        &mut self,
        _: &crate::actions::ReportIssue,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.open_url(&crate::report_issue::current_report_issue_url());
    }

    pub(super) fn save_session(&self, cx: &App) {
        if self.restoring_session {
            return;
        }
        let open_tabs: Vec<PathBuf> = self.docs.iter().filter_map(|d| d.path.clone()).collect();
        let active_file = self.doc().and_then(|d| d.path.clone());
        let pane = Some(
            match self.pane {
                Pane::Files => "files",
                Pane::Schema => "schema",
                Pane::Problems => "problems",
                Pane::Connections => "connections",
            }
            .to_string(),
        );
        let mut viewports = std::collections::BTreeMap::new();
        for doc in &self.docs {
            if let Some(path) = &doc.path {
                let (zoom, pan_x, pan_y) = doc.diagram.read(cx).viewport();
                viewports.insert(
                    path.clone(),
                    crate::session::ViewportState { zoom, pan_x, pan_y },
                );
            }
        }
        crate::session::save(&crate::session::SessionState {
            version: 1,
            project_dir: self.project.clone(),
            open_tabs,
            active_file,
            pane,
            editor_open: Some(self.editor_open),
            code_view: Some(self.code_only),
            recent: self.recent.clone(),
            viewports,
        });
    }

    pub(super) fn doc_index(&self, editor: &Entity<EditorState>) -> Option<usize> {
        self.docs
            .iter()
            .position(|doc| doc.editor.entity_id() == editor.entity_id())
    }

    pub(super) fn force_close_tab_at(&mut self, i: usize, cx: &mut Context<Self>) {
        if i >= self.docs.len() {
            return;
        }
        // fechar a aba ligada à sala encerra/sai da sala
        if self.collab_owns(self.docs[i].id) {
            self.stop_or_leave_collab_room(cx);
        }
        self.docs.remove(i);
        self.sync_acp_docs();
        if self.docs.is_empty()
            && let Some(ctrl) = self.connections.controller.as_mut()
        {
            // sem documento aberto, nenhuma conexão salva está "em uso"
            ctrl.state_mut().set_document_origin(None);
        }
        self.publish_recovery(cx);
        self.fk_pick = None;
        if self.active >= self.docs.len() {
            self.active = self.docs.len().saturating_sub(1);
        } else if i < self.active {
            self.active -= 1;
        }
        self.save_session(cx);
        cx.notify();
    }

    pub(super) fn save_and_close_tab_at(
        &mut self,
        i: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.docs.get(i) else {
            return;
        };
        let editor = doc.editor.clone();
        if let Some(path) = doc.path.clone() {
            if self.write(i, path, window, cx) {
                self.force_close_tab_at(i, cx);
            }
            return;
        }
        let dir = self
            .project
            .clone()
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let rx = cx.prompt_for_new_path(&dir, Some(&doc.title));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else { return };
            this.update_in(cx, |this, window, cx| {
                if let Some(i) = this.doc_index(&editor)
                    && this.write(i, path, window, cx)
                {
                    this.force_close_tab_at(i, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn close_tab_at(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(i) else {
            return;
        };
        if !doc.dirty {
            self.force_close_tab_at(i, cx);
            return;
        }
        let title = doc.title.clone();
        let editor = doc.editor.clone();
        let shell = cx.entity();
        let g = Glass::of_scaled(self.mode, self.translucent, self.ui_scale);
        window.open_dialog(cx, move |dialog, _, _| {
            let title = title.clone();
            let shell = shell.clone();
            let editor = editor.clone();
            dialog_frame(
                dialog,
                &g,
                440.,
                Some(crate::i18n::t("Alterações não salvas")),
            )
            .content(move |content, _, _| {
                let shell_save = shell.clone();
                let shell_discard = shell.clone();
                let editor_save = editor.clone();
                let editor_discard = editor.clone();
                content.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        .child(
                            div().text_size(TEXT_SM).child(
                                crate::i18n::t("Deseja salvar as alterações feitas em \"{}\"?")
                                    .replace("{}", &title),
                            ),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap(px(8.))
                                .child(
                                    Button::new("dlg-cancel-close")
                                        .ghost()
                                        .small()
                                        .label(crate::i18n::t("Cancelar"))
                                        .on_click(|_, window, cx| {
                                            window.close_dialog(cx);
                                        }),
                                )
                                .child(
                                    Button::new("dlg-discard-close")
                                        .ghost()
                                        .small()
                                        .label(crate::i18n::t("Descartar alterações"))
                                        .on_click(move |_, window, cx| {
                                            window.close_dialog(cx);
                                            shell_discard.update(cx, |s, cx| {
                                                if let Some(i) = s.doc_index(&editor_discard) {
                                                    s.force_close_tab_at(i, cx);
                                                }
                                            });
                                        }),
                                )
                                .child(
                                    Button::new("dlg-save-close")
                                        .primary()
                                        .small()
                                        .label(crate::i18n::t("Salvar"))
                                        .on_click(move |_, window, cx| {
                                            window.close_dialog(cx);
                                            shell_save.update(cx, |s, cx| {
                                                if let Some(i) = s.doc_index(&editor_save) {
                                                    s.save_and_close_tab_at(i, window, cx);
                                                }
                                            });
                                        }),
                                ),
                        ),
                )
            })
        });
    }

    pub(super) fn close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tab_at(self.active, window, cx);
    }

    pub(super) fn next_tab(&mut self, _: &NextTab, _: &mut Window, cx: &mut Context<Self>) {
        if !self.docs.is_empty() {
            self.active = (self.active + 1) % self.docs.len();
            self.fk_pick = None;
            self.save_session(cx);
            cx.notify();
        }
    }

    pub(super) fn prev_tab(&mut self, _: &PrevTab, _: &mut Window, cx: &mut Context<Self>) {
        if !self.docs.is_empty() {
            self.active = (self.active + self.docs.len() - 1) % self.docs.len();
            self.fk_pick = None;
            self.save_session(cx);
            cx.notify();
        }
    }
}

/// Lista os `.dbml` de uma pasta (até 3 níveis, sem pastas ocultas), em ordem.
pub(super) fn scan(dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            let hidden = p
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.'));
            if p.is_dir() && depth < 3 && !hidden {
                walk(&p, depth + 1, out);
            } else if p.extension().is_some_and(|e| e == "dbml") {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, 0, &mut out);
    out
}

/// Branch atual lendo `.git/HEAD` (sobe os diretórios; sem processo externo).
/// HEAD solto (detached) vira o hash abreviado.
pub(super) fn git_branch(start: &Path) -> Option<String> {
    let git = start
        .ancestors()
        .map(|d| d.join(".git"))
        .find(|g| g.exists())?;
    // worktree/submódulo: `.git` é um arquivo "gitdir: <caminho>"
    let dir = if git.is_file() {
        let text = std::fs::read_to_string(&git).ok()?;
        git.parent()?.join(text.strip_prefix("gitdir:")?.trim())
    } else {
        git
    };
    let head = std::fs::read_to_string(dir.join("HEAD")).ok()?;
    let head = head.trim();
    Some(match head.strip_prefix("ref: refs/heads/") {
        Some(b) => b.to_string(),
        None => head.chars().take(7).collect(),
    })
}

pub(super) fn file_title(p: &Path) -> String {
    p.file_name()
        .map_or_else(|| "?".to_string(), |n| n.to_string_lossy().into_owned())
}

/// Entradas avaliadas para decidir se o `sample.dbml` abre automaticamente na 1ª execução.
#[derive(Clone, Copy, Debug)]
pub(super) struct FirstRunSampleCheck {
    pub(super) sample_shown: bool,
    pub(super) has_open_docs: bool,
    pub(super) has_project_files: bool,
    pub(super) suppress_guide: bool,
}

/// Decide se o `sample.dbml` deve abrir automaticamente na inicialização do app Desktop.
#[must_use]
pub(super) fn should_auto_open_sample(check: FirstRunSampleCheck) -> bool {
    !check.sample_shown && !check.has_open_docs && !check.has_project_files && !check.suppress_guide
}

#[cfg(test)]
mod tests {
    use super::{FirstRunSampleCheck, should_auto_open_sample};

    #[test]
    fn auto_opens_sample_only_on_empty_first_run() {
        let base = FirstRunSampleCheck {
            sample_shown: false,
            has_open_docs: false,
            has_project_files: false,
            suppress_guide: false,
        };
        assert!(should_auto_open_sample(base));
        assert!(!should_auto_open_sample(FirstRunSampleCheck {
            sample_shown: true,
            ..base
        }));
        assert!(!should_auto_open_sample(FirstRunSampleCheck {
            has_open_docs: true,
            ..base
        }));
        assert!(!should_auto_open_sample(FirstRunSampleCheck {
            has_project_files: true,
            ..base
        }));
        assert!(!should_auto_open_sample(FirstRunSampleCheck {
            suppress_guide: true,
            ..base
        }));
    }
}
