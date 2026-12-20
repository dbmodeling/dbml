//! Transcrição do painel ACP: progresso de instalação, estado inicial,
//! mensagens e cartões de aprovação de permissão.

use std::path::Path;

use acp_client::constants::{STATUS_COMPLETED, STATUS_IN_PROGRESS};
use acp_client::{ConnectionState, PermissionDecision, ToolDiffDto};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Sizable, WindowExt};
use gpui_kit::*;

use crate::acp_bridge::{ChatEntry, ChatRole, PendingPermission, extract_install_command};
use crate::constants::{
    ACP_CARD_RADIUS_PX, ACP_PLAN_MARK_COMPLETED, ACP_PLAN_MARK_IN_PROGRESS, ACP_PLAN_MARK_PENDING,
    ACP_QUICK_PROMPTS, ACP_SCROLL_BOTTOM_THRESHOLD_PX, ACP_TEXT_INSTALL_REQUIRED, ACP_TEXT_PLAN,
    ACP_TEXT_RETRY, ACP_TEXT_START_FAILED, ID_ACP_AUTH_PREFIX, ID_ACP_ERR_RETRY,
    ID_ACP_PERM_DENY_PREFIX, ID_ACP_PERM_OPT_PREFIX, ID_ACP_QUICK_PROMPT_PREFIX,
};
use crate::glass::Glass;

use super::super::Shell;
use super::super::acp_markdown;

impl Shell {
    /// Área rolável com progresso, estado inicial, mensagens e permissões pendentes.
    pub(super) fn render_acp_transcript(
        &self,
        g: &Glass,
        is_connected: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // No fim (ou sem rolagem ainda): segue a resposta. Rolou para cima: não mexe.
        let max_y = f32::from(self.acp_scroll.max_offset().y);
        let offset_y = f32::from(self.acp_scroll.offset().y);
        if follows_stream(max_y, offset_y) {
            self.acp_scroll.scroll_to_bottom();
        }
        let mut transcript = div()
            .id("acp-transcript")
            .track_scroll(&self.acp_scroll)
            .flex_1()
            .overflow_y_scroll()
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(10.));

        // Live download / installation progress card.
        transcript = transcript.children(self.render_acp_install_progress(g));

        // Restrained Operate-mode empty state when connected with no messages yet.
        if is_connected
            && self.acp_bridge.messages.is_empty()
            && self.acp_bridge.install_progress.is_none()
        {
            transcript = transcript.child(self.render_acp_starter(g, cx));
        }

        // Zed-style flat transcript rendering (no noisy bordered cards for every message).
        for entry in &self.acp_bridge.messages {
            transcript = transcript.child(self.render_acp_entry(entry, g, cx));
        }

        transcript = transcript.children(self.render_acp_plan(g));

        for perm in self
            .acp_bridge
            .pending_permissions
            .iter()
            .filter(|p| !p.resolved)
            .cloned()
            .collect::<Vec<_>>()
        {
            transcript = transcript.child(Self::render_acp_permission_card(&perm, g, cx));
        }
        if !self.acp_bridge.pending_auth.is_empty() {
            transcript = transcript.child(self.render_acp_auth_card(g, cx));
        }
        transcript
    }

    /// Cartão com o plano do agente: uma linha por entrada, com o status de cada uma.
    fn render_acp_plan(&self, g: &Glass) -> Option<Div> {
        if self.acp_bridge.plan.is_empty() {
            return None;
        }
        let rows = self.acp_bridge.plan.iter().map(|entry| {
            let (mark, color) = match entry.status.as_str() {
                STATUS_COMPLETED => (ACP_PLAN_MARK_COMPLETED, g.text_muted),
                STATUS_IN_PROGRESS => (ACP_PLAN_MARK_IN_PROGRESS, g.accent),
                _ => (ACP_PLAN_MARK_PENDING, g.text_faint),
            };
            div()
                .flex()
                .gap(px(6.))
                .text_xs()
                .text_color(color)
                .child(div().flex_none().child(mark))
                .child(div().child(entry.content.clone()))
        });
        Some(
            div()
                .p(px(9.))
                .rounded(px(ACP_CARD_RADIUS_PX))
                .border_1()
                .border_color(g.edge_soft)
                .bg(g.sidebar)
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(g.text)
                        .child(crate::i18n::t(ACP_TEXT_PLAN)),
                )
                .children(rows),
        )
    }

    /// Cartão de progresso de download/instalação do agente.
    fn render_acp_install_progress(&self, g: &Glass) -> Option<Div> {
        let prog = self.acp_bridge.install_progress.as_ref()?;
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
        Some(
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
        )
    }

    /// Estado inicial quando conectado e sem mensagens: nome do agente e prompts rápidos.
    fn render_acp_starter(&self, g: &Glass, cx: &mut Context<Self>) -> Div {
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
        starter
    }

    /// Uma entrada da transcrição, conforme o papel da mensagem.
    fn render_acp_entry(&self, entry: &ChatEntry, g: &Glass, cx: &mut Context<Self>) -> Div {
        match &entry.role {
            ChatRole::User => div()
                .px(px(10.))
                .py(px(8.))
                .rounded(px(ACP_CARD_RADIUS_PX))
                .bg(g.hover)
                .text_xs()
                .text_color(g.text)
                .child(entry.text.clone()),
            ChatRole::Assistant => div()
                .px(px(2.))
                .py(px(2.))
                .child(acp_markdown::render_markdown(&entry.text, g)),
            ChatRole::Thought => div()
                .px(px(8.))
                .py(px(4.))
                .border_l_1()
                .border_color(g.edge)
                .text_xs()
                .text_color(g.text_faint)
                .child(entry.text.clone()),
            ChatRole::Tool { id, status } => {
                let status_text = if status.is_empty() {
                    "running"
                } else {
                    status.as_str()
                };
                let diff = self.acp_bridge.tool_diffs.get(id).map(|d| diff_summary(d));
                div()
                    .px(px(8.))
                    .py(px(5.))
                    .rounded(px(6.))
                    .bg(g.sidebar)
                    .border_1()
                    .border_color(g.edge_soft)
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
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
                    )
                    .children(diff.map(|text| {
                        div()
                            .text_xs()
                            .text_color(g.text_faint)
                            .truncate()
                            .child(text)
                    }))
            }
            ChatRole::Error => self.render_acp_error_card(&entry.text, g, cx),
            ChatRole::Notice(key) => div()
                .px(px(8.))
                .py(px(4.))
                .text_xs()
                .text_color(g.text_faint)
                .child(crate::i18n::t(key)),
        }
    }

    /// Cartão de erro com as saídas possíveis: copiar a instalação, tentar de novo, trocar de agente.
    fn render_acp_error_card(&self, text: &str, g: &Glass, cx: &mut Context<Self>) -> Div {
        let install_cmd = extract_install_command(text);
        let title = if install_cmd.is_some() {
            ACP_TEXT_INSTALL_REQUIRED
        } else {
            ACP_TEXT_START_FAILED
        };
        let mut actions = div().flex().flex_wrap().gap(px(6.)).pt(px(4.));
        if let Some(cmd) = install_cmd {
            let cmd_copy = cmd.clone();
            actions = actions.child(
                Button::new("acp-err-copy-cmd")
                    .primary()
                    .xsmall()
                    .label("Copy install command")
                    .on_click(cx.listener(move |_, _, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(cmd_copy.clone()));
                        window.push_notification("Install command copied to clipboard", cx);
                    })),
            );
        }
        if self.acp_bridge.state == ConnectionState::Disconnected {
            actions = actions.child(
                Button::new(ID_ACP_ERR_RETRY)
                    .ghost()
                    .xsmall()
                    .label(ACP_TEXT_RETRY)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.acp_retry(window, cx);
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
                    this.refresh_acp_agents(window, cx);
                    cx.notify();
                })),
        );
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
                    .child(title),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(g.text)
                    .child(acp_markdown::render_markdown(text, g)),
            )
            .child(actions)
    }

    /// Cartão de login: um botão por método que o agente ofereceu.
    fn render_acp_auth_card(&self, g: &Glass, cx: &mut Context<Self>) -> Div {
        let mut buttons = div().flex().flex_wrap().gap(px(6.));
        for method in &self.acp_bridge.pending_auth {
            let method_id = method.id.clone();
            buttons = buttons.child(
                Button::new(SharedString::from(format!(
                    "{ID_ACP_AUTH_PREFIX}{}",
                    method.id
                )))
                .primary()
                .xsmall()
                .label(method.name.clone())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.acp_bridge.authenticate(method_id.clone());
                    cx.notify();
                })),
            );
        }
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
                    .child(crate::i18n::t("Login necessário")),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(g.text_muted)
                    .child(crate::i18n::t(
                        "O agente pede que você faça login antes de continuar.",
                    )),
            )
            .child(buttons)
    }

    /// Cartão de aprovação de uma permissão pendente.
    fn render_acp_permission_card(
        perm: &PendingPermission,
        g: &Glass,
        cx: &mut Context<Self>,
    ) -> Div {
        let req_id_deny = perm.request_id.clone();
        // Cancelled encerraria o turno; Deny usa a rejeição que o agente ofereceu.
        let deny_decision = PermissionDecision::deny(&perm.options);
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
                    .resolve_permission(&req_id_deny, deny_decision.clone());
                cx.notify();
            })),
        );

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
            .child(buttons)
    }
}

/// Resumo do diff no card da ferramenta: `arquivo +adicionadas -removidas`, um por arquivo.
fn diff_summary(diffs: &[ToolDiffDto]) -> String {
    diffs
        .iter()
        .map(|diff| {
            let name = Path::new(&diff.path)
                .file_name()
                .map_or(diff.path.as_str(), |n| n.to_str().unwrap_or(&diff.path));
            let (added, removed) = diff.line_counts();
            format!("{name} +{added} -{removed}")
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// O transcript segue a resposta quando a distância até o fim cabe na folga.
/// `offset_y` é <= 0 (quanto mais abaixo, mais negativo); no fim, `max_y + offset_y` é ~0.
fn follows_stream(max_y: f32, offset_y: f32) -> bool {
    max_y + offset_y <= ACP_SCROLL_BOTTOM_THRESHOLD_PX
}

#[cfg(test)]
mod tests {
    use acp_client::ToolDiffDto;

    use super::{diff_summary, follows_stream};

    #[test]
    fn segue_a_resposta_quando_esta_no_fim() {
        assert!(follows_stream(0.0, 0.0), "sem rolagem ainda");
        assert!(follows_stream(800.0, -800.0), "no fim");
        assert!(follows_stream(800.0, -790.0), "dentro da folga");
    }

    #[test]
    fn nao_mexe_quando_o_usuario_rolou_para_cima() {
        assert!(!follows_stream(800.0, -100.0));
        assert!(!follows_stream(800.0, 0.0));
    }

    #[test]
    fn resume_o_diff_com_nome_do_arquivo_e_linhas() {
        let diffs = [ToolDiffDto {
            path: "/w/schema.dbml".to_owned(),
            old_text: Some("a\nb".to_owned()),
            new_text: "a\nc\nd".to_owned(),
        }];
        assert_eq!(diff_summary(&diffs), "schema.dbml +2 -1");
    }
}
