//! Documentos abertos: abas, análise, layout, recuperação, sessão e projeto.

use super::tabs::scan;
use super::*;

use super::collab_panel::collab_blocks_disk as collab_panel_blocks;

/// Caminho onde gravar o sidecar de arestas: nenhum sem arquivo ou quando bloqueado.
pub(super) fn edges_sidecar_target(path: Option<&Path>, blocked: bool) -> Option<&Path> {
    path.filter(|_| !blocked)
}

/// Texto (já traduzido) do aviso quando o núcleo recusa a relação por arraste.
fn link_refused_notice(e: &dbml_edit::LinkError) -> String {
    use crate::constants::{LINK_NEEDS_COLUMN_NOTICE, LINK_REFUSED_NOTICE};
    match e {
        dbml_edit::LinkError::NoSinglePrimaryKey(table) => {
            crate::i18n::t(LINK_NEEDS_COLUMN_NOTICE).replace("{}", table)
        }
        other => crate::i18n::t(LINK_REFUSED_NOTICE).replace("{}", &other.to_string()),
    }
}

impl Shell {
    pub(super) fn snapshot_of(doc: &Doc, cx: &App) -> crate::history::DocSnapshot {
        let d = doc.diagram.read(cx);
        let (selected, selected_enum, multi) = d.selection_state();
        crate::history::DocSnapshot {
            text: doc.last_text.clone(),
            pos: doc.history.share_pos(d.positions()),
            edges: d.edges().clone(),
            detail: d.detail().clone(),
            collapsed: d.collapsed_group_names().clone(),
            selected,
            selected_enum,
            multi,
        }
    }

    /// Grava `edges` no sidecar do arquivo (sem caminho = documento novo: nada a gravar).
    /// `blocked` = convidado de sala ao vivo: só o Host grava (ADR 0013).
    pub(super) fn save_edges(doc: &Doc, blocked: bool, cx: &App) {
        if let Some(path) = edges_sidecar_target(doc.path.as_deref(), blocked)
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

    fn on_editor_change(
        &mut self,
        ed: &Entity<EditorState>,
        ev: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(ev, InputEvent::Change) {
            return;
        }
        let val = ed.read(cx).value().to_string();
        let suppress = self.suppress_history;
        let mut text_changed = false;
        if let Some(doc) = self.docs.iter_mut().find(|d| &d.editor == ed) {
            let now = std::time::Instant::now();
            text_changed = val.as_str() != doc.last_text.as_ref();
            if !suppress && text_changed && !doc.history.extend_text_run(now) {
                let snap = Self::snapshot_of(doc, cx);
                doc.history.push_text_edit(snap, now);
            }
            doc.last_text = std::sync::Arc::from(val.as_str());
            doc.dirty = doc.last_text.as_ref() != doc.saved_text.as_ref();
        }
        self.schedule_analysis(ed, !suppress && text_changed, cx);
        if !suppress && let Some(i) = self.doc_index(ed) {
            self.schedule_autosave(i, window, cx);
        }
        self.publish_recovery(cx);
        self.sync_acp_docs();
        cx.notify();
    }

    fn on_diagram_observed(&mut self, d: &Entity<Diagram>, cx: &mut Context<Self>) {
        // recolher/expandir feito no canvas: um passo de desfazer, sidecar e sala
        if let Some(before) = d.update(cx, |d, _| d.take_collapse_change()) {
            self.commit_collapse_change(d, before, cx);
        }
        if let Some(i) = self.docs.iter().position(|doc| &doc.diagram == d) {
            // `save_layout` ignora a aba ligada à sala quando este Desktop é convidado
            self.save_layout(i, cx);
        }
        let sum = d.read(cx).summary();
        if self.last_summary.as_ref() != Some(&sum) {
            let prev_selected = self.last_summary.as_ref().and_then(|s| s.0.as_deref());
            if prev_selected != sum.0.as_deref() {
                self.fk_pick = None;
            }
            let had_selection = self
                .last_summary
                .as_ref()
                .is_some_and(|s| s.0.is_some() || !s.1.is_empty());
            let now_has_selection = sum.0.is_some() || !sum.1.is_empty();
            if now_has_selection && !had_selection {
                self.inspector_open = true;
                self.save_prefs();
            }
            self.last_summary = Some(sum);
            self.save_session(cx);
            cx.notify();
        }
    }

    fn on_diagram_event(
        &mut self,
        diag_entity: &Entity<Diagram>,
        ev: &DiagramEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev {
            DiagramEvent::CreateRef { from, to } => {
                let mut refused = None;
                self.edit_text(false, window, cx, |text| {
                    dbml_edit::link_columns(text, (&from.0, &from.1), (&to.0, to.1.as_deref()))
                        .map_err(|e| refused = Some(e))
                        .ok()
                });
                if let Some(e) = refused {
                    window.push_notification(link_refused_notice(&e), cx);
                }
            }
            DiagramEvent::AddColumn(table) => self.add_column_to(table.clone(), window, cx),
            DiagramEvent::Rename(table) => {
                self.inspector_open = true;
                self.start_edit(EditTarget::Table(table.clone()), table.clone(), window, cx);
            }
            DiagramEvent::Select(table) => {
                let _ = table;
                self.inspector_open = true;
                self.save_prefs();
                cx.notify();
            }
            DiagramEvent::SelectEnum(name) => {
                let _ = name;
                self.fk_pick = None;
                self.inspector_open = true;
                self.save_prefs();
                cx.notify();
            }
            DiagramEvent::PositionsChanged {
                before: old_pos,
                same_step,
            } => {
                if let Some(doc) = self.docs.iter_mut().find(|d| &d.diagram == diag_entity) {
                    // só a aba ligada à sala publica posições
                    if self.collab_doc_id == Some(doc.id) && self.collab_bridge.can_publish() {
                        for (name, (x, y)) in doc.diagram.read(cx).positions_snapshot() {
                            if old_pos.get(&name) != Some(&(x, y)) {
                                self.collab_bridge.push_local_table_pos(
                                    name,
                                    f64::from(x),
                                    f64::from(y),
                                );
                            }
                        }
                    }
                    if !same_step {
                        let mut before = Self::snapshot_of(doc, cx);
                        before.pos = doc.history.share_pos(old_pos);
                        doc.history.push(before);
                    }
                }
            }
            DiagramEvent::BringToModel(item) => self.bring_to_model(*item, window, cx),
            DiagramEvent::DockTools(dock) => self.dock_tools(*dock, cx),
            DiagramEvent::EdgesChanged(old_edges) => {
                if let Some(doc) = self.docs.iter_mut().find(|d| &d.diagram == diag_entity) {
                    let mut before = Self::snapshot_of(doc, cx);
                    before.edges.clone_from(old_edges);
                    doc.history.push(before);
                    let blocked = collab_panel_blocks(
                        self.collab_bridge.is_active(),
                        self.collab_doc_id,
                        doc.id,
                        self.collab_bridge.is_host(),
                    );
                    Self::save_edges(doc, blocked, cx);
                }
            }
        }
    }

    /// Grava no sidecar se a linhagem está visível (mesmas regras de [`Self::save_edges`]).
    pub(super) fn save_lineage(doc: &Doc, blocked: bool, cx: &App) {
        if let Some(path) = edges_sidecar_target(doc.path.as_deref(), blocked)
            && let Err(e) =
                crate::session::save_show_lineage(path, doc.diagram.read(cx).show_lineage)
        {
            eprintln!(
                "{}",
                crate::i18n::t("não foi possível gravar o layout de {}: {}")
                    .replacen("{}", &path.display().to_string(), 1)
                    .replacen("{}", &e.to_string(), 1)
            );
        }
    }

    /// Grava no sidecar o nível de detalhe dos cartões (mesmas regras de [`Self::save_edges`]).
    pub(super) fn save_detail(doc: &Doc, blocked: bool, cx: &App) {
        if let Some(path) = edges_sidecar_target(doc.path.as_deref(), blocked)
            && let Err(e) = crate::session::save_detail(path, doc.diagram.read(cx).detail())
        {
            eprintln!(
                "{}",
                crate::i18n::t("não foi possível gravar o layout de {}: {}")
                    .replacen("{}", &path.display().to_string(), 1)
                    .replacen("{}", &e.to_string(), 1)
            );
        }
    }

    /// Registra uma mudança de recolhimento feita no canvas: passo de desfazer com o estado e
    /// seleção de antes (`change`), gravação do sidecar e publicação na sala.
    fn commit_collapse_change(
        &mut self,
        d: &Entity<Diagram>,
        change: crate::canvas::CollapseChange,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.docs.iter_mut().find(|doc| &doc.diagram == d) else {
            return;
        };
        if change.push_history {
            let mut snap = Self::snapshot_of(doc, cx);
            snap.collapsed = change.before;
            snap.selected = change.selected;
            snap.selected_enum = change.selected_enum;
            snap.multi = change.multi;
            doc.history.push(snap);
        }
        let doc_id = doc.id;
        let collapsed = d.read(cx).collapsed_group_names().clone();
        if let Some(doc) = self.docs.iter().find(|doc| doc.id == doc_id) {
            Self::save_collapsed_groups(doc, self.collab_blocks_disk(doc_id), cx);
        }
        self.publish_collab_collapsed(doc_id, &collapsed);
    }

    /// Grava no sidecar os grupos recolhidos (mesmas regras de [`Self::save_edges`]). O `.dbml`
    /// nunca é tocado.
    pub(super) fn save_collapsed_groups(doc: &Doc, blocked: bool, cx: &App) {
        if let Some(path) = edges_sidecar_target(doc.path.as_deref(), blocked)
            && let Err(e) = crate::session::save_collapsed_groups(
                path,
                doc.diagram.read(cx).collapsed_group_names(),
            )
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
        let show_lineage = path
            .as_deref()
            .is_none_or(crate::session::load_show_lineage);
        let detail = path
            .as_deref()
            .map(crate::session::load_detail)
            .unwrap_or_default();
        let collapsed_groups = path
            .as_deref()
            .map(crate::session::load_collapsed_groups)
            .unwrap_or_default();
        let tour_bounds = self.tour_bounds.clone();
        let diagram = cx.new(|cx| {
            let mut d = Diagram::new(dbml_analysis::analyze(&text), cx);
            d.set_edges(edges);
            d.set_detail(detail);
            d.set_collapsed_groups(collapsed_groups);
            d.seed_positions(saved_positions);
            d.show_lineage = show_lineage;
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
        let has_errors = has_dbml_errors(&diags);
        diagram.update(cx, |d, _| d.set_has_errors(has_errors));
        let table_hl = editor.update(cx, |e, cx| {
            e.create_range_decorations_collection(Vec::new(), cx)
        });
        let sub = cx.subscribe_in(&editor, window, |this, ed, ev, window, cx| {
            this.on_editor_change(ed, ev, window, cx);
        });
        let obs = cx.observe(&diagram, |this, d, cx| {
            this.on_diagram_observed(&d, cx);
        });
        let events = cx.subscribe_in(&diagram, window, |this, diag, ev, window, cx| {
            this.on_diagram_event(diag, ev, window, cx);
        });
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
        self.sync_acp_docs();
        self.fk_pick = None;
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
        // só a aba ligada à sala publica; a ponte envia o patch `última sincronia -> atual`
        if self.collab_owns(self.docs[i].id) && self.collab_bridge.can_publish() {
            let text = editor.read(cx).value().to_string();
            self.collab_bridge.push_local_source(&text);
        }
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
                let has_errors = has_dbml_errors(&doc.diags);
                doc.diagram.update(cx, |d, cx| {
                    // O preview da migração nunca pode ver um esquema incompleto como válido:
                    // descartaria as renomeações já declaradas.
                    if has_errors {
                        d.set_has_errors(true);
                    }
                    if apply_schema {
                        d.set_schema(schema);
                        cx.notify();
                    }
                    d.set_has_errors(has_errors);
                });
                editor.update(cx, |_, cx| cx.notify());
                cx.notify();
            })
            .ok();
        }));
    }

    /// Grava as posições dos cartões no sidecar (`<arquivo>.dbml.layout.json`) quando mudam
    /// (arrastar, desfazer/refazer, reorganizar, tabela nova), com debounce e em segundo plano.
    pub(super) fn save_layout(&mut self, i: usize, cx: &mut Context<Self>) {
        if self
            .docs
            .get(i)
            .is_some_and(|d| self.collab_blocks_disk(d.id))
        {
            return;
        }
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
            self.fk_pick = None;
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
            self.fk_pick = None;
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
                if !self.sample_shown {
                    self.sample_shown = true;
                    self.save_prefs();
                }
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
                    if !this.sample_shown {
                        this.sample_shown = true;
                        this.save_prefs();
                    }
                    this.open_path(first, window, cx);
                } else {
                    this.maybe_open_first_run_sample(window, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

/// `true` quando o texto tem erros de DBML: o esquema lido dele está incompleto.
pub(super) fn has_dbml_errors(diags: &[dbml_analysis::Diagnostic]) -> bool {
    diags
        .iter()
        .any(|d| d.severity == dbml_analysis::Severity::Error)
}

#[cfg(test)]
mod tests {
    use super::edges_sidecar_target;
    use std::path::Path;

    #[::core::prelude::v1::test]
    fn edges_sidecar_is_not_written_by_room_guest() {
        let path = Path::new("/tmp/schema.dbml");
        assert_eq!(edges_sidecar_target(Some(path), false), Some(path));
        assert_eq!(edges_sidecar_target(Some(path), true), None);
        assert_eq!(edges_sidecar_target(None, false), None);
    }
}
