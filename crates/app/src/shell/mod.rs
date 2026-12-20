//! Janela principal. Um *projeto* é uma pasta com um ou mais arquivos `.dbml`
//! (ou um arquivo avulso); cada arquivo aberto vira uma aba com editor e canvas.
//! Layout: barra de título com abas · barra de atividades · painel lateral
//! (Arquivos / Esquema / Problemas) · editor · canvas · inspector · barra de status.
//! Todas as ações passam por `actions::catalog`.

mod acp_markdown;
mod agent_panel;
mod bars_actions;
mod basic_edit;
#[cfg(test)]
mod basic_edit_tests;
mod collab_p2p;
mod collab_panel;
mod connect_dialog;
mod dialog_chrome;
mod documents;
pub(crate) mod edit_lock;
mod editing;
mod editing_ops;
mod export;
pub(crate) mod guide_ui;
mod import_dialog;
mod migration;
mod overlays;
mod panels;
mod persistence;
mod tabs;
mod types;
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
use persistence::file_in_use;
use tabs::{file_title, git_branch};
pub use types::{Doc, apply_theme_scaled, register_global_actions};
use types::{
    EditTarget, Pane, PropOwner, ResizeDrag, ResizeEdge, STANDARD_TYPES, View,
    extract_enums_from_dbml,
};

/// Máximo de tabelas (e de colunas) listadas na paleta por busca.
const PALETTE_HITS: usize = 30;
const NEW_TABLE_NAME: &str = "new_table";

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
    /// Export SQL inclui `INSERT` dos `Records` (opção do menu de export).
    export_sql_records: bool,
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
    /// primeira abertura do app já avaliada para o `sample.dbml`
    sample_shown: bool,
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
    /// seletor de destino da FK aberto no inspetor (#239): `(tabela, coluna, candidatas)`
    fk_pick: Option<(String, String, Vec<String>)>,
    /// seletor pesquisável aberto no composer ACP (`"__mode__"` ou `config_option.id`)
    acp_open_picker: Option<String>,
    acp_picker_search: Option<Entity<InputState>>,
    /// busca da lista de agentes externos
    acp_agent_search: Option<Entity<InputState>>,
    /// lista de agentes mostra o catálogo inteiro, não só os instalados
    acp_show_all_agents: bool,
    /// busca de agentes (PATH + registry) em andamento
    acp_agents_refreshing: bool,
    acp_poll_task: Option<Task<()>>,
    /// rolagem do transcript ACP: acompanha a resposta enquanto o usuário está no fim
    acp_scroll: ScrollHandle,
    /// Estado e ponte do Modo Ao Vivo (Live Collaborative Room).
    collab_popover_open: bool,
    collab_host_mode: crate::collab_bridge::CollabHostMode,
    collab_display_name: String,
    collab_relay_url: String,
    /// Segredo opcional do relay (`Authorization: Bearer` no registro da sala).
    collab_relay_secret: String,
    collab_bridge: crate::collab_bridge::CollabBridge,
    collab_peers: Vec<crate::collab_bridge::RemotePeerView>,
    collab_host_disconnected: bool,
    collab_name_input: Option<Entity<InputState>>,
    collab_join_input: Option<Entity<InputState>>,
    collab_relay_input: Option<Entity<InputState>>,
    collab_secret_input: Option<Entity<InputState>>,
    /// Preferências e estado de tela do P2P (convite direto, código de resposta, STUN).
    collab_p2p: collab_p2p::CollabP2pState,
    /// Último estilo da sala (cores de tabela, cor/collapse de grupo) conhecido pela aba ligada.
    collab_style: collab::SidecarLayoutSnapshot,
    collab_poll_task: Option<Task<()>>,
    /// `Doc::id` da aba ligada à sala: só ela recebe texto remoto e publica edições.
    collab_doc_id: Option<u64>,
    /// Tentativa de reconexão em andamento (exibida no popover).
    collab_reconnecting: Option<u32>,
    /// Disposição das barras (lado do rail, borda e recolhimento da ilha, botões ocultos).
    bars: crate::bars::BarsLayout,
    /// Estado e controlador do painel Conexões Salvas (tickets 06, 07, 14, 20).
    connections: panels::ConnectionsUiState,
}

impl Focusable for Shell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Shell {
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

    /// Foco órfão: ao fechar um diálogo, o gpui-component só devolve o foco ao elemento anterior
    /// se ele ainda existe (um menu `⋯` já fechado não existe). Sem isso o foco fica num handle
    /// morto e `dispatch_action` cai na raiz da janela, fora do `#shell`: o X e os atalhos
    /// só chegariam ao shell pelo repasse global adiado.
    fn reclaim_orphan_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx)
            || window.has_active_sheet(cx)
            || self.focus.contains_focused(window, cx)
        {
            return;
        }
        let focus = self.focus.clone();
        window.defer(cx, move |window, cx| {
            if !focus.contains_focused(window, cx) {
                window.focus(&focus, cx);
            }
        });
    }
}

impl Render for Shell {
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI shell builder; splitting obscures root hierarchy."
    )]
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.reclaim_orphan_focus(window, cx);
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
        // rail à direita = layout espelhado: inspector | canvas | painel lateral/editor | rail
        let mirrored = self.bars.rail_side.is_right();
        let tools_layout = (self.bars.tools_dock, self.bars.tools_collapsed);
        let (rail_lead, rail_trail) = if mirrored {
            (None, Some(rail))
        } else {
            (Some(rail), None)
        };
        // o canvas primeiro: ele aplica o ajuste à tela que a barra de status exibe
        let canvas = self.doc().map(|d| d.diagram.clone()).inspect(|e| {
            e.update(cx, |d, cx| {
                if d.glass.map(|x| (x.mode, x.translucent, x.editor_open))
                    != Some((g.mode, g.translucent, g.editor_open))
                {
                    d.glass = Some(g);
                    cx.notify();
                }
                d.set_tools_layout(tools_layout, cx);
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
        // puxadores trocam de borda junto com o lado do painel
        let (panel_edge, inspector_edge) = if mirrored {
            (HandleEdge::Leading, HandleEdge::Trailing)
        } else {
            (HandleEdge::Trailing, HandleEdge::Leading)
        };
        let agent_w = if self.agent_open {
            crate::constants::ACP_PANEL_W_PX
        } else {
            0.
        };
        let handle = |id: &'static str, edge: HandleEdge, target: ResizeEdge| {
            resize_handle(id, Axis::Horizontal)
                .inside(edge)
                .on_drag(target, |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.new(|_| ResizeDrag)
                })
        };
        // ordem horizontal derivada do lado do rail (espelhada à direita)
        let mut panes: Vec<AnyElement> = Vec::new();
        if sidebar_progress > 0. {
            panes.push(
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
                    .child(handle("resize-sidebar", panel_edge, ResizeEdge::Sidebar))
                    .into_any_element(),
            );
        }
        if editor_progress > 0. {
            panes.push(
                div()
                    .relative()
                    .flex_none()
                    .w(px(editor_width * editor_progress))
                    .h_full()
                    .overflow_hidden()
                    .opacity(editor_progress)
                    .child(div().w(px(editor_width)).h_full().child(editor))
                    .when(!code_view, |d| {
                        d.child(handle("resize-editor", panel_edge, ResizeEdge::Editor))
                    })
                    .into_any_element(),
            );
        }
        if code_progress < 1. || !code_view {
            panes.push(match canvas {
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
            });
        }
        // #264: montado já no quadro em que passa a aparecer (progresso ainda 0), para que o
        // campo focado por `start_edit` exista na árvore e o foco não fique órfão
        if inspector_progress > 0. || show_inspector {
            panes.push(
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
                        inspector_edge,
                        ResizeEdge::Inspector,
                    ))
                    .into_any_element(),
            );
        }
        panes.extend(agent_panel);
        if mirrored {
            panes.reverse();
        }
        let work = div()
            .id("work")
            .size_full()
            .flex()
            .on_drag_move(
                cx.listener(move |this, e: &DragMoveEvent<ResizeEdge>, _, cx| {
                    let x = f32::from(e.event.position.x);
                    let left = f32::from(e.bounds.left());
                    let right = f32::from(e.bounds.right());
                    // distância até a borda externa (lado do rail) ou até a oposta (inspector)
                    let (from_panel_edge, from_inspector_edge) = if mirrored {
                        (right - x, x - left)
                    } else {
                        (x - left, right - x)
                    };
                    match *e.drag(cx) {
                        ResizeEdge::Sidebar => {
                            let w = from_panel_edge.clamp(180., 440.);
                            if (this.widths.0 - w).abs() >= 0.5 {
                                this.widths.0 = w;
                                this.save_prefs();
                                cx.notify();
                            }
                        }
                        ResizeEdge::Editor => {
                            let sidebar = if show_sidebar { this.widths.0 } else { 0. };
                            let w = (from_panel_edge - sidebar).clamp(280., 900.);
                            if (this.widths.1 - w).abs() >= 0.5 {
                                this.widths.1 = w;
                                this.save_prefs();
                                cx.notify();
                            }
                        }
                        ResizeEdge::Inspector => {
                            // o painel do agente fica entre o inspector e a borda
                            let w = (from_inspector_edge - agent_w).clamp(240., 800.);
                            if (this.widths.2 - w).abs() >= 0.5 {
                                this.widths.2 = w;
                                this.save_prefs();
                                cx.notify();
                            }
                        }
                    }
                }),
            )
            .children(panes)
            .into_any_element();
        div()
            .id("shell")
            .key_context(actions::CTX)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::cancel_edit))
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
            .on_action(cx.listener(Self::show_connections))
            .on_action(cx.listener(Self::open_connect_to_saved))
            .on_action(cx.listener(Self::save_current_connection))
            .on_action(cx.listener(Self::reimport_from_saved))
            .on_action(cx.listener(Self::compare_drift_with_saved))
            .on_action(cx.listener(Self::start_new_connection_group))
            .on_action(cx.listener(Self::focus_connections_search))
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
            .on_action(cx.listener(Self::open_sample))
            .on_action(cx.listener(Self::report_issue))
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
            .on_action(cx.listener(Self::authenticate_acp_agent))
            .on_action(cx.listener(Self::stop_acp_agent))
            .on_action(cx.listener(Self::toggle_collab_popover))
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
            .on_action(cx.listener(Self::duplicate_tables))
            .on_action(cx.listener(Self::copy_tables))
            .on_action(cx.listener(Self::cut_tables))
            .on_action(cx.listener(Self::paste_tables))
            .on_action(cx.listener(Self::select_all_tables))
            .on_action(cx.listener(Self::arrange_tables))
            .on_action(cx.listener(Self::cycle_detail))
            .on_action(cx.listener(Self::cycle_all_detail))
            .on_action(cx.listener(Self::toggle_grid_snap))
            .on_action(cx.listener(Self::toggle_group_collapse))
            .on_action(cx.listener(Self::collapse_all_groups))
            .on_action(cx.listener(Self::expand_all_groups))
            .on_action(cx.listener(Self::open_context_menu))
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
            .on_action(cx.listener(Self::move_rail))
            .on_action(cx.listener(Self::move_tools))
            .on_action(cx.listener(Self::toggle_tools_collapsed))
            .on_action(cx.listener(Self::toggle_rail_button))
            .on_action(cx.listener(Self::reset_bars_layout))
            // modo Comparar e migração (botões do painel flutuante do canvas)
            .on_action(cx.listener(Self::compare_database))
            .on_action(cx.listener(Self::generate_migration))
            .on_action(cx.listener(Self::copy_migration))
            .on_action(cx.listener(Self::save_migration))
            .on_action(cx.listener(Self::bring_diff_change))
            .on_action(cx.listener(Self::bring_all_diff_changes))
            .on_action(cx.listener(Self::toggle_lineage))
            .on_action(cx.listener(Self::toggle_sql_records))
            .on_action(cx.listener(Self::install_ready_update))
            .on_action(cx.listener(Self::collab_host_p2p_room))
            .on_action(cx.listener(Self::collab_invite_direct))
            .on_action(cx.listener(Self::collab_join_room))
            .on_action(cx.listener(Self::collab_accept_answer))
            .on_action(cx.listener(Self::collab_toggle_p2p))
            .on_action(cx.listener(Self::collab_force_relay))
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
                    .children(rail_lead)
                    .child(div().flex_1().min_w_0().h_full().child(work))
                    .children(rail_trail),
            )
            .child(statusbar)
            .children(self.render_connections_toast(&g, cx))
            .children(self.render_collab_popover(&g, cx))
            .children(self.render_tour_overlay(&g, window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::editing_ops::patched;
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

    /// Toda ação do repasse global também precisa de `on_action` no `#shell`: o repasse roda com
    /// a janela emprestada quando a ação vem de um clique ou tecla e só alcança o shell adiado.
    #[test]
    fn every_global_action_is_bound_in_shell_render() {
        let src = include_str!("mod.rs");
        let table = include_str!("types.rs")
            .split("forward_actions!(cx, win, shell;")
            .nth(1)
            .and_then(|rest| rest.split(");").next())
            .expect("tabela de register_global_actions");
        let handlers: Vec<&str> = table
            .lines()
            .filter_map(|line| line.split("=>").nth(1))
            .map(|h| h.trim().trim_end_matches(','))
            .collect();
        assert!(
            handlers.len() > 100,
            "tabela lida pela metade: {handlers:?}"
        );
        let missing: Vec<&&str> = handlers
            .iter()
            .filter(|h| !src.contains(&format!(".on_action(cx.listener(Self::{h}))")))
            .collect();
        assert!(missing.is_empty(), "sem on_action no #shell: {missing:?}");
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
            "Self::duplicate_tables",
            "Self::reveal_in_dbml",
            "Self::theme_light",
            "Self::theme_dark",
            "Self::move_rail",
            "Self::move_tools",
            "Self::toggle_tools_collapsed",
            "Self::toggle_rail_button",
            "Self::reset_bars_layout",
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
