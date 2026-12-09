//! Host-side WebRTC acceptor (`RtcHostAcceptor`) sharing a single dual-stack UDP socket
//! across up to `MAX_RTC_PEERS` active `str0m::Rtc` peers and `MAX_PENDING_UPGRADES` in-flight upgrades.

use std::collections::HashMap;
use std::future::poll_fn;
use std::net::SocketAddr;
use std::task::Poll;
use std::time::{Duration, Instant};

use collab::constants::{
    DEFAULT_STUN_SERVERS, MAX_PENDING_UPGRADES, MAX_RTC_PEERS, PEER_SEND_QUEUE_CAPACITY,
    REASON_RTC_CHUNK_PROTOCOL, REASON_RTC_CLOSED, REASON_RTC_DETACHED,
    RTC_ICE_DISCONNECTED_GRACE_MS, RTC_SHUTDOWN_GRACE_MS, RTC_UPGRADE_TIMEOUT_MS,
};
use collab::hub::OutboundFrame;
use collab::signal::{HostIdentity, SignalMessage};
use collab::upgrade::{HostAction, HostEvent, HostUpgrade, HostUpgradeConfig};
use collab::{PeerRole, generate_upgrade_id};
use str0m::change::SdpOffer;
use str0m::net::{Protocol, Receive, Transmit};
use str0m::{Candidate, Event, IceConnectionState, Input, Rtc};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use crate::constants::{
    ICE_TRANSPORT_UDP, RTC_CMD_QUEUE_CAPACITY, RTC_EVENT_QUEUE_CAPACITY,
    RTC_SHUTDOWN_JOIN_SLACK_MS, SHUTDOWN_POLL_STEP_MS, UDP_RECV_BUF_LEN,
};
use crate::error::CollabRtcError;
use crate::rtc_util::{
    add_local_candidates, build_rtc_config, clamp_tokio_deadline, drain_rtc_outputs,
    extract_sdp_ice_ufrag, min_opt_instant, parse_remote_candidate, sleep_until_opt,
};
use crate::socket::DualStackUdpSocket;
use crate::stun::{
    StunDiscovery, StunPacketOutcome, extract_stun_local_ufrag, is_stun_packet,
    spawn_stun_resolver_into,
};
use crate::writer::{DataChannelPipe, RtcWriter};

const HOST_DISCONNECTED_FALLBACK_MS: u64 = RTC_ICE_DISCONNECTED_GRACE_MS + RTC_UPGRADE_TIMEOUT_MS;

/// Configuration for [`RtcHostAcceptor`].
#[derive(Debug, Clone)]
pub struct HostRtcConfig {
    /// Room identifier bound into Host ECDSA P-256 answer signatures.
    pub room_id: String,
    /// Ephemeral Host P-256 signing identity (required when `p2p_enabled` is `true`).
    pub identity: Option<HostIdentity>,
    /// Whether this room currently accepts P2P WebRTC upgrades (D15).
    pub p2p_enabled: bool,
    /// Configurable STUN servers (`stun:host:port`); empty list disables STUN (`[]` per D10).
    pub stun_servers: Vec<String>,
    /// Maximum concurrent RTC-connected guest peers (`<= MAX_RTC_PEERS`).
    pub max_rtc_peers: usize,
    /// Maximum concurrent in-flight P2P upgrades (`<= MAX_PENDING_UPGRADES`).
    pub max_pending_upgrades: usize,
    /// Whether to include `127.0.0.1` / `[::1]` host candidates alongside LAN addresses.
    pub include_loopback_candidates: bool,
}

impl HostRtcConfig {
    /// Builds a [`HostRtcConfig`] with default STUN servers and `MAX_RTC_PEERS` / `MAX_PENDING_UPGRADES`.
    #[must_use]
    pub fn new(room_id: impl Into<String>, identity: Option<HostIdentity>) -> Self {
        let p2p_enabled = identity.is_some();
        Self {
            room_id: room_id.into(),
            identity,
            p2p_enabled,
            stun_servers: DEFAULT_STUN_SERVERS
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            max_rtc_peers: MAX_RTC_PEERS,
            max_pending_upgrades: MAX_PENDING_UPGRADES,
            include_loopback_candidates: true,
        }
    }

    /// Overrides the configured STUN server URIs (pass an empty `Vec` to disable STUN).
    #[must_use]
    pub fn with_stun_servers(mut self, stun_servers: Vec<String>) -> Self {
        self.stun_servers = stun_servers;
        self
    }

    /// Controls whether loopback host candidates are advertised.
    #[must_use]
    pub const fn with_loopback_candidates(mut self, include: bool) -> Self {
        self.include_loopback_candidates = include;
        self
    }
}

/// Inbound control messages delivered to [`RtcHostAcceptor`] from the room actor.
#[derive(Debug, Clone)]
pub enum HostRtcCommand {
    /// Decrypted `FRAME_SIGNAL` received via relay or WS from an authenticated guest.
    InboundSignal {
        /// Authenticated origin `peer_id` from `FRAME_ROUTED`.
        from_peer_id: String,
        /// Peer's authenticated role in [`collab::hub::CollabHub`] (enforced by `Reassembler`).
        peer_role: PeerRole,
        /// Decrypted [`SignalMessage`].
        message: SignalMessage,
    },
    /// Notifies the acceptor that a peer left the room completely.
    PeerLeft {
        /// Departing guest `peer_id`.
        peer_id: String,
    },
    /// Dynamically enables or disables P2P upgrades on the Host.
    SetP2pEnabled(bool),
}

/// Events emitted by [`RtcHostAcceptor`] to the surrounding Host room actor.
#[derive(Debug)]
pub enum HostRtcEvent {
    /// Outbound encrypted signaling payload to route unicast to `target_peer_id`.
    SendSignal {
        /// Destination guest `peer_id`.
        target_peer_id: String,
        /// Signaling payload (answers carry Host ECDSA P-256 signature).
        message: SignalMessage,
    },
    /// Both `"sync"` and `"presence"` `DataChannel`s are open; caller should attach `writer` to [`collab::hub::CollabHub`].
    PeerConnected {
        /// Connected guest `peer_id`.
        peer_id: String,
        /// Matching upgrade identifier.
        upgrade_id: String,
        /// Bounded [`RtcWriter`] implementing [`collab::hub::PeerSink`].
        writer: RtcWriter,
    },
    /// Reassembled `"sync"` frame or `"presence"` frame ready for [`collab::hub::CollabHub::inbound_rtc_frame`].
    InboundFrame {
        /// Origin guest `peer_id`.
        peer_id: String,
        /// Raw wire frame bytes (`0x80`..`0x85` etc.).
        bytes: Vec<u8>,
    },
    /// Peer RTC link closed, failed, or violated `FRAME_CHUNK`; caller should detach RTC and fall back to WS.
    PeerDisconnected {
        /// Guest `peer_id` whose RTC link terminated.
        peer_id: String,
        /// Static teardown reason (e.g. `REASON_RTC_CHUNK_PROTOCOL`, `REASON_RTC_CLOSED`).
        reason: &'static str,
    },
}

/// Cloneable command handle to a running [`RtcHostAcceptor`].
#[derive(Clone, Debug)]
pub struct HostRtcHandle {
    local_port: u16,
    cmd_tx: mpsc::Sender<HostInternalCmd>,
    shutdown_tx: watch::Sender<bool>,
}

impl HostRtcHandle {
    /// Returns the ephemeral UDP port bound by the Host socket.
    #[must_use]
    pub const fn local_port(&self) -> u16 {
        self.local_port
    }

    /// Submits an inbound signaling message for processing by the Host RTC actor.
    ///
    /// # Errors
    ///
    /// Returns [`CollabRtcError::Shutdown`] if the acceptor actor has stopped.
    pub async fn send_signal(
        &self,
        from_peer_id: String,
        peer_role: PeerRole,
        message: SignalMessage,
    ) -> Result<(), CollabRtcError> {
        self.cmd_tx
            .send(HostInternalCmd::Public(HostRtcCommand::InboundSignal {
                from_peer_id,
                peer_role,
                message,
            }))
            .await
            .map_err(|_| CollabRtcError::Shutdown)
    }

    /// Non-blocking variant of [`Self::send_signal`].
    ///
    /// # Errors
    ///
    /// Returns [`CollabRtcError::CapacityExceeded`] if the command queue is full or
    /// [`CollabRtcError::Shutdown`] if the actor stopped.
    pub fn try_send_signal(
        &self,
        from_peer_id: String,
        peer_role: PeerRole,
        message: SignalMessage,
    ) -> Result<(), CollabRtcError> {
        self.cmd_tx
            .try_send(HostInternalCmd::Public(HostRtcCommand::InboundSignal {
                from_peer_id,
                peer_role,
                message,
            }))
            .map_err(|err| match err {
                mpsc::error::TrySendError::Full(_) => CollabRtcError::CapacityExceeded,
                mpsc::error::TrySendError::Closed(_) => CollabRtcError::Shutdown,
            })
    }

    /// Notifies the acceptor that `peer_id` departed the room.
    ///
    /// # Errors
    ///
    /// Returns [`CollabRtcError::Shutdown`] if the acceptor actor has stopped.
    pub async fn peer_left(&self, peer_id: String) -> Result<(), CollabRtcError> {
        self.cmd_tx
            .send(HostInternalCmd::Public(HostRtcCommand::PeerLeft {
                peer_id,
            }))
            .await
            .map_err(|_| CollabRtcError::Shutdown)
    }

    /// Toggles whether P2P upgrades are accepted on the Host.
    ///
    /// # Errors
    ///
    /// Returns [`CollabRtcError::Shutdown`] if the acceptor actor has stopped.
    pub async fn set_p2p_enabled(&self, enabled: bool) -> Result<(), CollabRtcError> {
        self.cmd_tx
            .send(HostInternalCmd::Public(HostRtcCommand::SetP2pEnabled(
                enabled,
            )))
            .await
            .map_err(|_| CollabRtcError::Shutdown)
    }

    /// Signals the Host RTC actor to close all active `Rtc` links and shut down cleanly within
    /// `RTC_SHUTDOWN_GRACE_MS`.
    pub fn trigger_shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
    }
}

/// Running Host WebRTC acceptor owning the command handle, event stream, and background task.
#[derive(Debug)]
pub struct RtcHostAcceptor {
    handle: HostRtcHandle,
    events_rx: mpsc::Receiver<HostRtcEvent>,
    task: JoinHandle<()>,
}

impl RtcHostAcceptor {
    /// Binds a single ephemeral dual-stack UDP socket and starts the Host WebRTC actor task.
    ///
    /// # Errors
    ///
    /// Returns [`CollabRtcError::Io`] if binding the UDP socket fails or
    /// [`CollabRtcError::InvalidConfig`] if `p2p_enabled` is `true` without a [`HostIdentity`].
    pub async fn bind(config: HostRtcConfig) -> Result<Self, CollabRtcError> {
        if config.p2p_enabled && config.identity.is_none() {
            return Err(CollabRtcError::InvalidConfig(
                "p2p_enabled requires a HostIdentity",
            ));
        }

        let socket = DualStackUdpSocket::bind_ephemeral().await?;
        let local_port = socket.local_port();
        let host_addrs = socket.local_host_addrs(config.include_loopback_candidates);

        let (cmd_tx, cmd_rx) = mpsc::channel(RTC_CMD_QUEUE_CAPACITY);
        let (events_tx, events_rx) = mpsc::channel(RTC_EVENT_QUEUE_CAPACITY);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        if !config.stun_servers.is_empty() {
            spawn_stun_resolver_into(
                config.stun_servers.clone(),
                cmd_tx.clone(),
                HostInternalCmd::ResolvedStunTargets,
            );
        }

        let upgrade_cfg = HostUpgradeConfig {
            room_id: config.room_id,
            p2p_enabled: config.p2p_enabled,
            max_rtc_peers: config.max_rtc_peers.min(MAX_RTC_PEERS),
            max_pending_upgrades: config.max_pending_upgrades.min(MAX_PENDING_UPGRADES),
            identity: config.identity,
        };

        let actor = HostActor::new(
            socket,
            host_addrs,
            upgrade_cfg,
            !config.stun_servers.is_empty(),
            cmd_rx,
            events_tx,
            shutdown_rx,
        );
        let task = tokio::spawn(actor.run());

        let handle = HostRtcHandle {
            local_port,
            cmd_tx,
            shutdown_tx,
        };

        Ok(Self {
            handle,
            events_rx,
            task,
        })
    }

    /// Returns a cloneable [`HostRtcHandle`].
    #[must_use]
    pub fn handle(&self) -> HostRtcHandle {
        self.handle.clone()
    }

    /// Receives the next [`HostRtcEvent`] from the acceptor, or `None` once shut down.
    pub async fn recv_event(&mut self) -> Option<HostRtcEvent> {
        self.events_rx.recv().await
    }

    /// Splits the acceptor into its handle, event receiver, and actor join handle.
    #[must_use]
    pub fn split(self) -> (HostRtcHandle, mpsc::Receiver<HostRtcEvent>, JoinHandle<()>) {
        (self.handle, self.events_rx, self.task)
    }

    /// Triggers clean shutdown and awaits termination within `RTC_SHUTDOWN_GRACE_MS`.
    pub async fn shutdown(self) {
        self.handle.trigger_shutdown();
        let _ = tokio::time::timeout(
            Duration::from_millis(RTC_SHUTDOWN_GRACE_MS + RTC_SHUTDOWN_JOIN_SLACK_MS),
            self.task,
        )
        .await;
    }
}

#[derive(Debug)]
enum HostInternalCmd {
    Public(HostRtcCommand),
    ResolvedStunTargets(Vec<SocketAddr>),
}

enum HostLoopAction {
    /// `closed`: o `watch` fechou (todos os emissores caíram sem `trigger_shutdown`).
    Shutdown {
        closed: bool,
    },
    Udp(Result<(usize, SocketAddr), CollabRtcError>),
    Cmd(Option<HostInternalCmd>),
    Outbound(Option<(String, Option<OutboundFrame>)>),
    Timer,
}

struct HostPeerSession {
    peer_id: String,
    upgrade_id: String,
    rtc: Rtc,
    pipe: DataChannelPipe,
    outbound_rx: Option<mpsc::Receiver<OutboundFrame>>,
    next_timeout: Instant,
    connected_emitted: bool,
    local_ice_complete_sent: bool,
    disconnected_since: Option<Instant>,
}

struct HostActor {
    socket: DualStackUdpSocket,
    host_addrs: Vec<SocketAddr>,
    upgrade: HostUpgrade,
    sessions: HashMap<String, HostPeerSession>,
    peer_order: Vec<String>,
    rr_cursor: usize,
    ufrag_to_peer: HashMap<String, String>,
    addr_to_peer: HashMap<SocketAddr, String>,
    stun: StunDiscovery,
    cmd_rx: mpsc::Receiver<HostInternalCmd>,
    events_tx: mpsc::Sender<HostRtcEvent>,
    shutdown_rx: watch::Receiver<bool>,
}

impl HostActor {
    fn new(
        socket: DualStackUdpSocket,
        host_addrs: Vec<SocketAddr>,
        upgrade_cfg: HostUpgradeConfig,
        stun_enabled: bool,
        cmd_rx: mpsc::Receiver<HostInternalCmd>,
        events_tx: mpsc::Sender<HostRtcEvent>,
        shutdown_rx: watch::Receiver<bool>,
    ) -> Self {
        Self {
            socket,
            host_addrs,
            upgrade: HostUpgrade::new(upgrade_cfg),
            sessions: HashMap::new(),
            peer_order: Vec::new(),
            rr_cursor: 0,
            ufrag_to_peer: HashMap::new(),
            addr_to_peer: HashMap::new(),
            stun: StunDiscovery::new(stun_enabled),
            cmd_rx,
            events_tx,
            shutdown_rx,
        }
    }

    async fn run(mut self) {
        let mut recv_buf = vec![0u8; UDP_RECV_BUF_LEN];

        loop {
            if *self.shutdown_rx.borrow() {
                break;
            }

            let now = Instant::now();
            self.flush_pending_chunks_all(now).await;
            let sleep_deadline = self.compute_next_tokio_deadline(now);

            let action = {
                let shutdown_rx = &mut self.shutdown_rx;
                let socket = &self.socket;
                let cmd_rx = &mut self.cmd_rx;
                let sessions = &mut self.sessions;
                let peer_order = &self.peer_order;
                let rr_cursor = &mut self.rr_cursor;

                tokio::select! {
                    biased;

                    changed = shutdown_rx.changed() => {
                        HostLoopAction::Shutdown { closed: changed.is_err() }
                    }

                    recv_res = socket.recv_from(&mut recv_buf) => {
                        HostLoopAction::Udp(recv_res)
                    }

                    cmd = cmd_rx.recv() => {
                        HostLoopAction::Cmd(cmd)
                    }

                    outbound = poll_fn(|cx| poll_next_outbound_disjoint(sessions, peer_order, rr_cursor, cx)) => {
                        HostLoopAction::Outbound(outbound)
                    }

                    () = sleep_until_opt(sleep_deadline), if sleep_deadline.is_some() => {
                        HostLoopAction::Timer
                    }
                }
            };

            match action {
                HostLoopAction::Shutdown { closed } => {
                    if closed || *self.shutdown_rx.borrow() {
                        break;
                    }
                }
                HostLoopAction::Udp(Ok((len, src_addr))) => {
                    let now = Instant::now();
                    self.handle_udp_packet(&recv_buf[..len], src_addr, now)
                        .await;
                }
                HostLoopAction::Udp(Err(err)) => {
                    tracing::debug!(?err, "host UDP recv_from error");
                }
                HostLoopAction::Cmd(Some(cmd)) => {
                    let now = Instant::now();
                    self.handle_command(cmd, now).await;
                }
                HostLoopAction::Cmd(None) => break,
                HostLoopAction::Outbound(Some((peer_id, frame_opt))) => {
                    let now = Instant::now();
                    self.handle_outbound_frame(&peer_id, frame_opt, now).await;
                }
                HostLoopAction::Outbound(None) => {}
                HostLoopAction::Timer => {
                    let now = Instant::now();
                    self.handle_timers(now).await;
                }
            }
        }

        self.graceful_shutdown().await;
    }

    fn compute_next_tokio_deadline(&self, now: Instant) -> Option<tokio::time::Instant> {
        let mut earliest = self.upgrade.next_deadline();
        earliest = min_opt_instant(earliest, self.stun.next_deadline());
        for session in self.sessions.values() {
            if session.rtc.is_alive() {
                earliest = min_opt_instant(earliest, Some(session.next_timeout));
            }
            if let Some(since) = session.disconnected_since {
                let disc_deadline = since + Duration::from_millis(HOST_DISCONNECTED_FALLBACK_MS);
                earliest = min_opt_instant(earliest, Some(disc_deadline));
            }
        }
        earliest.and_then(|t| clamp_tokio_deadline(now, t))
    }

    async fn handle_command(&mut self, cmd: HostInternalCmd, now: Instant) {
        match cmd {
            HostInternalCmd::Public(HostRtcCommand::InboundSignal {
                from_peer_id,
                peer_role,
                message,
            }) => {
                if let SignalMessage::Offer { .. } = &message
                    && let Some(session) = self.sessions.get_mut(&from_peer_id)
                {
                    session.pipe.set_role(peer_role);
                }
                let actions = self.upgrade.on(
                    HostEvent::RemoteSignal {
                        from_peer_id,
                        message,
                    },
                    now,
                );
                self.process_host_actions(actions, peer_role, now).await;
            }
            HostInternalCmd::Public(HostRtcCommand::PeerLeft { peer_id }) => {
                let actions = self.upgrade.on(HostEvent::PeerLeft { peer_id }, now);
                self.process_host_actions(actions, PeerRole::Viewer, now)
                    .await;
            }
            HostInternalCmd::Public(HostRtcCommand::SetP2pEnabled(enabled)) => {
                let actions = self.upgrade.on(HostEvent::SetP2pEnabled(enabled), now);
                self.process_host_actions(actions, PeerRole::Viewer, now)
                    .await;
            }
            HostInternalCmd::ResolvedStunTargets(targets) => {
                self.stun.set_targets(targets, now);
                if self.stun.is_done() {
                    self.emit_ice_complete_pending(now).await;
                } else {
                    self.drive_stun_probes(now).await;
                }
            }
        }
    }

    async fn handle_outbound_frame(
        &mut self,
        peer_id: &str,
        frame_opt: Option<OutboundFrame>,
        now: Instant,
    ) {
        let Some(frame) = frame_opt else {
            self.teardown_peer_session(peer_id, REASON_RTC_CLOSED, true, now)
                .await;
            return;
        };

        match frame {
            OutboundFrame::Binary {
                bytes, reliability, ..
            } => {
                let send_res = if let Some(session) = self.sessions.get_mut(peer_id) {
                    session
                        .pipe
                        .send_frame(&mut session.rtc, &bytes, reliability)
                } else {
                    return;
                };
                if let Err(err) = send_res {
                    tracing::debug!(peer_id, ?err, "failed sending outbound RTC frame");
                    self.teardown_peer_session(peer_id, REASON_RTC_CLOSED, true, now)
                        .await;
                    return;
                }
                self.drain_peer_session(peer_id, now).await;
            }
            OutboundFrame::Close { reason, .. } => {
                self.teardown_peer_session(peer_id, reason, true, now).await;
            }
        }
    }

    async fn flush_pending_chunks_all(&mut self, now: Instant) {
        let ids: Vec<String> = self
            .sessions
            .iter()
            .filter(|(_, s)| !s.pipe.is_sync_paused() && s.pipe.has_pending_chunks())
            .map(|(id, _)| id.clone())
            .collect();

        for peer_id in ids {
            let flush_res = if let Some(session) = self.sessions.get_mut(&peer_id) {
                session.pipe.flush_pending_chunks(&mut session.rtc)
            } else {
                continue;
            };
            if flush_res.is_err() {
                self.teardown_peer_session(&peer_id, REASON_RTC_CLOSED, true, now)
                    .await;
            } else {
                self.drain_peer_session(&peer_id, now).await;
            }
        }
    }

    async fn handle_udp_packet(&mut self, buf: &[u8], src_addr: SocketAddr, now: Instant) {
        match self
            .stun
            .try_handle_packet(buf, &self.socket, &self.host_addrs)
        {
            StunPacketOutcome::Consumed {
                new_srflx,
                just_finished,
            } => {
                if let Some((mapped, base)) = new_srflx {
                    self.on_new_srflx(mapped, base, now).await;
                }
                if just_finished {
                    self.emit_ice_complete_pending(now).await;
                }
                return;
            }
            StunPacketOutcome::NotOurs => {}
        }

        let Some(dst_addr) = self
            .socket
            .destination_for_source(src_addr, &self.host_addrs)
        else {
            return;
        };

        let Ok(recv) = Receive::new(Protocol::Udp, src_addr, dst_addr, buf) else {
            return;
        };
        let input = Input::Receive(now, recv);

        let fast_peer_id = if is_stun_packet(buf)
            && let Some(ufrag) = extract_stun_local_ufrag(buf)
        {
            self.ufrag_to_peer.get(ufrag).cloned()
        } else {
            self.addr_to_peer.get(&src_addr).cloned()
        };

        let target_peer_id = if let Some(pid) = fast_peer_id
            && self
                .sessions
                .get(&pid)
                .is_some_and(|s| s.rtc.accepts(&input))
        {
            Some(pid)
        } else {
            self.sessions
                .iter()
                .find(|(_, s)| s.rtc.accepts(&input))
                .map(|(pid, _)| pid.clone())
        };

        let Some(peer_id) = target_peer_id else {
            return;
        };

        self.addr_to_peer.insert(src_addr, peer_id.clone());
        let handle_res = if let Some(session) = self.sessions.get_mut(&peer_id) {
            session.rtc.handle_input(input)
        } else {
            return;
        };
        if let Err(err) = handle_res {
            tracing::debug!(peer_id, ?err, "str0m handle_input error");
            self.teardown_peer_session(&peer_id, REASON_RTC_DETACHED, true, now)
                .await;
            return;
        }

        self.drain_peer_session(&peer_id, now).await;
    }

    async fn handle_timers(&mut self, now: Instant) {
        let upgrade_actions = self.upgrade.on(HostEvent::Tick, now);
        self.process_host_actions(upgrade_actions, PeerRole::Viewer, now)
            .await;

        self.drive_stun_probes(now).await;

        let due_peers: Vec<String> = self
            .sessions
            .iter()
            .filter(|(_, s)| s.rtc.is_alive() && now >= s.next_timeout)
            .map(|(id, _)| id.clone())
            .collect();

        for peer_id in due_peers {
            let res = if let Some(session) = self.sessions.get_mut(&peer_id) {
                session.rtc.handle_input(Input::Timeout(now))
            } else {
                continue;
            };
            if res.is_err() {
                self.teardown_peer_session(&peer_id, REASON_RTC_DETACHED, true, now)
                    .await;
            } else {
                self.drain_peer_session(&peer_id, now).await;
            }
        }

        let timed_out_disconnected: Vec<String> = self
            .sessions
            .iter()
            .filter(|(_, s)| {
                s.disconnected_since.is_some_and(|since| {
                    now.duration_since(since)
                        >= Duration::from_millis(HOST_DISCONNECTED_FALLBACK_MS)
                })
            })
            .map(|(id, _)| id.clone())
            .collect();

        for peer_id in timed_out_disconnected {
            self.teardown_peer_session(&peer_id, REASON_RTC_DETACHED, true, now)
                .await;
        }
    }

    async fn drive_stun_probes(&mut self, now: Instant) {
        if self.stun.drive_probes(&self.socket, now).await {
            self.emit_ice_complete_pending(now).await;
        }
    }

    async fn on_new_srflx(&mut self, mapped: SocketAddr, base: SocketAddr, now: Instant) {
        let Ok(cand) = Candidate::server_reflexive(mapped, base, ICE_TRANSPORT_UDP) else {
            return;
        };
        let peer_ids: Vec<String> = self.sessions.keys().cloned().collect();
        for peer_id in peer_ids {
            let added_sdp = if let Some(session) = self.sessions.get_mut(&peer_id) {
                let sdp_cand = session
                    .rtc
                    .add_local_candidate(cand.clone())
                    .map(Candidate::to_sdp_string);
                let upgrade_id = session.upgrade_id.clone();
                self.drain_peer_session(&peer_id, now).await;
                sdp_cand.map(|s| (upgrade_id, s))
            } else {
                None
            };
            if let Some((upgrade_id, candidate)) = added_sdp {
                let actions = self.upgrade.on(
                    HostEvent::LocalIceCandidate {
                        peer_id,
                        upgrade_id,
                        candidate,
                        sdp_mid: None,
                        sdp_mline_index: None,
                    },
                    now,
                );
                self.process_host_actions(actions, PeerRole::Viewer, now)
                    .await;
            }
        }
    }

    async fn emit_ice_complete_pending(&mut self, now: Instant) {
        let pending_end: Vec<(String, String)> = self
            .sessions
            .values()
            .filter(|s| !s.local_ice_complete_sent)
            .map(|s| (s.peer_id.clone(), s.upgrade_id.clone()))
            .collect();
        for (peer_id, upgrade_id) in pending_end {
            if let Some(session) = self.sessions.get_mut(&peer_id) {
                session.local_ice_complete_sent = true;
            }
            let actions = self.upgrade.on(
                HostEvent::LocalIceComplete {
                    peer_id,
                    upgrade_id,
                },
                now,
            );
            self.process_host_actions(actions, PeerRole::Viewer, now)
                .await;
        }
    }

    async fn process_host_actions(
        &mut self,
        actions: Vec<HostAction>,
        role_hint: PeerRole,
        now: Instant,
    ) {
        for action in actions {
            match action {
                HostAction::CreateAnswer {
                    peer_id,
                    upgrade_id,
                    offer_sdp,
                    is_restart,
                } => {
                    self.handle_create_answer(
                        peer_id, upgrade_id, &offer_sdp, is_restart, role_hint, now,
                    )
                    .await;
                }
                HostAction::ApplyRemoteIce {
                    peer_id,
                    upgrade_id,
                    candidate,
                    ..
                } => {
                    self.handle_remote_ice(&peer_id, &upgrade_id, &candidate, now)
                        .await;
                }
                HostAction::ApplyRemoteIceEnd { .. } => {}
                HostAction::SendSignal {
                    target_peer_id,
                    message,
                } => {
                    let _ = self
                        .events_tx
                        .send(HostRtcEvent::SendSignal {
                            target_peer_id,
                            message,
                        })
                        .await;
                }
                HostAction::PeerRtcConnected {
                    peer_id,
                    upgrade_id,
                } => {
                    let (writer, new_rx) = RtcWriter::channel(PEER_SEND_QUEUE_CAPACITY);
                    if let Some(session) = self.sessions.get_mut(&peer_id) {
                        if let Some(mut old_rx) = session.outbound_rx.take() {
                            while let Ok(frame) = old_rx.try_recv() {
                                if let OutboundFrame::Binary {
                                    bytes, reliability, ..
                                } = frame
                                {
                                    let _ = session.pipe.send_frame(
                                        &mut session.rtc,
                                        &bytes,
                                        reliability,
                                    );
                                }
                            }
                        }
                        session.outbound_rx = Some(new_rx);
                        session.connected_emitted = true;
                    }
                    let _ = self
                        .events_tx
                        .send(HostRtcEvent::PeerConnected {
                            peer_id,
                            upgrade_id,
                            writer,
                        })
                        .await;
                }
                HostAction::ClosePeerRtc {
                    peer_id,
                    upgrade_id,
                } => {
                    let matches_session = self
                        .sessions
                        .get(&peer_id)
                        .is_some_and(|s| s.upgrade_id == upgrade_id);
                    if matches_session {
                        self.teardown_peer_session(&peer_id, REASON_RTC_CLOSED, false, now)
                            .await;
                    }
                }
            }
        }
    }

    async fn handle_create_answer(
        &mut self,
        peer_id: String,
        upgrade_id: String,
        offer_sdp: &str,
        is_restart: bool,
        role_hint: PeerRole,
        now: Instant,
    ) {
        let Ok(offer) = SdpOffer::from_sdp_string(offer_sdp) else {
            let actions = self.upgrade.on(
                HostEvent::LocalAnswerFailed {
                    peer_id,
                    upgrade_id,
                },
                now,
            );
            Box::pin(self.process_host_actions(actions, role_hint, now)).await;
            return;
        };

        if !is_restart || !self.sessions.contains_key(&peer_id) {
            self.remove_peer_session(&peer_id);
            let mut rtc = build_rtc_config().build(now);
            add_local_candidates(&mut rtc, &self.host_addrs, self.stun.discovered());
            self.sessions.insert(
                peer_id.clone(),
                HostPeerSession {
                    peer_id: peer_id.clone(),
                    upgrade_id: upgrade_id.clone(),
                    rtc,
                    pipe: DataChannelPipe::new(role_hint),
                    outbound_rx: None,
                    next_timeout: now,
                    connected_emitted: false,
                    local_ice_complete_sent: false,
                    disconnected_since: None,
                },
            );
            self.peer_order.push(peer_id.clone());
        } else if let Some(session) = self.sessions.get_mut(&peer_id) {
            session.upgrade_id.clone_from(&upgrade_id);
            session.disconnected_since = None;
            session.local_ice_complete_sent = false;
        }

        let answer_res = if let Some(session) = self.sessions.get_mut(&peer_id) {
            session.rtc.sdp_api().accept_offer(offer)
        } else {
            return;
        };

        let answer_sdp = match answer_res {
            Ok(answer) => answer.to_sdp_string(),
            Err(err) => {
                tracing::debug!(peer_id, ?err, "Host accept_offer failed");
                self.remove_peer_session(&peer_id);
                let actions = self.upgrade.on(
                    HostEvent::LocalAnswerFailed {
                        peer_id,
                        upgrade_id,
                    },
                    now,
                );
                Box::pin(self.process_host_actions(actions, role_hint, now)).await;
                return;
            }
        };

        if let Some(ufrag) = extract_sdp_ice_ufrag(&answer_sdp) {
            self.ufrag_to_peer
                .insert(ufrag.to_string(), peer_id.clone());
        }
        self.drain_peer_session(&peer_id, now).await;

        let actions = self.upgrade.on(
            HostEvent::LocalAnswerReady {
                peer_id: peer_id.clone(),
                upgrade_id: upgrade_id.clone(),
                answer_sdp,
            },
            now,
        );
        Box::pin(self.process_host_actions(actions, role_hint, now)).await;

        if self.stun.is_done() {
            if let Some(session) = self.sessions.get_mut(&peer_id) {
                session.local_ice_complete_sent = true;
            }
            let ice_done = self.upgrade.on(
                HostEvent::LocalIceComplete {
                    peer_id,
                    upgrade_id,
                },
                now,
            );
            Box::pin(self.process_host_actions(ice_done, role_hint, now)).await;
        }
    }

    async fn handle_remote_ice(
        &mut self,
        peer_id: &str,
        upgrade_id: &str,
        candidate: &str,
        now: Instant,
    ) {
        let Ok(Some(cand)) = parse_remote_candidate(candidate) else {
            return;
        };
        let mut matched = false;
        if let Some(session) = self.sessions.get_mut(peer_id)
            && session.upgrade_id == upgrade_id
        {
            session.rtc.add_remote_candidate(cand);
            matched = true;
        }
        if matched {
            self.drain_peer_session(peer_id, now).await;
        }
    }

    async fn drain_peer_session(&mut self, peer_id: &str, now: Instant) {
        let drained = {
            let Some(session) = self.sessions.get_mut(peer_id) else {
                return;
            };
            match drain_rtc_outputs(&mut session.rtc) {
                Ok(d) => {
                    session.next_timeout = d.next_timeout;
                    session.pipe.refresh_backpressure(&mut session.rtc);
                    d
                }
                Err(err) => {
                    tracing::debug!(peer_id, ?err, "str0m poll_output error on Host");
                    self.teardown_peer_session(peer_id, REASON_RTC_DETACHED, true, now)
                        .await;
                    return;
                }
            }
        };

        self.send_transmits(drained.transmits).await;

        for ev in drained.events {
            if !self.handle_rtc_event(peer_id, ev, now).await {
                return;
            }
        }
    }

    async fn handle_rtc_event(&mut self, peer_id: &str, ev: Event, now: Instant) -> bool {
        match ev {
            Event::ChannelOpen(id, label) => {
                let open_payload = if let Some(session) = self.sessions.get_mut(peer_id) {
                    let both = session.pipe.on_channel_open(&mut session.rtc, id, &label);
                    both.then(|| session.upgrade_id.clone())
                } else {
                    None
                };
                if let Some(upgrade_id) = open_payload {
                    let actions = self.upgrade.on(
                        HostEvent::DataChannelsOpen {
                            peer_id: peer_id.to_string(),
                            upgrade_id,
                        },
                        now,
                    );
                    Box::pin(self.process_host_actions(actions, PeerRole::Viewer, now)).await;
                }
                true
            }
            Event::ChannelData(data) => {
                let result = if let Some(session) = self.sessions.get_mut(peer_id) {
                    session.pipe.handle_channel_data(data.id, &data.data)
                } else {
                    return false;
                };
                match result {
                    Ok(Some(bytes)) => {
                        let _ = self
                            .events_tx
                            .send(HostRtcEvent::InboundFrame {
                                peer_id: peer_id.to_string(),
                                bytes,
                            })
                            .await;
                        true
                    }
                    Ok(None) => true,
                    Err(err) => {
                        tracing::debug!(peer_id, ?err, "chunk protocol violation on Host");
                        self.teardown_peer_session(peer_id, REASON_RTC_CHUNK_PROTOCOL, true, now)
                            .await;
                        false
                    }
                }
            }
            Event::ChannelBufferedAmountLow(id) => {
                if let Some(session) = self.sessions.get_mut(peer_id) {
                    session.pipe.on_buffered_amount_low(id);
                }
                true
            }
            Event::ChannelClose(id) => {
                let tracked = self
                    .sessions
                    .get_mut(peer_id)
                    .is_some_and(|s| s.pipe.on_channel_close(id));
                if tracked {
                    self.teardown_peer_session(peer_id, REASON_RTC_CLOSED, true, now)
                        .await;
                    return false;
                }
                true
            }
            Event::Closed => {
                self.teardown_peer_session(peer_id, REASON_RTC_CLOSED, true, now)
                    .await;
                false
            }
            Event::IceConnectionStateChange(state) => {
                let connected_restart_id = if let Some(session) = self.sessions.get_mut(peer_id) {
                    match state {
                        IceConnectionState::Disconnected => {
                            if session.disconnected_since.is_none() {
                                session.disconnected_since = Some(now);
                            }
                            None
                        }
                        IceConnectionState::Connected | IceConnectionState::Completed => {
                            session.disconnected_since = None;
                            session.pipe.both_open().then(|| session.upgrade_id.clone())
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                if let Some(upgrade_id) = connected_restart_id {
                    let actions = self.upgrade.on(
                        HostEvent::DataChannelsOpen {
                            peer_id: peer_id.to_string(),
                            upgrade_id,
                        },
                        now,
                    );
                    Box::pin(self.process_host_actions(actions, PeerRole::Viewer, now)).await;
                }
                true
            }
            _ => true,
        }
    }

    async fn teardown_peer_session(
        &mut self,
        peer_id: &str,
        reason: &'static str,
        notify_upgrade: bool,
        now: Instant,
    ) {
        let Some(mut session) = self.remove_peer_session(peer_id) else {
            return;
        };
        let was_connected = session.connected_emitted;
        if session.rtc.is_alive() {
            let _ = session.rtc.close();
            if let Ok(drained) = drain_rtc_outputs(&mut session.rtc) {
                self.send_transmits(drained.transmits).await;
            }
        }
        if notify_upgrade {
            let actions = self.upgrade.on(
                HostEvent::PeerRtcClosed {
                    peer_id: peer_id.to_string(),
                },
                now,
            );
            Box::pin(self.process_host_actions(actions, PeerRole::Viewer, now)).await;
        }
        if was_connected {
            let _ = self
                .events_tx
                .send(HostRtcEvent::PeerDisconnected {
                    peer_id: peer_id.to_string(),
                    reason,
                })
                .await;
        }
    }

    fn remove_peer_session(&mut self, peer_id: &str) -> Option<HostPeerSession> {
        self.peer_order.retain(|id| id != peer_id);
        self.ufrag_to_peer.retain(|_, pid| pid != peer_id);
        self.addr_to_peer.retain(|_, pid| pid != peer_id);
        self.sessions.remove(peer_id)
    }

    async fn send_transmits(&self, transmits: Vec<Transmit>) {
        for tx in transmits {
            if let Err(err) = self.socket.send_to(&tx.contents, tx.destination).await {
                tracing::debug!(dest = %tx.destination, ?err, "host UDP send_to error");
            }
        }
    }

    async fn graceful_shutdown(&mut self) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(RTC_SHUTDOWN_GRACE_MS);
        let peer_ids: Vec<String> = self.sessions.keys().cloned().collect();
        for peer_id in &peer_ids {
            if let Some(session) = self.sessions.get_mut(peer_id) {
                let _ = session.rtc.close();
            }
        }

        loop {
            let mut any_alive = false;
            let now = Instant::now();
            for peer_id in &peer_ids {
                let transmits_opt = if let Some(session) = self.sessions.get_mut(peer_id)
                    && session.rtc.is_alive()
                {
                    let _ = session.rtc.handle_input(Input::Timeout(now));
                    let transmits = drain_rtc_outputs(&mut session.rtc)
                        .ok()
                        .map(|d| d.transmits);
                    if session.rtc.is_alive() {
                        any_alive = true;
                    }
                    transmits
                } else {
                    None
                };
                if let Some(transmits) = transmits_opt {
                    self.send_transmits(transmits).await;
                }
            }
            if !any_alive || tokio::time::Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(SHUTDOWN_POLL_STEP_MS)).await;
        }

        for peer_id in peer_ids {
            if let Some(session) = self.remove_peer_session(&peer_id)
                && session.connected_emitted
            {
                let _ = self
                    .events_tx
                    .send(HostRtcEvent::PeerDisconnected {
                        peer_id,
                        reason: REASON_RTC_CLOSED,
                    })
                    .await;
            }
        }
    }
}

/// Generates a fresh cryptographic random `upgrade_id` for Host/Guest diagnostics or helpers.
///
/// # Errors
///
/// Returns [`CollabRtcError::Collab`] if OS entropy fails.
pub fn new_upgrade_id() -> Result<String, CollabRtcError> {
    Ok(generate_upgrade_id()?)
}

fn poll_next_outbound_disjoint(
    sessions: &mut HashMap<String, HostPeerSession>,
    peer_order: &[String],
    rr_cursor: &mut usize,
    cx: &mut std::task::Context<'_>,
) -> Poll<Option<(String, Option<OutboundFrame>)>> {
    let len = peer_order.len();
    if len == 0 {
        return Poll::Pending;
    }
    let start = *rr_cursor % len;
    for offset in 0..len {
        let idx = (start + offset) % len;
        let peer_id = &peer_order[idx];
        let Some(session) = sessions.get_mut(peer_id) else {
            continue;
        };
        if !session.pipe.ready_for_next_frame() {
            continue;
        }
        let Some(rx) = session.outbound_rx.as_mut() else {
            continue;
        };
        if let Poll::Ready(frame_opt) = rx.poll_recv(cx) {
            *rr_cursor = (idx + 1) % len;
            return Poll::Ready(Some((peer_id.clone(), frame_opt)));
        }
    }
    Poll::Pending
}
