//! Papel `host` do edge: a extensão é o Host (guarda o documento) de uma sala registrada num relay.
//! O edge fica entre ela e o relay, aceita os `DataChannel`s dos convidados (`RtcHostAcceptor`) e faz
//! a ponte entre convidados RTC e convidados que ficaram no WS (`FRAME_FORWARDED`), como o Host do
//! Desktop faz. Assina as answers com a identidade P-256 e nunca decifra quadros de aplicação.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use collab::constants::{CAP_P2P_V1, FRAME_AWARENESS, FRAME_SYNC_UPDATE, RTC_SHUTDOWN_GRACE_MS};
use collab::hub::{
    DeliveryChannel, FrameReliability, OutboundFrame, PeerSink as _, classify_frame, split_routed,
};
use collab::signal::HostIdentity;
use collab::{
    ControlMessage, NonceGenerator, PeerRole, RoomKey, encode_control_frame,
    encode_forwarded_frame, encode_routed_frame,
};
use collab_rtc::{HostRtcConfig, HostRtcEvent, HostRtcHandle, RtcHostAcceptor, RtcWriter};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use super::control::{EdgeEvent, EdgeEvents, TransportStatus};
use super::frames::{LimiterBook, is_signal, open_signal, peek_control, raw_tag, routed_signal};
use super::guest::SessionCmd;
use super::io::{LocalWs, Upstream, UpstreamEvent};
use crate::constants::{
    RTC_EDGE_CLOSE_PROTOCOL, RTC_EDGE_CLOSE_UPSTREAM_LOST, RTC_EDGE_ERR_P2P_UNAVAILABLE,
    RTC_EDGE_ERR_UPSTREAM, RTC_SHUTDOWN_JOIN_SLACK_MS,
};

/// Parâmetros fixos do papel Host-ponte.
pub struct HostSetup {
    /// WebSocket do relay.
    pub ws_url: String,
    /// Sala.
    pub room_id: String,
    /// Chave E2EE.
    pub room_key: RoomKey,
    /// Identidade P-256 que assina as answers.
    pub identity: HostIdentity,
    /// Servidores STUN.
    pub stun: Vec<String>,
}

struct HostRtc {
    handle: HostRtcHandle,
    events_rx: mpsc::Receiver<HostRtcEvent>,
    task: JoinHandle<()>,
}

#[derive(PartialEq, Eq)]
enum Flow {
    Continue,
    Stop,
}

struct Session<'a> {
    setup: &'a HostSetup,
    events: &'a EdgeEvents,
    nonces: NonceGenerator,
    rtc: Option<HostRtc>,
    roles: HashMap<String, PeerRole>,
    writers: HashMap<String, RtcWriter>,
    limits: LimiterBook,
    self_peer_id: Option<String>,
    status: TransportStatus,
}

/// Reescreve o `ClientHello` do Host anunciando `p2p-v1` quando o acceptor subiu.
fn rewrite_hello(bytes: &[u8], room_id: &str, advertise_p2p: bool) -> Option<Vec<u8>> {
    let Ok(collab::DecodedFrame::Control(ControlMessage::ClientHello {
        protocol_version,
        token,
        display_name,
        mut capabilities,
    })) = collab::decode_frame(bytes, room_id, None)
    else {
        return None;
    };
    if advertise_p2p && !capabilities.iter().any(|c| c == CAP_P2P_V1) {
        capabilities.push(CAP_P2P_V1.to_string());
    }
    encode_control_frame(&ControlMessage::ClientHello {
        protocol_version,
        token,
        display_name,
        capabilities,
    })
    .ok()
}

/// Roda uma sessão local do Host.
pub async fn run_session(
    setup: &HostSetup,
    mut local: LocalWs,
    mut cmds: mpsc::Receiver<SessionCmd>,
    events: &EdgeEvents,
    mut shutdown: watch::Receiver<bool>,
) {
    let Some(first) = local.recv_first(&mut shutdown).await else {
        return;
    };
    let rtc = bind_acceptor(setup, events).await;
    let Some(hello) = rewrite_hello(&first, &setup.room_id, rtc.is_some()) else {
        local
            .close(RTC_EDGE_CLOSE_PROTOCOL, "expected ClientHello")
            .await;
        shutdown_rtc(rtc).await;
        return;
    };
    let mut up = match Upstream::connect(&setup.ws_url).await {
        Ok(up) => up,
        Err(err) => {
            events.emit(EdgeEvent::error(RTC_EDGE_ERR_UPSTREAM, err.to_string()));
            local
                .close(RTC_EDGE_CLOSE_UPSTREAM_LOST, "upstream unavailable")
                .await;
            shutdown_rtc(rtc).await;
            return;
        }
    };
    let Ok(nonces) = NonceGenerator::new() else {
        shutdown_rtc(rtc).await;
        return;
    };
    let mut session = Session {
        setup,
        events,
        nonces,
        rtc,
        roles: HashMap::new(),
        writers: HashMap::new(),
        limits: LimiterBook::default(),
        self_peer_id: None,
        status: TransportStatus::Ws,
    };
    events.emit(EdgeEvent::Transport {
        via: TransportStatus::Ws,
    });
    if !up.send(hello).await {
        local
            .close(RTC_EDGE_CLOSE_UPSTREAM_LOST, "upstream lost")
            .await;
        session.teardown().await;
        return;
    }

    loop {
        let flow = tokio::select! {
            _ = shutdown.changed() => Flow::Stop,
            cmd = cmds.recv() => match cmd {
                Some(cmd) => {
                    session.on_command(cmd).await;
                    Flow::Continue
                }
                None => Flow::Stop,
            },
            frame = local.recv() => match frame {
                Some(bytes) => session.on_local_frame(bytes, &mut up).await,
                None => Flow::Stop,
            },
            ev = up.recv() => match ev {
                UpstreamEvent::Frame(bytes) => session.on_upstream_frame(bytes, &mut local).await,
                UpstreamEvent::Closed(code, reason) => {
                    session.teardown().await;
                    local.close(code.unwrap_or(RTC_EDGE_CLOSE_UPSTREAM_LOST), &reason).await;
                    return;
                }
                UpstreamEvent::Lost => {
                    session.teardown().await;
                    local.close(RTC_EDGE_CLOSE_UPSTREAM_LOST, "upstream lost").await;
                    return;
                }
            },
            ev = recv_rtc(&mut session.rtc), if session.rtc.is_some() => {
                session.on_rtc_event(ev, &mut up, &mut local).await
            }
        };
        if flow == Flow::Stop {
            break;
        }
    }
    session.teardown().await;
    up.close().await;
}

async fn bind_acceptor(setup: &HostSetup, events: &EdgeEvents) -> Option<HostRtc> {
    let cfg = HostRtcConfig::new(setup.room_id.clone(), Some(setup.identity.clone()))
        .with_stun_servers(setup.stun.clone());
    match RtcHostAcceptor::bind(cfg).await {
        Ok(acceptor) => {
            let (handle, events_rx, task) = acceptor.split();
            Some(HostRtc {
                handle,
                events_rx,
                task,
            })
        }
        Err(err) => {
            events.emit(EdgeEvent::error(
                RTC_EDGE_ERR_P2P_UNAVAILABLE,
                err.to_string(),
            ));
            None
        }
    }
}

async fn shutdown_rtc(rtc: Option<HostRtc>) {
    if let Some(rt) = rtc {
        rt.handle.trigger_shutdown();
        let wait = Duration::from_millis(RTC_SHUTDOWN_GRACE_MS + RTC_SHUTDOWN_JOIN_SLACK_MS);
        let _ = tokio::time::timeout(wait, rt.task).await;
    }
}

async fn recv_rtc(rtc: &mut Option<HostRtc>) -> Option<HostRtcEvent> {
    match rtc.as_mut() {
        Some(rt) => rt.events_rx.recv().await,
        None => std::future::pending().await,
    }
}

impl Session<'_> {
    async fn teardown(&mut self) {
        self.writers.clear();
        shutdown_rtc(self.rtc.take()).await;
    }

    fn sync_status(&mut self) {
        let next = if self.writers.is_empty() {
            TransportStatus::Ws
        } else {
            TransportStatus::Rtc
        };
        if self.status != next {
            self.status = next;
            self.events.emit(EdgeEvent::Transport { via: next });
        }
    }

    async fn on_command(&mut self, cmd: SessionCmd) {
        let enabled = match cmd {
            SessionCmd::ForceRelay | SessionCmd::SetP2p(false) => false,
            SessionCmd::SetP2p(true) => true,
        };
        if let Some(rt) = self.rtc.as_ref() {
            let _ = rt.handle.set_p2p_enabled(enabled).await;
        }
    }

    /// Remove os peers cujo `RtcWriter` falhou e pede à extensão a reconciliação (`SyncStep1`).
    fn drop_failed(&mut self, failed: &[String]) {
        if failed.is_empty() {
            return;
        }
        for peer in failed {
            self.writers.remove(peer);
        }
        self.sync_status();
        self.events.emit(EdgeEvent::Reconcile);
    }

    fn send_to_writer(
        writer: &mut RtcWriter,
        bytes: Vec<u8>,
        reliability: FrameReliability,
    ) -> bool {
        writer
            .try_send(OutboundFrame::Binary {
                bytes,
                reliability,
                channel: DeliveryChannel::Data,
            })
            .is_ok()
    }

    fn broadcast(
        &mut self,
        exclude: Option<&str>,
        bytes: &[u8],
        reliability: FrameReliability,
    ) -> Vec<String> {
        let mut failed = Vec::new();
        for (peer, writer) in &mut self.writers {
            if exclude == Some(peer.as_str()) {
                continue;
            }
            if !Self::send_to_writer(writer, bytes.to_vec(), reliability) {
                failed.push(peer.clone());
            }
        }
        failed
    }

    /// Quadro do Host local: dados vão aos convidados RTC e ao relay; unicast segue o caminho do alvo.
    async fn on_local_frame(&mut self, bytes: Vec<u8>, up: &mut Upstream) -> Flow {
        let (reliability, channel) = classify_frame(&bytes);
        if channel == DeliveryChannel::Data
            && let Some((target, inner)) = split_routed(&bytes)
        {
            match target {
                Some(target) => {
                    if let Some(writer) = self.writers.get_mut(&target) {
                        if Self::send_to_writer(writer, inner.to_vec(), reliability) {
                            return Flow::Continue;
                        }
                        self.drop_failed(&[target]);
                    }
                }
                None if !self.writers.is_empty() => {
                    let failed = if raw_tag(inner) == Some(FRAME_AWARENESS) {
                        match self
                            .self_peer_id
                            .as_deref()
                            .and_then(|me| encode_routed_frame(me, inner).ok())
                        {
                            Some(routed) => self.broadcast(None, &routed, reliability),
                            None => Vec::new(),
                        }
                    } else {
                        self.broadcast(None, inner, reliability)
                    };
                    self.drop_failed(&failed);
                }
                None => {}
            }
        }
        if up.send(bytes).await {
            Flow::Continue
        } else {
            Flow::Stop
        }
    }

    async fn on_upstream_frame(&mut self, bytes: Vec<u8>, local: &mut LocalWs) -> Flow {
        if let Some((origin, inner)) = split_routed(&bytes) {
            if is_signal(inner) {
                self.on_signal(origin.as_deref(), inner).await;
                return Flow::Continue;
            }
            if let Some(ctrl) = peek_control(inner, &self.setup.room_id) {
                self.on_control(ctrl).await;
            }
        }
        if local.send(bytes).await {
            Flow::Continue
        } else {
            Flow::Stop
        }
    }

    async fn on_signal(&mut self, origin: Option<&str>, inner: &[u8]) {
        let (Some(origin), Some(rt)) = (origin, self.rtc.as_ref()) else {
            return;
        };
        let Some(role) = self.roles.get(origin).copied() else {
            return;
        };
        if !self.limits.allow_signal(origin, Instant::now()) {
            return;
        }
        if let Some(message) = open_signal(inner, &self.setup.room_id, &self.setup.room_key) {
            let _ = rt
                .handle
                .send_signal(origin.to_string(), role, message)
                .await;
        }
    }

    async fn on_control(&mut self, ctrl: ControlMessage) {
        match ctrl {
            ControlMessage::Welcome { peer_id, peers, .. } => {
                self.self_peer_id = Some(peer_id);
                let stale: Vec<String> = self.writers.keys().cloned().collect();
                self.writers.clear();
                self.limits.clear();
                self.roles = peers.into_iter().map(|p| (p.peer_id, p.role)).collect();
                if let Some(rt) = self.rtc.as_ref() {
                    for peer in stale {
                        let _ = rt.handle.peer_left(peer).await;
                    }
                }
                self.sync_status();
            }
            ControlMessage::PeerJoined { peer } => {
                self.roles.insert(peer.peer_id, peer.role);
            }
            ControlMessage::PeerLeft { peer_id } => {
                self.roles.remove(&peer_id);
                self.writers.remove(&peer_id);
                self.limits.remove(&peer_id);
                if let Some(rt) = self.rtc.as_ref() {
                    let _ = rt.handle.peer_left(peer_id).await;
                }
                self.sync_status();
            }
            _ => {}
        }
    }

    async fn on_rtc_event(
        &mut self,
        ev: Option<HostRtcEvent>,
        up: &mut Upstream,
        local: &mut LocalWs,
    ) -> Flow {
        let Some(ev) = ev else {
            self.rtc = None;
            return Flow::Continue;
        };
        match ev {
            HostRtcEvent::SendSignal {
                target_peer_id,
                message,
            } => {
                if let Some(routed) = routed_signal(
                    &target_peer_id,
                    &message,
                    &self.setup.room_id,
                    &self.setup.room_key,
                    &self.nonces,
                ) && !up.send(routed).await
                {
                    return Flow::Stop;
                }
            }
            HostRtcEvent::PeerConnected {
                peer_id, writer, ..
            } => {
                self.writers.insert(peer_id, writer);
                self.sync_status();
            }
            HostRtcEvent::PeerDisconnected { peer_id, .. } => {
                self.writers.remove(&peer_id);
                self.sync_status();
                self.events.emit(EdgeEvent::Reconcile);
            }
            HostRtcEvent::InboundFrame { peer_id, bytes } => {
                return self.on_rtc_frame(&peer_id, &bytes, up, local).await;
            }
        }
        Flow::Continue
    }

    /// Quadro de um convidado RTC: entrega à extensão como o relay entregaria (`ROUTED(origem)`),
    /// espalha para os demais convidados RTC e para o relay (`FORWARDED`), que repassa aos do WS.
    async fn on_rtc_frame(
        &mut self,
        peer_id: &str,
        bytes: &[u8],
        up: &mut Upstream,
        local: &mut LocalWs,
    ) -> Flow {
        let Some((_, inner)) = split_routed(bytes) else {
            return Flow::Continue;
        };
        let Some(role) = self.roles.get(peer_id).copied() else {
            return Flow::Continue;
        };
        let Some(tag) = self
            .limits
            .check_rtc_frame(peer_id, role, inner, Instant::now())
        else {
            return Flow::Continue;
        };
        let Ok(routed) = encode_routed_frame(peer_id, inner) else {
            return Flow::Continue;
        };
        if !local.send(routed.clone()).await {
            return Flow::Stop;
        }
        let (rtc_payload, reliability) = if tag == FRAME_AWARENESS {
            (routed, FrameReliability::Unreliable)
        } else if tag == FRAME_SYNC_UPDATE {
            (inner.to_vec(), FrameReliability::Reliable)
        } else {
            return Flow::Continue;
        };
        let failed = self.broadcast(Some(peer_id), &rtc_payload, reliability);
        self.drop_failed(&failed);
        if let Ok(forwarded) = encode_forwarded_frame(peer_id, inner)
            && !up.send(forwarded).await
        {
            return Flow::Stop;
        }
        Flow::Continue
    }
}
