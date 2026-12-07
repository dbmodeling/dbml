//! Janela principal. Um *projeto* é uma pasta com um ou mais arquivos `.dbml`
//! (ou um arquivo avulso); cada arquivo aberto vira uma aba com editor e canvas.
//! Layout: barra de título com abas · barra de atividades · painel lateral
//! (Arquivos / Esquema / Problemas) · editor · canvas · inspector · barra de status.
//! Todas as ações passam por `actions::catalog`.

mod acp_markdown;
mod agent_panel;
mod connect_dialog;
mod dialog_chrome;
mod documents;
mod editing;
mod export;
pub(crate) mod guide_ui;
mod import_dialog;
mod overlays;
mod panels;
mod persistence;
mod updates;
mod view_actions;

use crate::actions::{self, *};
use crate::canvas::{Diagram, DiagramEvent, Tool};
use crate::glass::*;
use crate::motion;
use dbml_analysis::Severity;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::input::{
    Editor, EditorState, Escape, Input, InputEvent, InputState, RangeDecoration,
    RangeDecorationCollection, RangeDecorationStyle,
};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::resizable::{HandleEdge, resize_handle};
use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, InteractiveElementExt as _, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::{Path, PathBuf};

use dialog_chrome::*;
use documents::{file_title, git_branch};
use persistence::file_in_use;

/// Máximo de tabelas (e de colunas) listadas na paleta por busca.
const PALETTE_HITS: usize = 30;
const NEW_TABLE_NAME: &str = "new_table";

/// Um arquivo aberto (aba).
pub struct Doc {
    /// identifica a cópia de recuperação (`recovery`) desta aba
    id: u64,
    /// sublinhados de diagnóstico lidos pelo highlighter do editor
    marks: crate::ide::DiagMarks,
    /// geração do texto analisado; resultados de análise de gerações antigas são descartados
    parse_gen: u64,
    /// análise (analyze + lint) com debounce, em segundo plano
    parse_task: Option<Task<()>>,
    /// posições já gravadas (ou lidas) no sidecar de layout
    layout_saved: std::collections::HashMap<String, (f32, f32)>,
    /// gravação do sidecar com debounce
    layout_task: Option<Task<()>>,
    path: Option<PathBuf>,
    title: String,
    editor: Entity<EditorState>,
    diagram: Entity<Diagram>,
    saved_text: std::sync::Arc<str>,
    last_text: std::sync::Arc<str>,
    history: crate::history::UndoHistory,
    dirty: bool,
    autosave: Option<Task<()>>,
    /// conteúdo do disco já avisado como conflito (evita repetir o aviso a cada leitura)
    watch_warned: Option<std::sync::Arc<str>>,
    /// conteúdo do disco sobre o qual o primeiro Salvar avisou; repetir Salvar sobrescreve
    save_armed: Option<std::sync::Arc<str>>,
    diags: Vec<dbml_analysis::Diagnostic>,
    /// realce do bloco da tabela selecionada no editor
    table_hl: RangeDecorationCollection,
    /// (tabela, texto) para os quais `table_hl` foi calculado; evita reparsear a cada frame
    hl_key: (Option<String>, std::sync::Arc<str>),
}

impl Doc {
    fn counts(&self) -> (usize, usize) {
        let n = |s| self.diags.iter().filter(|d| d.severity == s).count();
        (n(Severity::Error), n(Severity::Warning))
    }
}

/// Campo em edição no inspector (um por vez, como no Figma).
#[derive(Clone, PartialEq, Eq, Debug)]
enum EditTarget {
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
}

/// Visão do espaço de trabalho: só canvas, canvas + editor, ou só editor.
#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Diagram,
    Split,
    Code,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pane {
    Files,
    Schema,
    Problems,
}

const STANDARD_TYPES: &[(&str, &str)] = &[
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

fn extract_enums_from_dbml(text: &str) -> Vec<String> {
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

pub struct Shell {
    /// Pasta do projeto; `None` = arquivos avulsos.
    project: Option<PathBuf>,
    /// `.dbml` encontrados na pasta do projeto.
    files: Vec<PathBuf>,
    docs: Vec<Doc>,
    active: usize,
    untitled: usize,
    pane: Pane,
    sidebar_open: bool,
    editor_open: bool,
    /// com `editor_open`: editor ocupa tudo, sem canvas nem inspector
    code_only: bool,
    inspector_open: bool,
    mode: Mode,
    /// chrome translúcido (há blur no fundo da janela)
    translucent: bool,
    lang_pref: Option<crate::i18n::Lang>,
    /// larguras dos painéis (sidebar, editor, inspector; salvas em preferências)
    widths: (f32, f32, f32),
    /// largura da coluna de tipos de dados no inspector
    col_type_w: f32,
    editing: Option<(EditTarget, Entity<InputState>, Subscription)>,
    last_summary: Option<crate::canvas::Summary>,
    palette: Entity<CommandState>,
    quick_search: Entity<CommandState>,
    focus: FocusHandle,
    subs: Vec<Subscription>,
    /// modal "Conectar ao banco" aberto (referências fracas), para a paleta e o atalho da senha
    connect_dialog: Option<connect_dialog::ConnectHandles>,
    dragging_window: bool,
    ui_scale: f32,
    inspector_auto_hide: bool,
    restoring_session: bool,
    suppress_history: bool,
    import_dialect: sql_import::SqlDialect,
    /// (caminho de origem, branch git) — recalculado só quando o arquivo ativo/pasta muda
    git_branch: (Option<PathBuf>, Option<String>),
    /// `.dbml` abertos/salvos recentemente, mais recente primeiro (tela inicial)
    recent: Vec<crate::session::RecentFile>,
    /// filtro do explorador (aberto = `Some`)
    filter: Option<(Entity<InputState>, Subscription)>,
    /// coluna expandida no acordeão do inspector: `(tabela, Option<coluna>)`
    open_col: Option<(String, Option<String>)>,
    /// seções/grupos recolhidos manualmente no painel Esquema
    collapsed: std::collections::HashSet<String>,
    last_canvas: Option<EntityId>,
    canvas_epoch: u64,
    popover_epoch: u64,
    /// tarefa que confere periodicamente se os arquivos abertos mudaram no disco
    disk_watcher: Option<Task<()>>,
    /// consulta a caixa de entrada de `handoff` (segunda instância, "Abrir com" do macOS)
    handoff_poll: Option<Task<()>>,
    /// gravação (com debounce) das cópias de recuperação das abas não salvas
    recovery_task: Option<Task<()>>,
    /// há cópias de recuperação no disco (ou pendentes de gravação)
    recovery_active: bool,
    /// leituras de arquivo/pasta em andamento em segundo plano (mostra "Abrindo…" na barra)
    loading: usize,
    /// `.dbml` de uma pasta fora do projeto (arquivo avulso), varridos em segundo plano
    loose_files: (PathBuf, Vec<PathBuf>),
    /// tabela a selecionar quando o primeiro documento abrir (harness de screenshot)
    preselect: Option<String>,
    /// tour guiado já concluído ou pulado pelo usuário
    onboarding_done: bool,
    /// última versão vista no modal de novidades
    last_seen_version: Option<String>,
    /// passo ativo do tour guiado (`Some(idx)` quando aberto)
    tour_step: Option<usize>,
    /// bounds reais medidos pelo layout do GPUI para cada alvo do tour
    tour_bounds: guide_ui::TourBoundsMap,
    /// atualização automática (preferência `auto_update`)
    auto_update: bool,
    /// controlador do auto-update (thread própria; a UI só lê o estado e pede checagens)
    updates: crate::auto_update::Controller,
    /// espera mudanças de estado do updater (canal `watch`, sem polling)
    update_observer: Option<Task<()>>,
    /// some com "Atualizado" depois de 4 s
    update_dismiss: Option<Task<()>>,
    /// painel lateral do agente ACP aberto
    agent_open: bool,
    /// menu dropdown `+` de External Agents aberto
    acp_menu_open: bool,
    /// drawer de sessões salvas aberto
    acp_sessions_open: bool,
    /// seção de configuração manual (`+ Add More Agents`) expandida
    acp_config_open: bool,
    /// comando/args/label do agente ACP (persistidos em `settings.txt`)
    acp_command: String,
    acp_args: String,
    acp_label: String,
    /// estado e canais do cliente ACP
    acp_bridge: crate::acp_bridge::AcpBridge,
    acp_prompt_input: Option<Entity<InputState>>,
    acp_cmd_input: Option<Entity<InputState>>,
    acp_args_input: Option<Entity<InputState>>,
    /// seletor pesquisável aberto no composer ACP (`"__mode__"` ou `config_option.id`)
    acp_open_picker: Option<String>,
    acp_picker_search: Option<Entity<InputState>>,
    acp_poll_task: Option<Task<()>>,
}

impl Focusable for Shell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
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

impl Shell {
    /// `start`: arquivo, pasta ou nada (abre o exemplo).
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
            acp_open_picker: None,
            acp_picker_search: None,
            acp_poll_task: None,
        };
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

    fn doc(&self) -> Option<&Doc> {
        self.docs.get(self.active)
    }

    fn with_diagram(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Diagram)) {
        if let Some(doc) = self.docs.get(self.active) {
            doc.diagram.update(cx, |d, cx| {
                f(d);
                cx.notify();
            });
        }
    }
}

macro_rules! forward_actions {
    ($cx:ident, $win:ident, $shell:ident; $($a:ident => $m:ident),* $(,)?) => {
        $({
            let shell = $shell.clone();
            $cx.on_action(move |a: &$a, cx| {
                let shell = shell.clone();
                $win.update(cx, |_, window, cx| shell.update(cx, |s, cx| s.$m(a, window, cx))).ok();
            });
        })*
    };
}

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
        ShowShortcuts => show_shortcuts,
        ShowTour => show_tour,
        ShowWhatsNew => show_whats_new,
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
        ToggleLegend => toggle_legend,
        ToggleMinimap => toggle_minimap,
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
        DuplicateTable => duplicate_table,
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
        ToggleAutoUpdate => toggle_auto_update,
    );
}

#[derive(Clone, Copy)]
enum ResizeEdge {
    Sidebar,
    Editor,
    Inspector,
}

#[derive(Clone)]
struct ResizeDrag;
impl Render for ResizeDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut g = Glass::of_scaled(self.mode, self.translucent, self.ui_scale);
        g.editor_open = self.editor_open;
        // responsivo: painéis colapsam apenas em larguras extremamente reduzidas
        let width = f32::from(window.viewport_size().width);
        let has_selection = self.doc().is_some_and(|d| {
            let diag = d.diagram.read(cx);
            diag.selected().is_some()
                || !diag.selection().is_empty()
                || diag.selected_enum().is_some()
                || diag.selected_ref().is_some()
        });
        let show_sidebar = self.sidebar_open && !self.editor_open && width >= 500.;
        let show_editor = self.editor_open && width >= 500.;
        let show_inspector = self.inspector_open
            && (!self.inspector_auto_hide || has_selection)
            && !self.docs.is_empty()
            && width >= 600.;
        // "Code": só o editor; canvas e inspector nem são montados
        let code_view = self.view() == View::Code && show_editor;
        let show_inspector = show_inspector && !code_view;
        let panel_duration = if cx.has_active_drag() {
            std::time::Duration::ZERO
        } else {
            motion::SLOW
        };
        let sidebar_progress = motion::value(
            "sidebar-motion",
            f32::from(show_sidebar),
            panel_duration,
            window,
            cx,
        );
        let editor_progress = motion::value(
            "editor-motion",
            f32::from(show_editor),
            panel_duration,
            window,
            cx,
        );
        let inspector_progress = motion::value(
            "inspector-motion",
            f32::from(show_inspector),
            panel_duration,
            window,
            cx,
        );
        let code_progress = motion::value(
            "code-view-motion",
            f32::from(code_view),
            panel_duration,
            window,
            cx,
        );
        let editor_width =
            self.widths.1 + ((width - f32::from(RAIL_W)).max(0.) - self.widths.1) * code_progress;
        self.sync_table_highlight(cx);
        let titlebar = self.titlebar(
            &g,
            window.is_maximized(),
            width < 1000.,
            (show_inspector, has_selection),
            cx,
        );
        let rail = self.rail(&g, cx);
        // o canvas primeiro: ele aplica o ajuste à tela que a barra de status exibe
        let canvas = self.doc().map(|d| d.diagram.clone()).inspect(|e| {
            e.update(cx, |d, cx| {
                if d.glass.map(|x| (x.mode, x.translucent, x.editor_open))
                    != Some((g.mode, g.translucent, g.editor_open))
                {
                    d.glass = Some(g);
                    cx.notify();
                }
            });
        });
        let canvas_id = canvas.as_ref().map(Entity::entity_id);
        if self.last_canvas != canvas_id {
            self.last_canvas = canvas_id;
            self.canvas_epoch = self.canvas_epoch.wrapping_add(1);
        }
        let sidebar = self.sidebar(&g, window, cx);
        let inspector = self.inspector(&g, window, cx);
        let agent_panel = if self.agent_open {
            Some(self.render_agent_panel(&g, window, cx))
        } else {
            None
        };
        let editor = self.editor_panel(&g, cx);
        let origin = self
            .doc()
            .and_then(|d| d.path.clone())
            .or_else(|| self.project.clone());
        if self.git_branch.0 != origin {
            let branch = origin.as_deref().and_then(git_branch);
            self.git_branch = (origin, branch);
        }
        let statusbar = self.statusbar(&g, width < 1000., cx);
        let handle = |id: &'static str, edge: HandleEdge, target: ResizeEdge| {
            resize_handle(id, Axis::Horizontal)
                .inside(edge)
                .on_drag(target, |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.new(|_| ResizeDrag)
                })
        };
        let work = div()
            .id("work")
            .size_full()
            .flex()
            .on_drag_move(
                cx.listener(move |this, e: &DragMoveEvent<ResizeEdge>, _, cx| {
                    let x = f32::from(e.event.position.x);
                    let left = f32::from(e.bounds.left());
                    let right = f32::from(e.bounds.right());
                    match *e.drag(cx) {
                        ResizeEdge::Sidebar => {
                            let w = (x - left).clamp(180., 440.);
                            if (this.widths.0 - w).abs() >= 0.5 {
                                this.widths.0 = w;
                                this.save_prefs();
                                cx.notify();
                            }
                        }
                        ResizeEdge::Editor => {
                            let start = left + if show_sidebar { this.widths.0 } else { 0. };
                            let w = (x - start).clamp(280., 900.);
                            if (this.widths.1 - w).abs() >= 0.5 {
                                this.widths.1 = w;
                                this.save_prefs();
                                cx.notify();
                            }
                        }
                        ResizeEdge::Inspector => {
                            let w = (right - x).clamp(240., 800.);
                            if (this.widths.2 - w).abs() >= 0.5 {
                                this.widths.2 = w;
                                this.save_prefs();
                                cx.notify();
                            }
                        }
                    }
                }),
            )
            .when(sidebar_progress > 0., |d| {
                d.child(
                    div()
                        .relative()
                        .flex_none()
                        .w(px(self.widths.0 * sidebar_progress))
                        .h_full()
                        .overflow_hidden()
                        .opacity(sidebar_progress)
                        .child(div().w(px(self.widths.0)).h_full().child(sidebar))
                        .child(guide_ui::track_tour_anchor(
                            crate::guide::TourTarget::Sidebar,
                            self.tour_bounds.clone(),
                        ))
                        .child(handle(
                            "resize-sidebar",
                            HandleEdge::Trailing,
                            ResizeEdge::Sidebar,
                        )),
                )
            })
            .when(editor_progress > 0., |d| {
                d.child(
                    div()
                        .relative()
                        .flex_none()
                        .w(px(editor_width * editor_progress))
                        .h_full()
                        .overflow_hidden()
                        .opacity(editor_progress)
                        .child(div().w(px(editor_width)).h_full().child(editor))
                        .when(!code_view, |d| {
                            d.child(handle(
                                "resize-editor",
                                HandleEdge::Trailing,
                                ResizeEdge::Editor,
                            ))
                        }),
                )
            })
            .when(code_progress < 1. || !code_view, |d| {
                d.child(match canvas {
                    Some(canvas) => div()
                        .id("canvas")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .bg(g.surface)
                        .child(canvas)
                        .with_animation(
                            ("canvas-file", self.canvas_epoch),
                            motion::animation(motion::BASE),
                            Styled::opacity,
                        )
                        .into_any_element(),
                    None => div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(self.empty_state(&g, cx))
                        .into_any_element(),
                })
            })
            .when(inspector_progress > 0., |d| {
                d.child(
                    div()
                        .relative()
                        .flex_none()
                        .w(px(self.widths.2 * inspector_progress))
                        .h_full()
                        .overflow_hidden()
                        .opacity(inspector_progress)
                        .child(div().w(px(self.widths.2)).h_full().child(inspector))
                        .child(guide_ui::track_tour_anchor(
                            crate::guide::TourTarget::Inspector,
                            self.tour_bounds.clone(),
                        ))
                        .child(handle(
                            "resize-inspector",
                            HandleEdge::Leading,
                            ResizeEdge::Inspector,
                        )),
                )
            })
            .children(agent_panel)
            .into_any_element();
        div()
            .id("shell")
            .key_context(actions::CTX)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::new_file))
            .on_action(cx.listener(Self::open_file))
            .on_action(cx.listener(Self::open_folder))
            .on_action(cx.listener(Self::save_file))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::close_tab))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::prev_tab))
            .on_action(cx.listener(Self::show_files))
            .on_action(cx.listener(Self::show_schema))
            .on_action(cx.listener(Self::show_problems))
            .on_action(cx.listener(Self::quit))
            .on_action(cx.listener(Self::format_document))
            .on_action(cx.listener(Self::move_line_up))
            .on_action(cx.listener(Self::move_line_down))
            .on_action(cx.listener(Self::open_palette))
            .on_action(cx.listener(Self::open_quick_search))
            .on_action(cx.listener(Self::toggle_diff_mode))
            .on_action(cx.listener(Self::next_diff_change))
            .on_action(cx.listener(Self::prev_diff_change))
            .on_action(cx.listener(Self::toggle_focus_mode))
            .on_action(cx.listener(Self::cycle_focus_depth))
            .on_action(cx.listener(Self::import_sql_ddl))
            .on_action(cx.listener(Self::export_sql_postgres))
            .on_action(cx.listener(Self::export_sql_mysql))
            .on_action(cx.listener(Self::export_sql_sqlite))
            .on_action(cx.listener(Self::export_sql_sqlserver))
            .on_action(cx.listener(Self::export_sql_oracle))
            .on_action(cx.listener(Self::export_mermaid))
            .on_action(cx.listener(Self::export_docs_html))
            .on_action(cx.listener(Self::export_docs_markdown))
            .on_action(cx.listener(Self::export_png))
            .on_action(cx.listener(Self::export_jpeg))
            .on_action(cx.listener(Self::export_svg))
            .on_action(cx.listener(Self::connect_database))
            .on_action(cx.listener(Self::toggle_password_visibility))
            .on_action(cx.listener(Self::add_preset_uuid_pk))
            .on_action(cx.listener(Self::add_preset_bigint_pk))
            .on_action(cx.listener(Self::add_preset_timestamps))
            .on_action(cx.listener(Self::add_preset_soft_delete))
            .on_action(cx.listener(Self::show_shortcuts))
            .on_action(cx.listener(Self::show_tour))
            .on_action(cx.listener(Self::show_whats_new))
            .on_action(cx.listener(Self::toggle_theme))
            .on_action(cx.listener(Self::theme_light))
            .on_action(cx.listener(Self::theme_dark))
            .on_action(cx.listener(Self::lang_portuguese))
            .on_action(cx.listener(Self::lang_english))
            .on_action(cx.listener(Self::toggle_editor))
            .on_action(cx.listener(Self::show_diagram_view))
            .on_action(cx.listener(Self::show_split_view))
            .on_action(cx.listener(Self::show_code_view))
            .on_action(cx.listener(Self::filter_explorer))
            .on_action(cx.listener(Self::toggle_sidebar))
            .on_action(cx.listener(Self::toggle_inspector))
            .on_action(cx.listener(Self::toggle_agent_panel))
            .on_action(cx.listener(Self::toggle_legend))
            .on_action(cx.listener(Self::toggle_minimap))
            .on_action(cx.listener(Self::fit))
            .on_action(cx.listener(Self::relayout))
            .on_action(cx.listener(Self::zoom_in))
            .on_action(cx.listener(Self::zoom_out))
            .on_action(cx.listener(Self::reset_zoom))
            .on_action(cx.listener(Self::tool_select))
            .on_action(cx.listener(Self::tool_hand))
            .on_action(cx.listener(Self::deselect))
            .on_action(cx.listener(Self::toggle_edge_straight))
            .on_action(cx.listener(Self::reset_edge_curve))
            .on_action(cx.listener(Self::new_table))
            .on_action(cx.listener(Self::new_enum))
            .on_action(cx.listener(Self::duplicate_table))
            .on_action(cx.listener(Self::reveal_in_dbml))
            .on_action(cx.listener(Self::edit_table_note))
            .on_action(cx.listener(Self::delete_selection))
            .on_action(cx.listener(Self::rename_selected))
            .on_action(cx.listener(Self::reset_panels))
            .on_action(cx.listener(Self::group_selection))
            .on_action(cx.listener(Self::ungroup_selection))
            .on_action(cx.listener(Self::zoom_in_ui))
            .on_action(cx.listener(Self::zoom_out_ui))
            .on_action(cx.listener(Self::reset_ui_zoom))
            .on_action(cx.listener(Self::toggle_auto_collapse_inspector))
            .on_action(cx.listener(Self::check_for_updates))
            .on_action(cx.listener(Self::restart_to_update))
            .on_action(cx.listener(Self::toggle_auto_update))
            .size_full()
            .font_family(FONT)
            .text_color(g.text)
            .bg(g.chrome)
            .flex()
            .flex_col()
            .child(titlebar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(rail)
                    .child(div().flex_1().min_w_0().h_full().child(work)),
            )
            .child(statusbar)
            .children(self.render_tour_overlay(&g, window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::editing::patched;
    use super::{Shell, git_branch};

    #[test]
    fn export_write_errors_provide_a_recovery_action() {
        use std::io::{Error, ErrorKind};

        assert!(
            super::export::export_write_hint(&Error::from(ErrorKind::PermissionDenied))
                .contains("Escolha outra pasta")
        );
        #[cfg(windows)]
        assert!(
            super::export::export_write_hint(&Error::from_raw_os_error(1224))
                .contains("exporte com outro nome")
        );
    }

    #[test]
    fn svg_embeds_geist_faces_and_keeps_text_editable() {
        let svg = super::export::embed_svg_fonts("<svg><text>orders</text></svg>".into());
        assert!(svg.starts_with("<svg><style>"));
        assert!(svg.contains("font-family:'Geist Mono';font-weight:500"));
        assert_eq!(
            svg.matches("data:font/ttf;base64,").count(),
            crate::FONTS.len()
        );
        assert!(svg.ends_with("</style><text>orders</text></svg>"));
    }

    use std::ffi::OsStr;
    use std::path::PathBuf;

    #[test]
    fn new_table_name_is_valid_and_unique() {
        let name = dbml_edit::unique_table_name("", super::NEW_TABLE_NAME);
        let text = dbml_edit::add_table("", &name);
        assert_eq!(name, "new_table");
        assert!(dbml_analysis::analyze(&text).table(&name).is_some());
        assert_ne!(
            dbml_edit::unique_table_name(&text, super::NEW_TABLE_NAME),
            name
        );
    }

    #[test]
    fn git_branch_reads_head_walking_up() {
        let root = std::env::temp_dir().join(format!("dbm-git-{}", std::process::id()));
        let sub = root.join("a/b");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/feat/x\n").unwrap();
        assert_eq!(git_branch(&sub.join("x.dbml")).as_deref(), Some("feat/x"));
        std::fs::write(root.join(".git/HEAD"), "0123456789abcdef\n").unwrap();
        assert_eq!(git_branch(&sub).as_deref(), Some("0123456"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn patched_applies_note_and_move() {
        let t = "Table a {\n  x int\n  y int\n}\n";
        let n = patched(t, dbml_edit::set_table_note(t, "a", Some("hi"))).unwrap();
        assert!(n.contains("Note: 'hi'"));
        let m = patched(t, dbml_edit::move_column(t, "a", "y", -1)).unwrap();
        assert!(m.find("y int").unwrap() < m.find("x int").unwrap());
        // limites e tabela inexistente não alteram o texto
        assert_eq!(
            patched(t, dbml_edit::move_column(t, "a", "x", -1)).unwrap(),
            t
        );
        assert!(patched(t, dbml_edit::move_column(t, "zz", "x", 1)).is_none());
    }

    #[test]
    fn resolve_export_dir_prefers_project_then_home_then_userprofile() {
        let proj = PathBuf::from("/tmp/project");
        assert_eq!(
            Shell::resolve_export_dir(
                Some(&proj),
                Some(OsStr::new("/home/u")),
                Some(OsStr::new("C:\\Users\\u")),
            ),
            proj
        );
        assert_eq!(
            Shell::resolve_export_dir(
                None,
                Some(OsStr::new("/home/u")),
                Some(OsStr::new("C:\\Users\\u")),
            ),
            PathBuf::from("/home/u")
        );
        assert_eq!(
            Shell::resolve_export_dir(None, None, Some(OsStr::new("C:\\Users\\u"))),
            PathBuf::from("C:\\Users\\u")
        );
    }

    #[test]
    fn all_catalog_sql_export_actions_are_bound_in_shell_render() {
        let src = include_str!("mod.rs");
        for handler in [
            "Self::export_sql_postgres",
            "Self::export_sql_mysql",
            "Self::export_sql_sqlite",
            "Self::export_sql_sqlserver",
            "Self::export_sql_oracle",
            "Self::export_mermaid",
            "Self::export_docs_html",
            "Self::export_docs_markdown",
            "Self::open_quick_search",
            "Self::toggle_focus_mode",
            "Self::cycle_focus_depth",
            "Self::toggle_diff_mode",
            "Self::next_diff_change",
            "Self::prev_diff_change",
            "Self::toggle_minimap",
            "Self::export_png",
            "Self::export_jpeg",
            "Self::export_svg",
            "Self::connect_database",
            "Self::toggle_password_visibility",
            "Self::add_preset_uuid_pk",
            "Self::add_preset_bigint_pk",
            "Self::add_preset_timestamps",
            "Self::add_preset_soft_delete",
            "Self::show_code_view",
            "Self::filter_explorer",
            "Self::duplicate_table",
            "Self::reveal_in_dbml",
            "Self::theme_light",
            "Self::theme_dark",
        ] {
            assert!(
                src.contains(&format!(".on_action(cx.listener({handler}))")),
                "Missing Shell::render .on_action listener for {handler}"
            );
        }
        let count = |group: &str| {
            crate::actions::catalog()
                .into_iter()
                .filter(|e| e.group == group)
                .count()
        };
        assert_eq!(count(crate::actions::GROUP_EXPORT_CODE), 8); // 5 bancos + Mermaid + HTML/MD docs
        assert_eq!(count(crate::actions::GROUP_EXPORT_IMAGE), 3); // PNG, JPEG, SVG
    }

    #[test]
    fn connection_hint_classifies_tls_and_cloud_errors() {
        assert!(super::connect_dialog::is_tls_cert_error(
            "could not connect: error communicating with database: invalid peer certificate: UnknownIssuer"
        ));
        assert!(!super::connect_dialog::is_tls_cert_error(
            "connection refused (os error 111)"
        ));
        assert!(
            super::connect_dialog::connection_hint(
                "invalid peer certificate: UnknownIssuer",
                false
            )
            .contains("TLS para Exigir")
        );
        assert!(
            super::connect_dialog::connection_hint("network is unreachable (os error 101)", false)
                .contains("Confira o host, a porta")
        );
        assert!(
            super::connect_dialog::connection_hint(
                "password authentication failed for user",
                false
            )
            .contains("Confira o usuário e a senha")
        );
        assert!(
            super::connect_dialog::connection_hint("unable to open database file", true)
                .contains("SQLite")
        );
    }
}
