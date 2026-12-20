//! Compositor do painel ACP: seletores de modo/configuração, popup de busca
//! e cartão de prompt.

use acp_client::CommandDto;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::{Disableable, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::constants::{
    ACP_CARD_RADIUS_PX, ACP_COMMAND_PREFIX, ACP_GAP_PX, ACP_PAD_PX, ACP_PICKER_LIST_MAX_H_PX,
    ACP_PICKER_MODE_KEY, ID_ACP_CANCEL, ID_ACP_CFG_PREFIX, ID_ACP_COMMAND_LIST,
    ID_ACP_COMMAND_PREFIX, ID_ACP_MODE_BTN, ID_ACP_PICKER_CLOSE, ID_ACP_PICKER_LIST,
    ID_ACP_PICKER_OPT_PREFIX, ID_ACP_SEND,
};
use crate::glass::Glass;

use super::super::Shell;

impl Shell {
    /// Rodapé com o popup de seleção (quando aberto) e o cartão do compositor.
    pub(super) fn render_acp_composer(
        &self,
        g: &Glass,
        is_connected: bool,
        is_busy: bool,
        cx: &mut Context<Self>,
    ) -> Div {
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

        let open_picker = self.acp_open_picker.clone();
        let selectors = self.render_acp_selectors(open_picker.as_deref(), cx);

        // Searchable dropdown popup rendered right above the composer when a selector is active.
        let picker_popup = open_picker
            .as_deref()
            .and_then(|key| self.render_acp_picker_popup(key, g, cx));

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

        div()
            .flex_none()
            .p(px(ACP_PAD_PX))
            .border_t_1()
            .border_color(g.edge_soft)
            .flex()
            .flex_col()
            .children(picker_popup)
            .children(self.render_acp_command_suggestions(g, cx))
            .child(composer_card)
    }

    /// Sugestões dos comandos que o agente anunciou, enquanto o texto é só `/` e o começo do nome.
    fn render_acp_command_suggestions(&self, g: &Glass, cx: &mut Context<Self>) -> Option<Div> {
        let typed = self.acp_prompt_input.as_ref()?.read(cx).value().to_string();
        let matches = matching_commands(&self.acp_bridge.commands, &typed);
        if matches.is_empty() {
            return None;
        }
        let mut list = div()
            .id(ID_ACP_COMMAND_LIST)
            .max_h(px(ACP_PICKER_LIST_MAX_H_PX))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.));
        for cmd in matches {
            let completion = format!("{ACP_COMMAND_PREFIX}{} ", cmd.name);
            list = list.child(
                div()
                    .id(SharedString::from(format!(
                        "{ID_ACP_COMMAND_PREFIX}{}",
                        cmd.name
                    )))
                    .px(px(8.))
                    .py(px(5.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .flex()
                    .gap(px(8.))
                    .hover(|s| s.bg(g.hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(input) = this.acp_prompt_input.clone() {
                            input.update(cx, |s, cx| {
                                s.set_value(completion.clone(), window, cx);
                                s.focus(window, cx);
                            });
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(g.text)
                            .flex_none()
                            .child(format!("{ACP_COMMAND_PREFIX}{}", cmd.name)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(g.text_muted)
                            .truncate()
                            .child(cmd.description.clone()),
                    ),
            );
        }
        Some(
            div()
                .mb(px(6.))
                .p(px(6.))
                .rounded(px(ACP_CARD_RADIUS_PX))
                .bg(g.sidebar)
                .border_1()
                .border_color(g.edge)
                .child(list),
        )
    }

    /// Botões de modo e de opções de configuração do agente.
    fn render_acp_selectors(&self, open_picker: Option<&str>, cx: &mut Context<Self>) -> Div {
        let mut selectors = div().flex().flex_wrap().items_center().gap(px(4.)).flex_1();

        if !self.acp_bridge.modes.is_empty() {
            let modes = &self.acp_bridge.modes;
            let current_id = self.acp_bridge.current_mode_id.as_deref().unwrap_or("");
            let current_idx = modes.iter().position(|m| m.id == current_id).unwrap_or(0);
            let label = modes[current_idx].name.clone();
            let is_open = open_picker == Some(ACP_PICKER_MODE_KEY);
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
            let is_open = open_picker == Some(cfg.id.as_str());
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
        selectors
    }

    /// Popup pesquisável com as opções do seletor `key`.
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI picker builder; splitting obscures popup hierarchy."
    )]
    fn render_acp_picker_popup(&self, key: &str, g: &Glass, cx: &mut Context<Self>) -> Option<Div> {
        let query = self
            .acp_picker_search
            .as_ref()
            .map(|s| s.read(cx).value().trim().to_lowercase())
            .unwrap_or_default();

        let (title, current_val, options, is_mode): (String, String, Vec<(String, String)>, bool) =
            if key == ACP_PICKER_MODE_KEY {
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
    }
}

/// Comandos cujo nome começa com o que foi digitado após `/`; vazio se o texto não é só o nome.
fn matching_commands<'a>(commands: &'a [CommandDto], typed: &str) -> Vec<&'a CommandDto> {
    let Some(query) = typed.strip_prefix(ACP_COMMAND_PREFIX) else {
        return Vec::new();
    };
    if query.contains(char::is_whitespace) {
        return Vec::new();
    }
    let query = query.to_lowercase();
    commands
        .iter()
        .filter(|cmd| cmd.name.to_lowercase().starts_with(&query))
        .collect()
}

#[cfg(test)]
mod tests {
    use acp_client::CommandDto;

    use super::matching_commands;

    fn cmd(name: &str) -> CommandDto {
        CommandDto {
            name: name.to_owned(),
            description: String::new(),
        }
    }

    #[test]
    fn sugere_comandos_so_enquanto_digita_o_nome_apos_a_barra() {
        let cmds = [cmd("review"), cmd("research"), cmd("plan")];
        let names = |typed: &str| -> Vec<&str> {
            matching_commands(&cmds, typed)
                .iter()
                .map(|c| c.name.as_str())
                .collect()
        };
        assert_eq!(names("/"), ["review", "research", "plan"]);
        assert_eq!(names("/re"), ["review", "research"]);
        assert_eq!(names("/REV"), ["review"]);
        assert!(names("review").is_empty(), "sem barra não sugere");
        assert!(names("/review a").is_empty(), "depois do nome não sugere");
    }
}
