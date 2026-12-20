//! Gavetas do painel ACP: cabeçalho, sessões salvas, seletor de agentes externos
//! e configuração manual de agente.

use acp_client::{ConnectionState, DiscoveredAgent};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::{Disableable as _, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::acp_bridge::ChatRole;
use crate::constants::{
    ACP_AGENT_LIST_MAX_H_PX, ACP_CARD_RADIUS_PX, ACP_HEADER_H_PX, ACP_PAD_PX, ACP_TEXT_ADD_CUSTOM,
    ACP_TEXT_AGENT, ACP_TEXT_DOWNLOAD, ACP_TEXT_EXPLORE, ACP_TEXT_NO_AGENTS, ACP_TEXT_NOT_FOUND,
    ACP_TEXT_REFRESH, ACP_TEXT_REFRESHING, ACP_TEXT_SET_UP, ACP_TEXT_SHOW_INSTALLED,
    ID_ACP_ADD_CUSTOM, ID_ACP_AGENT_EXPLORE, ID_ACP_AGENT_ITEM_PREFIX, ID_ACP_AGENT_LIST,
    ID_ACP_AGENT_PICKER_CLOSE, ID_ACP_AGENT_REFRESH, ID_ACP_CLOSE, ID_ACP_DISCONNECT,
    ID_ACP_NEW_THREAD, ID_ACP_SAVE_CONFIG, ID_ACP_SESSION_DEL_PREFIX, ID_ACP_SESSION_ITEM_PREFIX,
    ID_ACP_SESSIONS_BTN,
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
        can_stop: bool,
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
            .flex_none()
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
                                    this.reset_acp_agent_list(window, cx);
                                }
                                cx.notify();
                            })),
                    )
                    .when(can_stop, |d| {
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

    /// Seletor de agentes externos: mesmo cartão do seletor de modelo do composer.
    pub(super) fn render_acp_agent_picker(
        &self,
        g: &Glass,
        state: ConnectionState,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let show_agent_picker = self.acp_menu_open
            || (state == ConnectionState::Disconnected
                && self.acp_bridge.messages.is_empty()
                && !self.acp_config_open
                && !self.acp_sessions_open);
        if !show_agent_picker {
            return None;
        }

        let visible = self.visible_acp_agents(cx);
        let mut list = div()
            .id(ID_ACP_AGENT_LIST)
            .min_h_0()
            .max_h(px(ACP_AGENT_LIST_MAX_H_PX))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.));
        if visible.is_empty() {
            list = list.child(
                div()
                    .px(px(8.))
                    .py(px(10.))
                    .text_xs()
                    .text_color(g.text_faint)
                    .child(ACP_TEXT_NO_AGENTS),
            );
        }
        for agent in visible {
            list = list.child(self.render_acp_agent_row(agent, g, cx));
        }

        Some(
            div()
                .m(px(ACP_PAD_PX))
                .p(px(6.))
                // Em janela baixa quem encolhe é a lista, não o composer.
                .min_h_0()
                .rounded(px(ACP_CARD_RADIUS_PX))
                .bg(g.sidebar)
                .border_1()
                .border_color(g.edge)
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(self.render_acp_agent_picker_header(g, cx))
                .children(
                    self.acp_agent_search
                        .as_ref()
                        .map(|s| div().flex_none().child(Input::new(s).xsmall())),
                )
                .children(self.acp_bridge.agent_warnings.iter().map(|warning| {
                    div()
                        .flex_none()
                        .px(px(8.))
                        .py(px(4.))
                        .text_xs()
                        .text_color(g.warning)
                        .child(warning.clone())
                }))
                .child(list)
                .child(self.render_acp_agent_picker_footer(g, cx)),
        )
    }

    /// Título, atualizar e fechar (só há o que fechar quando o menu foi aberto pelo `+`).
    fn render_acp_agent_picker_header(&self, g: &Glass, cx: &mut Context<Self>) -> Div {
        let refreshing = self.acp_agents_refreshing;
        div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .px(px(2.))
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(g.text_muted)
                    .child(ACP_TEXT_AGENT),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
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
                    )
                    .when(self.acp_menu_open, |d| {
                        d.child(
                            Button::new(ID_ACP_AGENT_PICKER_CLOSE)
                                .ghost()
                                .xsmall()
                                .child(Icon::new(IconName::X).size(px(12.)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.acp_menu_open = false;
                                    cx.notify();
                                })),
                        )
                    }),
            )
    }

    /// Linha de agente: o atual fica destacado; os não instalados dizem o que o clique faz.
    fn render_acp_agent_row(
        &self,
        agent: DiscoveredAgent,
        g: &Glass,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let is_active = self
            .acp_bridge
            .active_profile
            .as_ref()
            .is_some_and(|p| p.label == agent.label);
        let hint = if agent.installed {
            None
        } else if matches!(agent.command.as_str(), "npx" | "uvx") {
            Some(ACP_TEXT_SET_UP)
        } else if agent.download_url.is_some() {
            Some(ACP_TEXT_DOWNLOAD)
        } else {
            Some(ACP_TEXT_NOT_FOUND)
        };
        let label = agent.label.clone();
        div()
            .id(SharedString::from(format!(
                "{ID_ACP_AGENT_ITEM_PREFIX}{}",
                agent.id
            )))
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
            .on_click(cx.listener(move |this, _, window, cx| {
                this.acp_select_discovered_agent(agent.clone(), window, cx);
            }))
            .child(
                div()
                    .text_xs()
                    .text_color(if is_active { g.text } else { g.text_muted })
                    .when(is_active, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .truncate()
                    .child(label),
            )
            .children(hint.map(|text| {
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(g.text_faint)
                    .child(text)
            }))
            .when(is_active, |d| {
                d.child(div().size(px(6.)).flex_none().rounded_full().bg(g.accent))
            })
    }

    /// Ações fixas abaixo da lista: alternar o catálogo e cadastrar um agente manualmente.
    fn render_acp_agent_picker_footer(&self, g: &Glass, cx: &mut Context<Self>) -> Div {
        let agents = &self.acp_bridge.discovered_agents;
        let missing = agents.iter().filter(|a| !a.installed).count();
        let searching = self
            .acp_agent_search
            .as_ref()
            .is_some_and(|s| !s.read(cx).value().trim().is_empty());
        let can_toggle = missing > 0 && missing < agents.len() && !searching;
        let toggle_label = if self.acp_show_all_agents {
            ACP_TEXT_SHOW_INSTALLED.to_owned()
        } else {
            format!("{ACP_TEXT_EXPLORE} ({missing})")
        };
        let (hover_bg, hover_text) = (g.hover, g.text);
        let row = |id: &'static str| {
            div()
                .id(id)
                .px(px(8.))
                .py(px(5.))
                .rounded(px(5.))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_xs()
                .text_color(g.text_muted)
                .hover(move |s| s.bg(hover_bg).text_color(hover_text))
        };
        div()
            .flex_none()
            .pt(px(4.))
            .border_t_1()
            .border_color(g.edge_soft)
            .flex()
            .flex_col()
            .when(can_toggle, |d| {
                d.child(
                    row(ID_ACP_AGENT_EXPLORE)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.acp_show_all_agents = !this.acp_show_all_agents;
                            cx.notify();
                        }))
                        .child(Icon::new(IconName::List).size(px(12.)))
                        .child(toggle_label),
                )
            })
            .child(
                row(ID_ACP_ADD_CUSTOM)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.acp_menu_open = false;
                        this.acp_config_open = !this.acp_config_open;
                        cx.notify();
                    }))
                    .child(Icon::new(IconName::Plus).size(px(12.)))
                    .child(ACP_TEXT_ADD_CUSTOM),
            )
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
