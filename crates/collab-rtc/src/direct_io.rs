//! Atores Tokio da sala direta: um socket UDP dual-stack, descoberta `srflx` por STUN, keepalive do
//! mapeamento NAT e o laço de E/S em volta dos núcleos sans-IO de [`crate::direct`].
//!
//! - [`DirectHostRoom`]: Host. Cria convites de uso único, aceita respostas e entrega os links
//!   abertos como [`RtcWriter`] (`PeerSink`) para o hub (`CollabHub::admit_direct_link`).
//! - [`DirectGuestConnector`]: convidado. Verifica a assinatura do convite **antes** de abrir
//!   qualquer socket, devolve o código de resposta e conecta quando o Host o aceita.

use std::collections::HashMap;
use std::future::poll_fn;
use std::net::SocketAddr;
use std::task::Poll;
use std::time::{Duration, Instant};

use collab::InviteLink;
use collab::PeerRole;
use collab::constants::{PEER_SEND_QUEUE_CAPACITY, REASON_RTC_CLOSED, RTC_SHUTDOWN_GRACE_MS};
use collab::hub::{FrameReliability, OutboundFrame};
use str0m::net::Transmit;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::constants::{
    RTC_CMD_QUEUE_CAPACITY, RTC_EVENT_QUEUE_CAPACITY, RTC_SHUTDOWN_JOIN_SLACK_MS,
    STUN_ATTEMPT_TIMEOUT_MS, UDP_RECV_BUF_LEN,
};
use crate::direct::{
    DirectEvent, DirectGuestAnswer, DirectGuestCore, DirectHostConfig, DirectHostCore,
    DirectInvite, LocalCandidates,
};
use crate::error::CollabRtcError;
use crate::rtc_util::{clamp_tokio_deadline, sleep_until_opt};
use crate::socket::DualStackUdpSocket;
use crate::stun::{
    StunDiscovery, StunPacketOutcome, build_binding_request, generate_tx_id,
    parse_stun_server_host_port,
};
use crate::writer::RtcWriter;

/// Eventos entregues ao adaptador (CLI, Desktop ou testes).
#[derive(Debug)]
#[non_exhaustive]
pub enum DirectRoomEvent {
    /// Os canais `sync` e `presence` abriram: o primeiro frame do convidado precisa ser um
    /// `ClientHello` em até `AUTH_HANDSHAKE_TIMEOUT_MS` (o núcleo fecha o link se nada chegar).
    Open {
        /// Identificador do link.
        link_id: String,
        /// Instante da abertura (`opened_at` de `CollabHub::admit_direct_link`).
        opened_at: Instant,
        /// Escritor limitado que o hub usa como `rtc_writer` do peer.
        writer: RtcWriter,
    },
    /// Qualquer outro evento do núcleo (`Frame`, `LinkClosed`, `InviteExpired`, ...).
    Event(DirectEvent),
}

/// Operações comuns aos dois núcleos, usadas pelo laço genérico.
trait DirectCore: Send + 'static {
    fn receive(&mut self, now: Instant, src: SocketAddr, dst: SocketAddr, data: &[u8]) -> bool;
    fn handle_timeout(&mut self, now: Instant);
    fn next_deadline(&self) -> Option<Instant>;
    fn drain_transmits(&mut self) -> Vec<Transmit>;
    fn drain_events(&mut self) -> Vec<DirectEvent>;
    fn send_frame(
        &mut self,
        link_id: &str,
        bytes: &[u8],
        reliability: FrameReliability,
        now: Instant,
    ) -> Result<(), CollabRtcError>;
    fn close_link(&mut self, link_id: &str, reason: &'static str);
    fn is_ready(&self, link_id: &str) -> bool;
    fn link_ids(&self) -> Vec<String>;
    fn refresh_local_candidates(&mut self, local: &LocalCandidates);
    fn keepalive_due(&mut self, _now: Instant) -> bool {
        false
    }
}

impl DirectCore for DirectHostCore {
    fn receive(&mut self, now: Instant, src: SocketAddr, dst: SocketAddr, data: &[u8]) -> bool {
        Self::receive(self, now, src, dst, data)
    }
    fn handle_timeout(&mut self, now: Instant) {
        Self::handle_timeout(self, now);
    }
    fn next_deadline(&self) -> Option<Instant> {
        Self::next_deadline(self)
    }
    fn drain_transmits(&mut self) -> Vec<Transmit> {
        Self::drain_transmits(self)
    }
    fn drain_events(&mut self) -> Vec<DirectEvent> {
        Self::drain_events(self)
    }
    fn send_frame(
        &mut self,
        link_id: &str,
        bytes: &[u8],
        reliability: FrameReliability,
        now: Instant,
    ) -> Result<(), CollabRtcError> {
        Self::send_frame(self, link_id, bytes, reliability, now)
    }
    fn close_link(&mut self, link_id: &str, reason: &'static str) {
        Self::close_link(self, link_id, reason);
    }
    fn is_ready(&self, link_id: &str) -> bool {
        Self::is_ready(self, link_id)
    }
    fn link_ids(&self) -> Vec<String> {
        Self::link_ids(self)
    }
    fn refresh_local_candidates(&mut self, local: &LocalCandidates) {
        Self::refresh_local_candidates(self, local);
    }
    fn keepalive_due(&mut self, now: Instant) -> bool {
        Self::keepalive_due(self, now)
    }
}

impl DirectCore for DirectGuestCore {
    fn receive(&mut self, now: Instant, src: SocketAddr, dst: SocketAddr, data: &[u8]) -> bool {
        Self::receive(self, now, src, dst, data)
    }
    fn handle_timeout(&mut self, now: Instant) {
        Self::handle_timeout(self, now);
    }
    fn next_deadline(&self) -> Option<Instant> {
        Self::next_deadline(self)
    }
    fn drain_transmits(&mut self) -> Vec<Transmit> {
        Self::drain_transmits(self)
    }
    fn drain_events(&mut self) -> Vec<DirectEvent> {
        Self::drain_events(self)
    }
    fn send_frame(
        &mut self,
        _link_id: &str,
        bytes: &[u8],
        reliability: FrameReliability,
        now: Instant,
    ) -> Result<(), CollabRtcError> {
        Self::send_frame(self, bytes, reliability, now)
    }
    fn close_link(&mut self, _link_id: &str, reason: &'static str) {
        self.close(reason);
    }
    fn is_ready(&self, _link_id: &str) -> bool {
        Self::is_ready(self)
    }
    fn link_ids(&self) -> Vec<String> {
        self.link_id().map(str::to_string).into_iter().collect()
    }
    fn refresh_local_candidates(&mut self, local: &LocalCandidates) {
        Self::refresh_local_candidates(self, local);
    }
}

type Job<C> = Box<dyn FnOnce(&mut C, Instant) + Send>;

/// Handle clonável de um ator de sala direta (executa operações no núcleo, na task do ator).
pub struct DirectHandle<C> {
    cmd_tx: mpsc::Sender<Job<C>>,
    shutdown_tx: watch::Sender<bool>,
    local_port: u16,
    local: LocalCandidates,
}

impl<C> Clone for DirectHandle<C> {
    fn clone(&self) -> Self {
        Self {
            cmd_tx: self.cmd_tx.clone(),
            shutdown_tx: self.shutdown_tx.clone(),
            local_port: self.local_port,
            local: self.local.clone(),
        }
    }
}

impl<C> std::fmt::Debug for DirectHandle<C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DirectHandle")
            .field("local_port", &self.local_port)
            .finish_non_exhaustive()
    }
}

impl<C: Send + 'static> DirectHandle<C> {
    /// Porta UDP efêmera do socket.
    #[must_use]
    pub const fn local_port(&self) -> u16 {
        self.local_port
    }

    /// Endereços locais anunciados nos candidatos ICE.
    #[must_use]
    pub const fn local_candidates(&self) -> &LocalCandidates {
        &self.local
    }

    /// Pede o encerramento do ator (fecha todos os links em até `RTC_SHUTDOWN_GRACE_MS`).
    pub fn trigger_shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
    }

    async fn call<R: Send + 'static>(
        &self,
        job: impl FnOnce(&mut C, Instant) -> R + Send + 'static,
    ) -> Result<R, CollabRtcError> {
        let (tx, rx) = oneshot::channel();
        let boxed: Job<C> = Box::new(move |core, now| {
            let _ = tx.send(job(core, now));
        });
        self.cmd_tx
            .send(boxed)
            .await
            .map_err(|_| CollabRtcError::Shutdown)?;
        rx.await.map_err(|_| CollabRtcError::Shutdown)
    }
}

/// Handle do Host da sala direta.
pub type DirectHostHandle = DirectHandle<DirectHostCore>;
/// Handle do convidado da sala direta.
pub type DirectGuestHandle = DirectHandle<DirectGuestCore>;

impl DirectHostHandle {
    /// Cria um convite de uso único com o ICE completo já coletado.
    ///
    /// # Errors
    ///
    /// [`CollabRtcError::CapacityExceeded`] com o limite de convites pendentes ou
    /// [`CollabRtcError::Shutdown`].
    pub async fn create_invite(&self) -> Result<DirectInvite, CollabRtcError> {
        let local = self.local.clone();
        self.call(move |core, now| core.create_invite(&local, now))
            .await?
    }

    /// Aceita o código `dbml-answer:<...>` colado pelo usuário.
    ///
    /// # Errors
    ///
    /// Erros de [`DirectHostCore::accept_answer`] (`convite já usado`, `convite expirado`, ...).
    pub async fn accept_answer(&self, code: String) -> Result<String, CollabRtcError> {
        self.call(move |core, now| core.accept_answer(&code, now))
            .await?
    }

    /// Define o papel (do token) que o `Reassembler` do link aplica depois da admissão.
    ///
    /// # Errors
    ///
    /// [`CollabRtcError::Shutdown`] se o ator parou.
    pub async fn set_role(&self, link_id: String, role: PeerRole) -> Result<(), CollabRtcError> {
        self.call(move |core, _| core.set_role(&link_id, role))
            .await
    }

    /// Encerra um link (ex.: o hub recusou o `ClientHello`).
    ///
    /// # Errors
    ///
    /// [`CollabRtcError::Shutdown`] se o ator parou.
    pub async fn close_link(
        &self,
        link_id: String,
        reason: &'static str,
    ) -> Result<(), CollabRtcError> {
        self.call(move |core, _| core.close_link(&link_id, reason))
            .await
    }
}

impl DirectGuestHandle {
    /// Inicia um ICE restart sinalizado pelo canal `sync`.
    ///
    /// # Errors
    ///
    /// Erros de [`DirectGuestCore::restart_ice`].
    pub async fn restart_ice(&self) -> Result<(), CollabRtcError> {
        self.call(DirectGuestCore::restart_ice).await?
    }
}

/// Host da sala direta rodando em uma task Tokio.
#[derive(Debug)]
pub struct DirectHostRoom {
    handle: DirectHostHandle,
    events_rx: mpsc::Receiver<DirectRoomEvent>,
    task: JoinHandle<()>,
}

impl DirectHostRoom {
    /// Abre o socket UDP, descobre os candidatos `srflx` (se houver STUN) e inicia o ator.
    ///
    /// # Errors
    ///
    /// [`CollabRtcError::Io`] se o bind falhar ou erros do núcleo ao criá-lo.
    pub async fn bind(
        config: DirectHostConfig,
        stun_servers: Vec<String>,
        include_loopback: bool,
    ) -> Result<Self, CollabRtcError> {
        let core = DirectHostCore::new(config)?;
        let (handle, events_rx, task) = spawn_actor(core, &stun_servers, include_loopback).await?;
        Ok(Self {
            handle,
            events_rx,
            task,
        })
    }

    /// Handle clonável.
    #[must_use]
    pub fn handle(&self) -> DirectHostHandle {
        self.handle.clone()
    }

    /// Próximo evento, ou `None` com o ator parado.
    pub async fn recv_event(&mut self) -> Option<DirectRoomEvent> {
        self.events_rx.recv().await
    }

    /// Encerra o ator e aguarda a task terminar.
    pub async fn shutdown(self) {
        self.handle.trigger_shutdown();
        let _ = tokio::time::timeout(
            Duration::from_millis(RTC_SHUTDOWN_GRACE_MS + RTC_SHUTDOWN_JOIN_SLACK_MS),
            self.task,
        )
        .await;
    }
}

/// Convidado da sala direta rodando em uma task Tokio.
#[derive(Debug)]
pub struct DirectGuestConnector {
    handle: DirectGuestHandle,
    events_rx: mpsc::Receiver<DirectRoomEvent>,
    task: JoinHandle<()>,
}

impl DirectGuestConnector {
    /// Verifica o convite (assinatura de `#os=` com `#h=`), descobre os candidatos, abre o
    /// socket e devolve o conector junto do código `dbml-answer:<...>`.
    ///
    /// Nenhum socket é aberto nem enviado qualquer pacote se a verificação falhar.
    ///
    /// # Errors
    ///
    /// Erros de [`DirectGuestCore::accept_invite`] (assinatura inválida, offer adulterado) e de
    /// E/S.
    pub async fn start(
        link: &InviteLink,
        stun_servers: Vec<String>,
        include_loopback: bool,
    ) -> Result<(Self, DirectGuestAnswer), CollabRtcError> {
        let mut core = DirectGuestCore::new(link)?;
        core.verify_offer()?;
        let socket = DualStackUdpSocket::bind_ephemeral().await?;
        let host_addrs = socket.local_host_addrs(include_loopback);
        let (srflx, stun_targets) = discover_srflx(&socket, &host_addrs, &stun_servers).await;
        let local = LocalCandidates {
            host: host_addrs.clone(),
            srflx,
        };
        let answer = core.accept_invite(&local, Instant::now())?;
        let (handle, events_rx, task) = run_actor(
            core,
            socket,
            host_addrs,
            local,
            stun_targets,
            include_loopback,
        );
        Ok((
            Self {
                handle,
                events_rx,
                task,
            },
            answer,
        ))
    }

    /// Handle clonável.
    #[must_use]
    pub fn handle(&self) -> DirectGuestHandle {
        self.handle.clone()
    }

    /// Próximo evento, ou `None` com o ator parado.
    pub async fn recv_event(&mut self) -> Option<DirectRoomEvent> {
        self.events_rx.recv().await
    }

    /// Encerra o ator e aguarda a task terminar.
    pub async fn shutdown(self) {
        self.handle.trigger_shutdown();
        let _ = tokio::time::timeout(
            Duration::from_millis(RTC_SHUTDOWN_GRACE_MS + RTC_SHUTDOWN_JOIN_SLACK_MS),
            self.task,
        )
        .await;
    }
}

async fn spawn_actor<C: DirectCore>(
    core: C,
    stun_servers: &[String],
    include_loopback: bool,
) -> Result<
    (
        DirectHandle<C>,
        mpsc::Receiver<DirectRoomEvent>,
        JoinHandle<()>,
    ),
    CollabRtcError,
> {
    let socket = DualStackUdpSocket::bind_ephemeral().await?;
    let host_addrs = socket.local_host_addrs(include_loopback);
    let (srflx, stun_targets) = discover_srflx(&socket, &host_addrs, stun_servers).await;
    let local = LocalCandidates {
        host: host_addrs.clone(),
        srflx,
    };
    Ok(run_actor(
        core,
        socket,
        host_addrs,
        local,
        stun_targets,
        include_loopback,
    ))
}

fn run_actor<C: DirectCore>(
    core: C,
    socket: DualStackUdpSocket,
    host_addrs: Vec<SocketAddr>,
    local: LocalCandidates,
    stun_targets: Vec<SocketAddr>,
    include_loopback: bool,
) -> (
    DirectHandle<C>,
    mpsc::Receiver<DirectRoomEvent>,
    JoinHandle<()>,
) {
    let (cmd_tx, cmd_rx) = mpsc::channel(RTC_CMD_QUEUE_CAPACITY);
    let (events_tx, events_rx) = mpsc::channel(RTC_EVENT_QUEUE_CAPACITY);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let handle = DirectHandle {
        cmd_tx,
        shutdown_tx,
        local_port: socket.local_port(),
        local,
    };
    let actor = DirectActor {
        core,
        socket,
        host_addrs,
        stun_targets,
        include_loopback,
        regather: false,
        cmd_rx,
        events_tx,
        shutdown_rx,
        outbound: HashMap::new(),
        order: Vec::new(),
        rr_cursor: 0,
    };
    (handle, events_rx, tokio::spawn(actor.run()))
}

/// Resolve os servidores STUN e descobre os candidatos `srflx` pelo mesmo socket do `Rtc`.
/// Devolve também os destinos resolvidos (usados no keepalive).
async fn discover_srflx(
    socket: &DualStackUdpSocket,
    host_addrs: &[SocketAddr],
    servers: &[String],
) -> (Vec<(SocketAddr, SocketAddr)>, Vec<SocketAddr>) {
    if servers.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut targets = Vec::new();
    for raw in servers {
        let Ok(host_port) = parse_stun_server_host_port(raw) else {
            continue;
        };
        if let Ok(addrs) = tokio::net::lookup_host(host_port).await {
            for addr in addrs {
                if !targets.contains(&addr) {
                    targets.push(addr);
                }
            }
        }
    }

    let srflx = discover_srflx_from(socket, host_addrs, &targets).await;
    (srflx, targets)
}

/// Descobre os candidatos `srflx` a partir de destinos STUN já resolvidos.
async fn discover_srflx_from(
    socket: &DualStackUdpSocket,
    host_addrs: &[SocketAddr],
    targets: &[SocketAddr],
) -> Vec<(SocketAddr, SocketAddr)> {
    if targets.is_empty() {
        return Vec::new();
    }
    let mut discovery = StunDiscovery::new(true);
    discovery.set_targets(targets.to_vec(), Instant::now());
    let mut buf = vec![0u8; UDP_RECV_BUF_LEN];
    while !discovery.is_done() {
        if discovery.drive_probes(socket, Instant::now()).await {
            break;
        }
        let wake = discovery
            .next_deadline()
            .and_then(|at| clamp_tokio_deadline(Instant::now(), at))
            .unwrap_or_else(|| {
                tokio::time::Instant::now() + Duration::from_millis(STUN_ATTEMPT_TIMEOUT_MS)
            });
        tokio::select! {
            res = socket.recv_from(&mut buf) => {
                if let Ok((len, _)) = res
                    && let StunPacketOutcome::Consumed { just_finished: true, .. } =
                        discovery.try_handle_packet(&buf[..len], socket, host_addrs)
                {
                    break;
                }
            }
            () = tokio::time::sleep_until(wake) => {}
        }
    }
    discovery.discovered().to_vec()
}

struct DirectActor<C: DirectCore> {
    core: C,
    socket: DualStackUdpSocket,
    host_addrs: Vec<SocketAddr>,
    stun_targets: Vec<SocketAddr>,
    include_loopback: bool,
    /// Um link entrou em retentativa: recoletar endereços locais (o público pode ter mudado).
    regather: bool,
    cmd_rx: mpsc::Receiver<Job<C>>,
    events_tx: mpsc::Sender<DirectRoomEvent>,
    shutdown_rx: watch::Receiver<bool>,
    outbound: HashMap<String, mpsc::Receiver<OutboundFrame>>,
    order: Vec<String>,
    rr_cursor: usize,
}

enum Action<C> {
    /// `true` quando o `watch` foi fechado (todos os emissores caíram sem `trigger_shutdown`).
    Shutdown {
        closed: bool,
    },
    Udp(Result<(usize, SocketAddr), CollabRtcError>),
    Cmd(Option<Job<C>>),
    Outbound(String, Option<OutboundFrame>),
    Timer,
}

impl<C: DirectCore> DirectActor<C> {
    async fn run(mut self) {
        let mut recv_buf = vec![0u8; UDP_RECV_BUF_LEN];
        loop {
            if *self.shutdown_rx.borrow() {
                break;
            }
            self.flush().await;
            if std::mem::take(&mut self.regather) {
                self.regather_local_candidates().await;
            }
            let now = Instant::now();
            let deadline = self
                .core
                .next_deadline()
                .and_then(|at| clamp_tokio_deadline(now, at));

            // `Rtc` não é `Sync`: o `select!` só enxerga um retrato de quem aceita o próximo frame.
            let ready: Vec<bool> = self.order.iter().map(|id| self.core.is_ready(id)).collect();
            let action = {
                let outbound = &mut self.outbound;
                let order = &self.order;
                let rr_cursor = &mut self.rr_cursor;
                tokio::select! {
                    biased;
                    changed = self.shutdown_rx.changed() => Action::Shutdown { closed: changed.is_err() },
                    res = self.socket.recv_from(&mut recv_buf) => Action::Udp(res),
                    cmd = self.cmd_rx.recv() => Action::Cmd(cmd),
                    next = poll_fn(|cx| poll_outbound(&ready, outbound, order, rr_cursor, cx)) => {
                        Action::Outbound(next.0, next.1)
                    }
                    () = sleep_until_opt(deadline), if deadline.is_some() => Action::Timer,
                }
            };

            let now = Instant::now();
            match action {
                Action::Shutdown { closed } => {
                    if closed || *self.shutdown_rx.borrow() {
                        break;
                    }
                }
                Action::Udp(Ok((len, src))) => {
                    if let Some(dst) = self.socket.destination_for_source(src, &self.host_addrs) {
                        self.core.receive(now, src, dst, &recv_buf[..len]);
                    }
                }
                Action::Udp(Err(err)) => tracing::debug!(?err, "UDP recv_from (sala direta)"),
                Action::Cmd(Some(job)) => job(&mut self.core, now),
                Action::Cmd(None) => break,
                Action::Outbound(link_id, frame) => self.on_outbound(&link_id, frame, now),
                Action::Timer => {
                    self.core.handle_timeout(now);
                    if self.core.keepalive_due(now) {
                        Self::send_stun_keepalive(&self.socket, &self.stun_targets).await;
                    }
                }
            }
        }
        self.graceful_shutdown().await;
    }

    fn on_outbound(&mut self, link_id: &str, frame: Option<OutboundFrame>, now: Instant) {
        match frame {
            Some(OutboundFrame::Binary {
                bytes, reliability, ..
            }) => {
                if let Err(err) = self.core.send_frame(link_id, &bytes, reliability, now) {
                    tracing::debug!(link_id, ?err, "falha ao enviar frame no link direto");
                    self.core.close_link(link_id, REASON_RTC_CLOSED);
                }
            }
            Some(OutboundFrame::Close { reason, .. }) => self.core.close_link(link_id, reason),
            None => self.core.close_link(link_id, REASON_RTC_CLOSED),
        }
    }

    /// Recoleta interfaces e `srflx` (STUN) e entrega ao núcleo antes da próxima retentativa.
    async fn regather_local_candidates(&mut self) {
        self.host_addrs = self.socket.local_host_addrs(self.include_loopback);
        let srflx = discover_srflx_from(&self.socket, &self.host_addrs, &self.stun_targets).await;
        self.core.refresh_local_candidates(&LocalCandidates {
            host: self.host_addrs.clone(),
            srflx,
        });
    }

    /// Binding Request periódico: mantém aberto o mapeamento NAT do socket enquanto há convite
    /// pendente. A resposta é ignorada (nenhum `Rtc` a aceita).
    async fn send_stun_keepalive(socket: &DualStackUdpSocket, targets: &[SocketAddr]) {
        for &target in targets {
            let Ok(tx_id) = generate_tx_id() else {
                continue;
            };
            if let Err(err) = socket.send_to(&build_binding_request(tx_id), target).await {
                tracing::debug!(%target, ?err, "keepalive STUN falhou");
            }
        }
    }

    /// Envia os datagramas pendentes e converte os eventos do núcleo para o adaptador.
    async fn flush(&mut self) {
        loop {
            let transmits = self.core.drain_transmits();
            for tx in &transmits {
                if let Err(err) = self.socket.send_to(&tx.contents, tx.destination).await {
                    tracing::debug!(dest = %tx.destination, ?err, "UDP send_to (sala direta)");
                }
            }
            let events = self.core.drain_events();
            if events.is_empty() && transmits.is_empty() {
                return;
            }
            for ev in events {
                self.dispatch(ev).await;
            }
        }
    }

    async fn dispatch(&mut self, ev: DirectEvent) {
        match ev {
            DirectEvent::LinkOpen { link_id } => {
                let (writer, rx) = RtcWriter::channel(PEER_SEND_QUEUE_CAPACITY);
                self.outbound.insert(link_id.clone(), rx);
                self.order.push(link_id.clone());
                let _ = self
                    .events_tx
                    .send(DirectRoomEvent::Open {
                        link_id,
                        opened_at: Instant::now(),
                        writer,
                    })
                    .await;
            }
            other => {
                match &other {
                    DirectEvent::LinkClosed { link_id, .. } => {
                        self.outbound.remove(link_id);
                        self.order.retain(|id| id != link_id);
                    }
                    // a sessão daquele link acabou: o próximo `Open` traz um escritor novo
                    DirectEvent::Reconnecting { link_id, .. } => {
                        self.outbound.remove(link_id);
                        self.order.retain(|id| id != link_id);
                        self.regather = true;
                    }
                    _ => {}
                }
                let _ = self.events_tx.send(DirectRoomEvent::Event(other)).await;
            }
        }
    }

    async fn graceful_shutdown(&mut self) {
        for link_id in self.core.link_ids() {
            self.core.close_link(&link_id, REASON_RTC_CLOSED);
        }
        self.flush().await;
    }
}

fn poll_outbound(
    ready: &[bool],
    outbound: &mut HashMap<String, mpsc::Receiver<OutboundFrame>>,
    order: &[String],
    rr_cursor: &mut usize,
    cx: &mut std::task::Context<'_>,
) -> Poll<(String, Option<OutboundFrame>)> {
    let len = order.len();
    if len == 0 {
        return Poll::Pending;
    }
    let start = *rr_cursor % len;
    for offset in 0..len {
        let idx = (start + offset) % len;
        let link_id = &order[idx];
        if !ready.get(idx).copied().unwrap_or(false) {
            continue;
        }
        let Some(rx) = outbound.get_mut(link_id) else {
            continue;
        };
        if let Poll::Ready(frame) = rx.poll_recv(cx) {
            *rr_cursor = (idx + 1) % len;
            return Poll::Ready((link_id.clone(), frame));
        }
    }
    Poll::Pending
}

#[cfg(test)]
mod tests {
    use super::*;
    use collab::RoomKey;
    use collab::signal::HostIdentity;

    const SALA_TESTE: &str = "direct-io-teste";
    const CHAVE_TESTE: u8 = 7;
    const ESPERA_ENCERRAMENTO: Duration = Duration::from_secs(2);

    /// Sem `trigger_shutdown`, derrubar todos os handles precisa encerrar o ator (e não girar a
    /// 100% de CPU com `watch::Receiver::changed()` devolvendo `Err` para sempre).
    #[tokio::test(flavor = "current_thread")]
    async fn actor_exits_when_all_handles_drop_without_shutdown() {
        let identity = HostIdentity::generate().expect("identidade");
        let config =
            DirectHostConfig::new(SALA_TESTE, RoomKey::from_bytes([CHAVE_TESTE; 32]), identity);
        let core = DirectHostCore::new(config).expect("núcleo");
        let (handle, events_rx, task) = spawn_actor(core, &[], true).await.expect("ator");
        drop(handle);
        drop(events_rx);
        let finished = tokio::time::timeout(ESPERA_ENCERRAMENTO, task).await;
        assert!(
            finished.is_ok(),
            "ator não encerrou após cair todos os handles"
        );
    }
}
