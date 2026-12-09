//! Cliente WebSocket (`tokio-tungstenite`) de uma sala Host/Relay, com reconexão por backoff,
//! upgrade progressivo WebRTC P2P no convidado (`RtcGuestConnector`) e ponte RTC no Host via
//! relay (`RtcHostAcceptor` + `FRAME_FORWARDED`).
//!
//! Terminal em 4401 (não autorizado), 4409 (sala cheia) e 4410 (sala encerrada); demais quedas
//! tentam de novo até [`COLLAB_RECONNECT_MAX_ATTEMPTS`]. Edições feitas offline vão para o
//! documento local e são empurradas com o estado completo assim que o `Welcome` chega.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use collab::constants::{
    AUTH_HANDSHAKE_TIMEOUT_MS, CAP_P2P_V1, FRAME_AWARENESS, FRAME_ENCRYPTED_FLAG, FRAME_ROUTED,
    FRAME_SYNC_STEP1, FRAME_SYNC_UPDATE, PROTOCOL_VERSION, WS_CLOSE_ROOM_CLOSED,
    WS_CLOSE_ROOM_FULL, WS_CLOSE_UNAUTHORIZED,
};
use collab::hub::{
    DeliveryChannel, FrameReliability, OutboundFrame, PeerSink, classify_frame, split_routed,
};
use collab::upgrade::{GuestUpgradeConfig, GuestUpgradeState};
use collab::{
    AppliedSync, CollabDoc, ControlMessage, DecodedFrame, HostIdentity, HostPublicKey,
    NonceGenerator, PeerAwareness, PeerInfo, PeerRole, RoomKey, decode_frame, decode_routed_frame,
    encode_awareness_frame, encode_control_frame, encode_data_frame, encode_forwarded_frame,
    encode_routed_frame,
};
use collab_rtc::{
    GuestRtcConfig, GuestRtcEvent, GuestRtcHandle, HostRtcConfig, HostRtcEvent, RtcGuestConnector,
    RtcHostAcceptor, RtcWriter,
};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message as WsMsg;

use super::p2p::{
    RelayHostRtc, await_rtc_shutdown, encode_routed_signal, map_guest_state_to_status,
    sync_transport_status,
};
use super::relay::{RelayAdmin, delete_room};
use super::sync::apply_local_edit;
use super::{
    AwarenessDraft, BridgeCommand, CollabEvent, DisconnectReason, EventSink, RemotePeerView,
    TransportStatus, full_state_update, local_external_source, local_style, local_table_pos,
};
use crate::constants::{
    COLLAB_DEFAULT_WS_ORIGIN, COLLAB_RECONNECT_BASE_MS, COLLAB_RECONNECT_MAX_ATTEMPTS,
    COLLAB_RECONNECT_MAX_MS, COLLAB_SCHEME_HTTP, COLLAB_SCHEME_HTTPS, COLLAB_SCHEME_WS,
    COLLAB_SCHEME_WSS, COLLAB_WS_ROOM_PREFIX, COLLAB_WS_ROOM_SUFFIX,
};

type WsStream =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;
type WsTx = futures_util::stream::SplitSink<WsStream, WsMsg>;

/// Tudo que a sessão de cliente possui.
pub(crate) struct ClientConfig {
    pub ws_url: String,
    pub room_id: String,
    pub token: String,
    pub display_name: String,
    pub room_key: RoomKey,
    pub nonces: NonceGenerator,
    pub doc: CollabDoc,
    /// Papel presumido antes do `Welcome` (Host via relay; convidado começa como Viewer).
    pub role: PeerRole,
    /// Host semeado = já hidratado; convidado só depois do primeiro `SyncStep2`.
    pub hydrated: bool,
    /// Links (Editor, Viewer) anunciados em `Connected` quando hospedando via relay.
    pub invite: Option<(String, String)>,
    /// Presente quando este cliente é o Host de uma sala no relay (encerra com `DELETE`).
    pub relay_admin: Option<RelayAdmin>,
    /// Chave pública P-256 do Host (`#h=`) quando convidado.
    pub host_public_key: Option<HostPublicKey>,
    /// Preferência `collab.p2p.allowAsGuest` quando convidado.
    pub allow_p2p: bool,
    /// Servidores STUN configuráveis (`[]` desabilita STUN).
    pub stun_servers: Vec<String>,
    /// Identidade P-256 efêmera do Host quando hospedando via relay com `enable_p2p: true`.
    pub host_identity: Option<HostIdentity>,
}

/// Como uma sessão WebSocket terminou.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SessionEnd {
    /// Pedido local (Sair/Encerrar) ou a UI descartou a ponte.
    Stopped,
    /// O Host encerrou a sala.
    RoomClosed,
    /// Encerramento sem volta.
    Terminal(DisconnectReason),
    /// Queda de rede: tentar de novo.
    Lost,
}

/// Classifica o código de fechamento recebido do servidor.
pub(crate) fn close_end(code: Option<u16>) -> SessionEnd {
    match code {
        Some(WS_CLOSE_ROOM_CLOSED) => SessionEnd::RoomClosed,
        Some(WS_CLOSE_UNAUTHORIZED) => SessionEnd::Terminal(DisconnectReason::Unauthorized),
        Some(WS_CLOSE_ROOM_FULL) => SessionEnd::Terminal(DisconnectReason::RoomFull),
        _ => SessionEnd::Lost,
    }
}

/// Atraso da tentativa `attempt` (0, 1, ...): `BASE * 2^attempt`, limitado a `MAX`.
pub(crate) fn backoff_delay(attempt: u32) -> Duration {
    let factor = 1u64.checked_shl(attempt).unwrap_or(u64::MAX);
    Duration::from_millis(
        COLLAB_RECONNECT_BASE_MS
            .saturating_mul(factor)
            .min(COLLAB_RECONNECT_MAX_MS),
    )
}

fn to_ws_scheme(url: &str) -> String {
    let lower = url.to_ascii_lowercase();
    if lower.starts_with(COLLAB_SCHEME_HTTPS) {
        format!("{COLLAB_SCHEME_WSS}{}", &url[COLLAB_SCHEME_HTTPS.len()..])
    } else if lower.starts_with(COLLAB_SCHEME_HTTP) {
        format!("{COLLAB_SCHEME_WS}{}", &url[COLLAB_SCHEME_HTTP.len()..])
    } else {
        url.to_string()
    }
}

/// URL `ws(s)://.../ws/room/<id>`: o relay (aceita `.../ws/room` no fim) ou a origem do convite.
pub(crate) fn room_ws_url(room_id: &str, relay: Option<&str>, base_url: &str) -> String {
    if let Some(relay) = relay.filter(|r| !r.is_empty()) {
        let base = to_ws_scheme(relay.trim());
        let trimmed = base.trim_end_matches('/');
        if trimmed.ends_with(COLLAB_WS_ROOM_SUFFIX) {
            return format!("{trimmed}/{room_id}");
        }
        return format!("{trimmed}{COLLAB_WS_ROOM_PREFIX}{room_id}");
    }
    let origin = if base_url.is_empty() {
        COLLAB_DEFAULT_WS_ORIGIN.to_string()
    } else {
        to_ws_scheme(base_url)
    };
    format!(
        "{}{COLLAB_WS_ROOM_PREFIX}{room_id}",
        origin.trim_end_matches('/')
    )
}

/// Decodifica um frame recebido, desembrulhando `FRAME_ROUTED` (devolve a ORIGEM).
pub(crate) fn decode_inbound(
    bytes: &[u8],
    room_id: &str,
    room_key: &RoomKey,
) -> Option<(Option<String>, DecodedFrame)> {
    if bytes.first() == Some(&FRAME_ROUTED) {
        let (from, inner) = decode_routed_frame(bytes).ok()?;
        let decoded = decode_frame(inner, room_id, Some(room_key)).ok()?;
        Some((Some(from), decoded))
    } else {
        decode_frame(bytes, room_id, Some(room_key))
            .ok()
            .map(|decoded| (None, decoded))
    }
}

/// Resultado de processar um frame ou comando: frames a enviar e, talvez, o fim da sessão.
#[derive(Default)]
pub(crate) struct Outcome {
    pub frames: Vec<Vec<u8>>,
    pub end: Option<SessionEnd>,
}

impl Outcome {
    fn send(frame: Option<Vec<u8>>) -> Self {
        Self {
            frames: frame.into_iter().collect(),
            end: None,
        }
    }

    fn end(end: SessionEnd) -> Self {
        Self {
            frames: Vec::new(),
            end: Some(end),
        }
    }
}

/// Estado vivo do cliente, preservado entre reconexões.
pub(crate) struct ClientState {
    pub cfg: ClientConfig,
    pub peers: HashMap<String, RemotePeerView>,
    /// Último `seq` de edição local já incorporado ao documento.
    pub acked_seq: u64,
    welcomed: bool,
    /// Identidade atribuída no `Welcome` (necessária para assinar a presença).
    self_info: Option<PeerInfo>,
    /// `seq` da presença local: monotônico, inclusive entre reconexões.
    awareness_seq: u64,
    /// Última presença local, reenviada após reconectar.
    awareness: Option<AwarenessDraft>,
    /// Metadados P2P da sessão atual do convidado.
    guest_peer_id: Option<String>,
    host_peer_id: Option<String>,
    host_supports_p2p: bool,
    host_p2p_enabled: bool,
}

impl ClientState {
    pub(crate) fn new(cfg: ClientConfig) -> Self {
        let host_p2p_enabled = cfg.host_identity.is_some();
        Self {
            cfg,
            peers: HashMap::new(),
            acked_seq: 0,
            welcomed: false,
            self_info: None,
            awareness_seq: 0,
            awareness: None,
            guest_peer_id: None,
            host_peer_id: None,
            host_supports_p2p: false,
            host_p2p_enabled,
        }
    }

    /// Frame de presença com o próximo `seq` (só depois do `Welcome`).
    fn awareness_frame(&mut self) -> Option<Vec<u8>> {
        let info = self.self_info.as_ref()?;
        let draft = self.awareness.as_ref()?;
        self.awareness_seq += 1;
        let packet = draft.to_packet(info, self.awareness_seq);
        encode_awareness_frame(
            &packet,
            &self.cfg.room_id,
            Some(&self.cfg.room_key),
            &self.cfg.nonces,
        )
        .ok()
    }

    fn can_publish(&self) -> bool {
        self.cfg.role.can_edit() && self.cfg.hydrated
    }

    fn encode(&self, tag: u8, payload: &[u8]) -> Option<Vec<u8>> {
        encode_data_frame(
            tag,
            &self.cfg.room_id,
            payload,
            Some(&self.cfg.room_key),
            &self.cfg.nonces,
        )
        .ok()
    }

    fn emit_text(&self, sink: &EventSink) {
        sink.emit(CollabEvent::RemoteDbml {
            text: self.cfg.doc.dbml_text(),
            acked_seq: self.acked_seq,
        });
    }

    fn emit_peers(&self, sink: &EventSink) {
        sink.emit(CollabEvent::PeersUpdated(
            self.peers.values().cloned().collect(),
        ));
    }

    /// Aplica um comando da UI ao documento; o frame só é enviado se houver conexão.
    pub(crate) fn apply_cmd(&mut self, cmd: BridgeCommand, sink: &EventSink) -> Outcome {
        match cmd {
            BridgeCommand::PushSource { base, next, seq } => {
                self.acked_seq = self.acked_seq.max(seq);
                if !self.can_publish() {
                    return Outcome::default();
                }
                let update = apply_local_edit(&self.cfg.doc, &base, &next);
                if self.cfg.doc.dbml_text() != next {
                    // havia edição remota que o editor não viu: devolve o texto mesclado
                    self.emit_text(sink);
                }
                Outcome::send(update.and_then(|u| self.encode(FRAME_SYNC_UPDATE, &u)))
            }
            BridgeCommand::PushTablePos { .. }
            | BridgeCommand::PushStyle(_)
            | BridgeCommand::PushExternalSource { .. }
                if !self.can_publish() =>
            {
                Outcome::default()
            }
            BridgeCommand::PushTablePos { table, x, y } => Outcome::send(
                local_table_pos(&self.cfg.doc, &table, x, y)
                    .and_then(|u| self.encode(FRAME_SYNC_UPDATE, &u)),
            ),
            BridgeCommand::PushStyle(change) => {
                Outcome::send(self.encode(FRAME_SYNC_UPDATE, &local_style(&self.cfg.doc, &change)))
            }
            BridgeCommand::PushExternalSource { text, seq } => {
                self.acked_seq = self.acked_seq.max(seq);
                let update = local_external_source(&self.cfg.doc, &text);
                if self.cfg.doc.dbml_text() != text {
                    self.emit_text(sink);
                }
                Outcome::send(update.and_then(|u| self.encode(FRAME_SYNC_UPDATE, &u)))
            }
            BridgeCommand::PushAwareness(draft) => {
                self.awareness = Some(draft);
                let frame = self.awareness_frame();
                Outcome::send(frame)
            }
            BridgeCommand::ForceRelay
            | BridgeCommand::SetP2pEnabled(_)
            | BridgeCommand::CreateDirectInvite { .. }
            | BridgeCommand::AcceptDirectAnswer { .. } => Outcome::default(),
            BridgeCommand::Stop { .. } => Outcome::end(SessionEnd::Stopped),
        }
    }

    /// Trata um frame recebido do servidor ou via `DataChannel`.
    pub(crate) fn handle_decoded(
        &mut self,
        decoded: DecodedFrame,
        from: Option<&str>,
        sink: &EventSink,
    ) -> Outcome {
        match decoded {
            DecodedFrame::Control(ControlMessage::Welcome {
                peer_id,
                role,
                color,
                peers: initial,
                ..
            }) => {
                self.cfg.role = role;
                let host_peer = initial.iter().find(|p| p.role == PeerRole::Host);
                self.guest_peer_id = Some(peer_id.clone());
                self.host_peer_id = host_peer.map(|p| p.peer_id.clone());
                self.host_supports_p2p = host_peer.is_some_and(|p| p.has_capability(CAP_P2P_V1));
                self.self_info = Some(PeerInfo {
                    peer_id,
                    display_name: self.cfg.display_name.clone(),
                    color,
                    role,
                    capabilities: Vec::new(),
                });
                self.welcomed = true;
                self.peers = initial
                    .into_iter()
                    .map(|p| {
                        (
                            p.peer_id.clone(),
                            RemotePeerView {
                                info: p,
                                awareness: None,
                                direct_link: false,
                            },
                        )
                    })
                    .collect();
                let (editor_url, viewer_url) = self.cfg.invite.clone().unzip();
                sink.emit(CollabEvent::Connected {
                    role,
                    editor_url,
                    viewer_url,
                });
                self.emit_peers(sink);
                let mut frames: Vec<Vec<u8>> = self
                    .encode(FRAME_SYNC_STEP1, &self.cfg.doc.encode_sync_step1())
                    .into_iter()
                    .collect();
                // reconexão (ou Host semeado): empurra o estado completo, inclusive o offline
                if self.can_publish()
                    && let Some(frame) = full_state_update(&self.cfg.doc)
                        .and_then(|u| self.encode(FRAME_SYNC_UPDATE, &u))
                {
                    frames.push(frame);
                }
                frames.extend(self.awareness_frame());
                Outcome { frames, end: None }
            }
            DecodedFrame::Control(ControlMessage::PeerJoined { peer }) => {
                if peer.role == PeerRole::Host {
                    self.host_peer_id = Some(peer.peer_id.clone());
                    self.host_supports_p2p = peer.has_capability(CAP_P2P_V1);
                }
                self.peers.insert(
                    peer.peer_id.clone(),
                    RemotePeerView {
                        info: peer,
                        awareness: None,
                        direct_link: false,
                    },
                );
                self.emit_peers(sink);
                Outcome::default()
            }
            DecodedFrame::Control(ControlMessage::PeerLeft { peer_id }) => {
                self.peers.remove(&peer_id);
                self.emit_peers(sink);
                Outcome::default()
            }
            DecodedFrame::Control(ControlMessage::HostDisconnected) => {
                self.host_peer_id = None;
                self.host_supports_p2p = false;
                sink.emit(CollabEvent::HostDisconnected);
                Outcome::default()
            }
            DecodedFrame::Control(ControlMessage::HostReconnected) => {
                sink.emit(CollabEvent::HostReconnected);
                Outcome::default()
            }
            DecodedFrame::Control(ControlMessage::RoomClosed { .. }) => {
                Outcome::end(SessionEnd::RoomClosed)
            }
            DecodedFrame::SyncUpdate(payload) => {
                // só o `SyncStep2` (resposta ao nosso `SyncStep1`) hidrata; um `Update` que chegue
                // antes dele é aplicado ao documento, mas o texto parcial não vai para a UI
                match self.cfg.doc.apply_sync_message(&payload) {
                    Ok(AppliedSync::Step2) => self.cfg.hydrated = true,
                    Ok(AppliedSync::Update) => {}
                    Err(_) => return Outcome::default(),
                }
                if self.cfg.hydrated {
                    self.emit_text(sink);
                    sink.emit(CollabEvent::RemoteLayout(self.cfg.doc.export_layout()));
                }
                Outcome::default()
            }
            DecodedFrame::SyncStep1(payload) if self.can_publish() => Outcome::send(
                self.cfg
                    .doc
                    .handle_sync_step1(&payload)
                    .ok()
                    .and_then(|s2| self.encode(FRAME_SYNC_UPDATE, &s2))
                    // pedido roteado pelo relay: responde em unicast para a origem
                    .and_then(|frame| match from {
                        Some(origin) => encode_routed_frame(origin, &frame).ok(),
                        None => Some(frame),
                    }),
            ),
            DecodedFrame::Awareness(aw) => {
                if accept_awareness(&mut self.peers, from, aw) {
                    self.emit_peers(sink);
                }
                Outcome::default()
            }
            _ => Outcome::default(),
        }
    }

    fn client_hello_capabilities(&self, host_rtc_active: bool) -> Vec<String> {
        let host_p2p = host_rtc_active && self.host_p2p_enabled;
        let guest_p2p = self.cfg.host_identity.is_none()
            && self.cfg.host_public_key.is_some()
            && self.cfg.allow_p2p;
        if host_p2p || guest_p2p {
            vec![CAP_P2P_V1.to_string()]
        } else {
            Vec::new()
        }
    }
}

/// Aceita presença só via envelope roteado, com `aw.peer_id` igual à origem, de um peer já
/// conhecido e com `seq` estritamente crescente (anti-replay). Devolve `true` se aceitou.
pub(crate) fn accept_awareness(
    peers: &mut HashMap<String, RemotePeerView>,
    from: Option<&str>,
    aw: PeerAwareness,
) -> bool {
    if from != Some(aw.peer_id.as_str()) {
        return false;
    }
    let Some(entry) = peers.get_mut(&aw.peer_id) else {
        return false;
    };
    if entry
        .awareness
        .as_ref()
        .is_some_and(|prev| aw.seq <= prev.seq)
    {
        return false;
    }
    entry.awareness = Some(aw);
    true
}

struct GuestP2pRuntime {
    handle: GuestRtcHandle,
    events_rx: Option<mpsc::Receiver<GuestRtcEvent>>,
    task: JoinHandle<()>,
    writer: Option<RtcWriter>,
    status: TransportStatus,
}

impl GuestP2pRuntime {
    fn start(cfg: &ClientConfig) -> Self {
        let upgrade_cfg = GuestUpgradeConfig {
            room_id: cfg.room_id.clone(),
            has_room_key: true,
            host_public_key: cfg.host_public_key.clone(),
            allow_p2p: cfg.allow_p2p,
        };
        let rtc_cfg = GuestRtcConfig::new(upgrade_cfg).with_stun_servers(cfg.stun_servers.clone());
        let (handle, rx, task) = RtcGuestConnector::start(rtc_cfg).split();
        Self {
            handle,
            events_rx: Some(rx),
            task,
            writer: None,
            status: TransportStatus::Ws,
        }
    }

    async fn shutdown(self) {
        self.handle.trigger_shutdown();
        await_rtc_shutdown(self.task).await;
    }
}

struct HostRelayP2pRuntime {
    rtc: RelayHostRtc,
    events_rx: Option<mpsc::Receiver<HostRtcEvent>>,
    task: JoinHandle<()>,
}

impl HostRelayP2pRuntime {
    async fn bind(cfg: &ClientConfig) -> Option<Self> {
        let identity = cfg.host_identity.clone()?;
        let rtc_cfg = HostRtcConfig::new(cfg.room_id.clone(), Some(identity))
            .with_stun_servers(cfg.stun_servers.clone());
        match RtcHostAcceptor::bind(rtc_cfg).await {
            Ok(acceptor) => {
                let (handle, rx, task) = acceptor.split();
                Some(Self {
                    rtc: RelayHostRtc::new(handle),
                    events_rx: Some(rx),
                    task,
                })
            }
            Err(err) => {
                tracing::warn!(?err, "failed to bind Relay Host P2P UDP socket");
                None
            }
        }
    }

    async fn shutdown(self) {
        self.rtc.handle.trigger_shutdown();
        await_rtc_shutdown(self.task).await;
    }
}

/// Laço principal: sessões com reconexão por backoff até um fim terminal.
pub(crate) async fn run_ws_client(
    cfg: ClientConfig,
    mut cmd_rx: mpsc::Receiver<BridgeCommand>,
    sink: Arc<EventSink>,
) {
    let mut host_rtc = HostRelayP2pRuntime::bind(&cfg).await;
    let mut st = ClientState::new(cfg);
    st.host_p2p_enabled = host_rtc.is_some();
    let mut attempt: u32 = 0;
    let end = loop {
        st.welcomed = false;
        let end = run_session(&mut st, &mut cmd_rx, &sink, &mut host_rtc).await;
        if end != SessionEnd::Lost {
            break end;
        }
        if st.welcomed {
            attempt = 0;
        }
        if attempt >= COLLAB_RECONNECT_MAX_ATTEMPTS {
            break SessionEnd::Terminal(DisconnectReason::GaveUp);
        }
        let delay = backoff_delay(attempt);
        attempt += 1;
        sink.emit(CollabEvent::Reconnecting { attempt });
        if wait_offline(&mut st, delay, &mut cmd_rx, &sink, &mut host_rtc).await {
            break SessionEnd::Stopped;
        }
    };
    if let Some(rtc) = host_rtc.take() {
        rtc.shutdown().await;
    }
    match end {
        SessionEnd::Stopped => {
            if let Some(admin) = st.cfg.relay_admin.take() {
                let _ = tokio::task::spawn_blocking(move || delete_room(&admin)).await;
            }
        }
        SessionEnd::RoomClosed => sink.emit(CollabEvent::RoomClosed),
        SessionEnd::Terminal(reason) => sink.emit(CollabEvent::Disconnected(reason)),
        SessionEnd::Lost => sink.emit(CollabEvent::Disconnected(DisconnectReason::GaveUp)),
    }
}

/// Espera o backoff ainda atendendo a UI: edições vão para o documento (offline). `true` = parar.
async fn wait_offline(
    st: &mut ClientState,
    delay: Duration,
    cmd_rx: &mut mpsc::Receiver<BridgeCommand>,
    sink: &EventSink,
    host_rtc: &mut Option<HostRelayP2pRuntime>,
) -> bool {
    let sleep = tokio::time::sleep(delay);
    tokio::pin!(sleep);
    loop {
        tokio::select! {
            () = &mut sleep => return false,
            cmd = cmd_rx.recv() => {
                let Some(cmd) = cmd else { return true };
                if let BridgeCommand::ForceRelay = &cmd {
                    apply_p2p_toggle_offline(st, false, sink, host_rtc).await;
                    continue;
                }
                if let BridgeCommand::SetP2pEnabled(enabled) = &cmd {
                    apply_p2p_toggle_offline(st, *enabled, sink, host_rtc).await;
                    continue;
                }
                if st.apply_cmd(cmd, sink).end.is_some() {
                    return true;
                }
            }
        }
    }
}

async fn apply_p2p_toggle_offline(
    st: &mut ClientState,
    enabled: bool,
    sink: &EventSink,
    host_rtc: &mut Option<HostRelayP2pRuntime>,
) {
    if st.cfg.host_identity.is_some() {
        st.host_p2p_enabled = enabled && host_rtc.is_some();
        if let Some(rtc) = host_rtc.as_ref() {
            let _ = rtc.rtc.handle.set_p2p_enabled(enabled).await;
        }
    } else {
        st.cfg.allow_p2p = enabled;
        if !enabled {
            sink.emit(CollabEvent::TransportStatusChanged(TransportStatus::Ws));
        }
    }
}

async fn run_session(
    st: &mut ClientState,
    cmd_rx: &mut mpsc::Receiver<BridgeCommand>,
    sink: &EventSink,
    host_rtc: &mut Option<HostRelayP2pRuntime>,
) -> SessionEnd {
    let connect = tokio_tungstenite::connect_async(st.cfg.ws_url.as_str());
    let Ok(Ok((ws, _))) =
        tokio::time::timeout(Duration::from_millis(AUTH_HANDSHAKE_TIMEOUT_MS), connect).await
    else {
        return SessionEnd::Lost;
    };
    let (mut ws_tx, mut ws_rx) = ws.split();
    let hello = ControlMessage::ClientHello {
        protocol_version: PROTOCOL_VERSION,
        token: st.cfg.token.clone(),
        display_name: st.cfg.display_name.clone(),
        capabilities: st.client_hello_capabilities(host_rtc.is_some()),
    };
    let Ok(hello) = encode_control_frame(&hello) else {
        return SessionEnd::Terminal(DisconnectReason::Failed);
    };
    if ws_tx.send(WsMsg::Binary(hello.into())).await.is_err() {
        return SessionEnd::Lost;
    }

    let mut guest_rtc: Option<GuestP2pRuntime> = None;
    let end = loop {
        tokio::select! {
            cmd = cmd_rx.recv() => match cmd {
                Some(cmd) => {
                    if let Some(end) = handle_session_cmd(st, cmd, &mut ws_tx, &mut guest_rtc, host_rtc, sink).await {
                        break end;
                    }
                }
                None => break SessionEnd::Stopped,
            },
            inbound = ws_rx.next() => match inbound {
                Some(Ok(WsMsg::Binary(bytes))) => {
                    if let Some(end) = handle_ws_binary(st, &bytes, &mut ws_tx, &mut guest_rtc, host_rtc, sink).await {
                        break end;
                    }
                }
                Some(Ok(WsMsg::Close(frame))) => {
                    break close_end(frame.map(|f| u16::from(f.code)));
                }
                Some(Ok(_)) => {}
                Some(Err(_)) | None => break SessionEnd::Lost,
            },
            ev = recv_guest_rtc_opt(&mut guest_rtc), if guest_rtc.as_ref().is_some_and(|g| g.events_rx.is_some()) => {
                match ev {
                    Some(ev) => {
                        if handle_guest_rtc_event(st, ev, &mut ws_tx, &mut guest_rtc, sink).await.is_err() {
                            break SessionEnd::Lost;
                        }
                    }
                    None => {
                        if let Some(rt) = guest_rtc.as_mut() {
                            rt.events_rx = None;
                        }
                    }
                }
            },
            ev = recv_host_rtc_opt(host_rtc), if host_rtc.as_ref().is_some_and(|h| h.events_rx.is_some()) => {
                match ev {
                    Some(ev) => {
                        if handle_host_rtc_event(st, ev, &mut ws_tx, host_rtc, sink).await.is_err() {
                            break SessionEnd::Lost;
                        }
                    }
                    None => {
                        if let Some(rt) = host_rtc.as_mut() {
                            rt.events_rx = None;
                        }
                    }
                }
            },
        }
    };

    if let Some(rt) = guest_rtc.take() {
        rt.shutdown().await;
    }
    if let Some(rtc) = host_rtc.as_mut() {
        for peer_id in rtc.rtc.take_all_peers(sink) {
            let _ = rtc.rtc.handle.peer_left(peer_id).await;
        }
    }
    if end == SessionEnd::Stopped {
        let _ = ws_tx.close().await;
    }
    end
}

async fn recv_guest_rtc_opt(guest_rtc: &mut Option<GuestP2pRuntime>) -> Option<GuestRtcEvent> {
    match guest_rtc.as_mut().and_then(|g| g.events_rx.as_mut()) {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

async fn recv_host_rtc_opt(host_rtc: &mut Option<HostRelayP2pRuntime>) -> Option<HostRtcEvent> {
    match host_rtc.as_mut().and_then(|h| h.events_rx.as_mut()) {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

async fn handle_session_cmd(
    st: &mut ClientState,
    cmd: BridgeCommand,
    ws_tx: &mut WsTx,
    guest_rtc: &mut Option<GuestP2pRuntime>,
    host_rtc: &mut Option<HostRelayP2pRuntime>,
    sink: &EventSink,
) -> Option<SessionEnd> {
    match cmd {
        BridgeCommand::ForceRelay => {
            apply_p2p_toggle_live(st, false, guest_rtc, host_rtc, sink).await;
            return None;
        }
        BridgeCommand::SetP2pEnabled(enabled) => {
            apply_p2p_toggle_live(st, enabled, guest_rtc, host_rtc, sink).await;
            return None;
        }
        _ => {}
    }
    let out = st.apply_cmd(cmd, sink);
    for frame in out.frames {
        if send_session_outbound(st, ws_tx, guest_rtc, host_rtc, frame, sink)
            .await
            .is_err()
        {
            return Some(SessionEnd::Lost);
        }
    }
    out.end
}

async fn apply_p2p_toggle_live(
    st: &mut ClientState,
    enabled: bool,
    guest_rtc: &mut Option<GuestP2pRuntime>,
    host_rtc: &mut Option<HostRelayP2pRuntime>,
    sink: &EventSink,
) {
    if st.cfg.host_identity.is_some() {
        st.host_p2p_enabled = enabled && host_rtc.is_some();
        if let Some(rt) = host_rtc.as_ref() {
            let _ = rt.rtc.handle.set_p2p_enabled(enabled).await;
        }
        return;
    }

    st.cfg.allow_p2p = enabled;
    if !enabled {
        if let Some(rt) = guest_rtc.as_mut() {
            rt.writer = None;
            sync_transport_status(&mut rt.status, TransportStatus::Ws, sink);
            let _ = rt.handle.force_relay().await;
        } else {
            sink.emit(CollabEvent::TransportStatusChanged(TransportStatus::Ws));
        }
        return;
    }

    if let Some(rt) = guest_rtc.as_ref() {
        let _ = rt.handle.toggle_p2p(true).await;
    } else {
        maybe_spawn_guest_rtc(st, guest_rtc).await;
    }
}

async fn maybe_spawn_guest_rtc(st: &ClientState, guest_rtc: &mut Option<GuestP2pRuntime>) {
    if guest_rtc.is_some()
        || st.cfg.host_identity.is_some()
        || !st.cfg.allow_p2p
        || st.cfg.host_public_key.is_none()
        || !st.host_supports_p2p
    {
        return;
    }
    let Some(guest_peer_id) = st.guest_peer_id.clone() else {
        return;
    };
    let rt = GuestP2pRuntime::start(&st.cfg);
    let _ = rt
        .handle
        .welcome(guest_peer_id, st.host_peer_id.clone(), st.host_supports_p2p)
        .await;
    *guest_rtc = Some(rt);
}

async fn handle_ws_binary(
    st: &mut ClientState,
    bytes: &[u8],
    ws_tx: &mut WsTx,
    guest_rtc: &mut Option<GuestP2pRuntime>,
    host_rtc: &mut Option<HostRelayP2pRuntime>,
    sink: &EventSink,
) -> Option<SessionEnd> {
    let (from, decoded) = decode_inbound(bytes, &st.cfg.room_id, &st.cfg.room_key)?;

    if let DecodedFrame::Signal(sig) = decoded {
        if let Some(origin) = from {
            if let Some(rt) = guest_rtc.as_ref() {
                let _ = rt.handle.send_signal(origin, sig).await;
            } else if let Some(rt) = host_rtc.as_mut()
                && let Some(role) = st.peers.get(&origin).map(|p| p.info.role)
                && rt.rtc.check_ws_signal_policy(&origin, Instant::now())
            {
                let _ = rt.rtc.handle.send_signal(origin, role, sig).await;
            }
        }
        return None;
    }

    let is_welcome = matches!(
        decoded,
        DecodedFrame::Control(ControlMessage::Welcome { .. })
    );
    let host_joined = match &decoded {
        DecodedFrame::Control(ControlMessage::PeerJoined { peer })
            if peer.role == PeerRole::Host =>
        {
            Some((peer.peer_id.clone(), peer.has_capability(CAP_P2P_V1)))
        }
        _ => None,
    };
    let is_host_disc = matches!(
        decoded,
        DecodedFrame::Control(ControlMessage::HostDisconnected)
    );
    let peer_left_id = match &decoded {
        DecodedFrame::Control(ControlMessage::PeerLeft { peer_id }) => Some(peer_id.clone()),
        _ => None,
    };
    let forward_to_rtc = classify_ws_forward_for_relay_host(bytes, &decoded, from.as_deref());

    let out = st.handle_decoded(decoded, from.as_deref(), sink);
    for frame in out.frames {
        if send_session_outbound(st, ws_tx, guest_rtc, host_rtc, frame, sink)
            .await
            .is_err()
        {
            return Some(SessionEnd::Lost);
        }
    }

    if let Some(end) = out.end {
        return Some(end);
    }

    if is_welcome {
        maybe_spawn_guest_rtc(st, guest_rtc).await;
        if let Some(rt) = host_rtc.as_mut() {
            for old_peer in rt.rtc.take_all_peers(sink) {
                let _ = rt.rtc.handle.peer_left(old_peer).await;
            }
        }
    } else if let Some((host_id, supports_p2p)) = host_joined {
        if let Some(rt) = guest_rtc.as_ref() {
            let _ = rt.handle.host_available(host_id, supports_p2p).await;
        } else {
            maybe_spawn_guest_rtc(st, guest_rtc).await;
        }
    } else if is_host_disc {
        if let Some(rt) = guest_rtc.as_mut() {
            rt.writer = None;
            sync_transport_status(&mut rt.status, TransportStatus::Ws, sink);
            let _ = rt.handle.host_disconnected().await;
        }
    } else if let Some(left_id) = peer_left_id
        && let Some(rt) = host_rtc.as_mut()
    {
        rt.rtc.remove_peer(&left_id, sink);
        let _ = rt.rtc.handle.peer_left(left_id).await;
    }

    if let (Some(rt), Some((origin, frame, reliability))) = (host_rtc.as_mut(), forward_to_rtc) {
        let failed = rt
            .rtc
            .broadcast_except(Some(&origin), &frame, reliability, sink);
        if send_host_fallback_step1s(st, ws_tx, &failed).await.is_err() {
            return Some(SessionEnd::Lost);
        }
    }

    None
}

fn classify_ws_forward_for_relay_host(
    raw_ws: &[u8],
    decoded: &DecodedFrame,
    from: Option<&str>,
) -> Option<(String, Vec<u8>, FrameReliability)> {
    let origin = from?.to_string();
    match decoded {
        DecodedFrame::SyncUpdate(_) => {
            let (_, inner) = split_routed(raw_ws)?;
            Some((origin, inner.to_vec(), FrameReliability::Reliable))
        }
        DecodedFrame::Awareness(_) => Some((origin, raw_ws.to_vec(), FrameReliability::Unreliable)),
        _ => None,
    }
}

async fn handle_guest_rtc_event(
    st: &mut ClientState,
    ev: GuestRtcEvent,
    ws_tx: &mut WsTx,
    guest_rtc: &mut Option<GuestP2pRuntime>,
    sink: &EventSink,
) -> Result<(), ()> {
    match ev {
        GuestRtcEvent::StateChanged(state) => {
            if let Some(rt) = guest_rtc.as_mut() {
                if state != GuestUpgradeState::Connected {
                    rt.writer = None;
                }
                sync_transport_status(&mut rt.status, map_guest_state_to_status(state), sink);
            }
        }
        GuestRtcEvent::Connected { writer, .. } => {
            if let Some(rt) = guest_rtc.as_mut() {
                rt.writer = Some(writer);
            }
        }
        GuestRtcEvent::Disconnected { .. } => {
            if let Some(rt) = guest_rtc.as_mut() {
                rt.writer = None;
            }
        }
        GuestRtcEvent::SendSignal {
            target_peer_id,
            message,
        } => {
            if let Some(routed) = encode_routed_signal(
                &target_peer_id,
                &message,
                &st.cfg.room_id,
                &st.cfg.room_key,
                &st.cfg.nonces,
            ) {
                ws_tx
                    .send(WsMsg::Binary(routed.into()))
                    .await
                    .map_err(|_| ())?;
            }
        }
        GuestRtcEvent::SendControl(ctrl) => {
            if let Ok(frame) = encode_control_frame(&ctrl) {
                ws_tx
                    .send(WsMsg::Binary(frame.into()))
                    .await
                    .map_err(|_| ())?;
            }
        }
        GuestRtcEvent::SendRtcSyncStep1 => {
            if let Some(frame) = st.encode(FRAME_SYNC_STEP1, &st.cfg.doc.encode_sync_step1()) {
                send_guest_frame(ws_tx, guest_rtc, frame, sink).await?;
            }
        }
        GuestRtcEvent::SendWsSyncStep1 => {
            if let Some(frame) = st.encode(FRAME_SYNC_STEP1, &st.cfg.doc.encode_sync_step1()) {
                ws_tx
                    .send(WsMsg::Binary(frame.into()))
                    .await
                    .map_err(|_| ())?;
            }
        }
        GuestRtcEvent::InboundFrame { bytes } => {
            if let Some((from, decoded)) = decode_inbound(&bytes, &st.cfg.room_id, &st.cfg.room_key)
            {
                let out = st.handle_decoded(decoded, from.as_deref(), sink);
                for frame in out.frames {
                    send_guest_frame(ws_tx, guest_rtc, frame, sink).await?;
                }
            }
        }
    }
    Ok(())
}

async fn handle_host_rtc_event(
    st: &mut ClientState,
    ev: HostRtcEvent,
    ws_tx: &mut WsTx,
    host_rtc: &mut Option<HostRelayP2pRuntime>,
    sink: &EventSink,
) -> Result<(), ()> {
    let Some(rt) = host_rtc.as_mut() else {
        return Ok(());
    };
    match ev {
        HostRtcEvent::SendSignal {
            target_peer_id,
            message,
        } => {
            if let Some(routed) = encode_routed_signal(
                &target_peer_id,
                &message,
                &st.cfg.room_id,
                &st.cfg.room_key,
                &st.cfg.nonces,
            ) {
                ws_tx
                    .send(WsMsg::Binary(routed.into()))
                    .await
                    .map_err(|_| ())?;
            }
        }
        HostRtcEvent::PeerConnected {
            peer_id, writer, ..
        } => {
            rt.rtc.attach_writer(peer_id, writer, sink);
        }
        HostRtcEvent::InboundFrame { peer_id, bytes } => {
            handle_relay_host_rtc_inbound(st, rt, ws_tx, &peer_id, &bytes, sink).await?;
        }
        HostRtcEvent::PeerDisconnected { peer_id, .. } => {
            rt.rtc.detach_writer(&peer_id, sink);
            if st.peers.contains_key(&peer_id) {
                send_host_fallback_step1s(st, ws_tx, &[peer_id]).await?;
            }
        }
    }
    Ok(())
}

async fn handle_relay_host_rtc_inbound(
    st: &mut ClientState,
    rt: &mut HostRelayP2pRuntime,
    ws_tx: &mut WsTx,
    peer_id: &str,
    bytes: &[u8],
    sink: &EventSink,
) -> Result<(), ()> {
    let Some((_, inner)) = split_routed(bytes) else {
        return Ok(());
    };
    let Some(role) = st.peers.get(peer_id).map(|p| p.info.role) else {
        return Ok(());
    };
    if rt
        .rtc
        .check_rtc_frame_policy(peer_id, role, inner, Instant::now())
        .is_none()
    {
        return Ok(());
    }
    let Ok(decoded) = decode_frame(inner, &st.cfg.room_id, Some(&st.cfg.room_key)) else {
        return Ok(());
    };
    match decoded {
        DecodedFrame::SyncStep1(payload) => {
            if let Ok(step2) = st.cfg.doc.handle_sync_step1(&payload)
                && let Some(frame) = st.encode(FRAME_SYNC_UPDATE, &step2)
                && !rt
                    .rtc
                    .send_unicast(peer_id, frame.clone(), FrameReliability::Reliable, sink)
            {
                if let Ok(routed) = encode_routed_frame(peer_id, &frame) {
                    ws_tx
                        .send(WsMsg::Binary(routed.into()))
                        .await
                        .map_err(|_| ())?;
                }
                send_host_fallback_step1s(st, ws_tx, &[peer_id.to_string()]).await?;
            }
        }
        DecodedFrame::SyncUpdate(payload) if role.can_edit() => {
            if st.cfg.doc.apply_sync_message(&payload).is_ok() {
                st.emit_text(sink);
                sink.emit(CollabEvent::RemoteLayout(st.cfg.doc.export_layout()));
                let failed =
                    rt.rtc
                        .broadcast_except(Some(peer_id), inner, FrameReliability::Reliable, sink);
                send_host_fallback_step1s(st, ws_tx, &failed).await?;
                if let Ok(forwarded) = encode_forwarded_frame(peer_id, inner) {
                    ws_tx
                        .send(WsMsg::Binary(forwarded.into()))
                        .await
                        .map_err(|_| ())?;
                }
            }
        }
        DecodedFrame::Awareness(aw) => {
            if accept_awareness(&mut st.peers, Some(peer_id), aw) {
                st.emit_peers(sink);
                if let Ok(routed) = encode_routed_frame(peer_id, inner) {
                    let _ = rt.rtc.broadcast_except(
                        Some(peer_id),
                        &routed,
                        FrameReliability::Unreliable,
                        sink,
                    );
                }
                if let Ok(forwarded) = encode_forwarded_frame(peer_id, inner) {
                    ws_tx
                        .send(WsMsg::Binary(forwarded.into()))
                        .await
                        .map_err(|_| ())?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

async fn send_session_outbound(
    st: &ClientState,
    ws_tx: &mut WsTx,
    guest_rtc: &mut Option<GuestP2pRuntime>,
    host_rtc: &mut Option<HostRelayP2pRuntime>,
    frame: Vec<u8>,
    sink: &EventSink,
) -> Result<(), ()> {
    if let Some(rt) = host_rtc.as_mut() {
        // Respostas unicast já endereçadas via `FRAME_ROUTED` (ex.: `SyncStep2` a pedido WS)
        // devem seguir somente pelo WebSocket até a origem; broadcasts de dados vão a RTC + Relay.
        if frame.first() != Some(&FRAME_ROUTED) {
            let (reliability, channel) = classify_frame(&frame);
            if channel == DeliveryChannel::Data {
                let rtc_bytes = if frame
                    .first()
                    .is_some_and(|&h| (h & !FRAME_ENCRYPTED_FLAG) == FRAME_AWARENESS)
                {
                    st.self_info
                        .as_ref()
                        .and_then(|info| encode_routed_frame(&info.peer_id, &frame).ok())
                } else {
                    Some(frame.clone())
                };
                if let Some(bytes) = rtc_bytes {
                    let failed = rt.rtc.broadcast_except(None, &bytes, reliability, sink);
                    send_host_fallback_step1s(st, ws_tx, &failed).await?;
                }
            }
        }
        return ws_tx
            .send(WsMsg::Binary(frame.into()))
            .await
            .map_err(|_| ());
    }
    send_guest_frame(ws_tx, guest_rtc, frame, sink).await
}

async fn send_guest_frame(
    ws_tx: &mut WsTx,
    guest_rtc: &mut Option<GuestP2pRuntime>,
    frame: Vec<u8>,
    sink: &EventSink,
) -> Result<(), ()> {
    let (reliability, channel) = classify_frame(&frame);
    if channel == DeliveryChannel::Data
        && let Some(rt) = guest_rtc.as_mut()
        && let Some(writer) = rt.writer.as_mut()
    {
        let outbound = OutboundFrame::Binary {
            bytes: frame.clone(),
            reliability,
            channel,
        };
        if writer.try_send(outbound).is_ok() {
            return Ok(());
        }
        rt.writer = None;
        sync_transport_status(&mut rt.status, TransportStatus::Ws, sink);
    }
    ws_tx
        .send(WsMsg::Binary(frame.into()))
        .await
        .map_err(|_| ())
}

async fn send_host_fallback_step1s(
    st: &ClientState,
    ws_tx: &mut WsTx,
    peer_ids: &[String],
) -> Result<(), ()> {
    if peer_ids.is_empty() {
        return Ok(());
    }
    let Some(step1) = st.encode(FRAME_SYNC_STEP1, &st.cfg.doc.encode_sync_step1()) else {
        return Ok(());
    };
    for peer_id in peer_ids {
        if let Ok(routed) = encode_routed_frame(peer_id, &step1) {
            ws_tx
                .send(WsMsg::Binary(routed.into()))
                .await
                .map_err(|_| ())?;
        }
    }
    Ok(())
}
