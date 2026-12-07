//! Zed-style collapsible GPUI Agent Panel for ACP (Agent Client Protocol),
//! with persisted sessions, live ACP Registry discovery, 1-click download progress,
//! and native Mode / Model / Config Option selectors.

use std::path::PathBuf;
use std::time::Duration;

use acp_client::{
    AgentProfile, ConnectionState, DiscoveredAgent, PermissionDecision, SavedAcpSession,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable, Icon, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::acp_bridge::{
    AcpBridge, ChatRole, build_schema_context, extract_install_command, profile_from_settings,
};
use crate::constants::{
    ACP_CARD_RADIUS_PX, ACP_GAP_PX, ACP_HEADER_H_PX, ACP_PAD_PX, ACP_PANEL_W_PX,
    ACP_PICKER_LIST_MAX_H_PX, ACP_PICKER_MODE_KEY, ACP_POLL_MS, ACP_QUICK_PROMPTS,
    ID_ACP_ADD_CUSTOM, ID_ACP_AGENT_ITEM_PREFIX, ID_ACP_CANCEL, ID_ACP_CFG_PREFIX, ID_ACP_CLOSE,
    ID_ACP_DISCONNECT, ID_ACP_MODE_BTN, ID_ACP_NEW_THREAD, ID_ACP_PANEL, ID_ACP_PERM_DENY_PREFIX,
    ID_ACP_PERM_OPT_PREFIX, ID_ACP_PICKER_CLOSE, ID_ACP_PICKER_LIST, ID_ACP_PICKER_OPT_PREFIX,
    ID_ACP_QUICK_PROMPT_PREFIX, ID_ACP_SAVE_CONFIG, ID_ACP_SEND, ID_ACP_SESSION_DEL_PREFIX,
    ID_ACP_SESSION_ITEM_PREFIX, ID_ACP_SESSIONS_BTN,
};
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
            self.acp_bridge.refresh_discovered_agents();
            Self::spawn_acp_registry_fetch(window, cx);
            self.sync_acp_active_doc(cx);
        } else {
            self.acp_menu_open = false;
            self.acp_sessions_open = false;
            self.acp_open_picker = None;
        }
        cx.notify();
    }

    fn spawn_acp_registry_fetch(window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let agents = cx
                .background_executor()
                .spawn(async { acp_client::discover_agents_with_registry() })
                .await;
            let _ = this.update(cx, |shell, cx| {
                shell.acp_bridge.discovered_agents = agents;
                cx.notify();
            });
        })
        .detach();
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
                    if matches!(ev, InputEvent::PressEnter { .. }) {
                        this.acp_send_prompt(window, cx);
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
    }

    pub(super) fn sync_acp_active_doc(&self, cx: &App) {
        if let Some(doc) = self.doc() {
            let text = doc.editor.read(cx).value().to_string();
            self.acp_bridge.sync_active_doc(doc.path.as_deref(), &text);
        } else {
            self.acp_bridge.sync_active_doc(None, "");
        }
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
        self.acp_bridge.disconnect();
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
            let res = acp_client::ensure_agent_installed_with_progress(&agent, |prog| {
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
                        shell.acp_bridge.install_progress = snap;
                        cx.notify();
                    })
                    .is_ok();
                if !keep {
                    break;
                }
            }

            let result = install_task.await;
            let _ = this.update_in(cx, |shell, window, cx| match result {
                Ok(profile) => {
                    shell.acp_bridge.refresh_discovered_agents();
                    Self::spawn_acp_registry_fetch(window, cx);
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
        self.sync_acp_active_doc(cx);
        let root = self.acp_workspace_root();
        let restored = AcpBridge::restore_messages(&saved.messages);
        match self.acp_bridge.connect_with_history(
            &saved.profile,
            &root,
            Some(saved.id.clone()),
            restored,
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

        self.sync_acp_active_doc(cx);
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
        let profile = profile_from_settings(&self.acp_label, &self.acp_command, &self.acp_args);
        self.acp_connect_profile(&profile, window, cx);
    }

    fn acp_disconnect(&mut self, cx: &mut Context<Self>) {
        self.acp_bridge.disconnect();
        self.acp_poll_task = None;
        self.acp_open_picker = None;
        cx.notify();
    }

    fn acp_send_text(&mut self, prompt: &str, window: &mut Window, cx: &mut Context<Self>) {
        let trimmed = prompt.trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        self.sync_acp_active_doc(cx);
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

    fn acp_send_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                        let writes = shell.acp_bridge.take_pending_writes();
                        let wrote = !writes.is_empty();
                        for (path, content) in writes {
                            shell.apply_acp_dbml_write(&path, content, window, cx);
                        }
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

    fn apply_acp_dbml_write(
        &mut self,
        canonical_path: &std::path::Path,
        content: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(doc) = self.doc() {
            let matches_active = doc
                .path
                .as_deref()
                .and_then(|p| std::fs::canonicalize(p).ok())
                .as_deref()
                == Some(canonical_path);
            if matches_active {
                doc.editor
                    .update(cx, |e, cx| e.replace_all(content, window, cx));
            }
        }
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
        let saved_count = self.acp_bridge.saved_sessions.len();

        let thread_title = self
            .acp_bridge
            .messages
            .iter()
            .find(|m| m.role == ChatRole::User)
            .map(|m| {
                let first = m.text.lines().next().unwrap_or("").trim();
                let mut s: String = first.chars().take(34).collect();
                if first.chars().count() > 34 {
                    s.push('…');
                }
                s
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| match &self.acp_bridge.agent_name {
                Some(name) if !name.is_empty() => format!("New {name} Thread"),
                _ => "ACP Agent".to_owned(),
            });

        let status_color = match state {
            ConnectionState::Ready => g.ok,
            ConnectionState::Busy | ConnectionState::Connecting => g.accent,
            ConnectionState::Disconnected => g.text_faint,
        };

        let header = div()
            .h(px(ACP_HEADER_H_PX))
            .px(px(ACP_PAD_PX))
            .bg(g.chrome)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.))
            .border_b_1()
            .border_color(g.edge_soft)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .size(px(7.))
                            .flex_none()
                            .rounded_full()
                            .bg(status_color),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(g.text)
                            .truncate()
                            .child(thread_title),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .flex_none()
                    .child(
                        Button::new(ID_ACP_SESSIONS_BTN)
                            .ghost()
                            .xsmall()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(3.))
                                    .child(Icon::new(IconName::List).size(px(13.)))
                                    .when(saved_count > 0, |d| {
                                        d.child(
                                            div()
                                                .text_xs()
                                                .text_color(g.text_faint)
                                                .child(saved_count.to_string()),
                                        )
                                    }),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.acp_sessions_open = !this.acp_sessions_open;
                                if this.acp_sessions_open {
                                    this.acp_menu_open = false;
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new(ID_ACP_NEW_THREAD)
                            .ghost()
                            .xsmall()
                            .child(Icon::new(IconName::Plus).size(px(14.)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.acp_menu_open = !this.acp_menu_open;
                                if this.acp_menu_open {
                                    this.acp_sessions_open = false;
                                    this.acp_bridge.refresh_discovered_agents();
                                    Self::spawn_acp_registry_fetch(window, cx);
                                }
                                cx.notify();
                            })),
                    )
                    .when(is_connected, |d| {
                        d.child(
                            Button::new(ID_ACP_DISCONNECT)
                                .ghost()
                                .xsmall()
                                .label("Stop")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.acp_disconnect(cx);
                                })),
                        )
                    })
                    .child(
                        Button::new(ID_ACP_CLOSE)
                            .ghost()
                            .xsmall()
                            .child(Icon::new(IconName::X).size(px(14.)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.agent_open = false;
                                this.acp_menu_open = false;
                                this.acp_sessions_open = false;
                                this.acp_open_picker = None;
                                cx.notify();
                            })),
                    ),
            );

        // Saved Sessions Drawer (resume or delete persisted threads).
        let sessions_drawer = if self.acp_sessions_open {
            let mut list = div()
                .id("acp-sessions-drawer")
                .max_h(px(260.))
                .overflow_y_scroll()
                .p(px(8.))
                .border_b_1()
                .border_color(g.edge)
                .bg(g.sidebar)
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .px(px(6.))
                        .pb(px(2.))
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(g.text_faint)
                        .child("Saved Sessions"),
                );

            if self.acp_bridge.saved_sessions.is_empty() {
                list = list.child(
                    div()
                        .px(px(6.))
                        .py(px(8.))
                        .text_xs()
                        .text_color(g.text_muted)
                        .child("No saved sessions yet. Start a thread with + to save it automatically."),
                );
            } else {
                let active_id = self.acp_bridge.active_thread_id.clone();
                for saved in self.acp_bridge.saved_sessions.clone() {
                    let is_current = active_id.as_deref() == Some(saved.id.as_str());
                    let saved_for_resume = saved.clone();
                    let del_id = saved.id.clone();
                    let row_id =
                        SharedString::from(format!("{ID_ACP_SESSION_ITEM_PREFIX}{}", saved.id));
                    let del_btn_id =
                        SharedString::from(format!("{ID_ACP_SESSION_DEL_PREFIX}{}", saved.id));
                    let agent_meta = if saved.profile.label.is_empty() {
                        saved.profile.command.clone()
                    } else {
                        saved.profile.label.clone()
                    };
                    let msg_count = saved.messages.len();

                    list = list.child(
                        div()
                            .px(px(6.))
                            .py(px(5.))
                            .rounded(px(6.))
                            .when(is_current, |d| d.bg(g.hover))
                            .hover({
                                let h = g.hover;
                                move |s| s.bg(h)
                            })
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.))
                            .child(
                                div()
                                    .id(row_id)
                                    .flex_1()
                                    .min_w_0()
                                    .cursor_pointer()
                                    .flex()
                                    .flex_col()
                                    .gap(px(1.))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.acp_resume_session(&saved_for_resume, window, cx);
                                    }))
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(if is_current {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(g.text)
                                            .truncate()
                                            .child(saved.title),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(g.text_faint)
                                            .child(format!("{agent_meta} · {msg_count} msgs")),
                                    ),
                            )
                            .child(
                                Button::new(del_btn_id)
                                    .ghost()
                                    .xsmall()
                                    .child(Icon::new(IconName::Trash).size(px(12.)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.acp_bridge.delete_session(&del_id);
                                        cx.notify();
                                    })),
                            ),
                    );
                }
            }
            Some(list)
        } else {
            None
        };

        // Zed-style External Agents dropdown.
        let show_agent_picker = self.acp_menu_open
            || (state == ConnectionState::Disconnected
                && self.acp_bridge.messages.is_empty()
                && !self.acp_config_open
                && !self.acp_sessions_open);

        let agent_menu = if show_agent_picker {
            let mut list = div()
                .id("acp-agent-picker")
                .max_h(px(270.))
                .overflow_y_scroll()
                .p(px(8.))
                .border_b_1()
                .border_color(g.edge)
                .bg(g.sidebar)
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .px(px(6.))
                        .pb(px(4.))
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(g.text_faint)
                        .child("External Agents"),
                );

            for agent in self.acp_bridge.discovered_agents.clone() {
                let installed = agent.installed;
                let can_download =
                    agent.download_url.is_some() || matches!(agent.command.as_str(), "npx" | "uvx");
                let row_id = SharedString::from(format!("{ID_ACP_AGENT_ITEM_PREFIX}{}", agent.id));
                let action_label = if installed {
                    "Use"
                } else if can_download {
                    "Download"
                } else {
                    "Not found"
                };
                let label = agent.label.clone();
                list = list.child(
                    div()
                        .id(row_id)
                        .px(px(8.))
                        .py(px(5.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_between()
                        .hover({
                            let h = g.hover;
                            move |s| s.bg(h)
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.acp_select_discovered_agent(agent.clone(), window, cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(7.))
                                .child(div().size(px(6.)).rounded_full().bg(if installed {
                                    g.ok
                                } else if can_download {
                                    g.accent
                                } else {
                                    g.text_faint
                                }))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(if installed || can_download {
                                            g.text
                                        } else {
                                            g.text_muted
                                        })
                                        .child(label),
                                ),
                        )
                        .child(
                            div()
                                .px(px(6.))
                                .py(px(2.))
                                .rounded(px(4.))
                                .bg(if installed || can_download {
                                    g.hover
                                } else {
                                    g.surface
                                })
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if installed {
                                    g.ok
                                } else if can_download {
                                    g.accent
                                } else {
                                    g.text_faint
                                })
                                .child(action_label),
                        ),
                );
            }

            list = list.child(
                div()
                    .mt(px(4.))
                    .pt(px(4.))
                    .border_t_1()
                    .border_color(g.edge_soft)
                    .child(
                        div()
                            .id(ID_ACP_ADD_CUSTOM)
                            .px(px(8.))
                            .py(px(5.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_xs()
                            .text_color(g.text_muted)
                            .hover({
                                let (h, t) = (g.hover, g.text);
                                move |s| s.bg(h).text_color(t)
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.acp_menu_open = false;
                                this.acp_config_open = !this.acp_config_open;
                                cx.notify();
                            }))
                            .child(Icon::new(IconName::Plus).size(px(12.)))
                            .child("Add More Agents"),
                    ),
            );
            Some(list)
        } else {
            None
        };

        let custom_config = if self.acp_config_open {
            let cmd_el = self.acp_cmd_input.as_ref().map_or_else(
                || div().into_any_element(),
                |s| Input::new(s).xsmall().into_any_element(),
            );
            let args_el = self.acp_args_input.as_ref().map_or_else(
                || div().into_any_element(),
                |s| Input::new(s).xsmall().into_any_element(),
            );
            Some(
                div()
                    .p(px(ACP_PAD_PX))
                    .border_b_1()
                    .border_color(g.edge)
                    .bg(g.sidebar)
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(g.text)
                            .child("Custom ACP Agent"),
                    )
                    .child(cmd_el)
                    .child(args_el)
                    .child(
                        div().flex().justify_end().child(
                            Button::new(ID_ACP_SAVE_CONFIG)
                                .primary()
                                .xsmall()
                                .label("Connect")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.acp_connect_custom(window, cx);
                                })),
                        ),
                    ),
            )
        } else {
            None
        };

        let mut transcript = div()
            .id("acp-transcript")
            .flex_1()
            .overflow_y_scroll()
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(10.));

        // Live download / installation progress card.
        if let Some(prog) = &self.acp_bridge.install_progress {
            let (pct, detail) = match prog.total_bytes {
                Some(total) if total > 0 => {
                    let ratio = (prog.downloaded_bytes as f32 / total as f32).clamp(0.0, 1.0);
                    let mb_done = prog.downloaded_bytes as f64 / (1024.0 * 1024.0);
                    let mb_total = total as f64 / (1024.0 * 1024.0);
                    (
                        ratio,
                        format!(
                            "{} · {:.1} / {:.1} MB ({:.0}%)",
                            prog.stage,
                            mb_done,
                            mb_total,
                            ratio * 100.0
                        ),
                    )
                }
                _ if prog.downloaded_bytes > 0 => {
                    let mb_done = prog.downloaded_bytes as f64 / (1024.0 * 1024.0);
                    (0.55, format!("{} · {:.1} MB", prog.stage, mb_done))
                }
                _ => (0.35, prog.stage.clone()),
            };
            transcript = transcript.child(
                div()
                    .p(px(10.))
                    .rounded(px(ACP_CARD_RADIUS_PX))
                    .border_1()
                    .border_color(g.edge)
                    .bg(g.sidebar)
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(g.text)
                            .child(format!("Setting up {}", prog.label)),
                    )
                    .child(div().text_xs().text_color(g.text_muted).child(detail))
                    .child(
                        div()
                            .w_full()
                            .h(px(5.))
                            .rounded_full()
                            .bg(g.hover)
                            .overflow_hidden()
                            .child(div().h_full().w(relative(pct)).rounded_full().bg(g.accent)),
                    ),
            );
        }

        // Restrained Operate-mode empty state when connected with no messages yet.
        if is_connected
            && self.acp_bridge.messages.is_empty()
            && self.acp_bridge.install_progress.is_none()
        {
            let mut starter = div()
                .pt(px(16.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(g.text)
                        .child(
                            self.acp_bridge
                                .agent_name
                                .clone()
                                .unwrap_or_else(|| "Agent ready".to_owned()),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(g.text_muted)
                        .child("Edits apply directly to your DBML buffer with full undo support."),
                );

            for (idx, prompt_text) in ACP_QUICK_PROMPTS.iter().enumerate() {
                let prompt_owned = (*prompt_text).to_owned();
                let btn_id = SharedString::from(format!("{ID_ACP_QUICK_PROMPT_PREFIX}{idx}"));
                starter = starter.child(
                    div()
                        .id(btn_id)
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(7.))
                        .border_1()
                        .border_color(g.edge_soft)
                        .bg(g.sidebar)
                        .cursor_pointer()
                        .text_xs()
                        .text_color(g.text_muted)
                        .hover({
                            let (h, t) = (g.hover, g.text);
                            move |s| s.bg(h).text_color(t)
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.acp_send_text(&prompt_owned, window, cx);
                        }))
                        .child(*prompt_text),
                );
            }
            transcript = transcript.child(starter);
        }

        // Zed-style flat transcript rendering (no noisy bordered cards for every message).
        for entry in &self.acp_bridge.messages {
            match &entry.role {
                ChatRole::User => {
                    transcript = transcript.child(
                        div()
                            .px(px(10.))
                            .py(px(8.))
                            .rounded(px(ACP_CARD_RADIUS_PX))
                            .bg(g.hover)
                            .text_xs()
                            .text_color(g.text)
                            .child(entry.text.clone()),
                    );
                }
                ChatRole::Assistant => {
                    transcript = transcript.child(
                        div()
                            .px(px(2.))
                            .py(px(2.))
                            .child(super::acp_markdown::render_markdown(&entry.text, g)),
                    );
                }
                ChatRole::Thought => {
                    transcript = transcript.child(
                        div()
                            .px(px(8.))
                            .py(px(4.))
                            .border_l_1()
                            .border_color(g.edge)
                            .text_xs()
                            .text_color(g.text_faint)
                            .child(entry.text.clone()),
                    );
                }
                ChatRole::Tool { status, .. } => {
                    let status_text = if status.is_empty() {
                        "running"
                    } else {
                        status.as_str()
                    };
                    transcript = transcript.child(
                        div()
                            .px(px(8.))
                            .py(px(5.))
                            .rounded(px(6.))
                            .bg(g.sidebar)
                            .border_1()
                            .border_color(g.edge_soft)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(g.text_muted)
                                    .truncate()
                                    .child(entry.text.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(g.text_faint)
                                    .flex_none()
                                    .child(status_text.to_owned()),
                            ),
                    );
                }
                ChatRole::Error => {
                    let install_cmd = extract_install_command(&entry.text);
                    let mut actions = div().flex().flex_wrap().gap(px(6.)).pt(px(4.));
                    if let Some(cmd) = install_cmd {
                        let cmd_copy = cmd.clone();
                        actions = actions.child(
                            Button::new("acp-err-copy-cmd")
                                .primary()
                                .xsmall()
                                .label("Copy install command")
                                .on_click(cx.listener(move |_, _, window, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        cmd_copy.clone(),
                                    ));
                                    window.push_notification(
                                        "Install command copied to clipboard",
                                        cx,
                                    );
                                })),
                        );
                    }
                    actions = actions.child(
                        Button::new("acp-err-switch-agent")
                            .ghost()
                            .xsmall()
                            .label("Choose another agent")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.acp_menu_open = true;
                                this.acp_sessions_open = false;
                                this.acp_bridge.refresh_discovered_agents();
                                Self::spawn_acp_registry_fetch(window, cx);
                                cx.notify();
                            })),
                    );
                    transcript = transcript.child(
                        div()
                            .p(px(10.))
                            .rounded(px(ACP_CARD_RADIUS_PX))
                            .bg(g.sidebar)
                            .border_1()
                            .border_color(g.danger)
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(g.danger)
                                    .child("Could not start agent"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(g.text)
                                    .child(super::acp_markdown::render_markdown(&entry.text, g)),
                            )
                            .child(actions),
                    );
                }
            }
        }

        for perm in self
            .acp_bridge
            .pending_permissions
            .iter()
            .filter(|p| !p.resolved)
            .cloned()
            .collect::<Vec<_>>()
        {
            let req_id_deny = perm.request_id.clone();
            let mut buttons = div().flex().flex_wrap().gap(px(6.));
            for (idx, opt) in perm.options.iter().enumerate() {
                let req_id = perm.request_id.clone();
                let opt_id = opt.option_id.clone();
                buttons = buttons.child(
                    Button::new(SharedString::from(format!(
                        "{ID_ACP_PERM_OPT_PREFIX}{}-{idx}",
                        perm.request_id
                    )))
                    .primary()
                    .xsmall()
                    .label(opt.name.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.acp_bridge.resolve_permission(
                            &req_id,
                            PermissionDecision::Selected {
                                option_id: opt_id.clone(),
                            },
                        );
                        cx.notify();
                    })),
                );
            }
            buttons = buttons.child(
                Button::new(SharedString::from(format!(
                    "{ID_ACP_PERM_DENY_PREFIX}{}",
                    perm.request_id
                )))
                .ghost()
                .xsmall()
                .label("Deny")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.acp_bridge
                        .resolve_permission(&req_id_deny, PermissionDecision::Cancelled);
                    cx.notify();
                })),
            );

            transcript = transcript.child(
                div()
                    .p(px(9.))
                    .rounded(px(ACP_CARD_RADIUS_PX))
                    .border_1()
                    .border_color(g.accent)
                    .bg(g.sidebar)
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(g.text)
                            .child(format!("Permission required: {}", perm.title)),
                    )
                    .child(buttons),
            );
        }

        // Unified Zed-style composer card at the bottom.
        let active_doc_label = self.doc().map(|d| {
            let sel = d.diagram.read(cx).selected().map(|t| t.name.clone());
            match sel {
                Some(table) => format!("{} · {}", d.title, table),
                None => d.title.clone(),
            }
        });

        let prompt_el = self.acp_prompt_input.as_ref().map_or_else(
            || div().into_any_element(),
            |s| Input::new(s).xsmall().into_any_element(),
        );

        let mut selectors = div().flex().flex_wrap().items_center().gap(px(4.)).flex_1();
        let open_picker = self.acp_open_picker.clone();

        if !self.acp_bridge.modes.is_empty() {
            let modes = &self.acp_bridge.modes;
            let current_id = self.acp_bridge.current_mode_id.as_deref().unwrap_or("");
            let current_idx = modes.iter().position(|m| m.id == current_id).unwrap_or(0);
            let label = modes[current_idx].name.clone();
            let is_open = open_picker.as_deref() == Some(ACP_PICKER_MODE_KEY);
            let mut btn = Button::new(ID_ACP_MODE_BTN)
                .xsmall()
                .label(format!("{label} ▾"))
                .on_click(cx.listener(|this, _, window, cx| {
                    if this.acp_open_picker.as_deref() == Some(ACP_PICKER_MODE_KEY) {
                        this.acp_open_picker = None;
                    } else {
                        this.acp_open_picker = Some(ACP_PICKER_MODE_KEY.to_owned());
                        if let Some(search) = this.acp_picker_search.clone() {
                            search.update(cx, |s, cx| {
                                s.set_value("", window, cx);
                                s.focus(window, cx);
                            });
                        }
                    }
                    cx.notify();
                }));
            btn = if is_open {
                btn.secondary()
            } else {
                btn.ghost()
            };
            selectors = selectors.child(btn);
        }

        let has_modes = !self.acp_bridge.modes.is_empty();
        for cfg in self.acp_bridge.config_options.clone() {
            if cfg.choices.is_empty() || (has_modes && cfg.category.as_deref() == Some("mode")) {
                continue;
            }
            let current_idx = cfg
                .choices
                .iter()
                .position(|c| c.value == cfg.current_value)
                .unwrap_or(0);
            let label = cfg.choices[current_idx].name.clone();
            let cfg_id = cfg.id.clone();
            let is_open = open_picker.as_deref() == Some(cfg.id.as_str());
            let btn_id = SharedString::from(format!("{ID_ACP_CFG_PREFIX}{}", cfg.id));
            let mut btn = Button::new(btn_id)
                .xsmall()
                .label(format!("{label} ▾"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.acp_open_picker.as_deref() == Some(cfg_id.as_str()) {
                        this.acp_open_picker = None;
                    } else {
                        this.acp_open_picker = Some(cfg_id.clone());
                        if let Some(search) = this.acp_picker_search.clone() {
                            search.update(cx, |s, cx| {
                                s.set_value("", window, cx);
                                s.focus(window, cx);
                            });
                        }
                    }
                    cx.notify();
                }));
            btn = if is_open {
                btn.secondary()
            } else {
                btn.ghost()
            };
            selectors = selectors.child(btn);
        }

        // Searchable dropdown popup rendered right above the composer when a selector is active.
        let picker_popup = open_picker.as_deref().and_then(|key| {
            let query = self
                .acp_picker_search
                .as_ref()
                .map(|s| s.read(cx).value().trim().to_lowercase())
                .unwrap_or_default();

            let (title, current_val, options, is_mode): (
                String,
                String,
                Vec<(String, String)>,
                bool,
            ) = if key == ACP_PICKER_MODE_KEY {
                if self.acp_bridge.modes.is_empty() {
                    return None;
                }
                (
                    "Mode".to_owned(),
                    self.acp_bridge.current_mode_id.clone().unwrap_or_default(),
                    self.acp_bridge
                        .modes
                        .iter()
                        .map(|m| (m.id.clone(), m.name.clone()))
                        .collect(),
                    true,
                )
            } else {
                let cfg = self
                    .acp_bridge
                    .config_options
                    .iter()
                    .find(|c| c.id == key)?;
                (
                    cfg.name.clone(),
                    cfg.current_value.clone(),
                    cfg.choices
                        .iter()
                        .map(|c| (c.value.clone(), c.name.clone()))
                        .collect(),
                    false,
                )
            };

            let filtered: Vec<(String, String)> = options
                .into_iter()
                .filter(|(val, name)| {
                    query.is_empty()
                        || name.to_lowercase().contains(&query)
                        || val.to_lowercase().contains(&query)
                })
                .collect();

            let mut list = div()
                .id(ID_ACP_PICKER_LIST)
                .max_h(px(ACP_PICKER_LIST_MAX_H_PX))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(2.));

            if filtered.is_empty() {
                list = list.child(
                    div()
                        .px(px(8.))
                        .py(px(10.))
                        .text_xs()
                        .text_color(g.text_faint)
                        .child("No matching options"),
                );
            } else {
                let key_owned = key.to_owned();
                for (idx, (opt_val, opt_name)) in filtered.into_iter().enumerate() {
                    let is_active = opt_val == current_val;
                    let key_for_click = key_owned.clone();
                    let val_for_click = opt_val.clone();
                    let row_id = SharedString::from(format!("{ID_ACP_PICKER_OPT_PREFIX}{idx}"));
                    list = list.child(
                        div()
                            .id(row_id)
                            .px(px(8.))
                            .py(px(5.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.))
                            .when(is_active, |d| d.bg(g.hover))
                            .hover(|s| s.bg(g.hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if is_mode {
                                    this.acp_bridge.set_mode(val_for_click.clone());
                                } else {
                                    this.acp_bridge.set_config_option(
                                        key_for_click.clone(),
                                        val_for_click.clone(),
                                    );
                                }
                                this.acp_open_picker = None;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(if is_active { g.text } else { g.text_muted })
                                    .when(is_active, |d| d.font_weight(FontWeight::SEMIBOLD))
                                    .truncate()
                                    .child(opt_name),
                            )
                            .when(is_active, |d| {
                                d.child(div().size(px(6.)).flex_none().rounded_full().bg(g.accent))
                            }),
                    );
                }
            }

            let search_el = self.acp_picker_search.as_ref().map_or_else(
                || div().into_any_element(),
                |s| Input::new(s).xsmall().into_any_element(),
            );

            Some(
                div()
                    .mb(px(6.))
                    .p(px(6.))
                    .rounded(px(ACP_CARD_RADIUS_PX))
                    .bg(g.sidebar)
                    .border_1()
                    .border_color(g.edge)
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(2.))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(g.text_muted)
                                    .child(title),
                            )
                            .child(
                                Button::new(ID_ACP_PICKER_CLOSE)
                                    .ghost()
                                    .xsmall()
                                    .child(Icon::new(IconName::X).size(px(12.)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.acp_open_picker = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(search_el)
                    .child(list),
            )
        });

        let composer_card = div()
            .p(px(8.))
            .rounded(px(10.))
            .bg(g.sidebar)
            .border_1()
            .border_color(g.edge)
            .flex()
            .flex_col()
            .gap(px(ACP_GAP_PX))
            .when_some(active_doc_label, |d, ctx_label| {
                d.child(
                    div().flex().items_center().gap(px(4.)).child(
                        div()
                            .px(px(6.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .bg(g.hover)
                            .text_xs()
                            .text_color(g.text_muted)
                            .child(ctx_label),
                    ),
                )
            })
            .child(prompt_el)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child(selectors)
                    .when(is_busy, |d| {
                        d.child(
                            Button::new(ID_ACP_CANCEL)
                                .ghost()
                                .xsmall()
                                .label("Cancel")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.acp_bridge.cancel_turn();
                                    cx.notify();
                                })),
                        )
                    })
                    .when(!is_busy, |d| {
                        d.child(
                            Button::new(ID_ACP_SEND)
                                .primary()
                                .xsmall()
                                .disabled(!is_connected)
                                .child(Icon::new(IconName::ArrowUp).size(px(13.)))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.acp_send_prompt(window, cx);
                                })),
                        )
                    }),
            );

        let footer = div()
            .p(px(ACP_PAD_PX))
            .border_t_1()
            .border_color(g.edge_soft)
            .flex()
            .flex_col()
            .children(picker_popup)
            .child(composer_card);

        div()
            .id(ID_ACP_PANEL)
            .flex_none()
            .w(px(ACP_PANEL_W_PX))
            .h_full()
            .bg(g.surface)
            .border_l_1()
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
