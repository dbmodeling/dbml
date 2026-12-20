//! Tipos centrais do shell (`Doc`, `View`, `Pane`, `EditTarget`), tema GPUI e ações globais.

use super::*;

/// Um arquivo aberto (aba).
pub struct Doc {
    /// identifica a cópia de recuperação (`recovery`) desta aba
    pub(super) id: u64,
    /// sublinhados de diagnóstico lidos pelo highlighter do editor
    pub(super) marks: crate::ide::DiagMarks,
    /// geração do texto analisado; resultados de análise de gerações antigas são descartados
    pub(super) parse_gen: u64,
    /// análise (analyze + lint) com debounce, em segundo plano
    pub(super) parse_task: Option<Task<()>>,
    /// posições já gravadas (ou lidas) no sidecar de layout
    pub(super) layout_saved: std::collections::HashMap<String, (f32, f32)>,
    /// gravação do sidecar com debounce
    pub(super) layout_task: Option<Task<()>>,
    pub(super) path: Option<PathBuf>,
    pub(super) title: String,
    pub(super) editor: Entity<EditorState>,
    pub(super) diagram: Entity<Diagram>,
    pub(super) saved_text: std::sync::Arc<str>,
    pub(super) last_text: std::sync::Arc<str>,
    pub(super) history: crate::history::UndoHistory,
    pub(super) dirty: bool,
    pub(super) autosave: Option<Task<()>>,
    /// conteúdo do disco já avisado como conflito (evita repetir o aviso a cada leitura)
    pub(super) watch_warned: Option<std::sync::Arc<str>>,
    /// conteúdo do disco sobre o qual o primeiro Salvar avisou; repetir Salvar sobrescreve
    pub(super) save_armed: Option<std::sync::Arc<str>>,
    pub(super) diags: Vec<dbml_analysis::Diagnostic>,
    /// realce do bloco da tabela selecionada no editor
    pub(super) table_hl: RangeDecorationCollection,
    /// (tabela, texto) para os quais `table_hl` foi calculado; evita reparsear a cada frame
    pub(super) hl_key: (Option<String>, std::sync::Arc<str>),
}

impl Doc {
    pub(super) fn counts(&self) -> (usize, usize) {
        let n = |s| self.diags.iter().filter(|d| d.severity == s).count();
        (n(Severity::Error), n(Severity::Warning))
    }
}

/// Campo em edição no inspector (um por vez, como no Figma).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum EditTarget {
    Table(String),
    TableNote(String),
    ColName(String, String),
    ColType(String, String),
    ColDefault(String, String),
    ColCheck(String, String),
    ColNote(String, String),
    IndexName(String, usize),
    Enum(String),
    EnumVal(String, String),
    NewEnumVal(String),
    NewJunction(String, String),
    /// Chave da propriedade customizada.
    PropKey(PropOwner, String),
    /// Chave e valor atual da propriedade customizada.
    PropValue(PropOwner, String, String),
    /// Tabela, linha, coluna e literal atual da célula de `Records`.
    RecordCell(String, usize, usize, String),
}

/// Dono de uma propriedade customizada.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum PropOwner {
    Table(String),
    Column(String, String),
    Group(String),
}

impl PropOwner {
    pub(super) fn target(&self) -> dbml_edit::PropertyTarget<'_> {
        match self {
            Self::Table(table) => dbml_edit::PropertyTarget::Table(table),
            Self::Column(table, column) => dbml_edit::PropertyTarget::Column { table, column },
            Self::Group(group) => dbml_edit::PropertyTarget::Group(group),
        }
    }
}

/// Visão do espaço de trabalho: só canvas, canvas + editor, ou só editor.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum View {
    Diagram,
    Split,
    Code,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Pane {
    Files,
    Schema,
    Problems,
    Connections,
}

pub(super) const STANDARD_TYPES: &[(&str, &str)] = &[
    ("int", "inteiro de 4 bytes"),
    ("bigint", "inteiro de 8 bytes"),
    ("smallint", "inteiro de 2 bytes"),
    ("serial", "autoincremento"),
    ("varchar(255)", "texto de tamanho variável"),
    ("text", "texto longo"),
    ("boolean", "booleano"),
    ("uuid", "identificador único"),
    ("timestamp", "data e hora"),
    ("timestamptz", "data/hora com fuso"),
    ("date", "data"),
    ("time", "hora"),
    ("decimal(10,2)", "decimal exato"),
    ("float", "ponto flutuante"),
    ("double", "precisão dupla"),
    ("json", "JSON"),
    ("jsonb", "JSON binário"),
    ("bytea", "binário"),
];

pub(super) fn extract_enums_from_dbml(text: &str) -> Vec<String> {
    let mut enums = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Enum ") {
            let name = rest
                .split(|c: char| c.is_whitespace() || c == '{')
                .next()
                .unwrap_or("")
                .trim();
            if !name.is_empty() && !enums.contains(&name.to_string()) {
                enums.push(name.to_string());
            }
        }
    }
    enums
}

/// Aplica claro/escuro ao `gpui-component` e a identidade do app (fonte, acento, raios).
#[expect(
    dead_code,
    reason = "Non-scaled theme helper retained for API completeness"
)]
pub fn apply_theme(mode: Mode, cx: &mut App) {
    apply_theme_scaled(mode, false, 1.0, cx);
}

/// Aplica tema considerando a escala de UI configurada.
pub fn apply_theme_scaled(mode: Mode, translucent: bool, scale: f32, cx: &mut App) {
    let scale = scale * crate::glass::UI_BASE;
    Theme::change(
        match mode {
            Mode::Dark => ThemeMode::Dark,
            Mode::Light => ThemeMode::Light,
        },
        None,
        cx,
    );
    let g = Glass::of_scaled(mode, false, scale / crate::glass::UI_BASE);
    Theme::update(cx, |t| {
        t.motion.duration_fast = motion::FAST;
        t.motion.duration_normal = motion::BASE;
        t.motion.duration_slow = motion::SLOW;
        t.motion.easing_enter = motion::easing();
        t.motion.easing_exit = motion::easing();
        t.motion.easing_move = motion::easing();
        // o Root do gpui-component pinta este fundo atrás de tudo: opaco, ele esconde a translucidez da janela
        if translucent {
            t.tokens.background = gpui_kit::transparent_black().into();
        }
        t.font_family = FONT.into();
        t.mono_font_family = crate::glass::FONT_MONO.into();
        t.font_size = px((13. * scale).round());
        t.radius = px((8. * scale).round());
        t.radius_lg = px((12. * scale).round());
        // popovers, menus e tooltips: camada elevada com sombra (como no Zed)
        t.shadow = true;
        // acento em todo lugar que o componente usa "primário" (o botão tem campos próprios)
        let (hover, active) = (g.accent.opacity(0.88), g.accent.opacity(0.76));
        t.colors.primary = g.accent;
        t.colors.primary_hover = hover;
        t.colors.primary_active = active;
        t.colors.primary_foreground = gpui_kit::white();
        t.colors.button_primary = g.accent;
        t.colors.button_primary_hover = hover;
        t.colors.button_primary_active = active;
        t.colors.button_primary_foreground = gpui_kit::white();
        t.colors.ring = g.accent;
        // `opacity` só multiplica o alfa (island é translúcido); menus precisam de fundo sólido
        t.colors.popover = g.modal.alpha(1.);
        t.colors.overlay = g.scrim;
        t.colors.popover_foreground = g.text;
        t.colors.border = g.edge;
        // linha selecionada/hover de listas e menus (paleta, menus suspensos)
        t.colors.accent = g.active;
        t.colors.accent_foreground = g.text;
    });
}

macro_rules! forward_actions {
    ($cx:ident, $win:ident, $shell:ident; $($a:ident => $m:ident),* $(,)?) => {
        $({
            let shell = $shell.clone();
            $cx.on_action(move |a: &$a, cx| {
                let run = {
                    let (shell, a) = (shell.clone(), a.clone());
                    move |cx: &mut App| {
                        $win.update(cx, |_, window, cx| shell.update(cx, |s, cx| s.$m(&a, window, cx)))
                    }
                };
                // Despachada de dentro da janela (clique, tecla com o foco fora do `#shell`), ela
                // está emprestada e `update` falha sem rodar nada: repete quando o despacho acabar.
                if run(cx).is_err() {
                    cx.defer(move |cx| {
                        run(cx).ok();
                    });
                }
            });
        })*
    };
}

#[expect(
    clippy::too_many_lines,
    reason = "Flat global action dispatch table combining all shell actions."
)]
pub fn register_global_actions(win: AnyWindowHandle, shell: &Entity<Shell>, cx: &mut App) {
    forward_actions!(cx, win, shell;
        NewFile => new_file,
        OpenFile => open_file,
        OpenFolder => open_folder,
        SaveFile => save_file,
        Undo => undo,
        Redo => redo,
        CloseTab => close_tab,
        NextTab => next_tab,
        PrevTab => prev_tab,
        ShowFiles => show_files,
        ShowSchema => show_schema,
        ShowProblems => show_problems,
        ShowConnections => show_connections,
        ConnectToSaved => open_connect_to_saved,
        SaveCurrentConnection => save_current_connection,
        ReimportFromSaved => reimport_from_saved,
        CompareDriftWithSaved => compare_drift_with_saved,
        NewConnectionGroup => start_new_connection_group,
        FocusConnectionsSearch => focus_connections_search,
        Quit => quit,
        FormatDocument => format_document,
        ExportSqlPostgres => export_sql_postgres,
        ExportSqlMysql => export_sql_mysql,
        ExportSqlSqlite => export_sql_sqlite,
        ExportSqlSqlServer => export_sql_sqlserver,
        ExportSqlOracle => export_sql_oracle,
        ExportMermaid => export_mermaid,
        ExportDocsHtml => export_docs_html,
        ExportDocsMarkdown => export_docs_markdown,
        ExportPng => export_png,
        ExportJpeg => export_jpeg,
        ExportSvg => export_svg,
        ImportSqlDdl => import_sql_ddl,
        ConnectDatabase => connect_database,
        TogglePasswordVisibility => toggle_password_visibility,
        AddPresetUuidPk => add_preset_uuid_pk,
        AddPresetBigIntPk => add_preset_bigint_pk,
        AddPresetTimestamps => add_preset_timestamps,
        AddPresetSoftDelete => add_preset_soft_delete,
        MoveLineUp => move_line_up,
        MoveLineDown => move_line_down,
        OpenPalette => open_palette,
        QuickSearch => open_quick_search,
        ToggleFocusMode => toggle_focus_mode,
        CycleFocusDepth => cycle_focus_depth,
        ToggleDiffMode => toggle_diff_mode,
        NextDiffChange => next_diff_change,
        PrevDiffChange => prev_diff_change,
        CompareDatabase => compare_database,
        GenerateMigration => generate_migration,
        CopyMigration => copy_migration,
        SaveMigration => save_migration,
        BringDiffChange => bring_diff_change,
        BringAllDiffChanges => bring_all_diff_changes,
        ShowShortcuts => show_shortcuts,
        ShowTour => show_tour,
        ShowWhatsNew => show_whats_new,
        OpenSample => open_sample,
        ReportIssue => report_issue,
        ToggleTheme => toggle_theme,
        ThemeLight => theme_light,
        ThemeDark => theme_dark,
        LangPortuguese => lang_portuguese,
        LangEnglish => lang_english,
        ToggleEditor => toggle_editor,
        ShowDiagramView => show_diagram_view,
        ShowSplitView => show_split_view,
        ShowCodeView => show_code_view,
        FilterExplorer => filter_explorer,
        ToggleSidebar => toggle_sidebar,
        ToggleInspector => toggle_inspector,
        ToggleAgentPanel => toggle_agent_panel,
        AuthenticateAcpAgent => authenticate_acp_agent,
        StopAcpAgent => stop_acp_agent,
        ToggleLegend => toggle_legend,
        ToggleMinimap => toggle_minimap,
        ToggleLineage => toggle_lineage,
        ToggleSqlRecords => toggle_sql_records,
        FitView => fit,
        Relayout => relayout,
        ZoomIn => zoom_in,
        ZoomOut => zoom_out,
        ResetZoom => reset_zoom,
        ToolSelect => tool_select,
        ToolHand => tool_hand,
        Deselect => deselect,
        ToggleEdgeStraight => toggle_edge_straight,
        ResetEdgeCurve => reset_edge_curve,
        GroupSelection => group_selection,
        NewTable => new_table,
        NewEnum => new_enum,
        DuplicateTable => duplicate_tables,
        CopyTables => copy_tables,
        CutTables => cut_tables,
        PasteTables => paste_tables,
        SelectAllTables => select_all_tables,
        ArrangeTables => arrange_tables,
        MoveRail => move_rail,
        MoveTools => move_tools,
        ToggleRailButton => toggle_rail_button,
        ToggleToolsCollapsed => toggle_tools_collapsed,
        ResetBarsLayout => reset_bars_layout,
        CycleDetail => cycle_detail,
        CycleAllDetail => cycle_all_detail,
        ToggleGridSnap => toggle_grid_snap,
        ToggleGroupCollapse => toggle_group_collapse,
        CollapseAllGroups => collapse_all_groups,
        ExpandAllGroups => expand_all_groups,
        OpenContextMenu => open_context_menu,
        RevealInDbml => reveal_in_dbml,
        EditTableNote => edit_table_note,
        DeleteSelection => delete_selection,
        RenameSelected => rename_selected,
        ResetPanels => reset_panels,
        UngroupSelection => ungroup_selection,
        ZoomInUi => zoom_in_ui,
        ZoomOutUi => zoom_out_ui,
        ResetUiZoom => reset_ui_zoom,
        ToggleAutoCollapseInspector => toggle_auto_collapse_inspector,
        CheckForUpdates => check_for_updates,
        RestartToUpdate => restart_to_update,
        InstallReadyUpdate => install_ready_update,
        ToggleAutoUpdate => toggle_auto_update,
        CollabHostP2pRoom => collab_host_p2p_room,
        CollabToggleP2p => collab_toggle_p2p,
        CollabForceRelay => collab_force_relay,
        CollabInviteDirect => collab_invite_direct,
        CollabAcceptAnswer => collab_accept_answer,
        CollabJoinRoom => collab_join_room,
    );
}

#[derive(Clone, Copy)]
pub(super) enum ResizeEdge {
    Sidebar,
    Editor,
    Inspector,
}

#[derive(Clone)]
pub(super) struct ResizeDrag;
impl Render for ResizeDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl Shell {
    /// `start`: arquivo, pasta ou nada (abre o exemplo).
    #[expect(
        clippy::too_many_lines,
        reason = "Shell constructor initializing all panel states and background tasks."
    )]
    pub fn new(
        start: Option<PathBuf>,
        mode: Mode,
        translucent: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let prefs = crate::settings::load();
        let auto_update = prefs.auto_update;
        let mut this = Self {
            project: None,
            files: Vec::new(),
            docs: Vec::new(),
            active: 0,
            untitled: 0,
            pane: Pane::Schema,
            sidebar_open: crate::harness::var("DBM_SIDEBAR").is_some() || prefs.sidebar_open,
            editor_open: crate::harness::var("DBM_EDITOR").is_some(),
            code_only: false,
            inspector_open: crate::harness::var("DBM_INSPECTOR").is_some() || prefs.inspector_open,
            mode,
            translucent,
            lang_pref: prefs.lang,
            widths: (prefs.sidebar_w, prefs.editor_w, prefs.inspector_w),
            col_type_w: prefs.col_type_w,
            bars: prefs.bars_layout(),
            last_summary: None,
            editing: None,
            palette: cx.new(|cx| CommandState::new(window, cx)),
            quick_search: cx.new(|cx| CommandState::new(window, cx)),
            focus: cx.focus_handle(),
            subs: Vec::new(),
            connect_dialog: None,
            dragging_window: false,
            ui_scale: prefs.ui_scale,
            inspector_auto_hide: prefs.inspector_auto_hide,
            export_sql_records: prefs.export_sql_records,
            restoring_session: false,
            suppress_history: false,
            import_dialect: sql_import::SqlDialect::Postgres,
            git_branch: (None, None),
            recent: crate::session::load()
                .recent
                .into_iter()
                .filter(|r| r.path.is_file())
                .collect(),
            filter: None,
            open_col: None,
            collapsed: std::collections::HashSet::new(),
            last_canvas: None,
            canvas_epoch: 0,
            popover_epoch: 0,
            disk_watcher: None,
            handoff_poll: None,
            recovery_task: None,
            recovery_active: false,
            loading: 0,
            loose_files: (PathBuf::new(), Vec::new()),
            preselect: crate::harness::var("DBM_SELECT"),
            onboarding_done: prefs.onboarding_done,
            sample_shown: prefs.sample_shown,
            last_seen_version: prefs.last_seen_version,
            tour_step: None,
            tour_bounds: guide_ui::TourBoundsMap::default(),
            auto_update,
            updates: crate::auto_update::Controller::start(auto_update),
            update_observer: None,
            update_dismiss: None,
            agent_open: false,
            acp_menu_open: false,
            acp_sessions_open: false,
            acp_config_open: false,
            acp_command: prefs.acp_command,
            acp_args: prefs.acp_args,
            acp_label: prefs.acp_label,
            acp_bridge: crate::acp_bridge::AcpBridge::default(),
            acp_prompt_input: None,
            acp_cmd_input: None,
            acp_args_input: None,
            fk_pick: None,
            acp_open_picker: None,
            acp_picker_search: None,
            acp_agent_search: None,
            acp_show_all_agents: false,
            acp_agents_refreshing: false,
            acp_poll_task: None,
            acp_scroll: ScrollHandle::new(),
            collab_popover_open: false,
            collab_host_mode: crate::collab_bridge::CollabHostMode::LocalLan,
            collab_display_name: prefs.collab_display_name,
            collab_relay_url: prefs.collab_relay_url,
            collab_relay_secret: prefs.collab_relay_secret,
            collab_bridge: crate::collab_bridge::CollabBridge::new(),
            collab_peers: Vec::new(),
            collab_host_disconnected: false,
            collab_name_input: None,
            collab_join_input: None,
            collab_relay_input: None,
            collab_secret_input: None,
            collab_p2p: super::collab_p2p::CollabP2pState::from_prefs(
                prefs.collab_p2p_allow_as_guest,
                prefs.collab_p2p_stun_servers,
            ),
            collab_style: collab::SidecarLayoutSnapshot::default(),
            collab_poll_task: None,
            collab_doc_id: None,
            collab_reconnecting: None,
            connections: panels::ConnectionsUiState::new(window, cx),
        };
        this.connections.poll_task = Some(this.spawn_connections_poll(window, cx));
        this.update_observer = Some(this.spawn_update_observer(window, cx));
        this.disk_watcher = Some(Self::spawn_disk_watcher(window, cx));
        this.handoff_poll = Some(Self::spawn_handoff_poll(window, cx));
        // DBM_PANE: painel inicial (usado pelo harness de screenshot)
        this.pane = match crate::harness::var("DBM_PANE").as_deref() {
            Some("files") => Pane::Files,
            Some("problems") => Pane::Problems,
            _ => Pane::Schema,
        };
        match start {
            Some(p) if p.is_dir() => this.set_project(p, window, cx),
            Some(p) => this.open_path(p, window, cx),
            None => this.restore_session(window, cx),
        }
        this.adopt_recovery(window, cx);
        let entity = cx.entity().downgrade();
        window.defer(cx, move |window, cx| {
            let _ = entity.update(cx, |this, cx| {
                this.maybe_start_guide(window, cx);
                Self::announce_update(window, cx);
            });
        });
        this
    }
}
