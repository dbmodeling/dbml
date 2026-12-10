//! P2P nas Salas ao Vivo do Desktop (`collab-p2p-webrtc`, fase 7.2): view-models puros (status do
//! transporte, erros da sala direta, QR, visibilidade dos controles) e os trechos de render do
//! popover e da statusbar. Os modos LAN, "só esta máquina" e relay não passam por aqui: nenhum
//! texto novo aparece neles (D15).

use super::*;
use crate::collab_bridge::{
    CollabHostMode, DirectErrorKind, GuestP2pOptions, RemotePeerView, TransportStatus,
};
use crate::constants::{
    COLLAB_ACCEPT_ANSWER_LABEL, COLLAB_ANSWER_PLACEHOLDER, COLLAB_COPY_ANSWER_LABEL,
    COLLAB_COPY_INVITE_LABEL, COLLAB_DIRECT_GUEST_HINT, COLLAB_DIRECT_HOST_HINT,
    COLLAB_DIRECT_INVITE_ROLE_EDITOR, COLLAB_DIRECT_INVITE_ROLE_VIEWER,
    COLLAB_DIRECT_RETRYING_LABEL, COLLAB_ENABLE_P2P_LABEL, COLLAB_ERR_CONNECTION_LOST,
    COLLAB_ERR_DIRECT_OTHER, COLLAB_ERR_DIRECT_RECONNECT_EXHAUSTED, COLLAB_ERR_DIRECT_ROOM_FULL,
    COLLAB_ERR_INVITE_EXPIRED, COLLAB_ERR_INVITE_INVALID, COLLAB_ERR_INVITE_USED,
    COLLAB_FORCE_RELAY_LABEL, COLLAB_INVITE_EDITOR_LABEL, COLLAB_INVITE_VIEWER_LABEL,
    COLLAB_P2P_IP_NOTICE, COLLAB_PEER_LINK_TOOLTIP, COLLAB_QR_BOX_PX, COLLAB_QR_MAX_MODULE_PX,
    COLLAB_QR_MIN_MODULE_PX, COLLAB_QR_QUIET_MODULES, COLLAB_SECTION_GAP_PX, COLLAB_STATUS_GAP_PX,
    COLLAB_STATUS_ICON_PX, COLLAB_TRANSPORT_CONNECTING_LABEL, COLLAB_TRANSPORT_RTC_LABEL,
    COLLAB_TRANSPORT_WS_LABEL, ID_COLLAB_ACCEPT_ANSWER, ID_COLLAB_COPY_ANSWER,
    ID_COLLAB_COPY_INVITE, ID_COLLAB_FORCE_RELAY, ID_COLLAB_INVITE_EDITOR, ID_COLLAB_INVITE_VIEWER,
    ID_COLLAB_PEER_LINK, ID_COLLAB_TOGGLE_P2P, ID_STATUS_COLLAB_TRANSPORT,
};
use crate::constants::{
    COLLAB_DIRECT_INVITE_VALIDITY, COLLAB_DIRECT_NO_TOGGLE_NOTICE, COLLAB_DIRECT_ONLY_NOTICE,
    COLLAB_FORCE_RELAY_DONE_NOTICE, COLLAB_LEAVE_FIRST_NOTICE, COLLAB_NO_ROOM_NOTICE,
    COLLAB_NOT_P2P_NOTICE, COLLAB_P2P_DISABLED_NOTICE, COLLAB_P2P_ENABLED_NOTICE,
    COLLAB_P2P_PREF_OFF_NOTICE, COLLAB_P2P_PREF_ON_NOTICE, MS_PER_MINUTE,
};
use collab::{InviteLink, PeerRole};
use qrcode::{Color, EcLevel, QrCode};

// ---- estado ----

/// Convite direto emitido pelo Host e ainda não respondido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DirectInviteView {
    /// Identificador do convite (casa com o evento de expiração).
    pub upgrade_id: String,
    /// Link completo com `#o=`/`#os=`.
    pub link: String,
    /// Papel do convidado.
    pub role: PeerRole,
    /// Validade restante no momento da emissão, em minutos (arredondada para cima).
    pub valid_for_min: u64,
}

/// Preferências e estado de tela do P2P (preferências persistem; o resto vive só na sessão).
pub(super) struct CollabP2pState {
    /// `collab.p2p.allowAsGuest`.
    pub allow_as_guest: bool,
    /// `collab.p2p.stunServers`.
    pub stun_servers: Vec<String>,
    /// Convite direto pendente (Host da sala direta).
    pub invite: Option<DirectInviteView>,
    /// Código de resposta a devolver ao Host (convidado da sala direta).
    pub answer: Option<String>,
    /// Campo inline "Colar código de resposta" (Host).
    pub answer_input: Option<Entity<InputState>>,
    /// Retentativa automática em curso (convidado da sala direta): `(tentativa, total)`.
    pub retry: Option<(u32, u32)>,
}

impl CollabP2pState {
    pub(super) fn from_prefs(allow_as_guest: bool, stun_servers: Vec<String>) -> Self {
        Self {
            allow_as_guest,
            stun_servers,
            invite: None,
            answer: None,
            answer_input: None,
            retry: None,
        }
    }

    /// Esquece convite e resposta da sessão que acabou.
    pub(super) fn reset_session(&mut self) {
        self.invite = None;
        self.answer = None;
        self.retry = None;
    }

    /// Opções de P2P ao entrar numa sala como convidado.
    pub(super) fn guest_options(&self) -> GuestP2pOptions {
        GuestP2pOptions {
            allow_p2p: self.allow_as_guest,
            stun_servers: self.stun_servers.clone(),
        }
    }
}

// ---- lógica pura (testável sem janela) ----

/// Texto do status do transporte (chave i18n).
pub(super) const fn transport_label(status: TransportStatus) -> &'static str {
    match status {
        TransportStatus::Rtc => COLLAB_TRANSPORT_RTC_LABEL,
        TransportStatus::Connecting => COLLAB_TRANSPORT_CONNECTING_LABEL,
        TransportStatus::Ws => COLLAB_TRANSPORT_WS_LABEL,
    }
}

/// Texto do status (i18n já aplicado): durante uma retentativa da sala direta mostra
/// "Tentando de novo (2/3)…" no lugar de "Conectando…".
pub(super) fn transport_text(status: TransportStatus, retry: Option<(u32, u32)>) -> String {
    match retry {
        Some((attempt, max)) if status != TransportStatus::Rtc => {
            crate::i18n::t(COLLAB_DIRECT_RETRYING_LABEL)
                .replacen("{}", &attempt.to_string(), 1)
                .replacen("{}", &max.to_string(), 1)
        }
        _ => crate::i18n::t(transport_label(status)).to_string(),
    }
}

/// Ícone do status do transporte.
pub(super) const fn transport_icon(status: TransportStatus) -> IconName {
    match status {
        TransportStatus::Rtc => IconName::Link,
        TransportStatus::Connecting => IconName::RefreshCw,
        TransportStatus::Ws => IconName::PlugZap,
    }
}

/// Numa sala direta não existe relay: o status nunca é "Via relay", só "Conectando" até o link abrir.
pub(super) const fn display_transport(
    direct_room: bool,
    status: TransportStatus,
) -> TransportStatus {
    match (direct_room, status) {
        (true, TransportStatus::Ws) => TransportStatus::Connecting,
        (_, other) => other,
    }
}

/// A sessão tem P2P (Sala P2P com relay, Sala P2P direta ou convidado de uma delas)?
/// Só nelas aparece o status; LAN, "só esta máquina" e relay puro ficam como na v0.6.
pub(super) const fn session_is_p2p(direct_room: bool, can_toggle: bool, p2p_enabled: bool) -> bool {
    direct_room || can_toggle || p2p_enabled
}

/// Aviso inline "os participantes veem seu IP": enquanto o P2P estiver ligado na sessão.
pub(super) const fn session_shows_ip_notice(direct_room: bool, p2p_enabled: bool) -> bool {
    direct_room || p2p_enabled
}

/// Qual botão de controle de P2P a sessão mostra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum P2pControl {
    /// Nenhum (sala sem P2P ou sala direta, que não tem relay para onde voltar).
    None,
    /// "Forçar via relay".
    ForceRelay,
    /// "Reativar conexão direta (P2P)".
    Enable,
}

pub(super) const fn p2p_control(
    direct_room: bool,
    can_toggle: bool,
    p2p_enabled: bool,
) -> P2pControl {
    match (direct_room, can_toggle, p2p_enabled) {
        (true, _, _) | (_, false, _) => P2pControl::None,
        (false, true, true) => P2pControl::ForceRelay,
        (false, true, false) => P2pControl::Enable,
    }
}

/// Ícone de link direto por participante: o Host sabe por slot; o convidado só tem link com o Host.
pub(super) fn peer_shows_direct_link(
    peer: &RemotePeerView,
    viewer_is_host: bool,
    status: TransportStatus,
) -> bool {
    if viewer_is_host {
        peer.direct_link
    } else {
        peer.info.role == PeerRole::Host && status == TransportStatus::Rtc
    }
}

/// O texto colado é um convite direto (`#o=`) ou um link de sala comum?
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum JoinTarget {
    /// Link de Host/relay (WebSocket).
    Standard,
    /// Convite de sala direta: devolve um código de resposta.
    Direct,
}

pub(super) fn classify_join_link(link: &InviteLink) -> JoinTarget {
    if link.offer.is_some() {
        JoinTarget::Direct
    } else {
        JoinTarget::Standard
    }
}

/// Minutos (arredondando para cima, mínimo 1) de uma validade em milissegundos.
pub(super) const fn validity_minutes(expires_in_ms: u64) -> u64 {
    let minutes = expires_in_ms.div_ceil(MS_PER_MINUTE);
    if minutes == 0 { 1 } else { minutes }
}

/// Texto (i18n já aplicado) de uma falha da sala direta.
pub(super) fn direct_error_notice(kind: &DirectErrorKind) -> String {
    match kind {
        DirectErrorKind::InviteUsed => crate::i18n::t(COLLAB_ERR_INVITE_USED).to_string(),
        DirectErrorKind::InviteExpired => crate::i18n::t(COLLAB_ERR_INVITE_EXPIRED).to_string(),
        DirectErrorKind::InviteInvalid => crate::i18n::t(COLLAB_ERR_INVITE_INVALID).to_string(),
        DirectErrorKind::ConnectionLost => crate::i18n::t(COLLAB_ERR_CONNECTION_LOST).to_string(),
        DirectErrorKind::ReconnectExhausted => {
            crate::i18n::t(COLLAB_ERR_DIRECT_RECONNECT_EXHAUSTED).to_string()
        }
        DirectErrorKind::RoomFull => crate::i18n::t(COLLAB_ERR_DIRECT_ROOM_FULL).to_string(),
        DirectErrorKind::Other(detail) => {
            crate::i18n::t(COLLAB_ERR_DIRECT_OTHER).replace("{}", detail)
        }
    }
}

/// Modo de hospedagem preselecionado por "Colaboração: hospedar sala P2P": com relay configurado,
/// a variante com relay de sinalização; sem relay, a direta.
pub(super) fn preferred_p2p_mode(relay_url: &str) -> CollabHostMode {
    if relay_url.trim().is_empty() {
        CollabHostMode::P2pDirect
    } else {
        CollabHostMode::P2pRelay
    }
}

// ---- QR ----

/// Matriz de módulos de um QR (`true` = escuro).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct QrGrid {
    pub width: usize,
    pub dark: Vec<bool>,
}

/// QR do texto (correção `L`: o convite direto é longo e o canal é uma tela, não papel).
/// `None` se o texto não cabe no maior QR.
pub(super) fn qr_grid(text: &str) -> Option<QrGrid> {
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::L).ok()?;
    Some(QrGrid {
        width: code.width(),
        dark: code
            .to_colors()
            .into_iter()
            .map(|c| c == Color::Dark)
            .collect(),
    })
}

/// Lado de cada módulo para o QR caber em [`COLLAB_QR_BOX_PX`] (inteiro, entre o mínimo e o máximo).
pub(super) fn qr_module_px(width: usize) -> f32 {
    let total = width + 2 * COLLAB_QR_QUIET_MODULES;
    let total = f32::from(u16::try_from(total).unwrap_or(u16::MAX));
    (COLLAB_QR_BOX_PX / total)
        .floor()
        .clamp(COLLAB_QR_MIN_MODULE_PX, COLLAB_QR_MAX_MODULE_PX)
}

/// QR desenhado como grade de quadrados (um `paint_quad` por módulo escuro) sobre fundo claro com
/// margem: nenhuma imagem é gerada nem decodificada.
fn qr_element(grid: &QrGrid) -> AnyElement {
    let module = qr_module_px(grid.width);
    let quiet = COLLAB_QR_QUIET_MODULES;
    let cells = grid.width + 2 * quiet;
    let side = module * f32::from(u16::try_from(cells).unwrap_or(u16::MAX));
    let dark: Vec<(f32, f32)> = grid
        .dark
        .iter()
        .enumerate()
        .filter(|(_, d)| **d)
        .map(|(i, _)| {
            let (row, col) = (i / grid.width, i % grid.width);
            (
                module * f32::from(u16::try_from(col + quiet).unwrap_or(u16::MAX)),
                module * f32::from(u16::try_from(row + quiet).unwrap_or(u16::MAX)),
            )
        })
        .collect();
    div()
        .w(px(side))
        .h(px(side))
        .flex_none()
        .bg(gpui_kit::white())
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    for &(x, y) in &dark {
                        window.paint_quad(fill(
                            Bounds::new(
                                bounds.origin + point(px(x), px(y)),
                                size(px(module), px(module)),
                            ),
                            gpui_kit::black(),
                        ));
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

// ---- render ----

impl Shell {
    /// Texto inline de privacidade, sem modal.
    pub(super) fn p2p_ip_notice(g: &Glass) -> Div {
        div()
            .text_size(TEXT_XS)
            .text_color(g.warning)
            .child(crate::i18n::t(COLLAB_P2P_IP_NOTICE))
    }

    /// Linha "ícone + status do transporte" do painel da sala.
    pub(super) fn transport_status_row(&self, g: &Glass) -> Div {
        let status = display_transport(
            self.collab_bridge.is_direct_room(),
            self.collab_bridge.transport_status(),
        );
        div()
            .flex()
            .items_center()
            .gap(px(COLLAB_STATUS_GAP_PX))
            .text_size(TEXT_XS)
            .text_color(g.text_muted)
            .child(Icon::new(transport_icon(status)).size(px(COLLAB_STATUS_ICON_PX)))
            .child(transport_text(status, self.collab_p2p.retry))
    }

    /// Chip do status do transporte na statusbar (só em sala com P2P).
    pub(in crate::shell) fn collab_status_chip(&self, g: &Glass) -> Option<AnyElement> {
        let bridge = &self.collab_bridge;
        if !bridge.is_active()
            || !session_is_p2p(
                bridge.is_direct_room(),
                bridge.can_toggle_p2p(),
                bridge.p2p_enabled(),
            )
        {
            return None;
        }
        let status = display_transport(bridge.is_direct_room(), bridge.transport_status());
        let label = SharedString::from(transport_text(status, self.collab_p2p.retry));
        let color = if status == TransportStatus::Rtc {
            g.ok
        } else {
            g.text_muted
        };
        Some(
            div()
                .id(ID_STATUS_COLLAB_TRANSPORT)
                .role(Role::Status)
                .aria_label(label.clone())
                .flex()
                .items_center()
                .gap(px(COLLAB_STATUS_GAP_PX))
                .text_color(color)
                .child(Icon::new(transport_icon(status)).size(px(COLLAB_STATUS_ICON_PX)))
                .child(label)
                .into_any_element(),
        )
    }

    /// Ícone de link direto ao lado do nome do participante.
    pub(super) fn peer_link_icon(
        &self,
        g: &Glass,
        peer: &RemotePeerView,
        index: usize,
    ) -> Option<AnyElement> {
        peer_shows_direct_link(
            peer,
            self.collab_bridge.is_host(),
            self.collab_bridge.transport_status(),
        )
        .then(|| {
            div()
                .id((ID_COLLAB_PEER_LINK, index))
                .tooltip(move |window, cx| {
                    Tooltip::new(crate::i18n::t(COLLAB_PEER_LINK_TOOLTIP)).build(window, cx)
                })
                .child(
                    Icon::new(IconName::Link)
                        .size(px(COLLAB_STATUS_ICON_PX))
                        .text_color(g.ok),
                )
                .into_any_element()
        })
    }

    /// Controles de P2P da sessão ativa: aviso de IP, status, forçar relay/reativar e, na sala
    /// direta, convites e resposta.
    pub(super) fn render_p2p_session_section(
        &self,
        g: &Glass,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let bridge = &self.collab_bridge;
        let (direct, can_toggle, enabled) = (
            bridge.is_direct_room(),
            bridge.can_toggle_p2p(),
            bridge.p2p_enabled(),
        );
        if !session_is_p2p(direct, can_toggle, enabled) {
            return None;
        }
        let control = match p2p_control(direct, can_toggle, enabled) {
            P2pControl::None => None,
            P2pControl::ForceRelay => Some((ID_COLLAB_FORCE_RELAY, COLLAB_FORCE_RELAY_LABEL)),
            P2pControl::Enable => Some((ID_COLLAB_TOGGLE_P2P, COLLAB_ENABLE_P2P_LABEL)),
        };
        let toggle_to = control.map(|(id, _)| id == ID_COLLAB_TOGGLE_P2P);
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(COLLAB_SECTION_GAP_PX))
                .when(session_shows_ip_notice(direct, enabled), |d| {
                    d.child(Self::p2p_ip_notice(g))
                })
                .child(self.transport_status_row(g))
                .when_some(control.zip(toggle_to), |d, ((id, label), enable)| {
                    d.child(
                        Button::new(id)
                            .ghost()
                            .small()
                            .label(crate::i18n::t(label))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.collab_bridge.set_p2p_enabled(enable);
                                cx.notify();
                            })),
                    )
                })
                .when(bridge.is_direct_host(), |d| {
                    d.child(self.render_direct_host_section(g, cx))
                })
                .when(direct && !bridge.is_host(), |d| {
                    d.when_some(
                        self.render_direct_guest_section(g, cx),
                        gpui_kit::ParentElement::child,
                    )
                })
                .into_any_element(),
        )
    }

    fn render_direct_host_section(&self, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let invite = self.collab_p2p.invite.clone();
        let qr = invite.as_ref().and_then(|i| qr_grid(&i.link));
        div()
            .flex()
            .flex_col()
            .gap(px(COLLAB_SECTION_GAP_PX))
            .child(
                div()
                    .text_size(TEXT_XS)
                    .text_color(g.text_muted)
                    .child(crate::i18n::t(COLLAB_DIRECT_HOST_HINT)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(COLLAB_SECTION_GAP_PX))
                    .child(
                        Button::new(ID_COLLAB_INVITE_EDITOR)
                            .primary()
                            .small()
                            .label(crate::i18n::t(COLLAB_INVITE_EDITOR_LABEL))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.collab_bridge.create_direct_invite(PeerRole::Editor);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new(ID_COLLAB_INVITE_VIEWER)
                            .ghost()
                            .small()
                            .label(crate::i18n::t(COLLAB_INVITE_VIEWER_LABEL))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.collab_bridge.create_direct_invite(PeerRole::Viewer);
                                cx.notify();
                            })),
                    ),
            )
            .when_some(invite, |d, invite| {
                let role_label = if invite.role == PeerRole::Viewer {
                    COLLAB_DIRECT_INVITE_ROLE_VIEWER
                } else {
                    COLLAB_DIRECT_INVITE_ROLE_EDITOR
                };
                let link = invite.link;
                let validity = crate::i18n::t(COLLAB_DIRECT_INVITE_VALIDITY)
                    .replace("{}", &invite.valid_for_min.to_string());
                d.child(
                    div()
                        .text_size(TEXT_XS)
                        .text_color(g.text_muted)
                        .child(format!("{} · {validity}", crate::i18n::t(role_label))),
                )
                .child(
                    Button::new(ID_COLLAB_COPY_INVITE)
                        .primary()
                        .small()
                        .label(crate::i18n::t(COLLAB_COPY_INVITE_LABEL))
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
                        }),
                )
                .when_some(qr, |d, grid| d.child(qr_element(&grid)))
            })
            .when_some(self.collab_p2p.answer_input.clone(), |d, inp| {
                d.child(Input::new(&inp).small()).child(
                    Button::new(ID_COLLAB_ACCEPT_ANSWER)
                        .ghost()
                        .small()
                        .label(crate::i18n::t(COLLAB_ACCEPT_ANSWER_LABEL))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.accept_direct_answer_from_input(window, cx);
                        })),
                )
            })
            .into_any_element()
    }

    fn render_direct_guest_section(&self, g: &Glass, cx: &mut Context<Self>) -> Option<AnyElement> {
        let code = self.collab_p2p.answer.clone()?;
        let qr = qr_grid(&code);
        let copy = code.clone();
        let _ = cx;
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(COLLAB_SECTION_GAP_PX))
                .child(
                    div()
                        .text_size(TEXT_XS)
                        .text_color(g.text_muted)
                        .child(crate::i18n::t(COLLAB_DIRECT_GUEST_HINT)),
                )
                .child(
                    Button::new(ID_COLLAB_COPY_ANSWER)
                        .primary()
                        .small()
                        .label(crate::i18n::t(COLLAB_COPY_ANSWER_LABEL))
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                        }),
                )
                .when_some(qr, |d, grid| d.child(qr_element(&grid)))
                .into_any_element(),
        )
    }

    /// Cria o campo inline "Colar código de resposta" (e Enter aceita).
    pub(super) fn ensure_answer_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.collab_p2p.answer_input.is_some() {
            return;
        }
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::i18n::t(COLLAB_ANSWER_PLACEHOLDER))
        });
        let sub = cx.subscribe_in(
            &input,
            window,
            |this: &mut Shell, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.accept_direct_answer_from_input(window, cx);
                }
            },
        );
        self.subs.push(sub);
        self.collab_p2p.answer_input = Some(input);
    }

    /// Entrega ao Host o código colado no campo e limpa o campo.
    pub(super) fn accept_direct_answer_from_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(input) = self.collab_p2p.answer_input.clone() else {
            return;
        };
        let code = input.read(cx).value().to_string();
        if code.trim().is_empty() {
            return;
        }
        self.collab_bridge.accept_direct_answer(&code);
        input.update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }
}

// ---- comandos da palette (teclado, sem modal) ----

impl Shell {
    fn open_collab_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.collab_popover_open = true;
        self.ensure_collab_inputs(window, cx);
        cx.notify();
    }

    fn notify_collab(window: &mut Window, text: &'static str, cx: &mut Context<Self>) {
        window.push_notification(crate::i18n::t(text), cx);
    }

    /// "Colaboração: hospedar sala P2P": abre o popover com a variante P2P preselecionada (e o
    /// aviso de IP visível); o usuário confirma em "Iniciar sala".
    pub(super) fn collab_host_p2p_room(
        &mut self,
        _: &CollabHostP2pRoom,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.collab_host_mode = preferred_p2p_mode(&self.collab_relay_url);
        self.open_collab_popover(window, cx);
    }

    /// "Colaboração: alternar conexão direta (P2P)": na sala ativa liga/desliga o P2P; sem sala,
    /// alterna `collab.p2p.allowAsGuest` (preferência ao entrar em salas).
    pub(super) fn collab_toggle_p2p(
        &mut self,
        _: &CollabToggleP2p,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.collab_bridge.is_active() {
            self.collab_p2p.allow_as_guest = !self.collab_p2p.allow_as_guest;
            self.save_prefs();
            let text = if self.collab_p2p.allow_as_guest {
                COLLAB_P2P_PREF_ON_NOTICE
            } else {
                COLLAB_P2P_PREF_OFF_NOTICE
            };
            Self::notify_collab(window, text, cx);
        } else if self.collab_bridge.is_direct_room() {
            Self::notify_collab(window, COLLAB_DIRECT_NO_TOGGLE_NOTICE, cx);
        } else if !self.collab_bridge.can_toggle_p2p() {
            Self::notify_collab(window, COLLAB_NOT_P2P_NOTICE, cx);
        } else {
            let next = !self.collab_bridge.p2p_enabled();
            self.collab_bridge.set_p2p_enabled(next);
            let text = if next {
                COLLAB_P2P_ENABLED_NOTICE
            } else {
                COLLAB_P2P_DISABLED_NOTICE
            };
            Self::notify_collab(window, text, cx);
        }
        cx.notify();
    }

    /// "Colaboração: forçar via relay".
    pub(super) fn collab_force_relay(
        &mut self,
        _: &CollabForceRelay,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let bridge = &self.collab_bridge;
        let text = if !bridge.is_active() {
            COLLAB_NO_ROOM_NOTICE
        } else if bridge.is_direct_room() {
            COLLAB_DIRECT_NO_TOGGLE_NOTICE
        } else if !bridge.can_toggle_p2p() {
            COLLAB_NOT_P2P_NOTICE
        } else {
            self.collab_bridge.force_relay();
            COLLAB_FORCE_RELAY_DONE_NOTICE
        };
        Self::notify_collab(window, text, cx);
        cx.notify();
    }

    /// "Colaboração: convidar sem servidor": na sala direta gera o convite (texto + QR no
    /// popover); sem sala, preseleciona "Sala P2P direta" para o usuário iniciar.
    pub(super) fn collab_invite_direct(
        &mut self,
        _: &CollabInviteDirect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.collab_bridge.is_direct_host() {
            self.collab_bridge.create_direct_invite(PeerRole::Editor);
        } else if self.collab_bridge.is_active() {
            Self::notify_collab(window, COLLAB_DIRECT_ONLY_NOTICE, cx);
        } else {
            self.collab_host_mode = CollabHostMode::P2pDirect;
        }
        self.open_collab_popover(window, cx);
    }

    /// "Colaboração: aceitar resposta de convidado": foca o campo "Colar código de resposta" e,
    /// se ele já tiver o código, aceita.
    pub(super) fn collab_accept_answer(
        &mut self,
        _: &CollabAcceptAnswer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.collab_bridge.is_direct_host() {
            Self::notify_collab(window, COLLAB_DIRECT_ONLY_NOTICE, cx);
            return;
        }
        self.open_collab_popover(window, cx);
        let Some(input) = self.collab_p2p.answer_input.clone() else {
            return;
        };
        if input.read(cx).value().trim().is_empty() {
            let handle = input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        } else {
            self.accept_direct_answer_from_input(window, cx);
        }
    }

    /// "Colaboração: entrar em sala": foca o campo do convite (link normal ou convite direto) e,
    /// se ele já tiver texto, entra (no convite direto o código de resposta aparece inline).
    pub(super) fn collab_join_room(
        &mut self,
        _: &CollabJoinRoom,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.collab_bridge.is_active() {
            Self::notify_collab(window, COLLAB_LEAVE_FIRST_NOTICE, cx);
            return;
        }
        self.open_collab_popover(window, cx);
        let Some(input) = self.collab_join_input.clone() else {
            return;
        };
        if input.read(cx).value().trim().is_empty() {
            let handle = input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        } else {
            self.join_collab_room(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use collab::PeerInfo;

    fn peer(role: PeerRole, direct_link: bool) -> RemotePeerView {
        RemotePeerView {
            info: PeerInfo {
                peer_id: "p1".into(),
                display_name: "Ana".into(),
                color: "#60a5fa".into(),
                role,
                capabilities: Vec::new(),
            },
            awareness: None,
            direct_link,
        }
    }

    #[::core::prelude::v1::test]
    fn transport_labels_follow_the_ux_contract() {
        assert_eq!(transport_label(TransportStatus::Rtc), "Direto (P2P)");
        assert_eq!(
            transport_label(TransportStatus::Connecting),
            "Conectando direto…"
        );
        assert_eq!(transport_label(TransportStatus::Ws), "Via relay");
    }

    #[::core::prelude::v1::test]
    fn direct_room_never_shows_via_relay() {
        assert_eq!(
            display_transport(true, TransportStatus::Ws),
            TransportStatus::Connecting
        );
        assert_eq!(
            display_transport(true, TransportStatus::Rtc),
            TransportStatus::Rtc
        );
        assert_eq!(
            display_transport(false, TransportStatus::Ws),
            TransportStatus::Ws
        );
    }

    #[::core::prelude::v1::test]
    fn plain_rooms_get_no_p2p_ui() {
        // LAN/túnel/relay (v0.6): sem P2P, sem aviso, sem botão, sem chip na statusbar
        assert!(!session_is_p2p(false, false, false));
        assert!(!session_shows_ip_notice(false, false));
        assert_eq!(p2p_control(false, false, false), P2pControl::None);
    }

    #[::core::prelude::v1::test]
    fn p2p_sessions_show_notice_and_the_right_control() {
        // Sala P2P com relay (Host ou convidado com #h=)
        assert!(session_is_p2p(false, true, true));
        assert!(session_shows_ip_notice(false, true));
        assert_eq!(p2p_control(false, true, true), P2pControl::ForceRelay);
        // depois de forçar o relay: oferece reativar, sem repetir o aviso de IP
        assert!(session_is_p2p(false, true, false));
        assert!(!session_shows_ip_notice(false, false));
        assert_eq!(p2p_control(false, true, false), P2pControl::Enable);
        // sala direta: aviso sempre, nenhum botão (não há relay para onde voltar)
        assert!(session_shows_ip_notice(true, true));
        assert_eq!(p2p_control(true, false, true), P2pControl::None);
    }

    #[::core::prelude::v1::test]
    fn direct_link_icon_is_per_participant() {
        // Host: vem do slot de cada participante
        assert!(peer_shows_direct_link(
            &peer(PeerRole::Editor, true),
            true,
            TransportStatus::Rtc
        ));
        assert!(!peer_shows_direct_link(
            &peer(PeerRole::Editor, false),
            true,
            TransportStatus::Rtc
        ));
        // convidado: só tem link direto com o Host, e só com o transporte em RTC
        assert!(peer_shows_direct_link(
            &peer(PeerRole::Host, false),
            false,
            TransportStatus::Rtc
        ));
        assert!(!peer_shows_direct_link(
            &peer(PeerRole::Host, false),
            false,
            TransportStatus::Ws
        ));
        assert!(!peer_shows_direct_link(
            &peer(PeerRole::Editor, true),
            false,
            TransportStatus::Rtc
        ));
    }

    #[::core::prelude::v1::test]
    fn direct_errors_use_the_exact_contract_texts() {
        assert_eq!(
            direct_error_notice(&DirectErrorKind::InviteUsed),
            "Convite já usado"
        );
        assert_eq!(
            direct_error_notice(&DirectErrorKind::InviteExpired),
            "Convite expirado — gere um novo"
        );
        assert_eq!(
            direct_error_notice(&DirectErrorKind::InviteInvalid),
            "Convite inválido ou adulterado"
        );
        assert_eq!(
            direct_error_notice(&DirectErrorKind::ConnectionLost),
            "Conexão perdida — peça um novo convite"
        );
        assert!(direct_error_notice(&DirectErrorKind::Other("boom".into())).contains("boom"));
        assert_eq!(
            direct_error_notice(&DirectErrorKind::ReconnectExhausted),
            "Não foi possível conectar. Gere um convite novo."
        );
    }

    #[::core::prelude::v1::test]
    fn direct_retry_replaces_connecting_until_the_link_reopens() {
        assert_eq!(
            transport_text(TransportStatus::Connecting, Some((2, 3))),
            "Tentando de novo (2/3)…"
        );
        assert_eq!(
            transport_text(TransportStatus::Connecting, None),
            crate::i18n::t(COLLAB_TRANSPORT_CONNECTING_LABEL)
        );
        // reaberto: o resto da retentativa não aparece mais
        assert_eq!(
            transport_text(TransportStatus::Rtc, Some((2, 3))),
            crate::i18n::t(COLLAB_TRANSPORT_RTC_LABEL)
        );
    }

    #[::core::prelude::v1::test]
    fn join_link_with_offer_is_a_direct_invite() {
        let mut link = InviteLink::parse(&format!(
            "#room=r1&t=tok&k={}",
            collab::RoomKey::generate().unwrap().to_base64url()
        ))
        .unwrap();
        assert_eq!(classify_join_link(&link), JoinTarget::Standard);
        link.offer = Some("abc".into());
        assert_eq!(classify_join_link(&link), JoinTarget::Direct);
    }

    #[::core::prelude::v1::test]
    fn host_p2p_command_prefers_relay_variant_only_when_a_relay_is_configured() {
        assert_eq!(preferred_p2p_mode(""), CollabHostMode::P2pDirect);
        assert_eq!(preferred_p2p_mode("   "), CollabHostMode::P2pDirect);
        assert_eq!(
            preferred_p2p_mode("wss://relay.example.com"),
            CollabHostMode::P2pRelay
        );
        assert!(CollabHostMode::P2pRelay.is_p2p() && CollabHostMode::P2pDirect.is_p2p());
        assert!(!CollabHostMode::LocalLan.is_p2p() && !CollabHostMode::Relay.is_p2p());
        assert!(CollabHostMode::P2pRelay.uses_relay() && CollabHostMode::Relay.uses_relay());
        assert!(!CollabHostMode::P2pDirect.uses_relay());
    }

    #[::core::prelude::v1::test]
    fn qr_fits_a_long_direct_invite_inside_the_popover() {
        // convite direto realista: 6 params base64url (~600 caracteres)
        let invite = format!(
            "#room={}&t={}&k={}&h={}&o={}&os={}",
            "r".repeat(22),
            "t".repeat(43),
            "k".repeat(43),
            "h".repeat(44),
            "o".repeat(320),
            "s".repeat(86)
        );
        let grid = qr_grid(&invite).expect("o convite cabe no QR");
        assert_eq!(grid.dark.len(), grid.width * grid.width);
        assert!(grid.dark.iter().any(|d| *d) && grid.dark.iter().any(|d| !*d));
        let total = qr_module_px(grid.width) * (grid.width + 2 * COLLAB_QR_QUIET_MODULES) as f32;
        assert!(
            total <= COLLAB_QR_BOX_PX + f32::EPSILON,
            "QR de {total}px estoura o popover"
        );
        // o código de resposta é menor e ganha módulos maiores
        let answer = qr_grid(&format!("dbml-answer:{}", "a".repeat(320))).unwrap();
        assert!(answer.width < grid.width);
        assert!(qr_module_px(answer.width) >= qr_module_px(grid.width));
    }

    #[::core::prelude::v1::test]
    fn invite_validity_rounds_up_to_whole_minutes() {
        assert_eq!(validity_minutes(600_000), 10);
        assert_eq!(validity_minutes(599_000), 10);
        assert_eq!(validity_minutes(61_000), 2);
        assert_eq!(validity_minutes(1), 1);
        assert_eq!(validity_minutes(0), 1);
    }

    #[::core::prelude::v1::test]
    fn qr_rejects_text_larger_than_the_biggest_code() {
        assert!(qr_grid(&"x".repeat(4000)).is_none());
    }
}
