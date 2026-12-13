//! Gavetas do painel ACP: cabeçalho, sessões salvas, seletor de agentes externos
//! e configuração manual de agente.

use acp_client::ConnectionState;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::{Disableable as _, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::acp_bridge::ChatRole;
use crate::constants::{
    ACP_AGENT_LIST_MAX_H_PX, ACP_HEADER_H_PX, ACP_PAD_PX, ACP_TEXT_ADD_CUSTOM, ACP_TEXT_ALL_AGENTS,
    ACP_TEXT_DOWNLOAD, ACP_TEXT_EXPLORE, ACP_TEXT_INSTALLED, ACP_TEXT_NO_AGENTS,
    ACP_TEXT_NOT_FOUND, ACP_TEXT_REFRESH, ACP_TEXT_REFRESHING, ACP_TEXT_SET_UP,
    ACP_TEXT_SHOW_INSTALLED, ACP_TEXT_USE, ID_ACP_ADD_CUSTOM, ID_ACP_AGENT_EXPLORE,
    ID_ACP_AGENT_ITEM_PREFIX, ID_ACP_AGENT_LIST, ID_ACP_AGENT_REFRESH, ID_ACP_CLOSE,
    ID_ACP_DISCONNECT, ID_ACP_NEW_THREAD, ID_ACP_SAVE_CONFIG, ID_ACP_SESSION_DEL_PREFIX,
    ID_ACP_SESSION_ITEM_PREFIX, ID_ACP_SESSIONS_BTN,
};
use crate::glass::Glass;

use super::super::Shell;

impl Shell {
    /// Cabeçalho do painel: status, título da thread e ações (sessões, nova thread, parar, fechar).
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI header builder; splitting obscures the panel hierarchy."
    )]
    pub(super) fn render_acp_header(
        &self,
        g: &Glass,
        state: ConnectionState,
        is_connected: bool,
        cx: &mut Context<Self>,
    ) -> Div {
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

        div()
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
                                    this.refresh_acp_agents(window, cx);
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
            )
    }

    /// Gaveta de sessões salvas (retomar ou apagar threads persistidas).
    pub(super) fn render_acp_sessions_drawer(
        &self,
        g: &Glass,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if self.acp_sessions_open {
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
        }
    }

    /// Seletor de agentes externos no estilo Zed.
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI picker builder; splitting obscures popup hierarchy."
    )]
    pub(super) fn render_acp_agent_picker(
        &self,
        g: &Glass,
        state: ConnectionState,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let show_agent_picker = self.acp_menu_open
            || (state == ConnectionState::Disconnected
                && self.acp_bridge.messages.is_empty()
                && !self.acp_config_open
                && !self.acp_sessions_open);

        if show_agent_picker {
            let visible = self.visible_acp_agents(cx);
            let installed = self
                .acp_bridge
                .discovered_agents
                .iter()
                .filter(|a| a.installed)
                .count();
            let total = self.acp_bridge.discovered_agents.len();
            let searching = self
                .acp_agent_search
                .as_ref()
                .is_some_and(|s| !s.read(cx).value().trim().is_empty());
            let show_all = self.acp_show_all_agents || installed == 0;
            let title = if show_all || searching {
                ACP_TEXT_ALL_AGENTS
            } else {
                ACP_TEXT_INSTALLED
            };
            let refreshing = self.acp_agents_refreshing;

            let mut list = div()
                .id(ID_ACP_AGENT_LIST)
                .max_h(px(ACP_AGENT_LIST_MAX_H_PX))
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
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(g.text_faint)
                                .child(title),
                        )
                        .child(
                            Button::new(ID_ACP_AGENT_REFRESH)
                                .ghost()
                                .xsmall()
                                .label(if refreshing {
                                    ACP_TEXT_REFRESHING
                                } else {
                                    ACP_TEXT_REFRESH
                                })
                                .disabled(refreshing)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.refresh_acp_agents(window, cx);
                                })),
                        ),
                )
                .children(
                    self.acp_agent_search
                        .as_ref()
                        .map(|s| div().pb(px(4.)).child(Input::new(s).xsmall())),
                );

            if visible.is_empty() {
                list = list.child(
                    div()
                        .px(px(8.))
                        .py(px(5.))
                        .text_xs()
                        .text_color(g.text_faint)
                        .child(ACP_TEXT_NO_AGENTS),
                );
            }

            for agent in visible {
                let installed = agent.installed;
                let via_runner = matches!(agent.command.as_str(), "npx" | "uvx");
                let can_download = agent.download_url.is_some() || via_runner;
                let row_id = SharedString::from(format!("{ID_ACP_AGENT_ITEM_PREFIX}{}", agent.id));
                let action_label = if installed {
                    ACP_TEXT_USE
                } else if via_runner {
                    ACP_TEXT_SET_UP
                } else if can_download {
                    ACP_TEXT_DOWNLOAD
                } else {
                    ACP_TEXT_NOT_FOUND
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

            if installed > 0 && installed < total && !searching {
                list = list.child(
                    Button::new(ID_ACP_AGENT_EXPLORE)
                        .ghost()
                        .xsmall()
                        .label(if show_all {
                            ACP_TEXT_SHOW_INSTALLED.to_owned()
                        } else {
                            format!("{ACP_TEXT_EXPLORE} ({})", total - installed)
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.acp_show_all_agents = !this.acp_show_all_agents;
                            cx.notify();
                        })),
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
                            .child(ACP_TEXT_ADD_CUSTOM),
                    ),
            );
            Some(list)
        } else {
            None
        }
    }

    /// Gaveta de configuração manual de agente ACP (comando + argumentos).
    pub(super) fn render_acp_custom_config(
        &self,
        g: &Glass,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if self.acp_config_open {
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
        }
    }
}
