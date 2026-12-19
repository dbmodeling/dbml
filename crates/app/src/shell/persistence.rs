//! Arquivo em disco: novo/abrir/salvar, autosave, vigia de disco, handoff e saída.

use super::*;

impl Shell {
    // ---- ações: arquivos e abas ----

    pub(super) fn new_file(&mut self, _: &NewFile, window: &mut Window, cx: &mut Context<Self>) {
        self.open_untitled(window, cx);
    }

    /// Garante um documento ativo antes de importar (Connect/Import a partir da tela inicial).
    pub(super) fn ensure_doc_for_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.docs.get(self.active).is_none() {
            self.open_untitled(window, cx);
        }
    }

    /// `true` quando há documento ativo com texto (Substituir precisa de confirmação).
    pub(super) fn has_doc_content(&self, cx: &App) -> bool {
        self.doc()
            .is_some_and(|d| !d.editor.read(cx).value().trim().is_empty())
    }

    fn open_untitled(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.untitled += 1;
        let title = format!("untitled-{}.dbml", self.untitled);
        self.add_doc(String::new(), None, title, window, cx);
        self.editor_open = true;
        self.sidebar_open = false;
        self.save_prefs();
    }

    #[expect(
        clippy::unused_self,
        reason = "GPUI cx.listener requires &mut self on action handlers"
    )]
    pub(super) fn open_file(&mut self, _: &OpenFile, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(crate::i18n::t("Abrir").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                for p in paths {
                    this.open_path(p, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    #[expect(
        clippy::unused_self,
        reason = "GPUI cx.listener requires &mut self on action handlers"
    )]
    pub(super) fn open_folder(
        &mut self,
        _: &OpenFolder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(crate::i18n::t("Abrir projeto").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(dir) = paths.into_iter().next() else {
                return;
            };
            this.update_in(cx, |this, window, cx| this.set_project(dir, window, cx))
                .ok();
        })
        .detach();
    }

    pub(super) fn save_file(&mut self, _: &SaveFile, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.doc() else { return };
        if self.collab_blocks_disk(doc.id) {
            window.push_notification(
                crate::i18n::t("Na sala ao vivo, só o Host grava o arquivo"),
                cx,
            );
            return;
        }
        if let Some(path) = doc.path.clone() {
            self.write(self.active, path, window, cx);
            return;
        }
        let dir = self
            .project
            .clone()
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let editor = doc.editor.clone();
        let rx = cx.prompt_for_new_path(&dir, Some(&doc.title));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else { return };
            this.update_in(cx, |this, window, cx| {
                if let Some(i) = this.doc_index(&editor) {
                    this.write(i, path, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn schedule_autosave(
        &mut self,
        i: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let blocked = self.collab_blocks_disk(self.docs[i].id);
        let doc = &mut self.docs[i];
        doc.autosave = None;
        // convidado da sala: só o Host persiste (ADR 0013)
        if blocked || !doc.dirty || doc.path.is_none() {
            return;
        }
        let editor = doc.editor.clone();
        let bg = cx.background_executor().clone();
        let timer = bg.timer(std::time::Duration::from_millis(600));
        doc.autosave = Some(cx.spawn_in(window, async move |this, cx| {
            timer.await;
            let Ok(Some((path, text, saved))) = this.update_in(cx, |this, _, cx| {
                let doc = &this.docs[this.doc_index(&editor)?];
                let path = doc.path.clone().filter(|_| doc.dirty)?;
                Some((
                    path,
                    doc.editor.read(cx).value().to_string(),
                    doc.saved_text.clone(),
                ))
            }) else {
                return;
            };
            // leitura de conferência e gravação fora da thread da UI
            let (write_path, write_text) = (path.clone(), text.clone());
            let result = bg
                .spawn(async move {
                    let on_disk = std::fs::read_to_string(&write_path).ok();
                    if on_disk.as_deref() != Some(saved.as_ref()) {
                        return Err(None);
                    }
                    crate::session::atomic_write_sync(&write_path, &write_text).map_err(Some)
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.finish_autosave(&editor, &path, &text, result, window, cx);
            })
            .ok();
        }));
    }

    /// Conclui o autosave em segundo plano. `Err(None)` = o disco mudou (não sobrescreve).
    pub(super) fn finish_autosave(
        &mut self,
        editor: &Entity<EditorState>,
        path: &Path,
        text: &str,
        result: Result<(), Option<std::io::Error>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(i) = self.doc_index(editor) else {
            return;
        };
        let doc = &mut self.docs[i];
        if doc.path.as_deref() != Some(path) {
            return;
        }
        match result {
            Ok(()) => {
                doc.saved_text = std::sync::Arc::from(text);
                // se o usuário digitou durante a gravação, continua sujo (novo autosave já agendado)
                doc.dirty = doc.last_text.as_ref() != doc.saved_text.as_ref();
                doc.watch_warned = None;
                doc.save_armed = None;
            }
            Err(None) => {
                window.push_notification(
                    crate::i18n::t("O arquivo mudou no disco. Salve manualmente para confirmar."),
                    cx,
                );
            }
            Err(Some(e)) => {
                eprintln!("Could not save {}: {e}", path.display());
                window.push_notification(crate::i18n::t(save_error_hint(&e)), cx);
            }
        }
        self.publish_recovery(cx);
        cx.notify();
    }

    /// Abre na janela existente o que outra instância ou o sistema entregou (`handoff`).
    pub(super) fn spawn_handoff_poll(window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        let bg = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                bg.timer(std::time::Duration::from_millis(250)).await;
                let requests = crate::handoff::take();
                let notices = crate::session::take_notices();
                if requests.is_empty() && notices.is_empty() {
                    continue;
                }
                let alive = this.update_in(cx, |this, window, cx| {
                    for notice in notices {
                        window.push_notification(notice, cx);
                    }
                    if !requests.is_empty() {
                        window.activate_window();
                    }
                    for path in requests.into_iter().flat_map(|r| r.paths) {
                        if path.is_dir() {
                            this.set_project(path, window, cx);
                        } else {
                            this.open_path(path, window, cx);
                        }
                    }
                });
                if alive.is_err() {
                    return;
                }
            }
        })
    }

    /// Confere em segundo plano, a cada 1,5 s, se os arquivos abertos mudaram no disco
    /// (`git pull`, outro editor). A leitura roda fora da thread da UI.
    pub(super) fn spawn_disk_watcher(window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        let bg = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                bg.timer(std::time::Duration::from_millis(1500)).await;
                let Ok(paths) = this.update_in(cx, |this, _, _| {
                    this.docs
                        .iter()
                        .filter_map(|d| d.path.clone())
                        .collect::<Vec<_>>()
                }) else {
                    return;
                };
                if paths.is_empty() {
                    continue;
                }
                let reads = bg
                    .spawn(async move {
                        paths
                            .into_iter()
                            .map(|p| {
                                let text = crate::disk_sync::read_disk(&p);
                                (p, text)
                            })
                            .collect::<Vec<_>>()
                    })
                    .await;
                if this
                    .update_in(cx, |this, window, cx| {
                        this.apply_disk_reads(reads, window, cx);
                    })
                    .is_err()
                {
                    return;
                }
            }
        })
    }

    pub(super) fn apply_disk_reads(
        &mut self,
        reads: Vec<(PathBuf, Option<String>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::disk_sync::{Watch, watch_decision};
        for (path, disk) in reads {
            let Some(i) = self
                .docs
                .iter()
                .position(|d| d.path.as_ref() == Some(&path))
            else {
                continue;
            };
            let doc = &mut self.docs[i];
            let decision = watch_decision(
                &doc.saved_text,
                &doc.last_text,
                disk.as_deref(),
                doc.watch_warned.as_deref(),
            );
            match decision {
                Watch::Idle => {}
                Watch::Reload(text) => self.reload_doc(i, &text, window, cx),
                Watch::Conflict(text) => {
                    doc.watch_warned = Some(std::sync::Arc::from(text.as_str()));
                    window.push_notification(
                        crate::i18n::t("{} mudou no disco e há edições não salvas aqui. Salvar sobrescreve a versão do disco.")
                            .replace("{}", &doc.title),
                        cx,
                    );
                }
            }
        }
    }

    /// Adota `text` (lido do disco) como conteúdo salvo e atual da aba `i`. A versão anterior
    /// do buffer entra no histórico, então Desfazer a recupera.
    pub(super) fn reload_doc(
        &mut self,
        i: usize,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // aba ligada à sala: só o Host tem arquivo; a mudança no disco entra na sala por diff de
        // linhas contra o estado atual dela (como o watcher da CLI), e a publicação do editor
        // logo abaixo vira no-op. O convidado não tem arquivo: ignora.
        if let Some(id) = self.docs.get(i).map(|d| d.id)
            && self.collab_owns(id)
        {
            if !self.collab_bridge.is_host() {
                return;
            }
            self.collab_bridge.push_external_source(text);
            self.publish_collab_style_from_disk(i);
        }
        let Some(doc) = self.docs.get_mut(i) else {
            return;
        };
        let new_arc: std::sync::Arc<str> = std::sync::Arc::from(text);
        let changed = doc.last_text != new_arc;
        if changed {
            let snap = Self::snapshot_of(doc, cx);
            doc.history.push(snap);
        }
        doc.saved_text = new_arc.clone();
        doc.last_text = new_arc;
        doc.dirty = false;
        doc.watch_warned = None;
        doc.save_armed = None;
        let editor = doc.editor.clone();
        let diagram = doc.diagram.clone();
        let edges = doc
            .path
            .as_deref()
            .map(crate::session::load_edges)
            .unwrap_or_default();
        let saved_positions = doc
            .path
            .as_deref()
            .map(crate::session::load_positions)
            .unwrap_or_default();
        let show_lineage = doc
            .path
            .as_deref()
            .is_none_or(crate::session::load_show_lineage);
        let detail = doc
            .path
            .as_deref()
            .map(crate::session::load_detail)
            .unwrap_or_default();
        let collapsed_groups = doc
            .path
            .as_deref()
            .map(crate::session::load_collapsed_groups)
            .unwrap_or_default();
        let title = doc.title.clone();
        if editor.read(cx).value().as_ref() != text {
            self.suppress_history = true;
            editor.update(cx, |e, cx| e.replace_all(text.to_owned(), window, cx));
            self.suppress_history = false;
        }
        let schema = dbml_analysis::analyze(text);
        diagram.update(cx, |d, cx| {
            d.set_detail(detail);
            d.set_schema(schema);
            d.set_collapsed_groups(collapsed_groups);
            d.take_collapse_change();
            d.set_edges(edges);
            d.seed_positions(saved_positions);
            d.show_lineage = show_lineage;
            cx.notify();
        });
        if changed {
            window.push_notification(
                crate::i18n::t("{} foi recarregado do disco.").replace("{}", &title),
                cx,
            );
        }
        self.publish_recovery(cx);
        cx.notify();
    }

    /// Salvar explícito (Ctrl+S, fechar aba, sair): síncrono porque o chamador precisa do resultado.
    pub(super) fn write(
        &mut self,
        i: usize,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(doc) = self.docs.get_mut(i) else {
            return false;
        };
        let text = doc.editor.read(cx).value().to_string();
        if doc.path.as_deref() == Some(path.as_path()) {
            let disk = crate::disk_sync::read_disk(&path);
            if !crate::disk_sync::save_allowed(
                &doc.saved_text,
                disk.as_deref(),
                doc.save_armed.as_deref(),
            ) {
                doc.save_armed = disk.map(|d| std::sync::Arc::from(d.as_str()));
                window.push_notification(
                    crate::i18n::t("O arquivo mudou no disco desde que foi aberto. Salve de novo para sobrescrever."),
                    cx,
                );
                return false;
            }
        }
        let ok = match crate::session::atomic_write_sync(&path, &text) {
            Ok(()) => {
                let saved: std::sync::Arc<str> = std::sync::Arc::from(text.as_str());
                doc.saved_text = saved.clone();
                doc.last_text = saved;
                doc.dirty = false;
                doc.watch_warned = None;
                doc.save_armed = None;
                self.publish_recovery(cx);
                let Some(doc) = self.docs.get_mut(i) else {
                    return true;
                };
                doc.autosave = None;
                window.push_notification(
                    crate::i18n::t("Salvo em {}").replace("{}", &path.display().to_string()),
                    cx,
                );
                doc.title = file_title(&path);
                doc.path = Some(path.clone());
                // arquivo novo/"salvar como": leva estilo das relações e posições para o sidecar
                Self::save_edges(doc, false, cx);
                Self::save_lineage(doc, false, cx);
                Self::save_detail(doc, false, cx);
                Self::save_collapsed_groups(doc, false, cx);
                doc.layout_saved.clear();
                self.save_layout(i, cx);
                if let Some(dir) = self.project.clone() {
                    Self::rescan(dir, window, cx);
                }
                self.touch_recent(path, cx);
                self.save_session(cx);
                self.sync_acp_docs();
                true
            }
            Err(e) => {
                eprintln!("Could not save {}: {e}", path.display());
                window.push_notification(crate::i18n::t(save_error_hint(&e)), cx);
                false
            }
        };
        cx.notify();
        ok
    }

    // ---- ações: janela ----

    pub(super) fn quit(&mut self, _: &Quit, window: &mut Window, cx: &mut Context<Self>) {
        self.request_exit(updates::ExitKind::Quit, window, cx);
    }

    /// Sai (ou reinicia para atualizar) passando pelo fluxo de alterações não salvas: documento
    /// sujo nunca é perdido sem confirmação, e a sessão é gravada antes de sair.
    pub(super) fn request_exit(
        &mut self,
        kind: updates::ExitKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.docs.iter().any(|d| d.dirty) {
            self.finish_exit(kind, cx);
            return;
        }
        let shell = cx.entity();
        let g = Glass::of_scaled(self.mode, self.translucent, self.ui_scale);
        window.open_dialog(cx, move |dialog, _, _| {
            let shell = shell.clone();
            dialog_frame(dialog, &g, 460., Some(crate::i18n::t("Alterações não salvas"))).content(move |content, _, _| {
                let shell_save = shell.clone();
                content.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        .child(div().text_size(TEXT_SM).child(
                            crate::i18n::t("Você tem alterações não salvas em documentos abertos. Salvar antes de sair?"),
                        ))
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap(px(8.))
                                .child(
                                    Button::new("dlg-cancel-quit")
                                        .ghost()
                                        .small()
                                        .label(crate::i18n::t("Cancelar"))
                                        .on_click(|_, window, cx| {
                                            window.close_dialog(cx);
                                        }),
                                )
                                .child(
                                    Button::new("dlg-discard-quit")
                                        .ghost()
                                        .small()
                                        .label(crate::i18n::t("Descartar alterações"))
                                        .on_click({
                                            let shell_discard = shell.clone();
                                            move |_, window, cx| {
                                                window.close_dialog(cx);
                                                shell_discard.update(cx, |s, cx| s.finish_exit(kind, cx));
                                            }
                                        }),
                                )
                                .child(
                                    Button::new("dlg-save-quit")
                                        .primary()
                                        .small()
                                        .label(crate::i18n::t("Salvar tudo e sair"))
                                        .on_click(move |_, window, cx| {
                                            window.close_dialog(cx);
                                            shell_save.update(cx, |s, cx| s.save_next_and_exit(kind, window, cx));
                                        }),
                                ),
                        ),
                )
            })
        });
    }

    pub(super) fn save_next_and_exit(
        &mut self,
        kind: updates::ExitKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(i) = self.docs.iter().position(|doc| doc.dirty) else {
            self.finish_exit(kind, cx);
            return;
        };
        let doc = &self.docs[i];
        if let Some(path) = doc.path.clone() {
            if self.write(i, path, window, cx) {
                self.save_next_and_exit(kind, window, cx);
            }
            return;
        }
        let editor = doc.editor.clone();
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
                    this.save_next_and_exit(kind, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }
}

/// Dica de recuperação para falha ao gravar o `.dbml`.
pub(super) fn save_error_hint(e: &std::io::Error) -> &'static str {
    if file_in_use(e) {
        "O arquivo está em uso. Feche-o no outro aplicativo ou use Salvar como."
    } else if e.kind() == std::io::ErrorKind::StorageFull {
        "O disco está cheio. Libere espaço ou use Salvar como."
    } else if e.kind() == std::io::ErrorKind::PermissionDenied {
        "Sem permissão para gravar nesta pasta. Use Salvar como para escolher outra."
    } else {
        "Suas alterações continuam abertas. Tente salvar novamente ou use Salvar como."
    }
}

pub(super) fn file_in_use(error: &std::io::Error) -> bool {
    cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 1224))
}
