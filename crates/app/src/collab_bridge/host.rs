//! Host embutido (Axum + WebSocket) do Desktop: delega política de sala, papéis,
//! roteamento, limitadores de taxa e tratamento de consumidores lentos para o `collab::hub`.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use collab::constants::{
    AUTH_HANDSHAKE_TIMEOUT_MS, CAP_P2P_V1, HOST_PEER_ID, MAX_ROOM_PEERS, MAX_ROUTED_FRAME_BYTES,
    MAX_WS_PER_IP, PEER_SEND_QUEUE_CAPACITY, WS_CLOSE_ROOM_FULL, WS_CLOSE_UNAUTHORIZED,
    WS_PING_INTERVAL_MS, WS_PONG_TIMEOUT_MS,
};
#[cfg(test)]
use collab::hub::PeerSlot;
use collab::hub::{
    CollabHub, DeliveryChannel, DirectAdmitError, FrameReliability, HostAwarenessUpdate,
    HostHubConfig, HubEvent, JoinReply, JoinRequest, OutboundFrame as HubOutbound, PeerSink,
    RoomTokenHashes, SinkError, TransportPath, authenticate_client_hello,
};
use collab::{
    CollabDoc, HostIdentity, NonceGenerator, PeerRole, RoomKey, clamp_display_name,
    decode_signal_frame, encode_control_frame,
};
use collab_rtc::{HostRtcConfig, HostRtcEvent, HostRtcHandle, RtcHostAcceptor, RtcWriter};
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot, watch};

use super::p2p::{
    PeerSignalLimiters, await_rtc_shutdown, encode_routed_signal, extract_host_signal_bytes,
    is_signal_frame, sync_transport_status,
};
use super::sync::apply_local_edit;
use super::{
    BridgeCommand, CollabEvent, CollabFailure, CollabHostMode, DisconnectReason, EventSink,
    FailureKind, RemotePeerView, RoomCreds, TransportStatus, local_style, local_table_pos,
};
use crate::constants::{
    COLLAB_ACTOR_QUEUE_PER_PEER, COLLAB_BIND_ANY, COLLAB_BIND_LOOPBACK, COLLAB_LAN_PROBE_ADDR,
    COLLAB_LOOPBACK_HOST, COLLAB_PONG_SIGNAL_CAP, COLLAB_REASON_ROOM_FULL,
    COLLAB_REASON_ROOM_NOT_FOUND, COLLAB_REASON_UNAUTHORIZED, COLLAB_ROUTE_WS_ROOM,
    COLLAB_SCHEME_HTTP, COLLAB_STOP_FLUSH_MS,
};

/// IP da interface de saída (LAN), sem enviar pacotes. `None` se só houver loopback.
fn lan_ip() -> Option<IpAddr> {
    let socket = std::net::UdpSocket::bind(COLLAB_BIND_ANY).ok()?;
    socket.connect(COLLAB_LAN_PROBE_ADDR).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

/// Endereço de escuta e host dos convites para o modo escolhido. Sem IP de LAN, recai no
/// loopback (o convite continua válido nesta máquina).
pub(crate) fn bind_and_invite_host(
    mode: CollabHostMode,
    lan: Option<IpAddr>,
) -> (&'static str, String) {
    match (mode, lan) {
        (CollabHostMode::Localhost, _) | (_, None) => {
            (COLLAB_BIND_LOOPBACK, COLLAB_LOOPBACK_HOST.to_string())
        }
        (_, Some(ip)) => (COLLAB_BIND_ANY, ip.to_string()),
    }
}

/// Conexões WebSocket abertas por IP; a vaga é devolvida quando o guarda cai.
pub(crate) type IpSlots = Arc<Mutex<HashMap<IpAddr, usize>>>;

pub(crate) struct IpSlot {
    slots: IpSlots,
    ip: IpAddr,
}

impl IpSlot {
    /// Reserva uma vaga para `ip`; `None` se já há [`MAX_WS_PER_IP`] conexões.
    pub(crate) fn acquire(slots: &IpSlots, ip: IpAddr) -> Option<Self> {
        let mut map = slots.lock().ok()?;
        let count = map.entry(ip).or_insert(0);
        if *count >= MAX_WS_PER_IP {
            return None;
        }
        *count += 1;
        Some(Self {
            slots: slots.clone(),
            ip,
        })
    }
}

impl Drop for IpSlot {
    fn drop(&mut self) {
        if let Ok(mut map) = self.slots.lock()
            && let Some(count) = map.get_mut(&self.ip)
        {
            *count = count.saturating_sub(1);
            if *count == 0 {
                map.remove(&self.ip);
            }
        }
    }
}

/// Tudo que o Host embutido precisa para subir.
pub(crate) struct HostSetup {
    pub(super) room_id: String,
    pub(super) hashes: RoomTokenHashes,
    pub(super) editor_token: String,
    pub(super) viewer_token: String,
    pub(super) creds_key_b64: String,
    pub(super) room_key: RoomKey,
    pub(super) doc: CollabDoc,
    pub(super) nonces: NonceGenerator,
    pub(super) mode: CollabHostMode,
    pub(super) display_name: String,
    pub(super) identity: Option<HostIdentity>,
    pub(super) stun_servers: Vec<String>,
}

impl HostSetup {
    pub(crate) fn new(
        creds: &RoomCreds,
        doc: CollabDoc,
        nonces: NonceGenerator,
        mode: CollabHostMode,
        display_name: &str,
    ) -> Self {
        Self {
            room_id: creds.room_id.clone(),
            hashes: RoomTokenHashes::from_plaintext(
                &creds.host_token,
                &creds.editor_token,
                &creds.viewer_token,
            ),
            editor_token: creds.editor_token.clone(),
            viewer_token: creds.viewer_token.clone(),
            creds_key_b64: creds.key.to_base64url(),
            room_key: RoomKey::from_bytes(*creds.key.as_bytes()),
            doc,
            nonces,
            mode,
            display_name: clamp_display_name(display_name),
            identity: None,
            stun_servers: Vec::new(),
        }
    }

    pub(crate) fn with_p2p(mut self, identity: HostIdentity, stun_servers: Vec<String>) -> Self {
        self.identity = Some(identity);
        self.stun_servers = stun_servers;
        self
    }

    fn invite(&self, base_url: &str, token: &str, host_key: Option<&str>) -> String {
        collab::InviteLink {
            base_url: base_url.to_string(),
            room_id: self.room_id.clone(),
            token: token.to_string(),
            key: Some(self.creds_key_b64.clone()),
            relay: None,
            host_key: host_key.map(str::to_string),
            offer: None,
            offer_sig: None,
        }
        .to_url()
    }
}

pub(crate) enum HostActorMsg {
    Join {
        role: PeerRole,
        display_name: String,
        capabilities: Vec<String>,
        writer: mpsc::Sender<HostOutbound>,
        reply: oneshot::Sender<Result<JoinReply, u16>>,
    },
    Leave {
        peer_id: String,
    },
    Inbound {
        peer_id: String,
        bytes: Vec<u8>,
    },
}

#[derive(Debug)]
pub(crate) enum HostOutbound {
    Binary(Vec<u8>),
    Close { code: u16, reason: &'static str },
}

pub(crate) struct DesktopPeerSink(pub(crate) mpsc::Sender<HostOutbound>);

impl PeerSink for DesktopPeerSink {
    fn try_send(&mut self, frame: HubOutbound) -> Result<(), SinkError> {
        let msg = match frame {
            HubOutbound::Binary { bytes, .. } => HostOutbound::Binary(bytes),
            HubOutbound::Close { code, reason } => HostOutbound::Close { code, reason },
        };
        self.0.try_send(msg).map_err(|err| match err {
            mpsc::error::TrySendError::Full(_) => SinkError::Full,
            mpsc::error::TrySendError::Closed(_) => SinkError::Closed,
        })
    }
}

/// Estado do ator do Host: delega a sala para [`CollabHub`] e mantém `acked_seq`, `EventSink`
/// e o conector opcional [`HostRtcHandle`] quando P2P está habilitado (D15).
pub(crate) struct HostRoom {
    pub(crate) hub: CollabHub<DesktopPeerSink, RtcWriter>,
    acked_seq: u64,
    pub(crate) sink: Arc<EventSink>,
    rtc_handle: Option<HostRtcHandle>,
    signal_limiters: PeerSignalLimiters,
    rtc_peers: HashSet<String>,
    transport_status: TransportStatus,
    pending_peer_left: Vec<String>,
    pending_p2p_toggle: Option<bool>,
    /// Sala direta sem servidor: sem link, o transporte é "Conectando", nunca "Via relay".
    direct_room: bool,
}

impl HostRoom {
    #[cfg(test)]
    pub(crate) fn new(
        room_id: String,
        doc: CollabDoc,
        room_key: RoomKey,
        nonces: NonceGenerator,
        display_name: &str,
        sink: Arc<EventSink>,
    ) -> Self {
        Self::new_with_p2p(
            room_id,
            doc,
            room_key,
            nonces,
            display_name,
            sink,
            false,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new_with_p2p(
        room_id: String,
        doc: CollabDoc,
        room_key: RoomKey,
        nonces: NonceGenerator,
        display_name: &str,
        sink: Arc<EventSink>,
        enable_p2p: bool,
        rtc_handle: Option<HostRtcHandle>,
    ) -> Self {
        let mut config = HostHubConfig::desktop(room_id, display_name);
        if enable_p2p && let Some(host_info) = config.host_participant.as_mut() {
            host_info.capabilities.push(CAP_P2P_V1.to_string());
        }
        Self {
            hub: CollabHub::new_host(config, doc, room_key, nonces, Instant::now()),
            acked_seq: 0,
            sink,
            rtc_handle,
            signal_limiters: PeerSignalLimiters::default(),
            rtc_peers: HashSet::new(),
            transport_status: TransportStatus::Ws,
            pending_peer_left: Vec::new(),
            pending_p2p_toggle: None,
            direct_room: false,
        }
    }

    /// Marca a sala como direta (D14): os convidados entram por links RTC admitidos pelo
    /// `ClientHello` do canal `sync` ([`Self::admit_direct_link`]).
    pub(crate) fn with_direct_room(mut self) -> Self {
        self.direct_room = true;
        self.sync_status();
        self
    }

    /// Admite um convidado da sala direta a partir do primeiro frame do canal `sync`. Devolve o
    /// `peer_id` e o papel (do token). O `Welcome` já foi enfileirado no `rtc_writer`.
    pub(crate) fn admit_direct_link(
        &mut self,
        first_frame: &[u8],
        tokens: &RoomTokenHashes,
        opened_at: Instant,
        writer: RtcWriter,
    ) -> Result<(String, PeerRole), DirectAdmitError> {
        // sem WebSocket: o sink inerte nunca recebe quadros (o canal fechado é só placeholder)
        let (inert, _rx) = mpsc::channel(1);
        let outcome = self.hub.admit_direct_link(
            first_frame,
            tokens,
            opened_at,
            Instant::now(),
            DesktopPeerSink(inert),
            writer,
        )?;
        let peer_id = outcome.reply.peer_info.peer_id.clone();
        let role = outcome.reply.peer_info.role;
        self.rtc_peers.insert(peer_id.clone());
        self.sync_status();
        self.dispatch_events(outcome.events);
        Ok((peer_id, role))
    }

    /// Frame de aplicação recebido de um convidado direto.
    pub(crate) fn inbound_direct_frame(&mut self, peer_id: &str, bytes: &[u8]) {
        let events = self.hub.inbound_rtc_frame(peer_id, bytes, Instant::now());
        self.dispatch_events(events);
    }

    /// O link direto do convidado caiu: ele sai da sala (sem fallback).
    pub(crate) fn direct_link_closed(&mut self, peer_id: &str) {
        let events = self.hub.detach_rtc_writer(
            peer_id,
            collab::constants::REASON_RTC_CLOSED,
            Instant::now(),
        );
        self.dispatch_events(events);
        if self.rtc_peers.remove(peer_id) {
            self.sync_status();
        }
    }

    #[cfg(test)]
    pub(crate) fn peers(&self) -> &HashMap<String, PeerSlot<DesktopPeerSink, RtcWriter>> {
        self.hub.peers()
    }

    #[cfg(test)]
    pub(crate) fn doc(&self) -> Option<&CollabDoc> {
        self.hub.doc()
    }

    #[cfg(test)]
    pub(crate) fn room_key(&self) -> Option<&RoomKey> {
        self.hub.room_key()
    }

    #[cfg(test)]
    pub(crate) fn nonces(&self) -> Option<&NonceGenerator> {
        self.hub.nonces()
    }

    /// Comando da UI; `true` = encerrar o Host.
    pub(crate) fn handle_cmd(&mut self, cmd: BridgeCommand) -> bool {
        let now = Instant::now();
        match cmd {
            BridgeCommand::PushSource { base, next, seq } => {
                self.acked_seq = self.acked_seq.max(seq);
                if let Some(doc) = self.hub.doc() {
                    if let Some(update) = apply_local_edit(doc, &base, &next) {
                        let events = self.hub.broadcast_host_sync_update(&update, now);
                        self.dispatch_events(events);
                    }
                    if let Some(doc) = self.hub.doc() {
                        let text = doc.dbml_text();
                        if text != next {
                            self.sink.emit(CollabEvent::RemoteDbml {
                                text,
                                acked_seq: self.acked_seq,
                            });
                        }
                    }
                }
                false
            }
            BridgeCommand::PushExternalSource { text, seq } => {
                self.acked_seq = self.acked_seq.max(seq);
                let events = self.hub.apply_external_source(&text, now);
                self.dispatch_events(events);
                if let Some(doc) = self.hub.doc() {
                    let current = doc.dbml_text();
                    if current != text {
                        self.sink.emit(CollabEvent::RemoteDbml {
                            text: current,
                            acked_seq: self.acked_seq,
                        });
                    }
                }
                false
            }
            BridgeCommand::PushTablePos { table, x, y } => {
                if let Some(doc) = self.hub.doc()
                    && let Some(update) = local_table_pos(doc, &table, x, y)
                {
                    let events = self.hub.broadcast_host_sync_update(&update, now);
                    self.dispatch_events(events);
                }
                false
            }
            BridgeCommand::PushStyle(change) => {
                if let Some(doc) = self.hub.doc() {
                    let update = local_style(doc, &change);
                    let events = self.hub.broadcast_host_sync_update(&update, now);
                    self.dispatch_events(events);
                }
                false
            }
            BridgeCommand::PushAwareness(draft) => {
                let update = HostAwarenessUpdate {
                    cursor: draft.cursor,
                    selected_table: draft.selected_table,
                    dragging_table: draft.dragging_table,
                    viewport: draft.viewport,
                };
                let events = self.hub.publish_host_awareness(&update, now);
                self.dispatch_events(events);
                false
            }
            // convites e respostas diretas são tratados pelo laço da sala direta
            BridgeCommand::CreateDirectInvite { .. } | BridgeCommand::AcceptDirectAnswer { .. } => {
                false
            }
            BridgeCommand::ForceRelay => {
                self.pending_p2p_toggle = Some(false);
                false
            }
            BridgeCommand::SetP2pEnabled(enabled) => {
                self.pending_p2p_toggle = Some(enabled);
                false
            }
            BridgeCommand::Stop { reason } => {
                let events = self.hub.close_room(&reason, now);
                self.dispatch_events(events);
                true
            }
        }
    }

    pub(crate) fn handle_actor(&mut self, msg: HostActorMsg) {
        let now = Instant::now();
        match msg {
            HostActorMsg::Join {
                role,
                display_name,
                capabilities,
                writer,
                reply,
            } => {
                let req = JoinRequest::new(role, display_name).with_capabilities(capabilities);
                match self.hub.join_peer(&req, DesktopPeerSink(writer), now) {
                    Ok(outcome) => {
                        let _ = reply.send(Ok(outcome.reply));
                        self.dispatch_events(outcome.events);
                    }
                    Err(code) => {
                        let _ = reply.send(Err(code));
                    }
                }
            }
            HostActorMsg::Leave { peer_id } => {
                self.signal_limiters.remove(&peer_id);
                if self.rtc_peers.remove(&peer_id) {
                    self.sync_status();
                }
                let events = self.hub.leave_peer(&peer_id, now);
                self.dispatch_events(events);
                if self.rtc_handle.is_some() {
                    self.pending_peer_left.push(peer_id);
                }
            }
            HostActorMsg::Inbound { peer_id, bytes } => {
                if is_signal_frame(&bytes) {
                    self.handle_inbound_signal(&peer_id, &bytes, now);
                    return;
                }
                let events = self.hub.inbound_frame(&peer_id, &bytes, now);
                self.dispatch_events(events);
            }
        }
    }

    fn handle_inbound_signal(&mut self, peer_id: &str, bytes: &[u8], now: Instant) {
        let Some(inner) = extract_host_signal_bytes(bytes) else {
            return;
        };
        let Some(role) = self.hub.peers().get(peer_id).map(|p| p.info.role) else {
            return;
        };
        if !self.signal_limiters.allow(peer_id, now) {
            return;
        }
        let (Some(room_key), Some(rtc_handle)) = (self.hub.room_key(), self.rtc_handle.as_ref())
        else {
            return;
        };
        if let Ok(message) = decode_signal_frame(inner, self.hub.room_id(), room_key) {
            let _ = rtc_handle.try_send_signal(peer_id.to_string(), role, message);
        }
    }

    fn handle_rtc_event(&mut self, ev: HostRtcEvent) {
        let now = Instant::now();
        match ev {
            HostRtcEvent::SendSignal {
                target_peer_id,
                message,
            } => {
                if let (Some(room_key), Some(nonces)) = (self.hub.room_key(), self.hub.nonces())
                    && let Some(routed) = encode_routed_signal(
                        HOST_PEER_ID,
                        &message,
                        self.hub.room_id(),
                        room_key,
                        nonces,
                    )
                    && let Some(slot) = self.hub.peers().get(&target_peer_id)
                {
                    let _ = slot.ws_writer.0.try_send(HostOutbound::Binary(routed));
                }
            }
            HostRtcEvent::PeerConnected {
                peer_id, writer, ..
            } => {
                if self.hub.attach_rtc_writer(&peer_id, writer, now) {
                    self.rtc_peers.insert(peer_id);
                    self.sync_status();
                } else if self.rtc_handle.is_some() {
                    self.pending_peer_left.push(peer_id);
                }
            }
            HostRtcEvent::InboundFrame { peer_id, bytes } => {
                let events = self.hub.inbound_rtc_frame(&peer_id, &bytes, now);
                self.dispatch_events(events);
            }
            HostRtcEvent::PeerDisconnected { peer_id, reason } => {
                let events = self.hub.detach_rtc_writer(&peer_id, reason, now);
                self.dispatch_events(events);
                if self.rtc_peers.remove(&peer_id) {
                    self.sync_status();
                }
            }
        }
    }

    fn sync_status(&mut self) {
        let next = if self.rtc_peers.is_empty() {
            if self.direct_room {
                TransportStatus::Connecting
            } else {
                TransportStatus::Ws
            }
        } else {
            TransportStatus::Rtc
        };
        sync_transport_status(&mut self.transport_status, next, &self.sink);
    }

    fn dispatch_events(&mut self, events: Vec<HubEvent<DesktopPeerSink, RtcWriter>>) {
        for ev in events {
            match ev {
                HubEvent::DocMutated => {
                    if let Some(doc) = self.hub.doc() {
                        self.sink.emit(CollabEvent::RemoteDbml {
                            text: doc.dbml_text(),
                            acked_seq: self.acked_seq,
                        });
                        self.sink
                            .emit(CollabEvent::RemoteLayout(doc.export_layout()));
                    }
                }
                HubEvent::PeersChanged => self.emit_views(),
                HubEvent::CloseSlowPeer {
                    peer_id,
                    ws_writer,
                    mut rtc_writer,
                    code,
                    reason,
                } => {
                    if let Some(rtc) = rtc_writer.as_mut() {
                        let _ = rtc.try_send(HubOutbound::Close { code, reason });
                    }
                    drop(rtc_writer);
                    if self.rtc_peers.remove(&peer_id) {
                        self.sync_status();
                    }
                    if self.rtc_handle.is_some() {
                        self.pending_peer_left.push(peer_id);
                    }
                    deliver_close_with_fallback(ws_writer.0, None, code, reason);
                }
                HubEvent::CloseRoomPeer {
                    peer_id,
                    ws_writer,
                    mut rtc_writer,
                    room_closed_frame,
                    code,
                    reason,
                } => {
                    if let Some(rtc) = rtc_writer.as_mut() {
                        if self.direct_room
                            && let Some(frame) = room_closed_frame.clone()
                        {
                            // sala direta: não há WebSocket, o aviso de encerramento vai pelo canal
                            let _ = rtc.try_send(HubOutbound::Binary {
                                bytes: frame,
                                reliability: FrameReliability::Reliable,
                                channel: DeliveryChannel::Data,
                            });
                        }
                        let _ = rtc.try_send(HubOutbound::Close { code, reason });
                    }
                    drop(rtc_writer);
                    self.rtc_peers.remove(&peer_id);
                    deliver_close_with_fallback(ws_writer.0, room_closed_frame, code, reason);
                }
                HubEvent::CloseRtcLink {
                    peer_id,
                    mut rtc_writer,
                    reason,
                } => {
                    let _ = rtc_writer.try_send(HubOutbound::Close { code: 0, reason });
                    drop(rtc_writer);
                    if self.rtc_peers.remove(&peer_id) {
                        self.sync_status();
                    }
                    tracing::debug!(peer_id, reason, "embedded host closed RTC link");
                }
                HubEvent::SendFallbackSyncStep1 { .. } | HubEvent::ForwardToRelay { .. } => {}
            }
        }
    }

    fn emit_views(&self) {
        let views = self
            .hub
            .peers()
            .values()
            .map(|e| RemotePeerView {
                info: e.info.clone(),
                awareness: e.awareness.clone(),
                direct_link: e.transport_via == TransportPath::Rtc,
            })
            .collect();
        self.sink.emit(CollabEvent::PeersUpdated(views));
    }
}

fn deliver_close_with_fallback(
    writer: mpsc::Sender<HostOutbound>,
    trailing_frame: Option<Vec<u8>>,
    code: u16,
    reason: &'static str,
) {
    let close = HostOutbound::Close { code, reason };
    let mut pending_frame = None;
    if let Some(bytes) = trailing_frame
        && let Err(mpsc::error::TrySendError::Full(msg)) =
            writer.try_send(HostOutbound::Binary(bytes))
    {
        pending_frame = Some(msg);
    }
    if pending_frame.is_some() {
        spawn_close_delivery(writer, pending_frame, close);
        return;
    }
    if let Err(mpsc::error::TrySendError::Full(close)) = writer.try_send(close) {
        spawn_close_delivery(writer, None, close);
    }
}

fn spawn_close_delivery(
    writer: mpsc::Sender<HostOutbound>,
    pending_frame: Option<HostOutbound>,
    close: HostOutbound,
) {
    if let Ok(rt) = tokio::runtime::Handle::try_current() {
        rt.spawn(async move {
            let wait = Duration::from_millis(COLLAB_STOP_FLUSH_MS);
            if let Some(frame) = pending_frame {
                let _ = writer.send_timeout(frame, wait).await;
            }
            let _ = writer.send_timeout(close, wait).await;
        });
    }
}

#[derive(Clone)]
struct EmbeddedWsState {
    room_id: String,
    hashes: RoomTokenHashes,
    actor_tx: mpsc::Sender<HostActorMsg>,
    ip_slots: IpSlots,
    /// Vira `true` quando o Host encerra: sockets ainda abertos fecham.
    shutdown: watch::Receiver<bool>,
}

pub(crate) async fn run_embedded_host(
    mut setup: HostSetup,
    mut cmd_rx: mpsc::Receiver<BridgeCommand>,
    sink: Arc<EventSink>,
) {
    let (bind, invite_host) = bind_and_invite_host(setup.mode, lan_ip());
    let listener = match TcpListener::bind(bind).await {
        Ok(l) => l,
        Err(err) => {
            sink.emit(CollabEvent::Error(CollabFailure {
                kind: FailureKind::BindHost,
                detail: err.to_string(),
            }));
            sink.emit(CollabEvent::Disconnected(DisconnectReason::Failed));
            return;
        }
    };
    let port = listener.local_addr().map_or(0, |a| a.port());
    let base_url = format!("{COLLAB_SCHEME_HTTP}{invite_host}:{port}");
    let identity = setup.identity.take();
    let host_key_b64 = identity.as_ref().map(|id| id.public_key().to_base64url());
    let (rtc_handle, mut rtc_events, rtc_task) = match identity {
        Some(id) => {
            let cfg = HostRtcConfig::new(setup.room_id.clone(), Some(id))
                .with_stun_servers(setup.stun_servers.clone());
            match RtcHostAcceptor::bind(cfg).await {
                Ok(acceptor) => {
                    let (handle, rx, task) = acceptor.split();
                    (Some(handle), Some(rx), Some(task))
                }
                Err(err) => {
                    tracing::warn!(?err, "failed to bind Desktop Host P2P UDP socket");
                    (None, None, None)
                }
            }
        }
        None => (None, None, None),
    };
    let effective_host_key = host_key_b64.as_deref().filter(|_| rtc_handle.is_some());
    let editor_url = setup.invite(&base_url, &setup.editor_token, effective_host_key);
    let viewer_url = setup.invite(&base_url, &setup.viewer_token, effective_host_key);

    let (actor_tx, mut actor_rx) =
        mpsc::channel::<HostActorMsg>(MAX_ROOM_PEERS * COLLAB_ACTOR_QUEUE_PER_PEER);
    let (stop_tx, stop_rx) = watch::channel(false);
    let ws_state = EmbeddedWsState {
        room_id: setup.room_id.clone(),
        hashes: setup.hashes,
        actor_tx,
        ip_slots: IpSlots::default(),
        shutdown: stop_rx,
    };
    let app = Router::new()
        .route(COLLAB_ROUTE_WS_ROOM, get(embedded_ws_handler))
        .with_state(ws_state);

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async {
            let _ = shutdown_rx.await;
        })
        .await;
    });

    sink.emit(CollabEvent::Connected {
        role: PeerRole::Host,
        editor_url: Some(editor_url),
        viewer_url: Some(viewer_url),
    });

    let mut room = HostRoom::new_with_p2p(
        setup.room_id,
        setup.doc,
        setup.room_key,
        setup.nonces,
        &setup.display_name,
        sink,
        rtc_handle.is_some(),
        rtc_handle.clone(),
    );
    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => {
                let Some(cmd) = cmd else { break };
                let should_stop = room.handle_cmd(cmd);
                if let (Some(enabled), Some(handle)) = (room.pending_p2p_toggle.take(), &rtc_handle) {
                    let _ = handle.set_p2p_enabled(enabled).await;
                }
                drain_pending_peer_left(&mut room, rtc_handle.as_ref()).await;
                if should_stop {
                    break;
                }
            }
            msg = actor_rx.recv() => {
                let Some(msg) = msg else { break };
                room.handle_actor(msg);
                drain_pending_peer_left(&mut room, rtc_handle.as_ref()).await;
            }
            rtc_ev = recv_host_rtc_opt(&mut rtc_events), if rtc_events.is_some() => {
                match rtc_ev {
                    Some(ev) => {
                        room.handle_rtc_event(ev);
                        drain_pending_peer_left(&mut room, rtc_handle.as_ref()).await;
                    }
                    None => rtc_events = None,
                }
            }
        }
    }
    let _ = stop_tx.send(true);
    let _ = shutdown_tx.send(());
    if let (Some(handle), Some(task)) = (rtc_handle, rtc_task) {
        handle.trigger_shutdown();
        await_rtc_shutdown(task).await;
    }
}

async fn drain_pending_peer_left(room: &mut HostRoom, rtc_handle: Option<&HostRtcHandle>) {
    if let Some(handle) = rtc_handle {
        for peer_id in room.pending_peer_left.drain(..) {
            let _ = handle.peer_left(peer_id).await;
        }
    } else {
        room.pending_peer_left.clear();
    }
}

async fn recv_host_rtc_opt(rx: &mut Option<mpsc::Receiver<HostRtcEvent>>) -> Option<HostRtcEvent> {
    match rx {
        Some(receiver) => receiver.recv().await,
        None => std::future::pending().await,
    }
}

async fn embedded_ws_handler(
    ws: WebSocketUpgrade,
    Path(room_id): Path<String>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    State(state): State<EmbeddedWsState>,
) -> Response {
    if room_id != state.room_id {
        return (StatusCode::NOT_FOUND, COLLAB_REASON_ROOM_NOT_FOUND).into_response();
    }
    let Some(slot) = IpSlot::acquire(&state.ip_slots, addr.ip()) else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    ws.max_message_size(MAX_ROUTED_FRAME_BYTES)
        .max_frame_size(MAX_ROUTED_FRAME_BYTES)
        .on_upgrade(move |socket| async move {
            handle_embedded_socket(socket, state).await;
            drop(slot);
        })
}

async fn handle_embedded_socket(mut socket: WebSocket, state: EmbeddedWsState) {
    let timeout = Duration::from_millis(AUTH_HANDSHAKE_TIMEOUT_MS);
    let auth = tokio::time::timeout(timeout, socket.recv()).await;
    let Ok(Some(Ok(Message::Binary(hello_bytes)))) = auth else {
        let _ = close_embedded(
            &mut socket,
            WS_CLOSE_UNAUTHORIZED,
            COLLAB_REASON_UNAUTHORIZED,
        )
        .await;
        return;
    };
    let Some(hello) = authenticate_client_hello(&hello_bytes, &state.room_id, &state.hashes) else {
        let _ = close_embedded(
            &mut socket,
            WS_CLOSE_UNAUTHORIZED,
            COLLAB_REASON_UNAUTHORIZED,
        )
        .await;
        return;
    };

    let (writer_tx, writer_rx) = mpsc::channel::<HostOutbound>(PEER_SEND_QUEUE_CAPACITY);
    let (reply_tx, reply_rx) = oneshot::channel();
    if state
        .actor_tx
        .send(HostActorMsg::Join {
            role: hello.role,
            display_name: hello.display_name,
            capabilities: hello.capabilities,
            writer: writer_tx,
            reply: reply_tx,
        })
        .await
        .is_err()
    {
        return;
    }
    let Ok(Ok(joined)) = reply_rx.await else {
        let _ = close_embedded(&mut socket, WS_CLOSE_ROOM_FULL, COLLAB_REASON_ROOM_FULL).await;
        return;
    };

    let welcome = joined.to_welcome(&state.room_id);
    let peer_id = joined.peer_info.peer_id;
    if let Ok(frame) = encode_control_frame(&welcome)
        && socket.send(Message::Binary(frame.into())).await.is_err()
    {
        let _ = state.actor_tx.send(HostActorMsg::Leave { peer_id }).await;
        return;
    }

    run_peer_session(socket, &state, peer_id, writer_rx).await;
}

/// Sessão de um peer autenticado (espelha `run_peer_session` da CLI): o escritor manda Ping a
/// cada [`WS_PING_INTERVAL_MS`] e encerra sem Pong em [`WS_PONG_TIMEOUT_MS`]; o leitor termina
/// quando o escritor termina (timeout, erro de envio, Close) ou quando o Host encerra, e então o
/// slot do IP é liberado e os demais recebem `PeerLeft`.
async fn run_peer_session(
    socket: WebSocket,
    state: &EmbeddedWsState,
    peer_id: String,
    mut writer_rx: mpsc::Receiver<HostOutbound>,
) {
    let (mut ws_tx, mut ws_rx) = socket.split();
    let (pong_tx, mut pong_rx) = mpsc::channel::<()>(COLLAB_PONG_SIGNAL_CAP);
    let mut writer_task = tokio::spawn(async move {
        let mut ping_interval = tokio::time::interval(Duration::from_millis(WS_PING_INTERVAL_MS));
        ping_interval.tick().await;
        let mut awaiting_pong: Option<Instant> = None;
        loop {
            tokio::select! {
                out = writer_rx.recv() => match out {
                    Some(HostOutbound::Binary(bytes)) => {
                        if ws_tx.send(Message::Binary(bytes.into())).await.is_err() {
                            break;
                        }
                    }
                    Some(HostOutbound::Close { code, reason }) => {
                        let _ = ws_tx
                            .send(Message::Close(Some(CloseFrame {
                                code,
                                reason: reason.into(),
                            })))
                            .await;
                        break;
                    }
                    None => break,
                },
                _ = pong_rx.recv() => awaiting_pong = None,
                _ = ping_interval.tick() => {
                    if awaiting_pong.is_some_and(|sent| {
                        sent.elapsed() >= Duration::from_millis(WS_PONG_TIMEOUT_MS)
                    }) {
                        break;
                    }
                    if ws_tx.send(Message::Ping(Vec::new().into())).await.is_err() {
                        break;
                    }
                    awaiting_pong = Some(Instant::now());
                }
            }
        }
    });

    let stopped = host_stopped(state.shutdown.clone());
    tokio::pin!(stopped);
    loop {
        let msg = tokio::select! {
            incoming = ws_rx.next() => match incoming {
                Some(Ok(msg)) => msg,
                _ => break,
            },
            _ = &mut writer_task => break,
            () = &mut stopped => {
                // deixa o `RoomClosed` + Close já enfileirados saírem antes de cortar
                let flush = Duration::from_millis(COLLAB_STOP_FLUSH_MS);
                let _ = tokio::time::timeout(flush, &mut writer_task).await;
                break;
            }
        };
        match msg {
            Message::Binary(bytes) => {
                let inbound = HostActorMsg::Inbound {
                    peer_id: peer_id.clone(),
                    bytes: bytes.to_vec(),
                };
                if state.actor_tx.send(inbound).await.is_err() {
                    break;
                }
            }
            Message::Pong(_) => {
                let _ = pong_tx.try_send(());
            }
            Message::Close(_) => break,
            // Ping é respondido pelo próprio tungstenite; Text não faz parte do protocolo
            Message::Text(_) | Message::Ping(_) => {}
        }
    }

    writer_task.abort();
    let _ = state.actor_tx.send(HostActorMsg::Leave { peer_id }).await;
}

/// Resolve quando o Host encerra (ou o sinal some).
async fn host_stopped(mut rx: watch::Receiver<bool>) {
    while !*rx.borrow_and_update() {
        if rx.changed().await.is_err() {
            return;
        }
    }
}

async fn close_embedded(
    socket: &mut WebSocket,
    code: u16,
    reason: &'static str,
) -> Result<(), axum::Error> {
    socket
        .send(Message::Close(Some(CloseFrame {
            code,
            reason: reason.into(),
        })))
        .await
}
