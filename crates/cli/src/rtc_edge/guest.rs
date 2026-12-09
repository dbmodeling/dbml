//! Papel `guest` do edge: proxy entre o WS local da extensão e o WS remoto (relay ou Host), com o
//! upgrade progressivo para WebRTC feito aqui (mesma lógica do `HybridCollabTransport`).
//!
//! A extensão fala o protocolo de sala inalterado com o edge. O edge:
//! - reescreve o `ClientHello` para anunciar `p2p-v1` quando há chave da sala e `#h=`;
//! - guarda para si a sinalização `0x85` vinda do Host (ela alimenta o `RtcGuestConnector`);
//! - manda os quadros de dados pelo `DataChannel` quando ele está aberto e pelo WS no resto;
//! - avisa a extensão (`transport`, `reconcile`) a cada troca de caminho, para ela reenviar `SyncStep1`
//!   (fallback convergente, §3.1: o edge não tem documento para reconciliar sozinho).

use std::time::Duration;

use collab::constants::{CAP_P2P_V1, RTC_SHUTDOWN_GRACE_MS};
use collab::hub::{OutboundFrame, classify_frame, split_routed};
use collab::signal::HostPublicKey;
use collab::upgrade::{GuestUpgradeConfig, GuestUpgradeState};
use collab::{
    ControlMessage, DecodedFrame, NonceGenerator, PeerRole, RoomKey, decode_frame,
    encode_control_frame,
};
use collab_rtc::{GuestRtcConfig, GuestRtcEvent, GuestRtcHandle, RtcGuestConnector, RtcWriter};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use super::control::{EdgeEvent, EdgeEvents, TransportStatus};
use super::frames::{is_signal, open_signal, peek_control, routed_signal};
use super::io::{LocalWs, Upstream, UpstreamEvent};
use crate::constants::{
    RTC_EDGE_CLOSE_PROTOCOL, RTC_EDGE_CLOSE_UPSTREAM_LOST, RTC_EDGE_ERR_UPSTREAM,
    RTC_SHUTDOWN_JOIN_SLACK_MS,
};

/// Parâmetros fixos do papel convidado.
pub struct GuestSetup {
    /// WebSocket remoto.
    pub ws_url: String,
    /// Sala.
    pub room_id: String,
    /// Chave E2EE (sem ela não há P2P).
    pub room_key: Option<RoomKey>,
    /// Chave pública do Host (sem ela não há P2P).
    pub host_key: Option<HostPublicKey>,
    /// Servidores STUN.
    pub stun: Vec<String>,
    /// Preferência inicial de P2P.
    pub allow_p2p: bool,
}

/// Comandos de controle entregues à sessão ativa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionCmd {
    /// "Forçar via relay".
    ForceRelay,
    /// Liga/desliga a preferência de P2P.
    SetP2p(bool),
}

/// Estado do conector WebRTC do convidado.
struct GuestRtc {
    handle: GuestRtcHandle,
    events_rx: mpsc::Receiver<GuestRtcEvent>,
    task: JoinHandle<()>,
    writer: Option<RtcWriter>,
}

impl GuestRtc {
    async fn shutdown(self) {
        self.handle.trigger_shutdown();
        let wait = Duration::from_millis(RTC_SHUTDOWN_GRACE_MS + RTC_SHUTDOWN_JOIN_SLACK_MS);
        let _ = tokio::time::timeout(wait, self.task).await;
    }
}

/// Converte o estado sans-IO do convidado para o status exposto à extensão.
const fn status_of(state: GuestUpgradeState) -> TransportStatus {
    match state {
        GuestUpgradeState::Connected => TransportStatus::Rtc,
        GuestUpgradeState::Offering
        | GuestUpgradeState::WaitingAnswer
        | GuestUpgradeState::Connecting
        | GuestUpgradeState::Restarting => TransportStatus::Connecting,
        GuestUpgradeState::Idle | GuestUpgradeState::Fallback | GuestUpgradeState::Disabled => {
            TransportStatus::Ws
        }
    }
}

#[derive(PartialEq, Eq)]
enum Flow {
    Continue,
    Stop,
}

struct Session<'a> {
    setup: &'a GuestSetup,
    events: &'a EdgeEvents,
    nonces: NonceGenerator,
    allow_p2p: bool,
    rtc: Option<GuestRtc>,
    status: TransportStatus,
    guest_peer_id: Option<String>,
    host_peer_id: Option<String>,
    host_supports_p2p: bool,
}

/// `true` quando há chave da sala, `#h=` e a preferência local permite o P2P.
fn p2p_possible(setup: &GuestSetup, allow: bool) -> bool {
    allow && setup.room_key.is_some() && setup.host_key.is_some()
}

/// Reescreve o `ClientHello` do cliente local anunciando `p2p-v1` quando o P2P é possível.
fn rewrite_hello(bytes: &[u8], room_id: &str, advertise_p2p: bool) -> Option<Vec<u8>> {
    let Ok(DecodedFrame::Control(ControlMessage::ClientHello {
        protocol_version,
        token,
        display_name,
        mut capabilities,
    })) = decode_frame(bytes, room_id, None)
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

/// Roda uma sessão local: do primeiro `ClientHello` até o fim de um dos lados.
pub async fn run_session(
    setup: &GuestSetup,
    mut local: LocalWs,
    mut cmds: mpsc::Receiver<SessionCmd>,
    events: &EdgeEvents,
    mut shutdown: watch::Receiver<bool>,
) {
    let Some(first) = local.recv_first(&mut shutdown).await else {
        return;
    };
    let advertise = p2p_possible(setup, setup.allow_p2p);
    let Some(hello) = rewrite_hello(&first, &setup.room_id, advertise) else {
        local
            .close(RTC_EDGE_CLOSE_PROTOCOL, "expected ClientHello")
            .await;
        return;
    };
    let mut up = match Upstream::connect(&setup.ws_url).await {
        Ok(up) => up,
        Err(err) => {
            events.emit(EdgeEvent::error(RTC_EDGE_ERR_UPSTREAM, err.to_string()));
            local
                .close(RTC_EDGE_CLOSE_UPSTREAM_LOST, "upstream unavailable")
                .await;
            return;
        }
    };
    let Ok(nonces) = NonceGenerator::new() else {
        return;
    };
    let mut session = Session {
        setup,
        events,
        nonces,
        allow_p2p: setup.allow_p2p,
        rtc: None,
        status: TransportStatus::Ws,
        guest_peer_id: None,
        host_peer_id: None,
        host_supports_p2p: false,
    };
    events.emit(EdgeEvent::Transport {
        via: TransportStatus::Ws,
    });
    if !up.send(hello).await {
        local
            .close(RTC_EDGE_CLOSE_UPSTREAM_LOST, "upstream lost")
            .await;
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

async fn recv_rtc(rtc: &mut Option<GuestRtc>) -> Option<GuestRtcEvent> {
    match rtc.as_mut() {
        Some(rt) => rt.events_rx.recv().await,
        None => std::future::pending().await,
    }
}

impl Session<'_> {
    async fn teardown(&mut self) {
        if let Some(rt) = self.rtc.take() {
            rt.shutdown().await;
        }
    }

    fn set_status(&mut self, next: TransportStatus) {
        if self.status != next {
            self.status = next;
            self.events.emit(EdgeEvent::Transport { via: next });
        }
    }

    fn drop_writer(&mut self) {
        if let Some(rt) = self.rtc.as_mut() {
            rt.writer = None;
        }
    }

    async fn on_command(&mut self, cmd: SessionCmd) {
        match cmd {
            SessionCmd::ForceRelay | SessionCmd::SetP2p(false) => {
                self.allow_p2p = false;
                self.drop_writer();
                self.set_status(TransportStatus::Ws);
                if let Some(rt) = self.rtc.as_ref() {
                    let _ = rt.handle.force_relay().await;
                } else {
                    self.events.emit(EdgeEvent::Reconcile);
                }
            }
            SessionCmd::SetP2p(true) => {
                self.allow_p2p = true;
                if let Some(rt) = self.rtc.as_ref() {
                    let _ = rt.handle.toggle_p2p(true).await;
                } else {
                    self.maybe_spawn_rtc().await;
                }
            }
        }
    }

    async fn maybe_spawn_rtc(&mut self) {
        if self.rtc.is_some()
            || !p2p_possible(self.setup, self.allow_p2p)
            || !self.host_supports_p2p
        {
            return;
        }
        let (Some(guest_peer_id), Some(host_key)) =
            (self.guest_peer_id.clone(), self.setup.host_key.clone())
        else {
            return;
        };
        let upgrade = GuestUpgradeConfig {
            room_id: self.setup.room_id.clone(),
            has_room_key: true,
            host_public_key: Some(host_key),
            allow_p2p: self.allow_p2p,
        };
        let cfg = GuestRtcConfig::new(upgrade).with_stun_servers(self.setup.stun.clone());
        let (handle, events_rx, task) = RtcGuestConnector::start(cfg).split();
        let _ = handle
            .welcome(guest_peer_id, self.host_peer_id.clone(), true)
            .await;
        self.rtc = Some(GuestRtc {
            handle,
            events_rx,
            task,
            writer: None,
        });
    }

    /// Quadro do cliente local: dados vão pelo `DataChannel` quando aberto, o resto pelo WS.
    async fn on_local_frame(&mut self, bytes: Vec<u8>, up: &mut Upstream) -> Flow {
        let (reliability, channel) = classify_frame(&bytes);
        if channel == collab::hub::DeliveryChannel::Data
            && let Some(rt) = self.rtc.as_mut()
            && let Some(writer) = rt.writer.as_mut()
        {
            use collab::hub::PeerSink as _;
            let frame = OutboundFrame::Binary {
                bytes: bytes.clone(),
                reliability,
                channel,
            };
            if writer.try_send(frame).is_ok() {
                return Flow::Continue;
            }
            rt.writer = None;
            self.set_status(TransportStatus::Ws);
            self.events.emit(EdgeEvent::Reconcile);
        }
        if up.send(bytes).await {
            Flow::Continue
        } else {
            Flow::Stop
        }
    }

    /// Quadro do upstream: sinalização `0x85` fica no edge; o resto segue para a extensão.
    async fn on_upstream_frame(&mut self, bytes: Vec<u8>, local: &mut LocalWs) -> Flow {
        let routed = split_routed(&bytes);
        if let Some((origin, inner)) = routed.as_ref() {
            if is_signal(inner) {
                self.on_signal(origin.as_deref(), inner).await;
                return Flow::Continue;
            }
            if let Some(ctrl) = peek_control(inner, &self.setup.room_id) {
                self.on_control(&ctrl).await;
            }
        }
        if local.send(bytes).await {
            Flow::Continue
        } else {
            Flow::Stop
        }
    }

    async fn on_signal(&mut self, origin: Option<&str>, inner: &[u8]) {
        let (Some(origin), Some(key), Some(rt)) =
            (origin, self.setup.room_key.as_ref(), self.rtc.as_ref())
        else {
            return;
        };
        if let Some(message) = open_signal(inner, &self.setup.room_id, key) {
            let _ = rt.handle.send_signal(origin.to_string(), message).await;
        }
    }

    async fn on_control(&mut self, ctrl: &ControlMessage) {
        match ctrl {
            ControlMessage::Welcome { peer_id, peers, .. } => {
                self.guest_peer_id = Some(peer_id.clone());
                let host = peers.iter().find(|p| p.role == PeerRole::Host);
                self.host_peer_id = host.map(|p| p.peer_id.clone());
                self.host_supports_p2p = host.is_some_and(|p| p.has_capability(CAP_P2P_V1));
                self.maybe_spawn_rtc().await;
            }
            ControlMessage::PeerJoined { peer } if peer.role == PeerRole::Host => {
                self.host_peer_id = Some(peer.peer_id.clone());
                self.host_supports_p2p = peer.has_capability(CAP_P2P_V1);
                if let Some(rt) = self.rtc.as_ref() {
                    let _ = rt
                        .handle
                        .host_available(peer.peer_id.clone(), self.host_supports_p2p)
                        .await;
                } else {
                    self.maybe_spawn_rtc().await;
                }
            }
            ControlMessage::HostDisconnected => {
                self.host_supports_p2p = false;
                self.drop_writer();
                self.set_status(TransportStatus::Ws);
                if let Some(rt) = self.rtc.as_ref() {
                    let _ = rt.handle.host_disconnected().await;
                }
            }
            _ => {}
        }
    }

    async fn on_rtc_event(
        &mut self,
        ev: Option<GuestRtcEvent>,
        up: &mut Upstream,
        local: &mut LocalWs,
    ) -> Flow {
        let Some(ev) = ev else {
            // O conector parou sozinho: segue só pelo WS.
            self.rtc = None;
            self.set_status(TransportStatus::Ws);
            return Flow::Continue;
        };
        match ev {
            GuestRtcEvent::StateChanged(state) => {
                if state != GuestUpgradeState::Connected {
                    self.drop_writer();
                }
                self.set_status(status_of(state));
            }
            GuestRtcEvent::Connected { writer, .. } => {
                if let Some(rt) = self.rtc.as_mut() {
                    rt.writer = Some(writer);
                }
            }
            GuestRtcEvent::Disconnected { .. } => self.drop_writer(),
            GuestRtcEvent::SendSignal {
                target_peer_id,
                message,
            } => {
                let Some(key) = self.setup.room_key.as_ref() else {
                    return Flow::Continue;
                };
                if let Some(routed) = routed_signal(
                    &target_peer_id,
                    &message,
                    &self.setup.room_id,
                    key,
                    &self.nonces,
                ) && !up.send(routed).await
                {
                    return Flow::Stop;
                }
            }
            GuestRtcEvent::SendControl(ctrl) => {
                if let Ok(frame) = encode_control_frame(&ctrl)
                    && !up.send(frame).await
                {
                    return Flow::Stop;
                }
            }
            GuestRtcEvent::SendRtcSyncStep1 => self.events.emit(EdgeEvent::Reconcile),
            GuestRtcEvent::SendWsSyncStep1 => {
                self.drop_writer();
                self.events.emit(EdgeEvent::Reconcile);
            }
            GuestRtcEvent::InboundFrame { bytes } => {
                if !local.send(bytes).await {
                    return Flow::Stop;
                }
            }
        }
        Flow::Continue
    }
}
