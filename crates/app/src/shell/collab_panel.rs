//! Live Room Popover (`ID_COLLAB_POPOVER`) and event polling for Desktop GPUI (`crates/app`).

use super::*;
use crate::collab_bridge::{
    CollabEvent, CollabFailure, CollabHostMode, DisconnectReason, FailureKind, RemotePeerView,
};
use crate::constants::{
    COLLAB_DEFAULT_GUEST_NAME, COLLAB_DEFAULT_HOST_NAME, COLLAB_DIVIDER_H_PX,
    COLLAB_JOIN_PLACEHOLDER, COLLAB_MAX_RELAY_URL_LEN, COLLAB_MODE_GAP_PX, COLLAB_PEER_TEXT_PX,
    COLLAB_POLL_MS, COLLAB_POPOVER_BOTTOM_PX, COLLAB_POPOVER_GAP_PX, COLLAB_POPOVER_LEFT_PX,
    COLLAB_POPOVER_PAD_PX, COLLAB_POPOVER_RADIUS_PX, COLLAB_POPOVER_TITLE_TEXT_PX,
    COLLAB_POPOVER_W_PX, COLLAB_RELAY_PLACEHOLDER, COLLAB_SECTION_GAP_PX, ID_COLLAB_CLOSE,
    ID_COLLAB_COPY_EDITOR, ID_COLLAB_COPY_VIEWER, ID_COLLAB_JOIN, ID_COLLAB_LEAVE,
    ID_COLLAB_MODE_LOCAL, ID_COLLAB_MODE_LOCALHOST, ID_COLLAB_MODE_RELAY, ID_COLLAB_POPOVER,
    ID_COLLAB_START, ID_COLLAB_STOP,
};
use collab::{InviteLink, PeerRole, SidecarLayoutSnapshot, TablePos};
use std::collections::{BTreeMap, HashMap};

// ---- lógica pura do popover (testável sem janela) ----

/// Nome inicial do campo de nome de exibição: o salvo ou o padrão do Host.
fn initial_display_name(saved: &str) -> String {
    if saved.is_empty() {
        COLLAB_DEFAULT_HOST_NAME.to_string()
    } else {
        saved.to_string()
    }
}

/// Nome enviado ao entrar numa sala: o salvo ou o padrão de convidado.
fn join_display_name(saved: &str) -> &str {
    if saved.is_empty() {
        COLLAB_DEFAULT_GUEST_NAME
    } else {
        saved
    }
}

/// Link colado no campo "Entrar": `None` quando vazio ou inválido (sem sala/token ou chave ruim).
fn parse_join_link(raw: &str) -> Option<InviteLink> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    InviteLink::parse(trimmed).ok()
}

/// URL de relay digitada, aparada; `None` se excede o limite que `settings.txt` aceita.
fn normalize_relay_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    (trimmed.len() <= COLLAB_MAX_RELAY_URL_LEN).then(|| trimmed.to_string())
}

/// Posições do canvas (mundo) → snapshot de layout semeado na sala.
fn layout_from_positions(positions: HashMap<String, (f32, f32)>) -> SidecarLayoutSnapshot {
    let tables = positions
        .into_iter()
        .map(|(name, (x, y))| {
            (
                name,
                TablePos {
                    x: f64::from(x),
                    y: f64::from(y),
                },
            )
        })
        .collect();
    SidecarLayoutSnapshot {
        tables,
        colors: BTreeMap::new(),
        groups: BTreeMap::new(),
    }
}

/// Layout remoto → posições do canvas. Coordenadas não finitas são descartadas aqui também.
#[expect(
    clippy::cast_possible_truncation,
    reason = "posições do canvas são f32; o layout da sala trafega em f64"
)]
fn positions_from_layout(layout: &SidecarLayoutSnapshot) -> HashMap<String, (f32, f32)> {
    layout
        .tables
        .iter()
        .map(|(k, p)| (k.clone(), (p.x as f32, p.y as f32)))
        .filter(|(_, (x, y))| x.is_finite() && y.is_finite())
        .collect()
}

/// (id, rótulo i18n) do botão que encerra a sala (Host) ou sai dela (convidado).
const fn room_exit_button(is_host: bool) -> (&'static str, &'static str) {
    if is_host {
        (ID_COLLAB_STOP, "Encerrar sala")
    } else {
        (ID_COLLAB_LEAVE, "Sair da sala")
    }
}

/// Rótulo curto do papel de um participante na lista de peers.
const fn peer_role_label(role: PeerRole) -> &'static str {
    match role {
        PeerRole::Host => "Host",
        PeerRole::Editor => "Editor",
        PeerRole::Viewer => "Viewer",
    }
}

/// Mensagem PT-BR traduzível para um motivo terminal de desconexão (`None` se já houve `Error`).
const fn disconnect_message(reason: DisconnectReason) -> Option<&'static str> {
    match reason {
        DisconnectReason::Unauthorized => Some("Token recusado pela sala"),
        DisconnectReason::RoomFull => Some("Sala cheia"),
        DisconnectReason::GaveUp => Some("Conexão com a sala perdida"),
        DisconnectReason::Failed => None,
    }
}

/// Texto traduzido + detalhe técnico de uma falha da ponte de sala.
fn format_failure_message(failure: &CollabFailure) -> String {
    let prefix = match failure.kind {
        FailureKind::BindHost => crate::i18n::t("Falha ao abrir a porta do Host"),
        FailureKind::RelayRegister => crate::i18n::t("Falha ao registrar sala no relay"),
    };
    if failure.detail.is_empty() {
        prefix.to_string()
    } else {
        format!("{prefix}: {}", failure.detail)
    }
}

impl Shell {
    pub(super) fn toggle_collab_popover(
        &mut self,
        _: &ToggleCollabPopover,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.collab_popover_open = !self.collab_popover_open;
        if self.collab_popover_open {
            self.ensure_collab_inputs(window, cx);
        }
        cx.notify();
    }

    pub(super) fn ensure_collab_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.collab_name_input.is_none() {
            let initial = initial_display_name(&self.collab_display_name);
            self.collab_name_input = Some(cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("Display name")
                    .default_value(initial)
            }));
        }
        if self.collab_join_input.is_none() {
            self.collab_join_input =
                Some(cx.new(|cx| InputState::new(window, cx).placeholder(COLLAB_JOIN_PLACEHOLDER)));
        }
        if self.collab_relay_input.is_none() {
            let relay_val = self.collab_relay_url.clone();
            self.collab_relay_input = Some(cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(COLLAB_RELAY_PLACEHOLDER)
                    .default_value(relay_val)
            }));
        }
    }

    pub(super) fn start_collab_room(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_collab_prefs_from_inputs(cx);
        let (dbml, layout) = self.current_collab_seed(cx);
        let res = match self.collab_host_mode {
            CollabHostMode::Relay => {
                let relay_url = self.collab_relay_url.trim().to_string();
                if relay_url.is_empty() {
                    window.push_notification(crate::i18n::t("Informe a URL do relay"), cx);
                    return;
                }
                let name = initial_display_name(&self.collab_display_name);
                self.collab_bridge
                    .start_relay_host(&relay_url, &dbml, &layout, &name)
            }
            mode => self.collab_bridge.start_local_host(&dbml, &layout, mode),
        };
        if let Err(err) = res {
            tracing::error!("Failed to start live room: {err:#}");
            window.push_notification(err.to_string(), cx);
            return;
        }
        self.start_collab_poll(window, cx);
        self.sync_canvas_collab_state(cx);
        cx.notify();
    }

    pub(super) fn join_collab_room(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_collab_prefs_from_inputs(cx);
        let Some(input) = &self.collab_join_input else {
            return;
        };
        let raw_link = input.read(cx).value().to_string();
        if raw_link.trim().is_empty() {
            return;
        }
        if parse_join_link(&raw_link).is_none() {
            window.push_notification(crate::i18n::t("Link de sala inválido"), cx);
            return;
        }
        let name = join_display_name(&self.collab_display_name);
        if let Err(err) = self.collab_bridge.join_link(&raw_link, name) {
            tracing::error!("Failed to join live room: {err:#}");
            window.push_notification(crate::i18n::t("Link de sala inválido"), cx);
            return;
        }
        self.collab_popover_open = false;
        self.start_collab_poll(window, cx);
        self.sync_canvas_collab_state(cx);
        cx.notify();
    }

    pub(super) fn stop_or_leave_collab_room(&mut self, cx: &mut Context<Self>) {
        self.collab_bridge.stop_or_leave();
        self.collab_poll_task = None;
        self.collab_peers.clear();
        self.collab_host_disconnected = false;
        self.sync_canvas_collab_state(cx);
        cx.notify();
    }

    fn start_collab_poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let bg = cx.background_executor().clone();
        self.collab_poll_task = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                bg.timer(std::time::Duration::from_millis(COLLAB_POLL_MS))
                    .await;
                let keep_going = this
                    .update_in(cx, |this, window, cx| {
                        this.drain_collab_events(window, cx);
                        this.collab_bridge.is_active()
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        }));
    }

    fn drain_collab_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let events = self.collab_bridge.poll_events();
        if events.is_empty() {
            return;
        }
        for ev in events {
            match ev {
                CollabEvent::Connected { .. } | CollabEvent::HostReconnected => {
                    self.collab_host_disconnected = false;
                }
                CollabEvent::RemoteDbml { text, .. } => {
                    self.apply_remote_collab_dbml(text, window, cx);
                }
                CollabEvent::RemoteLayout(layout) => {
                    self.apply_remote_collab_layout(&layout, cx);
                }
                CollabEvent::PeersUpdated(peers) => {
                    self.collab_peers = peers;
                }
                CollabEvent::HostDisconnected => {
                    self.collab_host_disconnected = true;
                }
                CollabEvent::Reconnecting { attempt } => {
                    tracing::info!("Collab reconnecting (attempt {attempt})");
                }
                CollabEvent::RoomClosed => {
                    self.collab_peers.clear();
                    self.collab_host_disconnected = false;
                    self.collab_poll_task = None;
                    window.push_notification(crate::i18n::t("Sala encerrada pelo Host"), cx);
                }
                CollabEvent::Disconnected(reason) => {
                    self.collab_peers.clear();
                    self.collab_host_disconnected = false;
                    self.collab_poll_task = None;
                    if let Some(msg) = disconnect_message(reason) {
                        window.push_notification(crate::i18n::t(msg), cx);
                    }
                }
                CollabEvent::Error(failure) => {
                    tracing::warn!("Collab error: {failure}");
                    window.push_notification(format_failure_message(&failure), cx);
                }
            }
        }
        self.sync_canvas_collab_state(cx);
        cx.notify();
    }

    fn apply_remote_collab_dbml(
        &mut self,
        next_text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.docs.get(self.active) else {
            return;
        };
        let current = doc.editor.read(cx).value().to_string();
        if current == next_text {
            return;
        }
        let editor = doc.editor.clone();
        editor.update(cx, |ed, cx| {
            ed.set_value(next_text, window, cx);
        });
    }

    fn apply_remote_collab_layout(
        &mut self,
        layout: &SidecarLayoutSnapshot,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.docs.get(self.active) else {
            return;
        };
        let canvas = doc.diagram.clone();
        let positions = positions_from_layout(layout);
        canvas.update(cx, |c, cx| {
            c.merge_remote_positions(&positions, cx);
        });
    }

    pub(super) fn sync_canvas_collab_state(&self, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(self.active) else {
            return;
        };
        let active = self.collab_bridge.is_active();
        let viewer = self.collab_bridge.is_viewer();
        let host_disc = self.collab_host_disconnected;
        let peers = self.collab_peers.clone();
        doc.diagram.update(cx, |c, cx| {
            c.set_collab_state(active, viewer, host_disc, peers, cx);
        });
    }

    fn current_collab_seed(&self, cx: &Context<Self>) -> (String, SidecarLayoutSnapshot) {
        let Some(doc) = self.docs.get(self.active) else {
            return (String::new(), SidecarLayoutSnapshot::default());
        };
        let dbml = doc.editor.read(cx).value().to_string();
        (
            dbml,
            layout_from_positions(doc.diagram.read(cx).positions_snapshot()),
        )
    }

    fn sync_collab_prefs_from_inputs(&mut self, cx: &Context<Self>) {
        if let Some(inp) = &self.collab_name_input {
            self.collab_display_name = collab::clamp_display_name(&inp.read(cx).value());
        }
        if let Some(inp) = &self.collab_relay_input
            && let Some(url) = normalize_relay_url(&inp.read(cx).value())
        {
            self.collab_relay_url = url;
        }
        self.save_prefs();
    }

    /// Renders the floating Live Room Popover above the canvas tool island when open.
    pub(super) fn render_collab_popover(
        &self,
        g: &Glass,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.collab_popover_open {
            return None;
        }
        let active = self.collab_bridge.is_active();
        let body = if active {
            self.render_active_room_section(g, cx)
        } else {
            self.render_idle_room_section(g, cx)
        };

        let pop = div()
            .id(ID_COLLAB_POPOVER)
            .absolute()
            .left(px(COLLAB_POPOVER_LEFT_PX))
            .bottom(px(COLLAB_POPOVER_BOTTOM_PX))
            .w(px(COLLAB_POPOVER_W_PX))
            .p(px(COLLAB_POPOVER_PAD_PX))
            .rounded(px(COLLAB_POPOVER_RADIUS_PX))
            .bg(g.modal)
            .border_1()
            .border_color(g.edge)
            .flex()
            .flex_col()
            .gap(px(COLLAB_POPOVER_GAP_PX))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(COLLAB_POPOVER_TITLE_TEXT_PX))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(g.text)
                            .child(crate::i18n::t("Modo Ao Vivo (E2EE)")),
                    )
                    .child(
                        Button::new(ID_COLLAB_CLOSE)
                            .ghost()
                            .xsmall()
                            .icon(IconName::X)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.collab_popover_open = false;
                                cx.notify();
                            })),
                    ),
            )
            .child(body);

        Some(pop.into_any_element())
    }

    fn render_active_room_section(&self, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let editor_url = self.collab_bridge.editor_url().map(str::to_string);
        let viewer_url = self.collab_bridge.viewer_url().map(str::to_string);
        let (exit_id, exit_label) = room_exit_button(self.collab_bridge.is_host());

        let peer_rows: Vec<AnyElement> = self
            .collab_peers
            .iter()
            .map(|p: &RemotePeerView| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(COLLAB_PEER_TEXT_PX))
                    .text_color(g.text)
                    .child(p.info.display_name.clone())
                    .child(
                        div()
                            .text_size(TEXT_XS)
                            .text_color(g.text_muted)
                            .child(peer_role_label(p.info.role)),
                    )
                    .into_any_element()
            })
            .collect();

        div()
            .flex()
            .flex_col()
            .gap(px(COLLAB_SECTION_GAP_PX))
            .when_some(editor_url, |d, url| {
                d.child(
                    Button::new(ID_COLLAB_COPY_EDITOR)
                        .primary()
                        .small()
                        .label(crate::i18n::t("Copiar link Editor"))
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                        }),
                )
            })
            .when_some(viewer_url, |d, url| {
                d.child(
                    Button::new(ID_COLLAB_COPY_VIEWER)
                        .ghost()
                        .small()
                        .label(crate::i18n::t("Copiar link Viewer"))
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                        }),
                )
            })
            .children(peer_rows)
            .child(
                Button::new(exit_id)
                    .danger()
                    .small()
                    .label(crate::i18n::t(exit_label))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.stop_or_leave_collab_room(cx);
                    })),
            )
            .into_any_element()
    }

    fn render_idle_room_section(&self, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let lan_on = self.collab_host_mode == CollabHostMode::LocalLan;
        let localhost_on = self.collab_host_mode == CollabHostMode::Localhost;
        let relay_on = self.collab_host_mode == CollabHostMode::Relay;
        div()
            .flex()
            .flex_col()
            .gap(px(COLLAB_SECTION_GAP_PX))
            .when_some(self.collab_name_input.clone(), |d, inp| {
                d.child(Input::new(&inp).small())
            })
            .child(
                div()
                    .flex()
                    .gap(px(COLLAB_MODE_GAP_PX))
                    .child(
                        Button::new(ID_COLLAB_MODE_LOCAL)
                            .small()
                            .label("LAN")
                            .when(lan_on, ButtonVariants::primary)
                            .when(!lan_on, ButtonVariants::ghost)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.collab_host_mode = CollabHostMode::LocalLan;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new(ID_COLLAB_MODE_LOCALHOST)
                            .small()
                            .label(crate::i18n::t("Só este PC"))
                            .when(localhost_on, ButtonVariants::primary)
                            .when(!localhost_on, ButtonVariants::ghost)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.collab_host_mode = CollabHostMode::Localhost;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new(ID_COLLAB_MODE_RELAY)
                            .small()
                            .label("Relay")
                            .when(relay_on, ButtonVariants::primary)
                            .when(!relay_on, ButtonVariants::ghost)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.collab_host_mode = CollabHostMode::Relay;
                                cx.notify();
                            })),
                    ),
            )
            .when(relay_on, |d| {
                d.when_some(self.collab_relay_input.clone(), |d, inp| {
                    d.child(Input::new(&inp).small())
                })
            })
            .child(
                Button::new(ID_COLLAB_START)
                    .primary()
                    .small()
                    .label(crate::i18n::t("Iniciar sala"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.start_collab_room(window, cx);
                    })),
            )
            .child(div().h(px(COLLAB_DIVIDER_H_PX)).bg(g.edge_soft))
            .when_some(self.collab_join_input.clone(), |d, inp| {
                d.child(Input::new(&inp).small())
            })
            .child(
                Button::new(ID_COLLAB_JOIN)
                    .ghost()
                    .small()
                    .label(crate::i18n::t("Entrar com link"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.join_collab_room(window, cx);
                    })),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        initial_display_name, join_display_name, layout_from_positions, normalize_relay_url,
        parse_join_link, peer_role_label, positions_from_layout, room_exit_button,
    };
    use crate::constants::{
        COLLAB_DEFAULT_GUEST_NAME, COLLAB_DEFAULT_HOST_NAME, COLLAB_MAX_RELAY_URL_LEN,
        ID_COLLAB_LEAVE, ID_COLLAB_STOP,
    };
    use collab::{PeerRole, RoomKey, TablePos};
    use std::collections::HashMap;

    #[::core::prelude::v1::test]
    fn display_names_fall_back_to_role_defaults() {
        assert_eq!(initial_display_name(""), COLLAB_DEFAULT_HOST_NAME);
        assert_eq!(initial_display_name("Ana"), "Ana");
        assert_eq!(join_display_name(""), COLLAB_DEFAULT_GUEST_NAME);
        assert_eq!(join_display_name("Bia"), "Bia");
    }

    #[::core::prelude::v1::test]
    fn join_link_accepts_full_url_and_bare_fragment() {
        let key = RoomKey::generate().unwrap().to_base64url();
        let full = format!("  http://192.168.0.2:3000/#room=r1&t=tok&k={key}\n");
        let parsed = parse_join_link(&full).expect("link completo válido");
        assert_eq!(parsed.room_id, "r1");
        assert_eq!(parsed.token, "tok");
        assert_eq!(parsed.key.as_deref(), Some(key.as_str()));
        let bare = format!("#room=r2&t=tok2&k={key}");
        assert!(parse_join_link(&bare).is_some());
    }

    #[::core::prelude::v1::test]
    fn join_link_rejects_empty_or_incomplete_or_bad_key() {
        assert!(parse_join_link("   ").is_none());
        assert!(parse_join_link("http://host/#t=tok").is_none());
        assert!(parse_join_link("#room=r1").is_none());
        assert!(parse_join_link("#room=r1&t=tok").is_none());
        assert!(parse_join_link("#room=r1&t=tok&k=não-é-chave").is_none());
    }

    #[::core::prelude::v1::test]
    fn relay_url_is_trimmed_and_clamped_to_persistable_length() {
        assert_eq!(
            normalize_relay_url("  wss://relay.example.com  ").as_deref(),
            Some("wss://relay.example.com")
        );
        let max = "a".repeat(COLLAB_MAX_RELAY_URL_LEN);
        assert_eq!(normalize_relay_url(&max), Some(max.clone()));
        assert_eq!(normalize_relay_url(&format!("{max}a")), None);
    }

    #[::core::prelude::v1::test]
    fn layout_round_trips_positions_and_drops_non_finite() {
        let pos = HashMap::from([
            ("users".to_string(), (10.5_f32, -20.0_f32)),
            ("orders".to_string(), (0.0, 300.25)),
        ]);
        let mut layout = layout_from_positions(pos.clone());
        assert_eq!(layout.tables.len(), 2);
        assert!(layout.colors.is_empty() && layout.groups.is_empty());
        assert_eq!(positions_from_layout(&layout), pos);
        layout.tables.insert(
            "ghost".to_string(),
            TablePos {
                x: f64::NAN,
                y: 0.0,
            },
        );
        assert!(!positions_from_layout(&layout).contains_key("ghost"));
    }

    #[::core::prelude::v1::test]
    fn exit_button_and_role_labels() {
        assert_eq!(room_exit_button(true), (ID_COLLAB_STOP, "Encerrar sala"));
        assert_eq!(room_exit_button(false), (ID_COLLAB_LEAVE, "Sair da sala"));
        assert_eq!(peer_role_label(PeerRole::Host), "Host");
        assert_eq!(peer_role_label(PeerRole::Editor), "Editor");
        assert_eq!(peer_role_label(PeerRole::Viewer), "Viewer");
    }
}
