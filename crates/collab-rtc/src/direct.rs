//! Núcleo sans-IO da **sala direta sem servidor** (D14): convite de uso único com TTL, resposta
//! manual, links `DataChannel` e ICE restart sinalizado pelo próprio canal `sync` (`0x85`).
//!
//! Nada aqui abre socket nem dorme: todas as operações recebem `now: Instant` e devolvem
//! `Transmit`s / [`DirectEvent`]s para o adaptador (o ator Tokio de [`crate::direct_io`] ou um teste
//! em memória com relógio sintético).
//!
//! Fluxo (Host = offerer, Convidado = answerer):
//! 1. [`DirectHostCore::create_invite`] cria um `Rtc` pendente, coleta o ICE completo (sem
//!    trickle), reduz o offer a SDP compacto, cifra e assina → `#o=` / `#os=`.
//! 2. [`DirectGuestCore::accept_invite`] verifica a assinatura com `#h=` **antes** de gerar a
//!    answer e devolve o código `dbml-answer:<...>`.
//! 3. [`DirectHostCore::accept_answer`] consome o convite (uso único) e liga o ICE → DTLS → SCTP.
//! 4. O convidado manda `ClientHello` como primeiro frame do canal `sync`; a admissão é do hub
//!    (`CollabHub::admit_direct_link`).

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use collab::compact_sdp::{CompactSdp, CompactSetup, DirectAnswer, DirectOffer, SdpKind};
use collab::constants::{
    AUTH_HANDSHAKE_TIMEOUT_MS, DIRECT_INVITE_TTL_MS, FRAME_ENCRYPTED_FLAG, FRAME_SIGNAL,
    MAX_PENDING_DIRECT_INVITES, MAX_RTC_PEERS, MAX_SEEN_UPGRADE_IDS,
    REASON_DIRECT_RECONNECT_EXHAUSTED, REASON_RTC_AUTH_TIMEOUT, REASON_RTC_CHUNK_PROTOCOL,
    REASON_RTC_CLOSED, REASON_RTC_DETACHED, RTC_ICE_DISCONNECTED_GRACE_MS,
    RTC_MAX_UPGRADE_ATTEMPTS, RTC_UPGRADE_TIMEOUT_MS, STUN_KEEPALIVE_MS,
};
use collab::hub::FrameReliability;
use collab::signal::{
    HostIdentity, HostPublicKey, SignalMessage, decode_signal_frame, encode_signal_frame,
};
use collab::{AbortReason, InviteLink, NonceGenerator, PeerRole, RoomKey};
use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::crypto::dtls::DtlsCert;
use str0m::net::{Protocol, Receive, Transmit};
use str0m::{Event, IceConnectionState, Input, Rtc};

use crate::constants::{
    DIRECT_MAX_RECONNECT_ATTEMPTS, INVITE_EXPIRY_WAKE_SLACK_MS, MAX_DIRECT_ICE_RESTARTS_PER_LINK,
};
use crate::error::CollabRtcError;
use crate::rtc_util::{
    add_local_candidates, build_rtc_config, create_initial_offer_with_channels, drain_rtc_outputs,
    generate_dtls_cert, min_opt_instant, parse_remote_candidate,
};
use crate::writer::DataChannelPipe;
use reconnect::{PendingReconnect, ReconnectPlan, attempt_window, backoff, remote_material};

/// Tempo que um `Disconnected` do ICE precisa durar antes de o link ser dado como perdido
/// (mesma conta do Host com relay: tolerância + tentativa de recuperação).
const DISCONNECTED_TEARDOWN_MS: u64 = RTC_ICE_DISCONNECTED_GRACE_MS + RTC_UPGRADE_TIMEOUT_MS;

/// Endereços locais a anunciar nos candidatos ICE de um convite ou resposta.
#[derive(Debug, Clone, Default)]
pub struct LocalCandidates {
    /// Candidatos `host` (interfaces locais).
    pub host: Vec<SocketAddr>,
    /// Pares `(endereço refletido, base)` descobertos por STUN (`srflx`).
    pub srflx: Vec<(SocketAddr, SocketAddr)>,
}

/// Eventos emitidos pelos núcleos Host e Convidado da sala direta.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DirectEvent {
    /// Os canais `sync` e `presence` abriram; o link está pronto para o `ClientHello`.
    LinkOpen {
        /// Identificador do link (o `upgrade_id` do convite).
        link_id: String,
    },
    /// Frame de aplicação reconstruído (`sync`, `presence`); sinalização `0x85` nunca sai daqui.
    Frame {
        /// Link de origem.
        link_id: String,
        /// Bytes do frame.
        bytes: Vec<u8>,
    },
    /// O link terminou (ICE caiu, canal fechou, violação de chunk ou prazo de autenticação).
    LinkClosed {
        /// Link encerrado.
        link_id: String,
        /// Motivo estático (`REASON_RTC_*`).
        reason: &'static str,
    },
    /// O ICE ficou `Disconnected` além da tolerância: o convidado deve chamar `restart_ice`.
    IceDisconnected {
        /// Link afetado.
        link_id: String,
    },
    /// Um ICE restart sinalizado pelo `DataChannel` foi concluído.
    IceRestarted {
        /// Link afetado.
        link_id: String,
    },
    /// Um ICE restart expirou ou foi abortado pelo par.
    RestartFailed {
        /// Link afetado.
        link_id: String,
    },
    /// O link caiu (ou não abriu) e será recriado com o material já trocado, sem nova troca
    /// manual. Do lado do Host, a sessão do convidado acabou: ao reabrir (`LinkOpen` com o mesmo
    /// `link_id`) o primeiro frame volta a ser um `ClientHello`. Esgotadas as tentativas, vem
    /// `LinkClosed` com [`REASON_DIRECT_RECONNECT_EXHAUSTED`].
    Reconnecting {
        /// Link afetado.
        link_id: String,
        /// Número da tentativa (1-based).
        attempt: u32,
        /// Total de tentativas ([`DIRECT_MAX_RECONNECT_ATTEMPTS`]).
        max: u32,
    },
    /// Um convite pendente passou do TTL e seu `Rtc` foi descartado.
    InviteExpired {
        /// Identificador do convite expirado.
        upgrade_id: String,
    },
}

// ---- Livro de convites (uso único, TTL, limite) ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InviteFate {
    Used,
    Expired,
}

/// Registro dos convites diretos de um Host: pendentes (com validade), consumidos e expirados.
#[derive(Debug)]
pub struct DirectInviteBook {
    ttl: Duration,
    keepalive_every: Duration,
    max_pending: usize,
    pending: HashMap<String, Instant>,
    finished: VecDeque<(String, InviteFate)>,
    next_keepalive: Option<Instant>,
}

impl DirectInviteBook {
    /// Cria um livro com TTL [`DIRECT_INVITE_TTL_MS`], keepalive [`STUN_KEEPALIVE_MS`] e limite
    /// [`MAX_PENDING_DIRECT_INVITES`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_limits(
            Duration::from_millis(DIRECT_INVITE_TTL_MS),
            Duration::from_millis(STUN_KEEPALIVE_MS),
            MAX_PENDING_DIRECT_INVITES,
        )
    }

    /// Cria um livro com limites explícitos (testes e configurações customizadas).
    #[must_use]
    pub fn with_limits(ttl: Duration, keepalive_every: Duration, max_pending: usize) -> Self {
        Self {
            ttl,
            keepalive_every,
            max_pending,
            pending: HashMap::new(),
            finished: VecDeque::new(),
            next_keepalive: None,
        }
    }

    /// Quantidade de convites pendentes.
    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    /// `true` se ainda cabe outro convite pendente.
    #[must_use]
    pub fn has_capacity(&self) -> bool {
        self.pending.len() < self.max_pending
    }

    /// Registra um convite novo válido até `now + ttl`.
    ///
    /// # Errors
    ///
    /// Retorna [`CollabRtcError::CapacityExceeded`] se já houver o máximo de convites pendentes.
    pub fn register(
        &mut self,
        upgrade_id: String,
        now: Instant,
    ) -> Result<Instant, CollabRtcError> {
        if !self.has_capacity() {
            return Err(CollabRtcError::CapacityExceeded);
        }
        let expires_at = now + self.ttl;
        self.pending.insert(upgrade_id, expires_at);
        self.next_keepalive
            .get_or_insert(now + self.keepalive_every);
        Ok(expires_at)
    }

    /// Consome o convite `upgrade_id` (uso único).
    ///
    /// # Errors
    ///
    /// [`CollabRtcError::DirectInviteUnknown`], [`CollabRtcError::DirectInviteAlreadyUsed`] ou
    /// [`CollabRtcError::DirectInviteExpired`].
    pub fn take(&mut self, upgrade_id: &str, now: Instant) -> Result<(), CollabRtcError> {
        let Some(&expires_at) = self.pending.get(upgrade_id) else {
            return Err(match self.finished_fate(upgrade_id) {
                Some(InviteFate::Used) => CollabRtcError::DirectInviteAlreadyUsed,
                Some(InviteFate::Expired) => CollabRtcError::DirectInviteExpired,
                None => CollabRtcError::DirectInviteUnknown,
            });
        };
        if now > expires_at {
            self.pending.remove(upgrade_id);
            self.record(upgrade_id.to_string(), InviteFate::Expired);
            self.update_keepalive();
            return Err(CollabRtcError::DirectInviteExpired);
        }
        self.pending.remove(upgrade_id);
        self.record(upgrade_id.to_string(), InviteFate::Used);
        self.update_keepalive();
        Ok(())
    }

    /// Validade do convite pendente `upgrade_id` (só leitura; não consome nada).
    #[must_use]
    pub fn expires_at(&self, upgrade_id: &str) -> Option<Instant> {
        self.pending.get(upgrade_id).copied()
    }

    /// Remove os convites vencidos e devolve seus identificadores.
    pub fn sweep(&mut self, now: Instant) -> Vec<String> {
        let expired: Vec<String> = self
            .pending
            .iter()
            .filter(|&(_, &exp)| now > exp)
            .map(|(id, _)| id.clone())
            .collect();
        for id in &expired {
            self.pending.remove(id);
            self.record(id.clone(), InviteFate::Expired);
        }
        self.update_keepalive();
        expired
    }

    /// `true` (uma vez por intervalo) quando é hora de mandar um Binding Request STUN para manter
    /// o mapeamento NAT do socket enquanto houver convite pendente.
    pub fn keepalive_due(&mut self, now: Instant) -> bool {
        match self.next_keepalive {
            Some(at) if now >= at && !self.pending.is_empty() => {
                self.next_keepalive = Some(now + self.keepalive_every);
                true
            }
            _ => false,
        }
    }

    /// Próximo instante em que o livro precisa de atenção (expiração ou keepalive).
    #[must_use]
    pub fn next_deadline(&self) -> Option<Instant> {
        let first_expiry = self.pending.values().copied().min();
        // A expiração é estrita (`now > expires_at`), então o ator acorda 1 ms depois.
        let expiry_wake =
            first_expiry.map(|e| e + Duration::from_millis(INVITE_EXPIRY_WAKE_SLACK_MS));
        min_opt_instant(expiry_wake, self.next_keepalive)
    }

    fn finished_fate(&self, id: &str) -> Option<InviteFate> {
        self.finished
            .iter()
            .find(|(fid, _)| fid == id)
            .map(|&(_, fate)| fate)
    }

    fn record(&mut self, id: String, fate: InviteFate) {
        if self.finished.len() >= MAX_SEEN_UPGRADE_IDS {
            self.finished.pop_front();
        }
        self.finished.push_back((id, fate));
    }

    fn update_keepalive(&mut self) {
        if self.pending.is_empty() {
            self.next_keepalive = None;
        }
    }
}

impl Default for DirectInviteBook {
    fn default() -> Self {
        Self::new()
    }
}

// ---- Links `DataChannel` e motor comum ----

struct PendingRestart {
    pending: SdpPendingOffer,
    deadline: Instant,
}

struct DirectLink {
    rtc: Rtc,
    pipe: DataChannelPipe,
    next_timeout: Instant,
    /// Prazo para o link abrir (`DataChannel`s) depois de criado.
    connect_deadline: Instant,
    opened_at: Option<Instant>,
    /// O Host exige um primeiro frame em `AUTH_HANDSHAKE_TIMEOUT_MS`; o convidado já nasce `true`.
    first_frame_seen: bool,
    disconnected_since: Option<Instant>,
    disconnect_notified: bool,
    restart: Option<PendingRestart>,
    restart_attempts: u32,
    /// Material para recriar o link sem nova troca manual.
    plan: Option<ReconnectPlan>,
    /// Retentativas já gastas desde a última abertura.
    reconnect_attempts: u32,
}

enum Notice {
    Open,
    Frame(Vec<u8>),
}

impl DirectLink {
    fn new(
        rtc: Rtc,
        role: PeerRole,
        connect_deadline: Instant,
        first_frame_seen: bool,
        now: Instant,
    ) -> Self {
        Self {
            rtc,
            pipe: DataChannelPipe::new(role),
            next_timeout: now,
            connect_deadline,
            opened_at: None,
            first_frame_seen,
            disconnected_since: None,
            disconnect_notified: false,
            restart: None,
            restart_attempts: 0,
            plan: None,
            reconnect_attempts: 0,
        }
    }

    fn with_plan(mut self, plan: ReconnectPlan, reconnect_attempts: u32) -> Self {
        self.plan = Some(plan);
        self.reconnect_attempts = reconnect_attempts;
        self
    }

    /// Aplica um evento do `str0m`; devolve `Some(motivo)` se o link deve ser encerrado.
    fn apply_event(
        &mut self,
        ev: Event,
        now: Instant,
        notices: &mut Vec<Notice>,
    ) -> Option<&'static str> {
        match ev {
            Event::ChannelOpen(id, label) => {
                let both = self.pipe.on_channel_open(&mut self.rtc, id, &label);
                if both && self.opened_at.is_none() {
                    self.opened_at = Some(now);
                    // aberto: a próxima queda ganha tentativas novas, sem o limite do TTL
                    self.reconnect_attempts = 0;
                    if let Some(plan) = &mut self.plan {
                        plan.pre_open_limit = None;
                    }
                    notices.push(Notice::Open);
                }
                None
            }
            Event::ChannelData(data) => match self.pipe.handle_channel_data(data.id, &data.data) {
                Ok(Some(bytes)) => {
                    notices.push(Notice::Frame(bytes));
                    None
                }
                Ok(None) => None,
                Err(err) => {
                    tracing::debug!(?err, "violação de chunk no link direto");
                    Some(REASON_RTC_CHUNK_PROTOCOL)
                }
            },
            Event::ChannelBufferedAmountLow(id) => {
                self.pipe.on_buffered_amount_low(id);
                None
            }
            Event::ChannelClose(id) => self.pipe.on_channel_close(id).then_some(REASON_RTC_CLOSED),
            Event::Closed => Some(REASON_RTC_CLOSED),
            Event::IceConnectionStateChange(state) => {
                match state {
                    IceConnectionState::Disconnected => {
                        self.disconnected_since.get_or_insert(now);
                    }
                    IceConnectionState::Connected | IceConnectionState::Completed => {
                        self.disconnected_since = None;
                        self.disconnect_notified = false;
                        // O ICE chegou ao par: daqui o DTLS/SCTP tem uma janela curta para abrir
                        // (o convidado esperava o Host colar a resposta com o prazo do TTL).
                        if self.opened_at.is_none() {
                            self.connect_deadline =
                                self.connect_deadline.min(now + attempt_window());
                        }
                    }
                    _ => {}
                }
                None
            }
            _ => None,
        }
    }
}

/// Quem somos na conversa de sinalização dentro do `DataChannel`.
enum Side {
    Host(HostIdentity),
    Guest(HostPublicKey),
}

/// Estado comum aos núcleos Host e Convidado: links, saída de rede/eventos e sinalização `0x85`.
struct DirectEngine {
    room_id: String,
    key: RoomKey,
    nonces: NonceGenerator,
    side: Side,
    links: HashMap<String, DirectLink>,
    /// Links caídos aguardando a próxima retentativa (sem `Rtc`).
    reconnecting: HashMap<String, PendingReconnect>,
    /// Candidatos locais mais recentes (usados ao recriar um link).
    local: LocalCandidates,
    transmits: Vec<Transmit>,
    events: VecDeque<DirectEvent>,
}

impl DirectEngine {
    fn new(room_id: String, key: RoomKey, side: Side) -> Result<Self, CollabRtcError> {
        Ok(Self {
            room_id,
            key,
            nonces: NonceGenerator::new()?,
            side,
            links: HashMap::new(),
            reconnecting: HashMap::new(),
            local: LocalCandidates::default(),
            transmits: Vec::new(),
            events: VecDeque::new(),
        })
    }

    fn add_link(&mut self, link_id: &str, link: DirectLink, now: Instant) {
        self.links.insert(link_id.to_string(), link);
        self.pump(link_id, now);
    }

    /// Entrega um datagrama UDP ao link que o aceita; `true` se algum link o consumiu.
    fn receive(&mut self, now: Instant, src: SocketAddr, dst: SocketAddr, data: &[u8]) -> bool {
        let Ok(recv) = Receive::new(Protocol::Udp, src, dst, data) else {
            return false;
        };
        let input = Input::Receive(now, recv);
        let Some(link_id) = self
            .links
            .iter()
            .find(|(_, l)| l.rtc.accepts(&input))
            .map(|(id, _)| id.clone())
        else {
            return false;
        };
        // Avança o relógio antes do datagrama: um link ocioso (convidado esperando o Host colar a
        // resposta) fica sem `Input::Timeout` e o DTLS armaria o prazo do handshake no passado.
        let handled = self.links.get_mut(&link_id).is_some_and(|l| {
            l.rtc.handle_input(Input::Timeout(now)).is_ok() && l.rtc.handle_input(input).is_ok()
        });
        if handled {
            self.pump(&link_id, now);
        } else {
            self.fail_link(&link_id, REASON_RTC_DETACHED, now);
        }
        true
    }

    fn handle_timeout(&mut self, now: Instant) {
        self.run_due_reconnects(now);
        let ids: Vec<String> = self.links.keys().cloned().collect();
        for id in ids {
            self.link_timeouts(&id, now);
            if let Some(link) = self.links.get_mut(&id)
                && link.rtc.is_alive()
                && now >= link.next_timeout
            {
                if link.rtc.handle_input(Input::Timeout(now)).is_err() {
                    self.fail_link(&id, REASON_RTC_DETACHED, now);
                    continue;
                }
                self.pump(&id, now);
            }
        }
    }

    /// Falha de transporte: com material guardado e tentativas sobrando, agenda a recriação do
    /// link; senão encerra. Só `REASON_RTC_DETACHED` (ICE/DTLS sem rota) tenta de novo — canal
    /// fechado pelo par, prazo de autenticação e violação de chunk encerram direto.
    fn fail_link(&mut self, link_id: &str, reason: &'static str, now: Instant) {
        let retryable = reason == REASON_RTC_DETACHED
            && self.links.get(link_id).is_some_and(|l| l.plan.is_some());
        if !retryable {
            self.close_link(link_id, reason);
            return;
        }
        let Some(mut link) = self.links.remove(link_id) else {
            return;
        };
        // O `Rtc` antigo é descartado sem `close()`: um `close_notify`/ABORT que ainda chegasse
        // ao par derrubaria o lado de lá, que pode estar só esperando a rota voltar.
        let Some(plan) = link.plan.take() else {
            return;
        };
        self.schedule_reconnect(link_id, plan, link.reconnect_attempts + 1, now);
    }

    fn schedule_reconnect(
        &mut self,
        link_id: &str,
        plan: ReconnectPlan,
        attempt: u32,
        now: Instant,
    ) {
        let at = now + backoff(attempt);
        let within_ttl = plan.pre_open_limit.is_none_or(|limit| at < limit);
        if attempt > DIRECT_MAX_RECONNECT_ATTEMPTS || !within_ttl {
            self.events.push_back(DirectEvent::LinkClosed {
                link_id: link_id.to_string(),
                reason: REASON_DIRECT_RECONNECT_EXHAUSTED,
            });
            return;
        }
        self.events.push_back(DirectEvent::Reconnecting {
            link_id: link_id.to_string(),
            attempt,
            max: DIRECT_MAX_RECONNECT_ATTEMPTS,
        });
        self.reconnecting
            .insert(link_id.to_string(), PendingReconnect { plan, attempt, at });
    }

    /// Recria os links cuja espera venceu, com o mesmo certificado e as mesmas credenciais ICE.
    fn run_due_reconnects(&mut self, now: Instant) {
        let due: Vec<String> = self
            .reconnecting
            .iter()
            .filter(|(_, r)| now >= r.at)
            .map(|(id, _)| id.clone())
            .collect();
        for id in due {
            let Some(PendingReconnect { plan, attempt, .. }) = self.reconnecting.remove(&id) else {
                continue;
            };
            match plan.rebuild(&self.local, now) {
                Ok(rtc) => {
                    let window_end = now + attempt_window();
                    let deadline = plan
                        .pre_open_limit
                        .map_or(window_end, |limit| window_end.min(limit));
                    let link =
                        DirectLink::new(rtc, plan.role, deadline, plan.first_frame_seen, now)
                            .with_plan(plan, attempt);
                    self.add_link(&id, link, now);
                }
                Err(err) => {
                    tracing::debug!(?err, "falha ao recriar o link direto");
                    self.schedule_reconnect(&id, plan, attempt + 1, now);
                }
            }
        }
    }

    fn link_timeouts(&mut self, id: &str, now: Instant) {
        let Some(link) = self.links.get_mut(id) else {
            return;
        };
        let reason = if link.opened_at.is_none() && now > link.connect_deadline {
            Some(REASON_RTC_DETACHED)
        } else if link
            .opened_at
            .is_some_and(|at| !link.first_frame_seen && now > at + auth_timeout())
        {
            Some(REASON_RTC_AUTH_TIMEOUT)
        } else if link.opened_at.is_some()
            && link
                .disconnected_since
                .is_some_and(|since| now >= since + Duration::from_millis(DISCONNECTED_TEARDOWN_MS))
        {
            // antes de abrir, só `connect_deadline` vale: o convidado da sala direta fica com o
            // ICE "desconectado" enquanto espera o Host colar a resposta (minutos)
            Some(REASON_RTC_DETACHED)
        } else {
            None
        };
        if let Some(reason) = reason {
            self.fail_link(id, reason, now);
            return;
        }
        if let Some(since) = link.disconnected_since
            && !link.disconnect_notified
            && now >= since + Duration::from_millis(RTC_ICE_DISCONNECTED_GRACE_MS)
        {
            link.disconnect_notified = true;
            self.events.push_back(DirectEvent::IceDisconnected {
                link_id: id.to_string(),
            });
        }
        let Some(link) = self.links.get_mut(id) else {
            return;
        };
        if link.restart.as_ref().is_some_and(|r| now > r.deadline) {
            link.restart = None;
            self.events.push_back(DirectEvent::RestartFailed {
                link_id: id.to_string(),
            });
        }
    }

    fn next_deadline(&self) -> Option<Instant> {
        let mut earliest = None;
        for pending in self.reconnecting.values() {
            earliest = min_opt_instant(earliest, Some(pending.at));
        }
        for link in self.links.values() {
            if link.rtc.is_alive() {
                earliest = min_opt_instant(earliest, Some(link.next_timeout));
            }
            if link.opened_at.is_none() {
                earliest = min_opt_instant(earliest, Some(link.connect_deadline));
            }
            if let Some(at) = link.opened_at
                && !link.first_frame_seen
            {
                earliest = min_opt_instant(earliest, Some(at + auth_timeout()));
            }
            if let Some(since) = link.disconnected_since {
                earliest = min_opt_instant(
                    earliest,
                    Some(since + Duration::from_millis(DISCONNECTED_TEARDOWN_MS)),
                );
                if !link.disconnect_notified {
                    earliest = min_opt_instant(
                        earliest,
                        Some(since + Duration::from_millis(RTC_ICE_DISCONNECTED_GRACE_MS)),
                    );
                }
            }
            if let Some(restart) = &link.restart {
                earliest = min_opt_instant(earliest, Some(restart.deadline));
            }
        }
        earliest
    }

    /// Drena o `Rtc` do link até estabilizar (escritas viram novos `Transmit`s).
    fn pump(&mut self, link_id: &str, now: Instant) {
        loop {
            let Some(link) = self.links.get_mut(link_id) else {
                return;
            };
            let drained = match drain_rtc_outputs(&mut link.rtc) {
                Ok(d) => d,
                Err(err) => {
                    tracing::debug!(?err, "erro no poll_output do link direto");
                    self.fail_link(link_id, REASON_RTC_DETACHED, now);
                    return;
                }
            };
            link.next_timeout = drained.next_timeout;
            link.pipe.refresh_backpressure(&mut link.rtc);
            self.transmits.extend(drained.transmits);

            let mut notices = Vec::new();
            let mut closed = None;
            for ev in drained.events {
                if let Some(reason) = link.apply_event(ev, now, &mut notices) {
                    closed = Some(reason);
                    break;
                }
            }

            let mut dirty = false;
            for notice in notices {
                match notice {
                    Notice::Open => self.events.push_back(DirectEvent::LinkOpen {
                        link_id: link_id.to_string(),
                    }),
                    Notice::Frame(bytes) => dirty |= self.on_frame(link_id, bytes, now),
                }
            }
            if let Some(reason) = closed {
                self.close_link(link_id, reason);
                return;
            }

            if let Some(link) = self.links.get_mut(link_id)
                && !link.pipe.is_sync_paused()
                && link.pipe.has_pending_chunks()
            {
                if link.pipe.flush_pending_chunks(&mut link.rtc).is_err() {
                    self.close_link(link_id, REASON_RTC_CLOSED);
                    return;
                }
                dirty = true;
            }
            if !dirty {
                return;
            }
        }
    }

    /// Roteia um frame reconstruído; devolve `true` se escreveu algo no link (exige novo `pump`).
    fn on_frame(&mut self, link_id: &str, bytes: Vec<u8>, now: Instant) -> bool {
        let Some(&header) = bytes.first() else {
            return false;
        };
        let first_seen = self.links.get(link_id).is_some_and(|l| l.first_frame_seen);
        if header & !FRAME_ENCRYPTED_FLAG == FRAME_SIGNAL {
            // Antes do primeiro frame de aplicação o par ainda não se autenticou: sem sinalização.
            return first_seen && self.on_signal(link_id, &bytes, now);
        }
        if let Some(link) = self.links.get_mut(link_id) {
            link.first_frame_seen = true;
        }
        self.events.push_back(DirectEvent::Frame {
            link_id: link_id.to_string(),
            bytes,
        });
        false
    }

    fn on_signal(&mut self, link_id: &str, frame: &[u8], now: Instant) -> bool {
        let msg = match decode_signal_frame(frame, &self.room_id, &self.key) {
            Ok(msg) if msg.upgrade_id() == link_id => msg,
            Ok(_) => return false,
            Err(err) => {
                tracing::debug!(?err, "sinalização inválida no DataChannel descartada");
                return false;
            }
        };
        match msg {
            SignalMessage::Offer { sdp, .. } => self.host_answers_restart(link_id, &sdp, now),
            SignalMessage::Answer { sdp, sig, .. } => {
                self.guest_applies_restart_answer(link_id, &sdp, &sig, now)
            }
            SignalMessage::Ice { candidate, .. } => {
                if let Ok(Some(cand)) = parse_remote_candidate(&candidate)
                    && let Some(link) = self.links.get_mut(link_id)
                {
                    link.rtc.add_remote_candidate(cand);
                    return true;
                }
                false
            }
            SignalMessage::Abort { .. } => {
                if let Some(link) = self.links.get_mut(link_id)
                    && link.restart.take().is_some()
                {
                    self.events.push_back(DirectEvent::RestartFailed {
                        link_id: link_id.to_string(),
                    });
                }
                false
            }
            SignalMessage::IceEnd { .. } => false,
        }
    }

    fn host_answers_restart(&mut self, link_id: &str, offer_sdp: &str, _now: Instant) -> bool {
        let Side::Host(identity) = &self.side else {
            return false;
        };
        let identity = identity.clone();
        let abort = SignalMessage::Abort {
            upgrade_id: link_id.to_string(),
            reason: AbortReason::Error,
        };
        let Some(link) = self.links.get_mut(link_id) else {
            return false;
        };
        // O convidado só pode pedir `RTC_MAX_UPGRADE_ATTEMPTS` restarts por link: acima disso o
        // Host recusa sem processar o SDP (o canal `sync` não vira vetor de custo ilimitado).
        if link.restart_attempts >= MAX_DIRECT_ICE_RESTARTS_PER_LINK {
            self.send_signal(link_id, &abort);
            return true;
        }
        link.restart_attempts += 1;
        let Ok(offer) = SdpOffer::from_sdp_string(offer_sdp) else {
            self.send_signal(link_id, &abort);
            return true;
        };
        let Some(link) = self.links.get_mut(link_id) else {
            return false;
        };
        let Ok(answer) = link.rtc.sdp_api().accept_offer(offer) else {
            self.send_signal(link_id, &abort);
            return true;
        };
        let local_creds = link.rtc.direct_api().local_ice_credentials();
        if let Some(plan) = &mut link.plan {
            plan.refresh_after_restart(local_creds, remote_material(offer_sdp));
        }
        let answer_sdp = answer.to_sdp_string();
        let sig = identity.sign_answer(&self.room_id, link_id, link_id, &answer_sdp);
        self.events.push_back(DirectEvent::IceRestarted {
            link_id: link_id.to_string(),
        });
        self.send_signal(
            link_id,
            &SignalMessage::Answer {
                upgrade_id: link_id.to_string(),
                sdp: answer_sdp,
                sig,
            },
        );
        true
    }

    fn guest_applies_restart_answer(
        &mut self,
        link_id: &str,
        answer_sdp: &str,
        sig: &str,
        _now: Instant,
    ) -> bool {
        let Side::Guest(host_key) = &self.side else {
            return false;
        };
        let verified = host_key
            .verify_answer(&self.room_id, link_id, link_id, answer_sdp, sig)
            .is_ok();
        let Some(link) = self.links.get_mut(link_id) else {
            return false;
        };
        let Some(restart) = link.restart.take() else {
            return false;
        };
        let applied = verified
            && SdpAnswer::from_sdp_string(answer_sdp).is_ok_and(|answer| {
                link.rtc
                    .sdp_api()
                    .accept_answer(restart.pending, answer)
                    .is_ok()
            });
        if applied {
            let local_creds = link.rtc.direct_api().local_ice_credentials();
            if let Some(plan) = &mut link.plan {
                plan.refresh_after_restart(local_creds, remote_material(answer_sdp));
            }
        }
        self.events.push_back(if applied {
            DirectEvent::IceRestarted {
                link_id: link_id.to_string(),
            }
        } else {
            DirectEvent::RestartFailed {
                link_id: link_id.to_string(),
            }
        });
        applied
    }

    /// Cifra e envia uma sinalização `0x85` pelo canal `sync`; `true` se escreveu no link.
    fn send_signal(&mut self, link_id: &str, msg: &SignalMessage) -> bool {
        let Ok(frame) = encode_signal_frame(msg, &self.room_id, &self.key, &self.nonces) else {
            return false;
        };
        let Some(link) = self.links.get_mut(link_id) else {
            return false;
        };
        link.pipe
            .send_frame(&mut link.rtc, &frame, FrameReliability::Reliable)
            .is_ok()
    }

    fn restart_ice(&mut self, link_id: &str, now: Instant) -> Result<(), CollabRtcError> {
        if !matches!(self.side, Side::Guest(_)) {
            return Err(CollabRtcError::InvalidConfig(
                "only the guest initiates an ICE restart",
            ));
        }
        let link = self
            .links
            .get_mut(link_id)
            .ok_or(CollabRtcError::ChannelClosed)?;
        if link.restart.is_some() {
            return Err(CollabRtcError::Aborted(AbortReason::Busy));
        }
        if link.restart_attempts >= RTC_MAX_UPGRADE_ATTEMPTS {
            return Err(CollabRtcError::CapacityExceeded);
        }
        let mut changes = link.rtc.sdp_api();
        changes.ice_restart(true);
        let (offer, pending) = changes.apply().ok_or(CollabRtcError::InvalidConfig(
            "ICE restart produced no offer",
        ))?;
        let sdp = offer.to_sdp_string();
        link.restart_attempts += 1;
        link.restart = Some(PendingRestart {
            pending,
            deadline: now + Duration::from_millis(RTC_UPGRADE_TIMEOUT_MS),
        });
        let sent = self.send_signal(
            link_id,
            &SignalMessage::Offer {
                upgrade_id: link_id.to_string(),
                sdp,
            },
        );
        if !sent {
            if let Some(link) = self.links.get_mut(link_id) {
                link.restart = None;
            }
            return Err(CollabRtcError::ChannelClosed);
        }
        self.pump(link_id, now);
        Ok(())
    }

    fn refresh_local_candidates(&mut self, local: &LocalCandidates) {
        self.local = local.clone();
        for link in self.links.values_mut() {
            add_local_candidates(&mut link.rtc, &local.host, &local.srflx);
        }
    }

    fn send_frame(
        &mut self,
        link_id: &str,
        bytes: &[u8],
        reliability: FrameReliability,
        now: Instant,
    ) -> Result<(), CollabRtcError> {
        let link = self
            .links
            .get_mut(link_id)
            .ok_or(CollabRtcError::ChannelClosed)?;
        link.pipe.send_frame(&mut link.rtc, bytes, reliability)?;
        self.pump(link_id, now);
        Ok(())
    }

    fn set_role(&mut self, link_id: &str, role: PeerRole) {
        if let Some(link) = self.links.get_mut(link_id) {
            link.pipe.set_role(role);
        }
    }

    fn is_ready(&self, link_id: &str) -> bool {
        self.links
            .get(link_id)
            .is_some_and(|l| l.pipe.ready_for_next_frame())
    }

    fn close_link(&mut self, link_id: &str, reason: &'static str) {
        if self.reconnecting.remove(link_id).is_some() {
            self.events.push_back(DirectEvent::LinkClosed {
                link_id: link_id.to_string(),
                reason,
            });
            return;
        }
        let Some(mut link) = self.links.remove(link_id) else {
            return;
        };
        if link.rtc.is_alive() {
            let _ = link.rtc.close();
            if let Ok(drained) = drain_rtc_outputs(&mut link.rtc) {
                self.transmits.extend(drained.transmits);
            }
        }
        self.events.push_back(DirectEvent::LinkClosed {
            link_id: link_id.to_string(),
            reason,
        });
    }

    /// Links vivos ou aguardando retentativa.
    fn link_count(&self) -> usize {
        self.links.len() + self.reconnecting.len()
    }

    fn all_link_ids(&self) -> Vec<String> {
        self.links
            .keys()
            .chain(self.reconnecting.keys())
            .cloned()
            .collect()
    }
}

fn auth_timeout() -> Duration {
    Duration::from_millis(AUTH_HANDSHAKE_TIMEOUT_MS)
}

// ---- Host ----

/// Convite direto emitido pelo Host (parâmetros `#o=` e `#os=` do link).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectInvite {
    /// Identificador do convite (chave do `Rtc` pendente; também o `link_id` após aceitar).
    pub upgrade_id: String,
    /// Offer compacto cifrado em base64url (`#o=`).
    pub offer_b64: String,
    /// Assinatura ECDSA P-256 do Host sobre o offer (`#os=`).
    pub offer_sig_b64: String,
    /// Quando o convite expira.
    pub expires_at: Instant,
    /// Candidatos que couberam no offer compacto.
    pub candidate_count: usize,
}

impl DirectInvite {
    /// Preenche `#o=` e `#os=` em `link` (com `#room`, `#t`, `#k` e `#h` já definidos).
    pub fn apply_to(&self, link: &mut InviteLink) {
        link.offer = Some(self.offer_b64.clone());
        link.offer_sig = Some(self.offer_sig_b64.clone());
    }
}

struct PendingInvite {
    rtc: Rtc,
    pending_offer: SdpPendingOffer,
    /// Certificado do `Rtc` (o mesmo fingerprint do convite) para as retentativas.
    cert: DtlsCert,
}

/// Configuração do núcleo Host da sala direta.
#[derive(Debug, Clone)]
pub struct DirectHostConfig {
    /// Identificador da sala (AAD da cifra e transcript da assinatura).
    pub room_id: String,
    /// Chave E2EE da sala (`#k=`).
    pub key: RoomKey,
    /// Identidade ECDSA P-256 do Host (`#h=`).
    pub identity: HostIdentity,
    /// Validade dos convites.
    pub invite_ttl: Duration,
    /// Intervalo do keepalive STUN.
    pub keepalive_every: Duration,
    /// Máximo de convites pendentes.
    pub max_pending_invites: usize,
}

impl DirectHostConfig {
    /// Config com os limites padrão do protocolo.
    #[must_use]
    pub fn new(room_id: impl Into<String>, key: RoomKey, identity: HostIdentity) -> Self {
        Self {
            room_id: room_id.into(),
            key,
            identity,
            invite_ttl: Duration::from_millis(DIRECT_INVITE_TTL_MS),
            keepalive_every: Duration::from_millis(STUN_KEEPALIVE_MS),
            max_pending_invites: MAX_PENDING_DIRECT_INVITES,
        }
    }
}

/// Núcleo sans-IO do Host da sala direta: convites pendentes, links e sinalização no `sync`.
pub struct DirectHostCore {
    engine: DirectEngine,
    invites: DirectInviteBook,
    pending: HashMap<String, PendingInvite>,
    identity: HostIdentity,
}

impl std::fmt::Debug for DirectHostCore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DirectHostCore")
            .field("pending_invites", &self.pending.len())
            .field("links", &self.engine.links.len())
            .finish_non_exhaustive()
    }
}

impl DirectHostCore {
    /// Cria o núcleo Host.
    ///
    /// # Errors
    ///
    /// Retorna [`CollabRtcError::Collab`] se a entropia do SO falhar.
    pub fn new(config: DirectHostConfig) -> Result<Self, CollabRtcError> {
        Ok(Self {
            engine: DirectEngine::new(
                config.room_id,
                config.key,
                Side::Host(config.identity.clone()),
            )?,
            invites: DirectInviteBook::with_limits(
                config.invite_ttl,
                config.keepalive_every,
                config.max_pending_invites,
            ),
            pending: HashMap::new(),
            identity: config.identity,
        })
    }

    /// Cria um convite de uso único: `Rtc` pendente com ICE completo (sem trickle), offer
    /// compacto cifrado e assinado.
    ///
    /// # Errors
    ///
    /// [`CollabRtcError::CapacityExceeded`] com o limite de convites pendentes; erros de SDP,
    /// cifra ou assinatura caso contrário.
    pub fn create_invite(
        &mut self,
        local: &LocalCandidates,
        now: Instant,
    ) -> Result<DirectInvite, CollabRtcError> {
        self.expire(now);
        if !self.invites.has_capacity() {
            return Err(CollabRtcError::CapacityExceeded);
        }
        self.engine.local = local.clone();
        let cert = generate_dtls_cert()?;
        let mut rtc = build_rtc_config().set_dtls_cert(cert.clone()).build(now);
        add_local_candidates(&mut rtc, &local.host, &local.srflx);
        let (_, _, offer, pending_offer) = create_initial_offer_with_channels(&mut rtc).ok_or(
            CollabRtcError::InvalidConfig("could not build the direct offer"),
        )?;
        let offer_sdp = offer.to_sdp_string();
        drop(offer);

        let mut compact = CompactSdp::from_sdp(&offer_sdp)?;
        compact.trim_candidates_to_budget(0);
        let candidate_count = compact.candidates.len();
        let direct = DirectOffer::seal(
            &compact,
            &self.identity,
            &self.engine.room_id,
            &self.engine.key,
            &self.engine.nonces,
        )?;
        let expires_at = self.invites.register(direct.upgrade_id.clone(), now)?;
        self.pending.insert(
            direct.upgrade_id.clone(),
            PendingInvite {
                rtc,
                pending_offer,
                cert,
            },
        );
        Ok(DirectInvite {
            upgrade_id: direct.upgrade_id,
            offer_b64: direct.sealed_b64,
            offer_sig_b64: direct.sig_b64,
            expires_at,
            candidate_count,
        })
    }

    /// Aceita o código `dbml-answer:<...>` do convidado: consome o convite (uso único) e liga o
    /// ICE. Devolve o `link_id` (igual ao `upgrade_id` do convite).
    ///
    /// # Errors
    ///
    /// [`CollabRtcError::DirectInviteAlreadyUsed`], [`CollabRtcError::DirectInviteExpired`],
    /// [`CollabRtcError::DirectInviteUnknown`], [`CollabRtcError::CapacityExceeded`] (sala cheia),
    /// ou erro de decifra/SDP se a resposta estiver adulterada ou malformada.
    pub fn accept_answer(&mut self, code: &str, now: Instant) -> Result<String, CollabRtcError> {
        self.expire(now);
        let answer = DirectAnswer::open_code(code, &self.engine.room_id, &self.engine.key)?;
        if self.engine.link_count() >= MAX_RTC_PEERS {
            return Err(CollabRtcError::CapacityExceeded);
        }
        let expires_at = self.invites.expires_at(&answer.upgrade_id);
        self.invites.take(&answer.upgrade_id, now)?;
        let Some(PendingInvite {
            mut rtc,
            pending_offer,
            cert,
        }) = self.pending.remove(&answer.upgrade_id)
        else {
            return Err(CollabRtcError::DirectInviteUnknown);
        };
        // O `Rtc` ficou parado desde `create_invite` (a troca manual leva minutos): sem avançar
        // o relógio, o DTLS arma o prazo do handshake no instante da criação e estoura na hora.
        rtc.handle_input(Input::Timeout(now))?;
        let answer_sdp = answer.sdp.to_sdp(SdpKind::Answer)?;
        let parsed = SdpAnswer::from_sdp_string(&answer_sdp)?;
        rtc.sdp_api().accept_answer(pending_offer, parsed)?;
        let plan = remote_material(&answer_sdp).map(|remote| ReconnectPlan {
            cert,
            local_creds: rtc.direct_api().local_ice_credentials(),
            remote_creds: remote.creds,
            remote_fingerprint: remote.fingerprint,
            remote_candidates: remote.candidates,
            controlling: true,
            // o convidado `active` inicia o DTLS; `passive` espera o Host
            dtls_active: answer.sdp.setup == CompactSetup::Passive,
            opens_channels: true,
            role: PeerRole::Viewer,
            first_frame_seen: false,
            pre_open_limit: expires_at,
        });
        let mut link = DirectLink::new(
            rtc,
            PeerRole::Viewer,
            now + Duration::from_millis(RTC_UPGRADE_TIMEOUT_MS),
            false,
            now,
        );
        link.plan = plan;
        let link_id = answer.upgrade_id;
        self.engine.add_link(&link_id, link, now);
        Ok(link_id)
    }

    fn expire(&mut self, now: Instant) {
        for id in self.invites.sweep(now) {
            self.pending.remove(&id);
            self.engine
                .events
                .push_back(DirectEvent::InviteExpired { upgrade_id: id });
        }
    }

    /// Convites pendentes.
    #[must_use]
    pub fn pending_invites(&self) -> usize {
        self.invites.pending_count()
    }

    /// Entrega um datagrama UDP; `true` se algum link o consumiu.
    pub fn receive(&mut self, now: Instant, src: SocketAddr, dst: SocketAddr, data: &[u8]) -> bool {
        self.engine.receive(now, src, dst, data)
    }

    /// Avança timers: expiração de convites, ICE, prazo do primeiro frame e ICE desconectado.
    pub fn handle_timeout(&mut self, now: Instant) {
        self.expire(now);
        self.engine.handle_timeout(now);
    }

    /// `true` uma vez por [`STUN_KEEPALIVE_MS`] enquanto houver convite pendente.
    pub fn keepalive_due(&mut self, now: Instant) -> bool {
        self.invites.keepalive_due(now)
    }

    /// Próximo instante em que [`Self::handle_timeout`] precisa rodar.
    #[must_use]
    pub fn next_deadline(&self) -> Option<Instant> {
        min_opt_instant(self.invites.next_deadline(), self.engine.next_deadline())
    }

    /// Datagramas UDP a enviar.
    pub fn drain_transmits(&mut self) -> Vec<Transmit> {
        std::mem::take(&mut self.engine.transmits)
    }

    /// Eventos acumulados.
    pub fn drain_events(&mut self) -> Vec<DirectEvent> {
        self.engine.events.drain(..).collect()
    }

    /// Envia um frame ao convidado `link_id` (chunking e backpressure no `DataChannelPipe`).
    ///
    /// # Errors
    ///
    /// [`CollabRtcError::ChannelClosed`] se o link não existe ou o canal fechou.
    pub fn send_frame(
        &mut self,
        link_id: &str,
        bytes: &[u8],
        reliability: FrameReliability,
        now: Instant,
    ) -> Result<(), CollabRtcError> {
        self.engine.send_frame(link_id, bytes, reliability, now)
    }

    /// Define o papel (do token) aplicado ao `Reassembler` do link depois da admissão.
    pub fn set_role(&mut self, link_id: &str, role: PeerRole) {
        self.engine.set_role(link_id, role);
    }

    /// `true` se o link pode receber o próximo frame da fila de saída.
    #[must_use]
    pub fn is_ready(&self, link_id: &str) -> bool {
        self.engine.is_ready(link_id)
    }

    /// Encerra o link (ex.: o hub recusou o `ClientHello`).
    pub fn close_link(&mut self, link_id: &str, reason: &'static str) {
        self.engine.close_link(link_id, reason);
    }

    /// Reanuncia endereços locais nos links ativos (troca de rede do Host) antes de responder a
    /// um ICE restart.
    pub fn refresh_local_candidates(&mut self, local: &LocalCandidates) {
        self.engine.refresh_local_candidates(local);
    }

    /// Identificadores dos links ativos.
    #[must_use]
    pub fn link_ids(&self) -> Vec<String> {
        self.engine.all_link_ids()
    }
}

// ---- Convidado ----

/// Resposta gerada pelo convidado (`dbml-answer:<...>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectGuestAnswer {
    /// Código para colar em "Aceitar resposta" no Host.
    pub code: String,
    /// `upgrade_id` do convite respondido (também o `link_id`).
    pub upgrade_id: String,
}

/// Núcleo sans-IO do convidado da sala direta.
pub struct DirectGuestCore {
    engine: DirectEngine,
    host_key: HostPublicKey,
    offer_b64: String,
    offer_sig_b64: String,
    link_id: Option<String>,
}

impl std::fmt::Debug for DirectGuestCore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DirectGuestCore")
            .field("link_id", &self.link_id)
            .finish_non_exhaustive()
    }
}

impl DirectGuestCore {
    /// Prepara o convidado a partir do link de convite direto (`#room`, `#k`, `#h`, `#o`, `#os`).
    ///
    /// # Errors
    ///
    /// [`CollabRtcError::InvalidDirectInvite`] se faltar algum parâmetro; erro de chave se
    /// `#k=` ou `#h=` forem inválidos.
    pub fn new(link: &InviteLink) -> Result<Self, CollabRtcError> {
        let key = RoomKey::from_base64url(
            link.key
                .as_deref()
                .ok_or(CollabRtcError::InvalidDirectInvite("missing #k"))?,
        )?;
        let host_key = link
            .host_public_key()?
            .ok_or(CollabRtcError::InvalidDirectInvite("missing #h"))?;
        let offer_b64 = link
            .offer
            .clone()
            .ok_or(CollabRtcError::InvalidDirectInvite("missing #o"))?;
        let offer_sig_b64 = link
            .offer_sig
            .clone()
            .ok_or(CollabRtcError::InvalidDirectInvite("missing #os"))?;
        Ok(Self {
            engine: DirectEngine::new(link.room_id.clone(), key, Side::Guest(host_key.clone()))?,
            host_key,
            offer_b64,
            offer_sig_b64,
            link_id: None,
        })
    }

    /// Verifica a assinatura de `#os=` com `#h=` (e a cifra de `#o=`) sem criar `Rtc`, socket ou
    /// pacote algum. Devolve o `upgrade_id` do convite.
    ///
    /// # Errors
    ///
    /// [`CollabRtcError::Collab`] (`InvalidSignature` / `DecryptFailed`) se o convite foi
    /// adulterado ou assinado por outro Host.
    pub fn verify_offer(&self) -> Result<String, CollabRtcError> {
        let (upgrade_id, _) = DirectOffer::open_verified(
            &self.offer_b64,
            &self.offer_sig_b64,
            &self.engine.room_id,
            &self.engine.key,
            &self.host_key,
        )?;
        Ok(upgrade_id)
    }

    /// Verifica a assinatura do offer com `#h=` **antes** de montar a answer e devolve o código
    /// de resposta.
    ///
    /// # Errors
    ///
    /// [`CollabRtcError::Collab`] (`InvalidSignature` / `DecryptFailed`) se o convite foi
    /// adulterado; erros de SDP se o offer reconstruído não for aceito.
    pub fn accept_invite(
        &mut self,
        local: &LocalCandidates,
        now: Instant,
    ) -> Result<DirectGuestAnswer, CollabRtcError> {
        let (upgrade_id, compact) = DirectOffer::open_verified(
            &self.offer_b64,
            &self.offer_sig_b64,
            &self.engine.room_id,
            &self.engine.key,
            &self.host_key,
        )?;
        let offer_sdp = compact.to_sdp(SdpKind::Offer)?;
        let offer = SdpOffer::from_sdp_string(&offer_sdp)?;
        self.engine.local = local.clone();
        let cert = generate_dtls_cert()?;
        let mut rtc = build_rtc_config().set_dtls_cert(cert.clone()).build(now);
        add_local_candidates(&mut rtc, &local.host, &local.srflx);
        let answer = rtc.sdp_api().accept_offer(offer)?;
        let mut answer_compact = CompactSdp::from_sdp(&answer.to_sdp_string())?;
        let ttl_end = now + Duration::from_millis(DIRECT_INVITE_TTL_MS);
        let plan = remote_material(&offer_sdp).map(|remote| ReconnectPlan {
            cert,
            local_creds: rtc.direct_api().local_ice_credentials(),
            remote_creds: remote.creds,
            remote_fingerprint: remote.fingerprint,
            remote_candidates: remote.candidates,
            controlling: false,
            dtls_active: answer_compact.setup == CompactSetup::Active,
            opens_channels: false,
            role: PeerRole::Host,
            first_frame_seen: true,
            pre_open_limit: Some(ttl_end),
        });
        answer_compact.trim_candidates_to_budget(collab::constants::UPGRADE_ID_BYTES_LEN);
        let code = DirectAnswer {
            upgrade_id: upgrade_id.clone(),
            sdp: answer_compact,
        }
        .seal_code(&self.engine.room_id, &self.engine.key, &self.engine.nonces)?;

        let mut link = DirectLink::new(rtc, PeerRole::Host, ttl_end, true, now);
        link.plan = plan;
        self.engine.add_link(&upgrade_id, link, now);
        self.link_id = Some(upgrade_id.clone());
        Ok(DirectGuestAnswer { code, upgrade_id })
    }

    /// `link_id` ativo (após [`Self::accept_invite`]).
    #[must_use]
    pub fn link_id(&self) -> Option<&str> {
        self.link_id.as_deref()
    }

    /// Entrega um datagrama UDP; `true` se o link o consumiu.
    pub fn receive(&mut self, now: Instant, src: SocketAddr, dst: SocketAddr, data: &[u8]) -> bool {
        self.engine.receive(now, src, dst, data)
    }

    /// Avança timers do link.
    pub fn handle_timeout(&mut self, now: Instant) {
        self.engine.handle_timeout(now);
    }

    /// Próximo instante em que [`Self::handle_timeout`] precisa rodar.
    #[must_use]
    pub fn next_deadline(&self) -> Option<Instant> {
        self.engine.next_deadline()
    }

    /// Datagramas UDP a enviar.
    pub fn drain_transmits(&mut self) -> Vec<Transmit> {
        std::mem::take(&mut self.engine.transmits)
    }

    /// Eventos acumulados.
    pub fn drain_events(&mut self) -> Vec<DirectEvent> {
        self.engine.events.drain(..).collect()
    }

    /// Envia um frame ao Host (o primeiro deve ser o `ClientHello`).
    ///
    /// # Errors
    ///
    /// [`CollabRtcError::ChannelClosed`] se o canal ainda não abriu ou fechou.
    pub fn send_frame(
        &mut self,
        bytes: &[u8],
        reliability: FrameReliability,
        now: Instant,
    ) -> Result<(), CollabRtcError> {
        let id = self.link_id.clone().ok_or(CollabRtcError::ChannelClosed)?;
        self.engine.send_frame(&id, bytes, reliability, now)
    }

    /// `true` se o link pode receber o próximo frame da fila de saída.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.link_id
            .as_deref()
            .is_some_and(|id| self.engine.is_ready(id))
    }

    /// Encerra o link.
    pub fn close(&mut self, reason: &'static str) {
        if let Some(id) = self.link_id.clone() {
            self.engine.close_link(&id, reason);
        }
    }

    /// Reanuncia os endereços locais (troca de rede) antes de [`Self::restart_ice`].
    pub fn refresh_local_candidates(&mut self, local: &LocalCandidates) {
        self.engine.refresh_local_candidates(local);
    }

    /// Inicia um ICE restart sinalizado pelo canal `sync` (`0x85`), no máximo
    /// [`RTC_MAX_UPGRADE_ATTEMPTS`] vezes por sessão.
    ///
    /// # Errors
    ///
    /// [`CollabRtcError::CapacityExceeded`] após o limite de tentativas,
    /// [`CollabRtcError::Aborted`] se já há um restart em curso e
    /// [`CollabRtcError::ChannelClosed`] se o canal `sync` não está vivo.
    pub fn restart_ice(&mut self, now: Instant) -> Result<(), CollabRtcError> {
        let id = self.link_id.clone().ok_or(CollabRtcError::ChannelClosed)?;
        self.engine.restart_ice(&id, now)
    }
}

mod reconnect;

#[cfg(test)]
mod interop_tests;
#[cfg(test)]
mod tests;
