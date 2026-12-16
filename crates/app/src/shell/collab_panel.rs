//! Popover do Modo Ao Vivo (`ID_COLLAB_POPOVER`) e drenagem dos eventos da sala no Desktop GPUI.
//!
//! A sala fica presa à aba em que foi criada/aberta (`collab_doc_id`): só ela recebe texto e
//! layout remotos e publica edições, mesmo que o usuário troque de aba.

use super::collab_p2p::{
    DirectInviteView, JoinTarget, classify_join_link, direct_error_notice, validity_minutes,
};
use super::*;
use crate::collab_bridge::{
    CollabEvent, CollabHostMode, DisconnectReason, FailureKind, HostP2pOptions, RemotePeerView,
    StyleChange,
};
use crate::constants::{
    COLLAB_DEFAULT_GUEST_NAME, COLLAB_DEFAULT_HOST_NAME, COLLAB_DIRECT_ACCEPTED_NOTICE,
    COLLAB_DIVIDER_H_PX, COLLAB_ERR_INVITE_EXPIRED, COLLAB_JOIN_PLACEHOLDER,
    COLLAB_MAX_RELAY_SECRET_LEN, COLLAB_MAX_RELAY_URL_LEN, COLLAB_MODE_GAP_PX,
    COLLAB_MODE_P2P_DIRECT_LABEL, COLLAB_MODE_P2P_RELAY_LABEL, COLLAB_PEER_TEXT_PX, COLLAB_POLL_MS,
    COLLAB_POPOVER_BOTTOM_PX, COLLAB_POPOVER_GAP_PX, COLLAB_POPOVER_LEFT_PX, COLLAB_POPOVER_PAD_PX,
    COLLAB_POPOVER_RADIUS_PX, COLLAB_POPOVER_TITLE_TEXT_PX, COLLAB_POPOVER_W_PX,
    COLLAB_RELAY_PLACEHOLDER, COLLAB_ROLE_EDITOR, COLLAB_ROLE_HOST, COLLAB_ROLE_VIEWER,
    COLLAB_SECTION_GAP_PX, ID_COLLAB_CLOSE, ID_COLLAB_COPY_EDITOR, ID_COLLAB_COPY_VIEWER,
    ID_COLLAB_JOIN, ID_COLLAB_LEAVE, ID_COLLAB_MODE_LOCAL, ID_COLLAB_MODE_LOCALHOST,
    ID_COLLAB_MODE_P2P_DIRECT, ID_COLLAB_MODE_P2P_RELAY, ID_COLLAB_MODE_RELAY, ID_COLLAB_POPOVER,
    ID_COLLAB_START, ID_COLLAB_STOP,
};
use collab::constants::{HASH_PARAM_KEY, HASH_PARAM_ROOM, HASH_PARAM_TOKEN};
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

/// Por que um link colado no campo "Entrar" foi recusado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JoinLinkError {
    /// Campo vazio: nada a fazer, sem aviso.
    Empty,
    /// Tem sala e token, mas falta a chave E2EE `k` (o convidado não conseguiria decifrar).
    MissingKey,
    /// Sem sala/token ou chave malformada.
    Invalid,
}

impl JoinLinkError {
    /// Chave i18n do aviso; `None` para campo vazio.
    const fn notice(self) -> Option<&'static str> {
        match self {
            Self::Empty => None,
            Self::MissingKey => {
                Some("Convite sem a chave de criptografia (k): peça ao Host o link completo")
            }
            Self::Invalid => Some("Link de sala inválido"),
        }
    }
}

/// `true` se o fragmento do convite traz o parâmetro `name` com valor.
fn has_param(raw: &str, name: &str) -> bool {
    let fragment = raw.split_once('#').map_or(raw, |(_, f)| f);
    fragment
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .any(|(k, v)| k == name && !v.is_empty())
}

/// Valida o link colado: exige sala, token e chave `k`.
fn parse_join_link(raw: &str) -> Result<InviteLink, JoinLinkError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(JoinLinkError::Empty);
    }
    let missing_key = has_param(trimmed, HASH_PARAM_ROOM)
        && has_param(trimmed, HASH_PARAM_TOKEN)
        && !has_param(trimmed, HASH_PARAM_KEY);
    if missing_key {
        return Err(JoinLinkError::MissingKey);
    }
    match InviteLink::parse(trimmed) {
        Ok(link) if link.key.is_some() => Ok(link),
        Ok(_) => Err(JoinLinkError::MissingKey),
        Err(_) => Err(JoinLinkError::Invalid),
    }
}

/// URL de relay digitada, aparada; `None` se excede o limite que `settings.txt` aceita.
fn normalize_relay_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    (trimmed.len() <= COLLAB_MAX_RELAY_URL_LEN).then(|| trimmed.to_string())
}

/// Segredo do relay digitado, aparado; `None` se excede o limite que `settings.txt` aceita.
fn normalize_relay_secret(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    (trimmed.len() <= COLLAB_MAX_RELAY_SECRET_LEN).then(|| trimmed.to_string())
}

/// Título da aba nova do convidado: o nome (id) da sala. A aba nunca tem arquivo.
fn guest_tab_title(room_id: &str) -> String {
    crate::i18n::t("Sala {}").replace("{}", room_id)
}

/// Só o estilo (cores/grupos/detalhe) de um layout, sem posições.
fn style_of(layout: &SidecarLayoutSnapshot) -> SidecarLayoutSnapshot {
    SidecarLayoutSnapshot {
        tables: BTreeMap::new(),
        colors: layout.colors.clone(),
        groups: layout.groups.clone(),
        detail: layout.detail.clone(),
    }
}

/// Grupos recolhidos (`groups.<nome>.collapsed`) de um layout da sala.
fn collapsed_of(layout: &SidecarLayoutSnapshot) -> std::collections::BTreeSet<String> {
    layout
        .groups
        .iter()
        .filter(|(_, group)| group.collapsed)
        .map(|(name, _)| name.clone())
        .collect()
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
        detail: schema::DetailConfig::default(),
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
        PeerRole::Host => COLLAB_ROLE_HOST,
        PeerRole::Editor => COLLAB_ROLE_EDITOR,
        PeerRole::Viewer => COLLAB_ROLE_VIEWER,
    }
}

/// Chave i18n (com `{}` para o detalhe técnico) de uma falha da sala.
const fn failure_notice(kind: FailureKind) -> &'static str {
    match kind {
        FailureKind::BindHost => "Não foi possível abrir a porta do Host: {}",
        FailureKind::RelayRegister => "O relay recusou a sala: {}",
    }
}

/// Chave i18n do aviso de fim de sessão; `None` quando uma falha já foi avisada.
const fn disconnect_notice(reason: DisconnectReason) -> Option<&'static str> {
    match reason {
        DisconnectReason::Unauthorized => Some("Convite recusado pela sala (token inválido)"),
        DisconnectReason::RoomFull => Some("A sala está cheia"),
        DisconnectReason::GaveUp => Some("Conexão com a sala perdida"),
        DisconnectReason::Failed => None,
    }
}

/// `true` quando a aba `doc_id` pertence a uma sala ao vivo e este Desktop é convidado
/// (Editor ou Viewer — nunca o Host).
pub(super) const fn is_collab_guest(
    room_active: bool,
    bound_doc: Option<u64>,
    doc_id: Option<u64>,
    is_host: bool,
) -> bool {
    matches!((bound_doc, doc_id), (Some(b), Some(d)) if room_active && !is_host && b == d)
}

/// `true` quando a aba ativa pode disparar Reimportar ou Comparar drift contra um banco:
/// exige documento ativo e proíbe convidado de sala ao vivo (M9 / ticket 16).
pub(super) const fn collab_allows_reimport_or_compare(
    room_active: bool,
    bound_doc: Option<u64>,
    doc_id: Option<u64>,
    is_host: bool,
) -> bool {
    doc_id.is_some() && !is_collab_guest(room_active, bound_doc, doc_id, is_host)
}

/// Persistência é só do Host (ADR 0013): a aba ligada à sala não grava em disco no convidado.
pub(super) const fn collab_blocks_disk(
    room_active: bool,
    bound_doc: Option<u64>,
    doc_id: u64,
    is_host: bool,
) -> bool {
    is_collab_guest(room_active, bound_doc, Some(doc_id), is_host)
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
                    .placeholder(crate::i18n::t("Nome de exibição"))
                    .default_value(initial)
            }));
        }
        if self.collab_join_input.is_none() {
            let join =
                cx.new(|cx| InputState::new(window, cx).placeholder(COLLAB_JOIN_PLACEHOLDER));
            // Enter no campo entra na sala (teclado, sem tocar no botão)
            let sub = cx.subscribe_in(
                &join,
                window,
                |this: &mut Shell, _, ev: &InputEvent, window, cx| {
                    if matches!(ev, InputEvent::PressEnter { .. }) {
                        this.join_collab_room(window, cx);
                    }
                },
            );
            self.subs.push(sub);
            self.collab_join_input = Some(join);
        }
        self.ensure_answer_input(window, cx);
        if self.collab_secret_input.is_none() {
            let secret = self.collab_relay_secret.clone();
            self.collab_secret_input = Some(cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(crate::i18n::t("Segredo do relay (opcional)"))
                    .masked(true)
                    .default_value(secret)
            }));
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

    // ---- aba ligada à sala ----

    /// Índice da aba ligada à sala ativa.
    pub(super) fn collab_doc_index(&self) -> Option<usize> {
        let id = self.collab_doc_id?;
        self.docs.iter().position(|d| d.id == id)
    }

    /// `true` quando `doc_id` é a aba ligada à sala ativa.
    pub(super) fn collab_owns(&self, doc_id: u64) -> bool {
        self.collab_bridge.is_active() && self.collab_doc_id == Some(doc_id)
    }

    /// `true` quando a aba `doc_id` não deve gravar em disco (convidado da sala).
    pub(super) fn collab_blocks_disk(&self, doc_id: u64) -> bool {
        collab_blocks_disk(
            self.collab_bridge.is_active(),
            self.collab_doc_id,
            doc_id,
            self.collab_bridge.is_host(),
        )
    }

    /// `true` quando a aba ativa está ligada a uma sala ao vivo como convidado (não Host).
    pub(super) fn is_collab_guest(&self) -> bool {
        is_collab_guest(
            self.collab_bridge.is_active(),
            self.collab_doc_id,
            self.doc().map(|d| d.id),
            self.collab_bridge.is_host(),
        )
    }

    /// `true` quando a aba ativa pode disparar Reimportar ou Comparar drift.
    pub(super) fn can_reimport_or_compare_drift(&self) -> bool {
        collab_allows_reimport_or_compare(
            self.collab_bridge.is_active(),
            self.collab_doc_id,
            self.doc().map(|d| d.id),
            self.collab_bridge.is_host(),
        )
    }

    /// Viewer só fica somente leitura na aba ligada à sala; as outras abas seguem livres.
    pub(super) fn collab_viewer_lock(&self) -> bool {
        self.collab_bridge.is_viewer()
            && self
                .docs
                .get(self.active)
                .is_some_and(|d| self.collab_doc_id == Some(d.id))
    }

    // ---- ciclo de vida ----

    pub(super) fn start_collab_room(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_collab_prefs_from_inputs(cx);
        let Some(doc_id) = self.docs.get(self.active).map(|d| d.id) else {
            return;
        };
        let (dbml, layout) = self.current_collab_seed(cx);
        let name = initial_display_name(&self.collab_display_name);
        let started = match self.collab_host_mode {
            mode @ (CollabHostMode::Relay | CollabHostMode::P2pRelay) => {
                if self.collab_relay_url.is_empty() {
                    window.push_notification(crate::i18n::t("Informe a URL do relay"), cx);
                    return;
                }
                let secret = self.collab_relay_secret.clone();
                // só a variante P2P liga o upgrade WebRTC (D15); o relay puro segue como na v0.6
                let p2p = HostP2pOptions {
                    enable_p2p: mode == CollabHostMode::P2pRelay,
                    stun_servers: self.collab_p2p.stun_servers.clone(),
                };
                self.collab_bridge.start_relay_host_with_p2p(
                    &self.collab_relay_url,
                    Some(secret.as_str()),
                    &dbml,
                    &layout,
                    &name,
                    p2p,
                )
            }
            CollabHostMode::P2pDirect => self.collab_bridge.start_direct_host(
                &dbml,
                &layout,
                &name,
                self.collab_p2p.stun_servers.clone(),
            ),
            mode => self
                .collab_bridge
                .start_local_host(&dbml, &layout, mode, &name),
        };
        if let Err(err) = started {
            tracing::error!("Failed to start live room: {err:#}");
            window.push_notification(
                crate::i18n::t("Não foi possível iniciar a sala: {}")
                    .replace("{}", &err.to_string()),
                cx,
            );
            return;
        }
        self.collab_doc_id = Some(doc_id);
        self.collab_style = style_of(&layout);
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
        let link = match parse_join_link(&raw_link) {
            Ok(link) => link,
            Err(err) => {
                if let Some(msg) = err.notice() {
                    window.push_notification(crate::i18n::t(msg), cx);
                }
                return;
            }
        };
        let name = join_display_name(&self.collab_display_name).to_string();
        let direct = classify_join_link(&link) == JoinTarget::Direct;
        if direct {
            // sala direta: a assinatura do Host é verificada antes de qualquer socket; o código de
            // resposta aparece inline no popover (que continua aberto)
            if let Err(kind) = self.collab_bridge.join_direct(
                &raw_link,
                &name,
                self.collab_p2p.stun_servers.clone(),
            ) {
                window.push_notification(direct_error_notice(&kind), cx);
                return;
            }
        } else if let Err(err) =
            self.collab_bridge
                .join_link_with_p2p(&raw_link, &name, self.collab_p2p.guest_options())
        {
            tracing::error!("Failed to join live room: {err:#}");
            window.push_notification(crate::i18n::t("Link de sala inválido"), cx);
            return;
        }
        // o convidado SEMPRE ganha uma aba nova, sem arquivo: a aba ativa (e o arquivo dela)
        // nunca é sobrescrita pelo conteúdo da sala, e ao sair ela continua sem arquivo
        self.add_doc(
            String::new(),
            None,
            guest_tab_title(&link.room_id),
            window,
            cx,
        );
        let Some(doc_id) = self.docs.last().map(|d| d.id) else {
            return;
        };
        self.collab_doc_id = Some(doc_id);
        self.collab_style = SidecarLayoutSnapshot::default();
        // convite direto: o popover fica aberto para mostrar o código de resposta
        self.collab_popover_open = direct;
        self.collab_p2p.reset_session();
        self.start_collab_poll(window, cx);
        self.sync_canvas_collab_state(cx);
        cx.notify();
    }

    pub(super) fn stop_or_leave_collab_room(&mut self, cx: &mut Context<Self>) {
        self.collab_bridge.stop_or_leave();
        self.collab_poll_task = None;
        self.reset_collab_session();
        self.sync_canvas_collab_state(cx);
        cx.notify();
    }

    /// Esquece a sessão na UI (a ponte já está inativa).
    fn reset_collab_session(&mut self) {
        self.collab_peers.clear();
        self.collab_host_disconnected = false;
        self.collab_reconnecting = None;
        self.collab_doc_id = None;
        self.collab_style = SidecarLayoutSnapshot::default();
        self.collab_p2p.reset_session();
    }

    fn start_collab_poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let bg = cx.background_executor().clone();
        self.collab_poll_task = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                bg.timer(std::time::Duration::from_millis(COLLAB_POLL_MS))
                    .await;
                let keep_going = this
                    .update_in(cx, |this, window, cx| {
                        this.publish_collab_presence(cx);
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

    /// Presença local da aba ligada → sala (a ponte deduplica e limita a 50 ms).
    fn publish_collab_presence(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.collab_doc_index() else {
            return;
        };
        let draft = self.docs[i].diagram.read(cx).local_awareness();
        self.collab_bridge.push_local_awareness(draft);
    }

    fn drain_collab_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let events = self.collab_bridge.poll_events();
        if events.is_empty() {
            return;
        }
        let mut ended = false;
        for ev in events {
            match ev {
                CollabEvent::Connected { .. } => {
                    self.collab_host_disconnected = false;
                    self.collab_reconnecting = None;
                    // convidado da sala direta conectado: o código de resposta já cumpriu o papel
                    if !self.collab_bridge.is_host() {
                        self.collab_p2p.answer = None;
                    }
                }
                CollabEvent::HostReconnected => {
                    self.collab_host_disconnected = false;
                    self.collab_reconnecting = None;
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
                    self.collab_reconnecting = Some(attempt);
                }
                CollabEvent::Disconnected(reason) => {
                    if let Some(msg) = disconnect_notice(reason) {
                        window.push_notification(crate::i18n::t(msg), cx);
                    }
                    ended = true;
                }
                CollabEvent::RoomClosed => {
                    window.push_notification(crate::i18n::t("A sala foi encerrada"), cx);
                    ended = true;
                }
                // o status vive na ponte (`transport_status`); a UI só relê ao redesenhar
                CollabEvent::TransportStatusChanged(status) => {
                    if status == crate::collab_bridge::TransportStatus::Rtc {
                        self.collab_p2p.retry = None;
                    }
                }
                CollabEvent::DirectReconnecting { attempt, max } => {
                    self.collab_p2p.retry = Some((attempt, max));
                }
                CollabEvent::DirectInvite {
                    upgrade_id,
                    link,
                    role,
                    expires_in_ms,
                } => {
                    self.collab_p2p.invite = Some(DirectInviteView {
                        upgrade_id,
                        link,
                        role,
                        valid_for_min: validity_minutes(expires_in_ms),
                    });
                }
                CollabEvent::DirectInviteExpired { upgrade_id } => {
                    if self
                        .collab_p2p
                        .invite
                        .as_ref()
                        .is_some_and(|i| i.upgrade_id == upgrade_id)
                    {
                        self.collab_p2p.invite = None;
                    }
                    window.push_notification(crate::i18n::t(COLLAB_ERR_INVITE_EXPIRED), cx);
                }
                CollabEvent::DirectAccepted => {
                    // o convite foi consumido (uso único): some o link e o QR
                    self.collab_p2p.invite = None;
                    window.push_notification(crate::i18n::t(COLLAB_DIRECT_ACCEPTED_NOTICE), cx);
                }
                CollabEvent::DirectAnswer { code } => self.collab_p2p.answer = Some(code),
                CollabEvent::DirectFailed(kind) => {
                    window.push_notification(direct_error_notice(&kind), cx);
                }
                CollabEvent::Error(failure) => {
                    tracing::warn!("Collab error: {:?} {}", failure.kind, failure.detail);
                    window.push_notification(
                        crate::i18n::t(failure_notice(failure.kind)).replace("{}", &failure.detail),
                        cx,
                    );
                }
            }
        }
        if ended {
            self.reset_collab_session();
        }
        self.sync_canvas_collab_state(cx);
        cx.notify();
    }

    /// Texto da sala → aba ligada. Substitui o conteúdo (hidratação do convidado inclusive) sem
    /// entrar no undo; só o Host agenda a gravação em disco.
    fn apply_remote_collab_dbml(
        &mut self,
        next_text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(i) = self.collab_doc_index() else {
            return;
        };
        let doc = &mut self.docs[i];
        let editor = doc.editor.clone();
        if editor.read(cx).value().as_ref() == next_text.as_str() {
            return;
        }
        doc.last_text = std::sync::Arc::from(next_text.as_str());
        doc.dirty = doc.last_text.as_ref() != doc.saved_text.as_ref();
        self.suppress_history = true;
        editor.update(cx, |ed, cx| {
            ed.set_value(next_text, window, cx);
        });
        self.suppress_history = false;
        // canvas acompanha; a publicação vira no-op (o texto já é o da sala)
        self.schedule_analysis(&editor, true, cx);
        if self.collab_bridge.is_host() {
            self.schedule_autosave(i, window, cx);
        }
        self.publish_recovery(cx);
    }

    fn apply_remote_collab_layout(
        &mut self,
        layout: &SidecarLayoutSnapshot,
        cx: &mut Context<Self>,
    ) {
        let Some(i) = self.collab_doc_index() else {
            return;
        };
        let canvas = self.docs[i].diagram.clone();
        let positions = positions_from_layout(layout);
        let remote_detail = layout.detail.clone();
        let remote_collapsed = collapsed_of(layout);
        canvas.update(cx, |c, cx| {
            c.merge_remote_positions(&positions, cx);
            if c.collapsed_group_names() != &remote_collapsed {
                c.set_collapsed_groups(remote_collapsed);
                cx.notify();
            }
            if c.detail() != &remote_detail {
                c.set_detail(remote_detail);
                cx.notify();
            }
        });
        // cores de tabela, detalhe e cor/collapse de grupo da sala: o Host os persiste no sidecar
        let style = style_of(layout);
        if style == self.collab_style {
            return;
        }
        self.collab_style = style.clone();
        if let Some(path) = self
            .collab_bridge
            .is_host()
            .then(|| self.docs[i].path.clone())
            .flatten()
        {
            cx.background_executor()
                .spawn(async move {
                    if let Err(err) = crate::session::save_style(&path, &style) {
                        tracing::warn!("Failed to save collab style to sidecar: {err}");
                    }
                })
                .detach();
        }
    }

    /// Estilo do sidecar recarregado do disco (Host) → sala, só o que mudou desde o último estado.
    pub(super) fn publish_collab_style_from_disk(&mut self, i: usize) {
        let Some(path) = self.docs.get(i).and_then(|d| d.path.clone()) else {
            return;
        };
        let style = crate::session::load_style(&path);
        for change in StyleChange::diff(&self.collab_style, &style) {
            self.collab_bridge.push_local_style(change);
        }
        self.collab_style = style;
    }

    /// Publica alteração local do nível de detalhe na sala (quando a aba ativa é a da sala e pode publicar).
    pub(super) fn publish_collab_detail(&mut self, doc_id: u64, detail: &schema::DetailConfig) {
        if !self.collab_owns(doc_id) || !self.collab_bridge.can_publish() {
            return;
        }
        let mut next = self.collab_style.clone();
        next.detail = detail.clone();
        next.detail.normalize();
        for change in StyleChange::diff(&self.collab_style, &next) {
            self.collab_bridge.push_local_style(change);
        }
        self.collab_style = next;
    }

    /// Publica na sala os grupos recolhidos da aba (quando é a da sala e pode publicar). A cor do
    /// grupo continua vindo do estado da sala.
    pub(super) fn publish_collab_collapsed(
        &mut self,
        doc_id: u64,
        collapsed: &std::collections::BTreeSet<String>,
    ) {
        if !self.collab_owns(doc_id) || !self.collab_bridge.can_publish() {
            return;
        }
        let mut next = self.collab_style.clone();
        for (name, group) in &mut next.groups {
            group.collapsed = collapsed.contains(name);
        }
        for name in collapsed {
            next.groups.entry(name.clone()).or_default().collapsed = true;
        }
        for change in StyleChange::diff(&self.collab_style, &next) {
            self.collab_bridge.push_local_style(change);
        }
        self.collab_style = next;
    }

    /// Estado ao vivo no canvas: só a aba ligada mostra a sala; as demais ficam neutras.
    pub(super) fn sync_canvas_collab_state(&self, cx: &mut Context<Self>) {
        let active = self.collab_bridge.is_active();
        let viewer = self.collab_bridge.is_viewer();
        let host_disc = self.collab_host_disconnected;
        for doc in &self.docs {
            let bound = active && self.collab_doc_id == Some(doc.id);
            let peers = if bound {
                self.collab_peers.clone()
            } else {
                Vec::new()
            };
            doc.diagram.update(cx, |c, cx| {
                c.set_collab_state(bound, bound && viewer, bound && host_disc, peers, cx);
            });
        }
    }

    fn current_collab_seed(&self, cx: &Context<Self>) -> (String, SidecarLayoutSnapshot) {
        let Some(doc) = self.docs.get(self.active) else {
            return (String::new(), SidecarLayoutSnapshot::default());
        };
        let dbml = doc.editor.read(cx).value().to_string();
        let mut layout = layout_from_positions(doc.diagram.read(cx).positions_snapshot());
        // cores/grupos do sidecar entram na sala (o Desktop não os edita, mas os peers sim)
        if let Some(path) = doc.path.as_deref() {
            let style = crate::session::load_style(path);
            layout.colors = style.colors;
            layout.groups = style.groups;
        }
        // o recolhimento da sessão é a fonte; a cor do grupo continua vindo do sidecar
        let collapsed = doc.diagram.read(cx).collapsed_group_names();
        for (name, group) in &mut layout.groups {
            group.collapsed = collapsed.contains(name);
        }
        for name in collapsed {
            layout.groups.entry(name.clone()).or_default().collapsed = true;
        }
        layout.detail = doc.diagram.read(cx).detail().clone();
        (dbml, layout)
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
        if let Some(inp) = &self.collab_secret_input
            && let Some(secret) = normalize_relay_secret(&inp.read(cx).value())
        {
            self.collab_relay_secret = secret;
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
            // o popover flutua sobre o canvas: sem isto o clique atravessa, o canvas toma o
            // foco e os campos (link, código de resposta) não recebem digitação nem colagem
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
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
        let reconnecting = self.collab_reconnecting.map(|attempt| {
            crate::i18n::t("Reconectando… (tentativa {})").replace("{}", &attempt.to_string())
        });

        let peer_rows: Vec<AnyElement> = self
            .collab_peers
            .iter()
            .enumerate()
            .map(|(index, p): (usize, &RemotePeerView)| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(COLLAB_PEER_TEXT_PX))
                    .text_color(g.text)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(COLLAB_MODE_GAP_PX))
                            .child(p.info.display_name.clone())
                            .when_some(
                                self.peer_link_icon(g, p, index),
                                gpui_kit::ParentElement::child,
                            ),
                    )
                    .child(
                        div()
                            .text_size(TEXT_XS)
                            .text_color(g.text_muted)
                            .child(peer_role_label(p.info.role)),
                    )
                    .into_any_element()
            })
            .collect();
        let p2p_section = self.render_p2p_session_section(g, cx);

        div()
            .flex()
            .flex_col()
            .gap(px(COLLAB_SECTION_GAP_PX))
            .when_some(reconnecting, |d, text| {
                d.child(
                    div()
                        .text_size(TEXT_XS)
                        .text_color(g.text_muted)
                        .child(text),
                )
            })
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
            .when_some(p2p_section, gpui_kit::ParentElement::child)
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

    fn mode_button(
        &self,
        id: &'static str,
        label: &'static str,
        mode: CollabHostMode,
        cx: &mut Context<Self>,
    ) -> Button {
        let on = self.collab_host_mode == mode;
        Button::new(id)
            .small()
            .label(crate::i18n::t(label))
            .when(on, ButtonVariants::primary)
            .when(!on, ButtonVariants::ghost)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.collab_host_mode = mode;
                cx.notify();
            }))
    }

    fn render_idle_room_section(&self, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let relay_on = self.collab_host_mode.uses_relay();
        let p2p_on = self.collab_host_mode.is_p2p();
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
                    .flex_wrap()
                    .gap(px(COLLAB_MODE_GAP_PX))
                    .child(self.mode_button(
                        ID_COLLAB_MODE_LOCAL,
                        "Rede local",
                        CollabHostMode::LocalLan,
                        cx,
                    ))
                    .child(self.mode_button(
                        ID_COLLAB_MODE_LOCALHOST,
                        "Só esta máquina",
                        CollabHostMode::Localhost,
                        cx,
                    ))
                    .child(self.mode_button(
                        ID_COLLAB_MODE_RELAY,
                        "Relay E2EE",
                        CollabHostMode::Relay,
                        cx,
                    ))
                    .child(self.mode_button(
                        ID_COLLAB_MODE_P2P_RELAY,
                        COLLAB_MODE_P2P_RELAY_LABEL,
                        CollabHostMode::P2pRelay,
                        cx,
                    ))
                    .child(self.mode_button(
                        ID_COLLAB_MODE_P2P_DIRECT,
                        COLLAB_MODE_P2P_DIRECT_LABEL,
                        CollabHostMode::P2pDirect,
                        cx,
                    )),
            )
            // aviso inline (sem modal) só ao escolher P2P: os outros modos não ganham texto novo
            .when(p2p_on, |d| d.child(Self::p2p_ip_notice(g)))
            .when(relay_on, |d| {
                d.when_some(self.collab_relay_input.clone(), |d, inp| {
                    d.child(Input::new(&inp).small())
                })
                .when_some(self.collab_secret_input.clone(), |d, inp| {
                    d.child(Input::new(&inp).small().mask_toggle())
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
        JoinLinkError, collab_allows_reimport_or_compare, collab_blocks_disk, disconnect_notice,
        guest_tab_title, initial_display_name, is_collab_guest, join_display_name,
        layout_from_positions, normalize_relay_secret, normalize_relay_url, parse_join_link,
        peer_role_label, positions_from_layout, room_exit_button, style_of,
    };
    use crate::collab_bridge::DisconnectReason;
    use crate::constants::{
        COLLAB_DEFAULT_GUEST_NAME, COLLAB_DEFAULT_HOST_NAME, COLLAB_MAX_RELAY_URL_LEN,
        COLLAB_ROLE_EDITOR, COLLAB_ROLE_HOST, COLLAB_ROLE_VIEWER, ID_COLLAB_LEAVE, ID_COLLAB_STOP,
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
    fn join_link_accepts_full_url_and_bare_fragment_with_key() {
        let key = RoomKey::generate().unwrap().to_base64url();
        let full = format!("  http://192.168.0.2:3000/#room=r1&t=tok&k={key}\n");
        let parsed = parse_join_link(&full).expect("link completo válido");
        assert_eq!(parsed.room_id, "r1");
        assert_eq!(parsed.token, "tok");
        assert_eq!(parsed.key.as_deref(), Some(key.as_str()));
        assert!(parse_join_link(&format!("#room=r2&t=tok2&k={key}")).is_ok());
    }

    #[::core::prelude::v1::test]
    fn join_link_without_key_is_refused_with_specific_notice() {
        let err = parse_join_link("#room=r2&t=tok2").unwrap_err();
        assert_eq!(err, JoinLinkError::MissingKey);
        assert!(err.notice().is_some_and(|m| m.contains("(k)")));
        assert_eq!(
            parse_join_link("http://h/#room=r2&t=tok2&k=").unwrap_err(),
            JoinLinkError::MissingKey
        );
    }

    #[::core::prelude::v1::test]
    fn join_link_rejects_empty_or_incomplete_or_bad_key() {
        assert_eq!(parse_join_link("   ").unwrap_err(), JoinLinkError::Empty);
        assert_eq!(JoinLinkError::Empty.notice(), None);
        assert_eq!(
            parse_join_link("http://host/#t=tok").unwrap_err(),
            JoinLinkError::Invalid
        );
        assert_eq!(
            parse_join_link("#room=r1").unwrap_err(),
            JoinLinkError::Invalid
        );
        assert_eq!(
            parse_join_link("#room=r1&t=tok&k=não-é-chave").unwrap_err(),
            JoinLinkError::Invalid
        );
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
        assert_eq!(peer_role_label(PeerRole::Host), COLLAB_ROLE_HOST);
        assert_eq!(peer_role_label(PeerRole::Editor), COLLAB_ROLE_EDITOR);
        assert_eq!(peer_role_label(PeerRole::Viewer), COLLAB_ROLE_VIEWER);
    }

    #[::core::prelude::v1::test]
    fn only_the_host_persists_the_bound_document() {
        // convidado: a aba ligada não grava; outras abas e o Host gravam normalmente
        assert!(collab_blocks_disk(true, Some(7), 7, false));
        assert!(!collab_blocks_disk(true, Some(7), 8, false));
        assert!(!collab_blocks_disk(true, Some(7), 7, true));
        assert!(!collab_blocks_disk(false, Some(7), 7, false));
        assert!(!collab_blocks_disk(true, None, 7, false));
    }

    #[::core::prelude::v1::test]
    fn collab_guest_cannot_trigger_reimport_or_compare_drift() {
        // convidado na aba ligada à sala: bloqueado para Reimportar e Comparar drift
        assert!(is_collab_guest(true, Some(7), Some(7), false));
        assert!(!collab_allows_reimport_or_compare(
            true,
            Some(7),
            Some(7),
            false
        ));

        // Host na aba da sala, convidado em outra aba local, ou sem sala ativa: liberado
        assert!(!is_collab_guest(true, Some(7), Some(7), true));
        assert!(collab_allows_reimport_or_compare(
            true,
            Some(7),
            Some(7),
            true
        ));
        assert!(!is_collab_guest(true, Some(7), Some(8), false));
        assert!(collab_allows_reimport_or_compare(
            true,
            Some(7),
            Some(8),
            false
        ));
        assert!(!is_collab_guest(false, Some(7), Some(7), false));
        assert!(collab_allows_reimport_or_compare(
            false,
            Some(7),
            Some(7),
            false
        ));

        // sem aba ativa não há documento para reimportar/comparar
        assert!(!collab_allows_reimport_or_compare(false, None, None, false));
    }

    #[::core::prelude::v1::test]
    fn guest_tab_is_named_after_the_room_and_secret_is_clamped() {
        assert!(guest_tab_title("r0OmId").contains("r0OmId"));
        assert_eq!(normalize_relay_secret("  abc  ").as_deref(), Some("abc"));
        let max = "s".repeat(crate::constants::COLLAB_MAX_RELAY_SECRET_LEN);
        assert_eq!(normalize_relay_secret(&max), Some(max.clone()));
        assert_eq!(normalize_relay_secret(&format!("{max}s")), None);
    }

    #[::core::prelude::v1::test]
    fn style_of_keeps_only_colors_and_groups() {
        let mut layout = layout_from_positions(HashMap::from([("a".to_string(), (1.0, 2.0))]));
        layout.colors.insert("a".into(), "#123456".into());
        let style = style_of(&layout);
        assert!(style.tables.is_empty());
        assert_eq!(style.colors.get("a").map(String::as_str), Some("#123456"));
    }

    #[::core::prelude::v1::test]
    fn startup_failure_is_not_announced_twice() {
        assert!(disconnect_notice(DisconnectReason::Failed).is_none());
        assert!(disconnect_notice(DisconnectReason::GaveUp).is_some());
        assert!(disconnect_notice(DisconnectReason::Unauthorized).is_some());
        assert!(disconnect_notice(DisconnectReason::RoomFull).is_some());
    }
}
