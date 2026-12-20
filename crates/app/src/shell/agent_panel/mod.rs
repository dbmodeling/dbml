//! Zed-style collapsible GPUI Agent Panel for ACP (Agent Client Protocol),
//! with persisted sessions, live ACP Registry discovery, 1-click download progress,
//! and native Mode / Model / Config Option selectors.

mod composer;
mod drawers;
mod transcript;

use std::path::PathBuf;
use std::time::Duration;

use acp_client::{AgentProfile, ConnectionState, DiscoveredAgent, SavedAcpSession};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::acp_bridge::{
    AcpBridge, ChatRole, OpenDoc, build_schema_context, profile_from_settings,
};
use crate::constants::{ACP_PANEL_W_PX, ACP_POLL_MS, ACP_TEXT_SEARCH_AGENTS, ID_ACP_PANEL};
use crate::glass::Glass;

use super::Shell;

impl Shell {
    pub(super) fn toggle_agent_panel(
        &mut self,
        _: &crate::actions::ToggleAgentPanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.agent_open = !self.agent_open;
        if self.agent_open {
            self.ensure_acp_inputs(window, cx);
            self.refresh_acp_agents(window, cx);
            if !self.acp_bridge.is_active() && self.acp_bridge.messages.is_empty() {
                self.reset_acp_agent_list(window, cx);
            }
            self.sync_acp_docs();
        } else {
            self.acp_menu_open = false;
            self.acp_sessions_open = false;
            self.acp_open_picker = None;
        }
        cx.notify();
    }

    /// Ação da paleta: o mesmo que o botão Stop do cabeçalho.
    pub(super) fn stop_acp_agent(
        &mut self,
        _: &crate::actions::StopAcpAgent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.acp_disconnect(cx);
    }

    /// Ação da paleta: autentica com o primeiro método oferecido (o card tem um botão por método).
    pub(super) fn authenticate_acp_agent(
        &mut self,
        _: &crate::actions::AuthenticateAcpAgent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(method) = self.acp_bridge.pending_auth.first() {
            let id = method.id.clone();
            self.acp_bridge.authenticate(id);
            cx.notify();
        }
    }

    /// Procura de novo os agentes: relê o `PATH` do shell e o catálogo, fora da thread da UI.
    fn refresh_acp_agents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.acp_agents_refreshing {
            return;
        }
        self.acp_agents_refreshing = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async { acp_client::discover_agents_with_registry_report() })
                .await;
            let _ = this.update(cx, |shell, cx| {
                shell.acp_agents_refreshing = false;
                shell.acp_bridge.discovered_agents = found.agents;
                shell.acp_bridge.agent_warnings = found.warnings;
                cx.notify();
            });
        })
        .detach();
    }

    /// Ao abrir, a lista volta a mostrar só os instalados, com a busca limpa e focada.
    fn reset_acp_agent_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.acp_show_all_agents = false;
        if let Some(search) = self.acp_agent_search.clone() {
            search.update(cx, |s, cx| {
                s.set_value("", window, cx);
                s.focus(window, cx);
            });
        }
    }

    /// Agentes visíveis na lista, conforme a busca e o modo "ver todos".
    fn visible_acp_agents(&self, cx: &App) -> Vec<DiscoveredAgent> {
        let query = self
            .acp_agent_search
            .as_ref()
            .map(|s| s.read(cx).value().to_string())
            .unwrap_or_default();
        acp_client::filter_agents(
            &self.acp_bridge.discovered_agents,
            &query,
            self.acp_show_all_agents,
        )
    }

    /// Tenta de novo o último agente depois de reler o `PATH` (o usuário pode ter acabado de
    /// instalar o programa que faltava). Preserva a conversa, se houver.
    fn acp_retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.acp_bridge.disconnect();
        self.acp_bridge.state = ConnectionState::Connecting;
        let agent_id = self.acp_bridge.active_agent_id.clone();
        self.acp_bridge
            .messages
            .retain(|m| !matches!(m.role, ChatRole::Error | ChatRole::Notice(_)));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .spawn(async { acp_client::refresh_user_path() })
                .await;
            let _ = this.update_in(cx, |shell, window, cx| {
                // O usuário escolheu outro agente enquanto o PATH era lido.
                if shell.acp_bridge.is_active() || shell.acp_bridge.active_agent_id != agent_id {
                    return;
                }
                shell.acp_reconnect(window, cx);
            });
        })
        .detach();
    }

    fn acp_reconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = self.acp_bridge.active_agent_id.as_ref().and_then(|id| {
            self.acp_bridge
                .discovered_agents
                .iter()
                .find(|a| &a.id == id)
                .cloned()
        });
        if self.acp_bridge.messages.is_empty()
            && let Some(agent) = picked
        {
            self.acp_select_discovered_agent(agent, window, cx);
            return;
        }
        let Some(profile) = self.acp_bridge.active_profile.clone() else {
            self.acp_bridge.state = ConnectionState::Disconnected;
            self.acp_menu_open = true;
            cx.notify();
            return;
        };
        self.sync_acp_docs();
        let root = self.acp_workspace_root();
        let thread = self.acp_bridge.active_thread_id.clone();
        let messages = self.acp_bridge.messages.clone();
        let resume = self.acp_bridge.agent_session_id.clone();
        match self
            .acp_bridge
            .connect_with_history(&profile, &root, thread, messages, resume)
        {
            Ok(()) => self.spawn_acp_poll(window, cx),
            Err(err) => self.acp_bridge.apply_event(acp_client::AgentEvent::Error {
                message: err.to_string(),
            }),
        }
        cx.notify();
    }

    pub(super) fn ensure_acp_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.acp_prompt_input.is_none() {
            let prompt = cx.new(|cx| {
                InputState::new(window, cx).placeholder("Ask about this schema… (Enter to send)")
            });
            let sub = cx.subscribe_in(
                &prompt,
                window,
                |this: &mut Shell, _, ev: &InputEvent, window, cx| {
                    match ev {
                        InputEvent::PressEnter { .. } => this.acp_send_prompt(window, cx),
                        // repinta para as sugestões de `/` acompanharem o que é digitado
                        InputEvent::Change => cx.notify(),
                        _ => {}
                    }
                },
            );
            self.subs.push(sub);
            self.acp_prompt_input = Some(prompt);
        }
        if self.acp_cmd_input.is_none() {
            let cmd = self.acp_command.clone();
            self.acp_cmd_input = Some(cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("e.g. agy, claude-code-acp, gemini")
                    .default_value(cmd)
            }));
        }
        if self.acp_args_input.is_none() {
            let args = self.acp_args.clone();
            self.acp_args_input = Some(cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("e.g. acp or --experimental-acp")
                    .default_value(args)
            }));
        }
        if self.acp_picker_search.is_none() {
            let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search…"));
            let sub = cx.subscribe_in(
                &search,
                window,
                |_: &mut Shell, _, ev: &InputEvent, _, cx| {
                    if matches!(ev, InputEvent::Change) {
                        cx.notify();
                    }
                },
            );
            self.subs.push(sub);
            self.acp_picker_search = Some(search);
        }
        if self.acp_agent_search.is_none() {
            let search =
                cx.new(|cx| InputState::new(window, cx).placeholder(ACP_TEXT_SEARCH_AGENTS));
            let sub = cx.subscribe_in(
                &search,
                window,
                |this: &mut Shell, _, ev: &InputEvent, window, cx| match ev {
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { .. } => {
                        if let Some(agent) = this.visible_acp_agents(cx).into_iter().next() {
                            this.acp_select_discovered_agent(agent, window, cx);
                        }
                    }
                    _ => {}
                },
            );
            self.subs.push(sub);
            self.acp_agent_search = Some(search);
        }
    }

    /// Todas as abas com arquivo, não só a ativa: a escrita do agente vale para a aba do
    /// arquivo mesmo depois de o usuário trocar de aba durante o turno.
    pub(super) fn sync_acp_docs(&self) {
        let viewer = self.collab_bridge.is_viewer();
        let docs = self
            .docs
            .iter()
            .filter_map(|doc| {
                Some(OpenDoc {
                    path: doc.path.clone()?,
                    // `last_text` acompanha cada `InputEvent::Change`; clonar o `Arc` é barato
                    text: doc.last_text.clone(),
                    read_only: viewer && self.collab_doc_id == Some(doc.id),
                })
            })
            .collect();
        self.acp_bridge.sync_open_docs(docs);
    }

    fn acp_workspace_root(&self) -> PathBuf {
        self.project
            .clone()
            .or_else(|| {
                self.doc().and_then(|d| {
                    d.path
                        .as_deref()
                        .and_then(|p| p.parent().map(PathBuf::from))
                })
            })
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    fn acp_select_discovered_agent(
        &mut self,
        agent: DiscoveredAgent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.acp_bridge.active_agent_id = Some(agent.id.clone());
        if agent.installed {
            self.acp_connect_profile(&agent.to_profile(), window, cx);
            return;
        }
        self.acp_menu_open = false;
        self.acp_sessions_open = false;
        self.acp_config_open = false;
        self.acp_open_picker = None;
        // `disconnect` cancela a instalação anterior; esta recebe uma geração nova.
        self.acp_bridge.disconnect();
        let (install_generation, cancel) = self.acp_bridge.begin_install();
        self.acp_bridge.messages.clear();
        self.acp_bridge.state = ConnectionState::Connecting;
        self.acp_bridge.agent_name = Some(agent.label.clone());
        self.acp_bridge.install_progress = Some(acp_client::InstallProgressDto {
            agent_id: agent.id.clone(),
            label: agent.label.clone(),
            stage: "Preparing download…".to_owned(),
            downloaded_bytes: 0,
            total_bytes: None,
        });
        cx.notify();

        let shared_progress: std::sync::Arc<
            std::sync::Mutex<Option<acp_client::InstallProgressDto>>,
        > = std::sync::Arc::new(std::sync::Mutex::new(
            self.acp_bridge.install_progress.clone(),
        ));
        let done_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let bg_progress = std::sync::Arc::clone(&shared_progress);
        let bg_done = std::sync::Arc::clone(&done_flag);

        let install_task = cx.background_executor().spawn(async move {
            let res = acp_client::ensure_agent_installed_cancellable(&agent, &cancel, |prog| {
                if let Ok(mut guard) = bg_progress.lock() {
                    *guard = Some(prog);
                }
            });
            bg_done.store(true, std::sync::atomic::Ordering::Release);
            res
        });

        cx.spawn_in(window, async move |this, cx| {
            while !done_flag.load(std::sync::atomic::Ordering::Acquire) {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                let snap = shared_progress.lock().ok().and_then(|g| g.clone());
                let keep = this
                    .update(cx, |shell, cx| {
                        let current = shell.acp_bridge.is_current_install(install_generation);
                        if current {
                            shell.acp_bridge.install_progress = snap;
                            cx.notify();
                        }
                        current
                    })
                    .unwrap_or(false);
                // Parou ou trocou de agente: o download já foi mandado cancelar.
                if !keep {
                    return;
                }
            }

            let result = install_task.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                // O usuário parou a instalação ou escolheu outro agente: este fim não vale mais.
                if !shell.acp_bridge.is_current_install(install_generation) {
                    return;
                }
                shell.acp_bridge.finish_install();
                match result {
                    Ok(profile) => {
                        shell.refresh_acp_agents(window, cx);
                        shell.acp_connect_profile(&profile, window, cx);
                    }
                    Err(err) => {
                        shell.acp_bridge.state = ConnectionState::Disconnected;
                        shell.acp_bridge.agent_name = None;
                        shell.acp_bridge.install_progress = None;
                        shell.acp_bridge.apply_event(acp_client::AgentEvent::Error {
                            message: err.to_string(),
                        });
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn acp_resume_session(
        &mut self,
        saved: &SavedAcpSession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.acp_menu_open = false;
        self.acp_sessions_open = false;
        self.acp_config_open = false;
        self.acp_open_picker = None;
        self.acp_bridge.active_agent_id = None;
        self.sync_acp_docs();
        let root = self.acp_workspace_root();
        let restored = AcpBridge::restore_messages(&saved.messages);
        match self.acp_bridge.connect_with_history(
            &saved.profile,
            &root,
            Some(saved.id.clone()),
            restored,
            saved.agent_session_id.clone(),
        ) {
            Ok(()) => self.spawn_acp_poll(window, cx),
            Err(err) => {
                self.acp_bridge.last_error = Some(err.to_string());
            }
        }
        cx.notify();
    }

    fn acp_connect_profile(
        &mut self,
        profile: &AgentProfile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !profile.is_configured() {
            self.acp_config_open = true;
            self.acp_bridge.last_error = Some("Configure an ACP agent command first.".to_owned());
            cx.notify();
            return;
        }
        profile.command.clone_into(&mut self.acp_command);
        self.acp_args = profile.args.join(" ");
        profile.label.clone_into(&mut self.acp_label);
        self.save_prefs();

        self.sync_acp_docs();
        let root = self.acp_workspace_root();
        match self.acp_bridge.connect(profile, &root) {
            Ok(()) => {
                self.acp_menu_open = false;
                self.acp_sessions_open = false;
                self.acp_config_open = false;
                self.spawn_acp_poll(window, cx);
            }
            Err(err) => {
                self.acp_bridge.last_error = Some(err.to_string());
            }
        }
        cx.notify();
    }

    fn acp_connect_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(cmd_in) = &self.acp_cmd_input {
            cmd_in
                .read(cx)
                .value()
                .trim()
                .clone_into(&mut self.acp_command);
        }
        if let Some(args_in) = &self.acp_args_input {
            args_in
                .read(cx)
                .value()
                .trim()
                .clone_into(&mut self.acp_args);
        }
        self.acp_bridge.active_agent_id = None;
        let profile = profile_from_settings(&self.acp_label, &self.acp_command, &self.acp_args);
        self.acp_connect_profile(&profile, window, cx);
    }

    /// Para a sessão ou, durante o download, cancela a instalação (os parciais são apagados).
    fn acp_disconnect(&mut self, cx: &mut Context<Self>) {
        self.acp_bridge.disconnect();
        self.acp_poll_task = None;
        self.acp_open_picker = None;
        cx.notify();
    }

    fn acp_send_text(&mut self, prompt: &str, window: &mut Window, cx: &mut Context<Self>) {
        let trimmed = prompt.trim().to_owned();
        // um turno por vez: Enter em Busy não envia e o texto fica no composer
        if trimmed.is_empty() || self.acp_bridge.state == ConnectionState::Busy {
            return;
        }
        self.sync_acp_docs();
        let context = self.doc().map(|doc| {
            let diagram = doc.diagram.read(cx);
            let selected_table = diagram.selected().map(|t| t.name.clone());
            build_schema_context(doc.path.as_deref(), selected_table, None, &doc.diags)
        });

        match self.acp_bridge.send_prompt(trimmed, context) {
            Ok(()) => {
                if let Some(input) = self.acp_prompt_input.clone() {
                    input.update(cx, |s, cx| s.set_value("", window, cx));
                }
            }
            Err(err) => {
                self.acp_bridge.last_error = Some(err.to_string());
            }
        }
        cx.notify();
    }

    pub(super) fn acp_send_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.acp_prompt_input.clone() else {
            return;
        };
        let prompt = input.read(cx).value().to_string();
        self.acp_send_text(&prompt, window, cx);
    }

    fn spawn_acp_poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.acp_poll_task = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(ACP_POLL_MS))
                    .await;
                let keep_going = this
                    .update_in(cx, |shell, window, cx| {
                        let events_changed = shell.acp_bridge.drain_events();
                        let wrote = shell.apply_acp_pending_writes(window, cx);
                        if events_changed || wrote {
                            cx.notify();
                        }
                        shell.acp_bridge.is_active()
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        }));
    }

    /// Aplica as escritas que o agente enfileirou; `true` se houve alguma.
    pub(super) fn apply_acp_pending_writes(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let writes = self.acp_bridge.take_pending_writes();
        let wrote = !writes.is_empty();
        for (path, content) in writes {
            self.apply_acp_dbml_write(&path, content, window, cx);
        }
        wrote
    }

    fn apply_acp_dbml_write(
        &mut self,
        canonical_path: &std::path::Path,
        content: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // a aba do arquivo, ativa ou não (o usuário pode ter trocado de aba durante o turno)
        let target = self.docs.iter_mut().find(|d| {
            d.path
                .as_deref()
                .and_then(|p| std::fs::canonicalize(p).ok())
                .as_deref()
                == Some(canonical_path)
        });
        let Some(doc) = target else {
            // aba fechada entre a escrita do agente e este poll: o texto vai para o disco
            if let Err(err) = crate::acp_bridge::write_to_disk(canonical_path, &content) {
                eprintln!("{err}");
            }
            return;
        };
        // o hook já recusou o Viewer; aqui só a corrida de entrar na sala no meio do poll
        if self.collab_bridge.is_viewer() && self.collab_doc_id == Some(doc.id) {
            window.push_notification(
                crate::i18n::t(super::edit_lock::VIEWER_READ_ONLY_NOTICE),
                cx,
            );
            return;
        }
        // passo próprio de desfazer: não se funde com a digitação do usuário logo antes
        let before = Self::snapshot_of(doc, cx);
        doc.history.push(before);
        let editor = doc.editor.clone();
        editor.update(cx, |e, cx| e.replace_all(content, window, cx));
    }

    pub(super) fn render_agent_panel(
        &mut self,
        g: &Glass,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.ensure_acp_inputs(window, cx);
        let state = self.acp_bridge.state;
        let is_connected = matches!(state, ConnectionState::Ready | ConnectionState::Busy);
        let is_busy = state == ConnectionState::Busy;
        // Stop também cancela o download (o estado é Connecting enquanto baixa)
        let can_stop = is_connected || self.acp_bridge.is_installing();

        let header = self.render_acp_header(g, state, can_stop, cx);
        let sessions_drawer = self.render_acp_sessions_drawer(g, cx);
        let agent_menu = self.render_acp_agent_picker(g, state, cx);
        let custom_config = self.render_acp_custom_config(g, cx);
        let transcript = self.render_acp_transcript(g, is_connected, cx);
        let footer = self.render_acp_composer(g, is_connected, is_busy, cx);

        div()
            .id(ID_ACP_PANEL)
            .flex_none()
            .w(px(ACP_PANEL_W_PX))
            .h_full()
            .bg(g.surface)
            .map(|d| {
                if self.bars.rail_side.is_right() {
                    d.border_r_1()
                } else {
                    d.border_l_1()
                }
            })
            .border_color(g.edge)
            .flex()
            .flex_col()
            .child(header)
            .children(sessions_drawer)
            .children(agent_menu)
            .children(custom_config)
            .child(transcript)
            .child(footer)
            .into_any_element()
    }
}
