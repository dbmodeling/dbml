//! Documentos abertos: abas, análise, layout, recuperação, sessão e projeto.

use super::*;

impl Shell {
    pub(super) fn snapshot_of(doc: &Doc, cx: &App) -> crate::history::DocSnapshot {
        let d = doc.diagram.read(cx);
        let (selected, selected_enum, multi) = d.selection_state();
        crate::history::DocSnapshot {
            text: doc.last_text.clone(),
            pos: doc.history.share_pos(d.positions()),
            edges: d.edges().clone(),
            selected,
            selected_enum,
            multi,
        }
    }

    /// Grava `edges` no sidecar do arquivo (sem caminho = documento novo: nada a gravar).
    pub(super) fn save_edges(doc: &Doc, cx: &App) {
        if let Some(path) = &doc.path
            && let Err(e) = crate::session::save_edges(path, doc.diagram.read(cx).edges())
        {
            eprintln!(
                "{}",
                crate::i18n::t("não foi possível gravar o layout de {}: {}")
                    .replacen("{}", &path.display().to_string(), 1)
                    .replacen("{}", &e.to_string(), 1)
            );
        }
    }

    pub(super) fn add_doc(
        &mut self,
        text: String,
        path: Option<PathBuf>,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let initial_arc: std::sync::Arc<str> = std::sync::Arc::from(text.as_str());
        let edges = path
            .as_deref()
            .map(crate::session::load_edges)
            .unwrap_or_default();
        let saved_positions = path
            .as_deref()
            .map(crate::session::load_positions)
            .unwrap_or_default();
        let tour_bounds = self.tour_bounds.clone();
        let diagram = cx.new(|cx| {
            let mut d = Diagram::new(dbml_analysis::analyze(&text), cx);
            d.set_edges(edges);
            d.seed_positions(saved_positions);
            d.tour_bounds = Some(tour_bounds);
            d
        });
        let layout_saved = diagram.read(cx).positions().clone();
        let mut marks = None;
        let editor = cx.new(|cx| {
            let mut st = EditorState::new(window, cx)
                .default_value(text)
                .line_number(true);
            marks = Some(crate::ide::install(&mut st, cx));
            st
        });
        let marks = marks.unwrap_or_default();
        let diags = editor.update(cx, crate::ide::refresh_diagnostics);
        *marks.borrow_mut() = crate::ide::diag_marks(&diags);
        let table_hl = editor.update(cx, |e, cx| {
            e.create_range_decorations_collection(Vec::new(), cx)
        });
        // texto → Schema → canvas, a cada edição
        let sub = cx.subscribe_in(
            &editor,
            window,
            |this: &mut Shell, ed, ev: &InputEvent, window, cx| {
                if !matches!(ev, InputEvent::Change) {
                    return;
                }
                let val = ed.read(cx).value().to_string();
                let suppress = this.suppress_history;
                if let Some(doc) = this.docs.iter_mut().find(|d| &d.editor == ed) {
                    let now = std::time::Instant::now();
                    if !suppress
                        && val.as_str() != doc.last_text.as_ref()
                        && !doc.history.extend_text_run(now)
                    {
                        // Passo novo: guarda o texto anterior e compartilha o mapa de
                        // posições com o passo vizinho (edições só-texto não o clonam).
                        let snap = Self::snapshot_of(doc, cx);
                        doc.history.push_text_edit(snap, now);
                    }
                    doc.last_text = std::sync::Arc::from(val.as_str());
                    doc.dirty = doc.last_text.as_ref() != doc.saved_text.as_ref();
                }
                // analyze + lint fora da thread da UI, 120 ms depois da última tecla
                this.schedule_analysis(ed, !suppress, cx);
                if !suppress && let Some(i) = this.doc_index(ed) {
                    this.schedule_autosave(i, window, cx);
                }
                this.publish_recovery(cx);
                cx.notify();
            },
        );
        // repinta o shell só quando muda algo que ele mostra (seleção, zoom, dica...);
        // mover/arrastar no canvas redesenha apenas o canvas
        let obs = cx.observe(&diagram, |this: &mut Shell, d, cx| {
            if let Some(i) = this.docs.iter().position(|doc| doc.diagram == d) {
                this.save_layout(i, cx);
            }
            let sum = d.read(cx).summary();
            if this.last_summary.as_ref() != Some(&sum) {
                let had_selection = this
                    .last_summary
                    .as_ref()
                    .is_some_and(|s| s.0.is_some() || !s.1.is_empty());
                let now_has_selection = sum.0.is_some() || !sum.1.is_empty();
                if now_has_selection && !had_selection {
                    this.inspector_open = true;
                    this.save_prefs();
                }
                this.last_summary = Some(sum);
                this.save_session(cx);
                cx.notify();
            }
        });
        let events = cx.subscribe_in(
            &diagram,
            window,
            |this: &mut Shell, diag_entity, ev: &DiagramEvent, window, cx| match ev {
                DiagramEvent::CreateRef { from, to } => {
                    let (f, t) = (from.clone(), to.clone());
                    this.edit_text(false, window, cx, |text| {
                        Some(dbml_edit::link_tables(text, &f.0, &t.0))
                    });
                }
                DiagramEvent::AddColumn(table) => this.add_column_to(table.clone(), window, cx),
                DiagramEvent::Rename(table) => {
                    this.inspector_open = true;
                    this.start_edit(EditTarget::Table(table.clone()), table.clone(), window, cx);
                }
                DiagramEvent::Select(table) => {
                    let _ = table;
                    this.inspector_open = true;
                    this.save_prefs();
                    cx.notify();
                }
                DiagramEvent::SelectEnum(name) => {
                    let _ = name;
                    this.inspector_open = true;
                    this.save_prefs();
                    cx.notify();
                }
                DiagramEvent::PositionsChanged(old_pos) => {
                    if let Some(doc) = this.docs.iter_mut().find(|d| &d.diagram == diag_entity) {
                        let (selected, selected_enum, multi) =
                            doc.diagram.read(cx).selection_state();
                        doc.history.push(crate::history::DocSnapshot {
                            text: doc.last_text.clone(),
                            pos: doc.history.share_pos(old_pos),
                            edges: doc.diagram.read(cx).edges().clone(),
                            selected,
                            selected_enum,
                            multi,
                        });
                    }
                }
                DiagramEvent::EdgesChanged(old_edges) => {
                    if let Some(doc) = this.docs.iter_mut().find(|d| &d.diagram == diag_entity) {
                        let mut before = Self::snapshot_of(doc, cx);
                        before.edges.clone_from(old_edges);
                        doc.history.push(before);
                        Self::save_edges(doc, cx);
                    }
                }
            },
        );
        self.subs.extend([sub, obs, events]);
        self.docs.push(Doc {
            id: crate::recovery::next_id(),
            marks,
            parse_gen: 0,
            parse_task: None,
            layout_saved,
            layout_task: None,
            path,
            title,
            editor,
            diagram,
            saved_text: initial_arc.clone(),
            last_text: initial_arc,
            history: crate::history::UndoHistory::new(),
            dirty: false,
            autosave: None,
            watch_warned: None,
            save_armed: None,
            diags,
            table_hl,
            hl_key: (None, std::sync::Arc::from("")),
        });
        self.active = self.docs.len() - 1;
        // DBM_SELECT: tabela pré-selecionada (harness de screenshot)
        if let Some(t) = self.preselect.take() {
            self.with_diagram(cx, |d| d.select(&t));
        }
        cx.notify();
    }

    /// Abre `path` em uma aba. A leitura roda em segundo plano (pasta de rede lenta não congela
    /// a janela); `finish_open` conclui na thread da UI.
    /// Agenda `analyze` + `lint` do texto atual para 120 ms depois, em segundo plano. Cada edição
    /// invalida a anterior (geração), então digitar rápido analisa só o texto final. O resultado
    /// atualiza diagnósticos, sublinhados e, se `apply_schema`, o canvas.
    pub(super) fn schedule_analysis(
        &mut self,
        editor: &Entity<EditorState>,
        apply_schema: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(i) = self.doc_index(editor) else {
            return;
        };
        let doc = &mut self.docs[i];
        doc.parse_gen += 1;
        let generation = doc.parse_gen;
        let text = doc.last_text.clone();
        let bg = cx.background_executor().clone();
        let editor = editor.clone();
        doc.parse_task = Some(cx.spawn(async move |this, cx| {
            bg.timer(std::time::Duration::from_millis(120)).await;
            let (schema, diags) = bg
                .spawn(async move { (dbml_analysis::analyze(&text), dbml_analysis::lint(&text)) })
                .await;
            this.update(cx, |this, cx| {
                let Some(i) = this.doc_index(&editor) else {
                    return;
                };
                let doc = &mut this.docs[i];
                if doc.parse_gen != generation {
                    return;
                }
                *doc.marks.borrow_mut() = crate::ide::diag_marks(&diags);
                doc.diags = diags;
                if apply_schema {
                    doc.diagram.update(cx, |d, cx| {
                        d.set_schema(schema);
                        cx.notify();
                    });
                }
                editor.update(cx, |_, cx| cx.notify());
                cx.notify();
            })
            .ok();
        }));
    }

    /// Grava as posições dos cartões no sidecar (`<arquivo>.dbml.layout.json`) quando mudam
    /// (arrastar, desfazer/refazer, reorganizar, tabela nova), com debounce e em segundo plano.
    pub(super) fn save_layout(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get_mut(i) else {
            return;
        };
        let Some(path) = doc.path.clone() else { return };
        let pos = doc.diagram.read(cx).positions().clone();
        if pos == doc.layout_saved {
            return;
        }
        doc.layout_saved.clone_from(&pos);
        let bg = cx.background_executor().clone();
        doc.layout_task = Some(cx.spawn(async move |_, _| {
            bg.timer(std::time::Duration::from_millis(400)).await;
            bg.spawn(async move {
                if let Err(e) = crate::session::save_positions(&path, &pos) {
                    eprintln!(
                        "{}",
                        crate::i18n::t("não foi possível gravar o layout de {}: {}")
                            .replacen("{}", &path.display().to_string(), 1)
                            .replacen("{}", &e.to_string(), 1)
                    );
                }
            })
            .await;
        }));
    }

    /// Publica as abas com edições não salvas (para o panic hook) e agenda a gravação das cópias
    /// de recuperação; salvar ou fechar a aba apaga a cópia na próxima gravação.
    pub(super) fn publish_recovery(&mut self, cx: &mut Context<Self>) {
        let live: Vec<crate::recovery::Live> = self
            .docs
            .iter()
            .filter(|d| d.dirty)
            .map(|d| crate::recovery::Live {
                id: d.id,
                title: d.title.clone(),
                path: d.path.clone(),
                text: d.last_text.clone(),
            })
            .collect();
        crate::recovery::set_live(live.clone());
        if live.is_empty() && !self.recovery_active {
            return;
        }
        self.recovery_active = !live.is_empty();
        let Some(dir) = crate::recovery::dir() else {
            return;
        };
        let bg = cx.background_executor().clone();
        self.recovery_task = Some(cx.spawn(async move |_, _| {
            bg.timer(std::time::Duration::from_millis(1500)).await;
            bg.spawn(async move {
                if let Err(e) = crate::recovery::write_all(&dir, &live) {
                    eprintln!("recovery: {e}");
                }
            })
            .await;
        }));
    }

    /// Devolve como abas não salvas o que uma execução anterior deixou em `recovery/`. A aba
    /// herda o id da cópia, então ela continua sendo regravada/apagada normalmente. Abas de
    /// arquivo voltam sem caminho: gravar exige "Salvar como", nada sobrescreve o disco calado.
    pub(super) fn adopt_recovery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dir) = crate::recovery::dir() else {
            return;
        };
        let entries = crate::recovery::read_all(&dir);
        if entries.is_empty() {
            return;
        }
        let count = entries.len();
        for entry in entries {
            let title = match &entry.path {
                Some(p) => crate::i18n::t("{} (recuperado)").replace("{}", &file_title(p)),
                None => crate::i18n::t("{} (recuperado)").replace("{}", &entry.title),
            };
            self.add_doc(entry.text, None, title, window, cx);
            if let Some(doc) = self.docs.last_mut() {
                doc.id = entry.id;
                doc.saved_text = std::sync::Arc::from("");
                doc.dirty = true;
            }
        }
        self.recovery_active = true;
        self.publish_recovery(cx);
        window.defer(cx, move |window, cx| {
            window.push_notification(
                crate::i18n::t("{} aba(s) com edições não salvas foram recuperadas de uma sessão que terminou de forma inesperada.")
                    .replace("{}", &count.to_string()),
                cx,
            );
        });
    }

    pub(super) fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self
            .docs
            .iter()
            .position(|d| d.path.as_ref() == Some(&path))
        {
            self.active = i;
            self.save_session(cx);
            cx.notify();
            return;
        }
        let bg = cx.background_executor().clone();
        let read_path = path.clone();
        self.loading += 1;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = bg
                .spawn(async move { std::fs::read_to_string(&read_path) })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.loading = this.loading.saturating_sub(1);
                this.finish_open(path, result, window, cx);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn finish_open(
        &mut self,
        path: PathBuf,
        result: std::io::Result<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(i) = self
            .docs
            .iter()
            .position(|d| d.path.as_ref() == Some(&path))
        {
            self.active = i;
            self.save_session(cx);
            cx.notify();
            return;
        }
        match result {
            Ok(text) => {
                let title = file_title(&path);
                self.add_doc(text, Some(path.clone()), title, window, cx);
                if self.project.is_none()
                    && let Some(dir) = path.parent()
                {
                    Self::rescan(dir.to_path_buf(), window, cx);
                }
                self.touch_recent(path, cx);
                self.save_session(cx);
            }
            Err(e) => {
                eprintln!("Could not open {}: {e}", path.display());
                let hint = match e.kind() {
                    std::io::ErrorKind::NotFound => {
                        "O arquivo foi movido ou removido. Escolha o arquivo novamente."
                    }
                    std::io::ErrorKind::PermissionDenied => {
                        "Sem acesso ao arquivo. Verifique as permissões ou abra uma cópia."
                    }
                    std::io::ErrorKind::InvalidData => {
                        "O arquivo não está em UTF-8. Abra uma cópia salva em UTF-8."
                    }
                    _ => "Não foi possível abrir o arquivo. Selecione-o novamente.",
                };
                window.push_notification(crate::i18n::t(hint), cx);
                cx.notify();
            }
        }
    }

    /// Varre `dir` em segundo plano e guarda a lista (projeto ou pasta do arquivo avulso).
    pub(super) fn rescan(dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let bg = cx.background_executor().clone();
        let scan_dir = dir.clone();
        cx.spawn_in(window, async move |this, cx| {
            let files = bg.spawn(async move { scan(&scan_dir) }).await;
            this.update_in(cx, |this, _, cx| {
                if this.project.as_ref() == Some(&dir) {
                    this.files = files;
                } else {
                    this.loose_files = (dir, files);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Registra o arquivo no histórico de recentes (não na restauração da sessão).
    pub(super) fn touch_recent(&mut self, path: PathBuf, cx: &App) {
        if self.restoring_session {
            return;
        }
        let Some(doc) = self.docs.iter().find(|d| d.path.as_ref() == Some(&path)) else {
            return;
        };
        let tables = doc.diagram.read(cx).schema().tables.len();
        crate::session::push_recent(
            &mut self.recent,
            crate::session::RecentFile {
                path,
                tables,
                at: crate::session::now_secs(),
            },
        );
    }

    pub(super) fn set_project(
        &mut self,
        dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.files.clear();
        self.project = Some(dir.clone());
        if crate::harness::var("DBM_PANE").is_none() {
            self.pane = Pane::Files;
        }
        self.save_session(cx);
        let bg = cx.background_executor().clone();
        self.loading += 1;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let scan_dir = dir.clone();
            let files = bg.spawn(async move { scan(&scan_dir) }).await;
            this.update_in(cx, |this, window, cx| {
                this.loading = this.loading.saturating_sub(1);
                if this.project.as_ref() != Some(&dir) {
                    return;
                }
                this.files = files;
                if let Some(first) = this.files.first().cloned() {
                    this.open_path(first, window, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Restaura a sessão anterior. Pasta, abas e arquivos são lidos em segundo plano; a janela
    /// abre na hora e `finish_restore` monta as abas quando a leitura termina.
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
        }
        self.restoring_session = false;
        if self.docs.is_empty() && self.project.is_none() {
            let text = include_str!("../../assets/sample.dbml").to_string();
            self.add_doc(text, None, "example.dbml".into(), window, cx);
        }
        cx.notify();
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
        self.docs.remove(i);
        self.publish_recovery(cx);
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
            self.save_session(cx);
            cx.notify();
        }
    }

    pub(super) fn prev_tab(&mut self, _: &PrevTab, _: &mut Window, cx: &mut Context<Self>) {
        if !self.docs.is_empty() {
            self.active = (self.active + self.docs.len() - 1) % self.docs.len();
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
