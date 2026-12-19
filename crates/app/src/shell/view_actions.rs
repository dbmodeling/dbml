//! Ações de visualização: painéis, vistas, filtro, foco, diff, tema, idioma, zoom e ferramentas.

use super::*;

impl Shell {
    pub(super) fn toggle_left_pane(&mut self, target: Option<Pane>, cx: &mut Context<Self>) {
        if let Some(pane) = target {
            // clicar no painel já aberto recolhe a barra lateral; caso contrário abre exclusivamente
            if self.sidebar_open && !self.editor_open && self.pane == pane {
                self.sidebar_open = false;
            } else {
                self.pane = pane;
                self.sidebar_open = true;
                self.editor_open = false;
                self.code_only = false;
            }
        } else {
            // alternar editor DBML de forma exclusiva com os outros painéis esquerdos;
            // de "Code" volta para "Split"
            if self.editor_open && !self.code_only {
                self.editor_open = false;
            } else {
                self.editor_open = true;
                self.sidebar_open = false;
            }
            self.code_only = false;
        }
        self.save_prefs();
        self.save_session(cx);
        cx.notify();
    }

    /// Realça no editor o bloco da tabela selecionada (fundo em `accent`; a biblioteca não
    /// desenha a barra lateral, só preenchimento). Só recalcula quando seleção ou texto mudam.
    pub(super) fn sync_table_highlight(&mut self, cx: &mut Context<Self>) {
        let accent = Glass::of_scaled(self.mode, self.translucent, self.ui_scale).accent;
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        let selected = doc
            .diagram
            .read(cx)
            .selected()
            .map(schema::Table::qualified_name);
        if doc.hl_key.0 == selected && doc.hl_key.1 == doc.last_text {
            return;
        }
        let range = selected
            .as_deref()
            .and_then(|t| crate::ide::table_block(&doc.last_text, t));
        doc.hl_key = (selected, doc.last_text.clone());
        let fill = range.map(|r| {
            RangeDecoration::new(r)
                .with_style(RangeDecorationStyle::Fill)
                .with_color(accent.opacity(0.07))
        });
        doc.table_hl.set(fill.into_iter().collect(), cx);
    }

    pub(super) fn view(&self) -> View {
        match (self.editor_open, self.code_only) {
            (false, _) => View::Diagram,
            (true, false) => View::Split,
            (true, true) => View::Code,
        }
    }

    pub(super) fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.editor_open = view != View::Diagram;
        self.code_only = view == View::Code;
        if self.editor_open {
            self.sidebar_open = false;
        }
        self.save_prefs();
        self.save_session(cx);
        cx.notify();
    }

    pub(super) fn show_diagram_view(
        &mut self,
        _: &ShowDiagramView,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_view(View::Diagram, cx);
    }

    pub(super) fn show_split_view(
        &mut self,
        _: &ShowSplitView,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_view(View::Split, cx);
    }

    pub(super) fn show_code_view(
        &mut self,
        _: &ShowCodeView,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_view(View::Code, cx);
    }

    /// Alterna o filtro do explorador de esquema.
    pub(super) fn filter_explorer(
        &mut self,
        _: &FilterExplorer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let toggle = self.pane == Pane::Schema && self.sidebar_open && !self.editor_open;
        self.pane = Pane::Schema;
        self.sidebar_open = true;
        self.editor_open = false;
        self.code_only = false;
        if toggle {
            self.toggle_filter_explorer(window, cx);
        } else {
            self.open_filter(window, cx);
        }
        self.save_prefs();
        self.save_session(cx);
    }

    /// Alterna o campo de filtro no cabeçalho do painel Esquema.
    pub(super) fn toggle_filter_explorer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.filter.is_some() {
            self.close_filter(window, cx);
        } else {
            self.open_filter(window, cx);
        }
    }

    pub(super) fn open_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((input, _)) = &self.filter {
            let handle = input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
            return;
        }
        let input = cx
            .new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("Filtrar tabelas…")));
        let handle = input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        let sub = cx.subscribe_in(
            &input,
            window,
            |_: &mut Shell, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            },
        );
        self.filter = Some((input, sub));
        cx.notify();
    }

    /// Esc: limpa e fecha o filtro, devolvendo o foco ao shell.
    pub(super) fn close_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.filter.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    pub(super) fn show_pane(&mut self, pane: Pane, cx: &mut Context<Self>) {
        self.toggle_left_pane(Some(pane), cx);
    }

    pub(super) fn show_files(&mut self, _: &ShowFiles, _: &mut Window, cx: &mut Context<Self>) {
        self.show_pane(Pane::Files, cx);
    }

    pub(super) fn show_schema(&mut self, _: &ShowSchema, _: &mut Window, cx: &mut Context<Self>) {
        self.show_pane(Pane::Schema, cx);
    }

    pub(super) fn show_problems(
        &mut self,
        _: &ShowProblems,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_pane(Pane::Problems, cx);
    }

    pub(super) fn toggle_focus_mode(
        &mut self,
        _: &ToggleFocusMode,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_diagram(cx, Diagram::toggle_focus_mode);
        cx.notify();
    }

    pub(super) fn cycle_focus_depth(
        &mut self,
        _: &CycleFocusDepth,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_diagram(cx, Diagram::cycle_focus_depth);
        cx.notify();
    }

    /// `true` com o modo Comparar ativo na aba atual (canvas somente leitura).
    pub(super) fn diff_active(&self, cx: &App) -> bool {
        self.doc().is_some_and(|d| d.diagram.read(cx).diff_active())
    }

    /// Entra/sai do modo Comparar (#18): base = arquivo no `HEAD` do git; head = buffer atual.
    pub(super) fn toggle_diff_mode(
        &mut self,
        _: &ToggleDiffMode,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.diff_active(cx) {
            self.with_diagram(cx, Diagram::exit_diff);
            cx.notify();
            return;
        }
        let Some(doc) = self.doc() else { return };
        let (diagram, path) = (doc.diagram.clone(), doc.path.clone());
        let ticket = diagram.update(cx, |d, cx| {
            cx.notify();
            d.begin_diff()
        });
        Self::load_diff_base(diagram, path, ticket, cx);
        cx.notify();
    }

    /// Lê a base do modo Comparar (`git show` + análise) em segundo plano e a entrega ao canvas.
    /// Resultado obsoleto é descartado: modo desligado/religado (ticket), aba fechada ou arquivo
    /// salvo em outro caminho durante a leitura (aí relê do caminho novo).
    pub(super) fn load_diff_base(
        diagram: Entity<Diagram>,
        path: Option<std::path::PathBuf>,
        ticket: u64,
        cx: &mut Context<Self>,
    ) {
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let from = path.clone();
            let base = bg
                .spawn(async move {
                    crate::git_base::head_source(from.as_deref())
                        .map_err(crate::git_base::HeadError::message)
                        .and_then(|src| {
                            if super::documents::has_dbml_errors(&dbml_analysis::lint(&src)) {
                                return Err(
                                    "A versão do HEAD tem erros de DBML e não pode ser comparada",
                                );
                            }
                            Ok(dbml_analysis::analyze(&src))
                        })
                })
                .await;
            this.update(cx, |this, cx| {
                let Some(current) = this
                    .docs
                    .iter()
                    .find(|d| d.diagram == diagram)
                    .map(|d| d.path.clone())
                else {
                    return;
                };
                if current != path {
                    if diagram.read(cx).diff_waiting_for(ticket) {
                        let ticket = diagram.update(cx, |d, _| d.begin_diff());
                        Self::load_diff_base(diagram, current, ticket, cx);
                    }
                    return;
                }
                diagram.update(cx, |d, cx| {
                    if d.finish_diff(ticket, base) {
                        cx.notify();
                    }
                });
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn next_diff_change(
        &mut self,
        _: &NextDiffChange,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_diagram(cx, |d| d.step_diff(true));
    }

    pub(super) fn prev_diff_change(
        &mut self,
        _: &PrevDiffChange,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_diagram(cx, |d| d.step_diff(false));
    }

    pub(super) fn set_theme(
        &mut self,
        mode: Mode,
        translucent: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mode = mode;
        self.translucent = translucent;
        window.set_background_appearance(crate::platform::window_background(translucent));
        self.apply_appearance(cx);
    }

    pub(super) fn toggle_theme(
        &mut self,
        _: &ToggleTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_theme(self.mode.toggled(), self.translucent, window, cx);
    }

    pub(super) fn theme_light(
        &mut self,
        _: &ThemeLight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_theme(Mode::Light, self.translucent, window, cx);
    }

    pub(super) fn theme_dark(
        &mut self,
        _: &ThemeDark,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_theme(Mode::Dark, self.translucent, window, cx);
    }

    pub(super) fn lang_portuguese(
        &mut self,
        _: &LangPortuguese,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.lang_pref = Some(crate::i18n::Lang::PtBr);
        crate::i18n::set(crate::i18n::Lang::PtBr);
        for doc in &self.docs {
            doc.diagram.update(cx, |_, cx| cx.notify());
        }
        self.apply_appearance(cx);
    }

    pub(super) fn lang_english(&mut self, _: &LangEnglish, _: &mut Window, cx: &mut Context<Self>) {
        self.lang_pref = Some(crate::i18n::Lang::En);
        crate::i18n::set(crate::i18n::Lang::En);
        for doc in &self.docs {
            doc.diagram.update(cx, |_, cx| cx.notify());
        }
        self.apply_appearance(cx);
    }

    pub(super) fn save_prefs(&self) {
        crate::settings::save(&crate::settings::Settings {
            mode: Some(self.mode),
            lang: self.lang_pref,
            translucent: Some(self.translucent),
            sidebar_w: self.widths.0,
            editor_w: self.widths.1,
            inspector_w: self.widths.2,
            col_type_w: self.col_type_w,
            ui_scale: self.ui_scale,
            inspector_auto_hide: self.inspector_auto_hide,
            export_sql_records: self.export_sql_records,
            sidebar_open: self.sidebar_open,
            inspector_open: self.inspector_open,
            onboarding_done: self.onboarding_done,
            sample_shown: self.sample_shown,
            last_seen_version: self.last_seen_version.clone(),
            auto_update: self.auto_update,
            acp_command: self.acp_command.clone(),
            acp_args: self.acp_args.clone(),
            acp_label: self.acp_label.clone(),
            collab_display_name: self.collab_display_name.clone(),
            collab_relay_url: self.collab_relay_url.clone(),
            collab_relay_secret: self.collab_relay_secret.clone(),
            collab_p2p_allow_as_guest: self.collab_p2p.allow_as_guest,
            collab_p2p_stun_servers: self.collab_p2p.stun_servers.clone(),
            rail_side: self.bars.rail_side,
            tools_dock: self.bars.tools_dock,
            tools_collapsed: self.bars.tools_collapsed,
            rail_hidden: self.bars.rail_hidden.clone(),
        });
    }

    pub(super) fn apply_appearance(&mut self, cx: &mut Context<Self>) {
        apply_theme_scaled(self.mode, self.translucent, self.ui_scale, cx);
        self.save_prefs();
        self.save_session(cx);
        cx.notify();
    }

    pub(super) fn set_ui_scale(&mut self, scale: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.ui_scale = (scale * 100.0).round() / 100.0;
        self.apply_appearance(cx);
        window.push_notification(
            crate::i18n::t("Escala da interface: {}%")
                .replace("{}", &((self.ui_scale * 100.0).round() as i32).to_string()),
            cx,
        );
    }

    pub(super) fn zoom_in_ui(&mut self, _: &ZoomInUi, window: &mut Window, cx: &mut Context<Self>) {
        let next = (self.ui_scale + 0.1).min(1.8);
        self.set_ui_scale(next, window, cx);
    }

    pub(super) fn zoom_out_ui(
        &mut self,
        _: &ZoomOutUi,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = (self.ui_scale - 0.1).max(0.75);
        self.set_ui_scale(next, window, cx);
    }

    pub(super) fn reset_ui_zoom(
        &mut self,
        _: &ResetUiZoom,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_ui_scale(1.0, window, cx);
    }

    pub(super) fn toggle_auto_collapse_inspector(
        &mut self,
        _: &ToggleAutoCollapseInspector,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inspector_auto_hide = !self.inspector_auto_hide;
        self.save_prefs();
        let msg = if self.inspector_auto_hide {
            crate::i18n::t("Inspetor: recolher automaticamente sem seleção (ativado)")
        } else {
            crate::i18n::t("Inspetor: sempre visível (desativado)")
        };
        window.push_notification(msg, cx);
        cx.notify();
    }

    pub(super) fn reset_panels(&mut self, _: &ResetPanels, _: &mut Window, cx: &mut Context<Self>) {
        let d = crate::settings::Settings::default();
        self.widths = (d.sidebar_w, d.editor_w, d.inspector_w);
        self.col_type_w = d.col_type_w;
        self.save_prefs();
        self.save_session(cx);
        cx.notify();
    }

    pub(super) fn toggle_editor(
        &mut self,
        _: &ToggleEditor,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_left_pane(None, cx);
    }

    pub(super) fn toggle_sidebar(
        &mut self,
        _: &ToggleSidebar,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sidebar_open || self.editor_open {
            self.sidebar_open = false;
            self.editor_open = false;
            self.code_only = false;
        } else {
            self.sidebar_open = true;
            self.editor_open = false;
            self.code_only = false;
        }
        self.save_prefs();
        self.save_session(cx);
        cx.notify();
    }

    pub(super) fn toggle_inspector(
        &mut self,
        _: &ToggleInspector,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inspector_open = !self.inspector_open;
        self.save_prefs();
        self.save_session(cx);
        cx.notify();
    }

    pub(super) fn toggle_legend(
        &mut self,
        _: &ToggleLegend,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_diagram(cx, |d| d.legend_open = !d.legend_open);
    }

    pub(super) fn toggle_minimap(
        &mut self,
        _: &ToggleMinimap,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_diagram(cx, crate::canvas::Diagram::toggle_minimap);
    }

    pub(super) fn toggle_lineage(
        &mut self,
        _: &ToggleLineage,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_diagram(cx, |d| d.show_lineage = !d.show_lineage);
        if let Some(doc) = self.doc() {
            Self::save_lineage(doc, self.collab_blocks_disk(doc.id), cx);
        }
    }

    pub(super) fn toggle_sql_records(
        &mut self,
        _: &ToggleSqlRecords,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.export_sql_records = !self.export_sql_records;
        self.save_prefs();
        let msg = if self.export_sql_records {
            crate::i18n::t("Export SQL: dados de exemplo incluídos")
        } else {
            crate::i18n::t("Export SQL: só a estrutura")
        };
        window.push_notification(msg, cx);
        cx.notify();
    }

    pub(super) fn fit(&mut self, _: &FitView, _: &mut Window, cx: &mut Context<Self>) {
        self.with_diagram(cx, crate::canvas::Diagram::fit);
    }

    pub(super) fn relayout(&mut self, _: &Relayout, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_mutation(window, cx) {
            return;
        }
        if let Some(doc) = self.docs.get_mut(self.active) {
            let before = Self::snapshot_of(doc, cx);
            doc.history.push(before);
        }
        self.with_diagram(cx, crate::canvas::Diagram::relayout);
    }

    pub(super) fn zoom_in(&mut self, _: &ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        self.with_diagram(cx, |d| d.zoom_by(1.25));
    }

    pub(super) fn zoom_out(&mut self, _: &ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        self.with_diagram(cx, |d| d.zoom_by(1. / 1.25));
    }

    pub(super) fn reset_zoom(&mut self, _: &ResetZoom, _: &mut Window, cx: &mut Context<Self>) {
        self.with_diagram(cx, Diagram::reset_zoom);
    }

    pub(super) fn tool_select(&mut self, _: &ToolSelect, _: &mut Window, cx: &mut Context<Self>) {
        self.with_diagram(cx, |d| d.tool = Tool::Select);
    }

    pub(super) fn tool_hand(&mut self, _: &ToolHand, _: &mut Window, cx: &mut Context<Self>) {
        self.with_diagram(cx, |d| d.tool = Tool::Hand);
    }

    pub(super) fn deselect(&mut self, _: &Deselect, _: &mut Window, cx: &mut Context<Self>) {
        // Esc com o seletor de destino da FK aberto só o fecha (nada é criado)
        if self.fk_pick.take().is_some() {
            cx.notify();
            return;
        }
        // Esc no modo Comparar fecha o preview da migração ou sai do modo (restaura vista e seleção)
        if self.diff_active(cx) {
            self.with_diagram(cx, |d| {
                if !d.close_migration() {
                    d.exit_diff();
                }
            });
            cx.notify();
            return;
        }
        self.with_diagram(cx, crate::canvas::Diagram::deselect);
    }

    pub(super) fn toggle_edge_straight(
        &mut self,
        _: &ToggleEdgeStraight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_mutation(window, cx) {
            return;
        }
        if let Some(doc) = self.doc() {
            doc.diagram.update(cx, |d, cx| d.edit_edge(false, cx));
        }
    }

    pub(super) fn reset_edge_curve(
        &mut self,
        _: &ResetEdgeCurve,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_mutation(window, cx) {
            return;
        }
        if let Some(doc) = self.doc() {
            doc.diagram.update(cx, |d, cx| d.edit_edge(true, cx));
        }
    }
}
