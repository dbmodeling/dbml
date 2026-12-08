//! Host embutido (Axum + WebSocket) do Desktop: dono do documento da sala, autentica peers com
//! `ClientHello`, limita conexões por IP e frames por peer, e difunde updates/presença.

use std::collections::HashMap;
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
    AUTH_HANDSHAKE_TIMEOUT_MS, FRAME_AWARENESS, FRAME_ENCRYPTED_FLAG, FRAME_ROUTED,
    FRAME_SYNC_STEP1, FRAME_SYNC_UPDATE, MAX_AWARENESS_PER_SEC, MAX_ROOM_PEERS,
    MAX_ROUTED_FRAME_BYTES, MAX_SYNC_PER_SEC, MAX_WS_PER_IP, PEER_SEND_QUEUE_CAPACITY,
    PROTOCOL_VERSION, WS_CLOSE_ROOM_CLOSED, WS_CLOSE_ROOM_FULL, WS_CLOSE_SLOW_CONSUMER,
    WS_CLOSE_UNAUTHORIZED,
};
use collab::{
    CollabDoc, ControlMessage, DecodedFrame, NonceGenerator, PeerAwareness, PeerInfo, PeerRole,
    RoomKey, clamp_display_name, constant_time_eq, decode_frame, decode_routed_frame,
    encode_control_frame, encode_data_frame, encode_routed_frame, peer_color_for_index, sha256_hex,
};
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};

use super::sync::apply_local_edit;
use super::{
    BridgeCommand, CollabEvent, CollabFailure, CollabHostMode, DisconnectReason, EventSink,
    FailureKind, RemotePeerView, RoomCreds, local_table_pos,
};
use crate::constants::{
    COLLAB_ACTOR_QUEUE_PER_PEER, COLLAB_BIND_ANY, COLLAB_BIND_LOOPBACK, COLLAB_LAN_PROBE_ADDR,
    COLLAB_LOOPBACK_HOST, COLLAB_REASON_ROOM_CLOSED, COLLAB_REASON_ROOM_FULL,
    COLLAB_REASON_ROOM_NOT_FOUND, COLLAB_REASON_SLOW_CONSUMER, COLLAB_REASON_UNAUTHORIZED,
    COLLAB_ROUTE_WS_ROOM, COLLAB_SCHEME_HTTP,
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

/// Janela fixa de 1 s por peer (mesma lógica do relay da CLI).
pub(crate) struct RateWindow {
    window_start: Instant,
    count: u32,
    limit: u32,
}

impl RateWindow {
    pub(crate) fn new(limit: u32) -> Self {
        Self {
            window_start: Instant::now(),
            count: 0,
            limit,
        }
    }

    pub(crate) fn allow_at(&mut self, now: Instant) -> bool {
        if now.duration_since(self.window_start) >= Duration::from_secs(1) {
            self.window_start = now;
            self.count = 0;
        }
        if self.count >= self.limit {
            return false;
        }
        self.count += 1;
        true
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

#[derive(Clone)]
struct TokenHashes {
    room_id: String,
    host: String,
    editor: String,
    viewer: String,
}

impl TokenHashes {
    fn authenticate(&self, token: &str) -> Option<PeerRole> {
        let h = sha256_hex(token);
        if constant_time_eq(h.as_bytes(), self.host.as_bytes()) {
            Some(PeerRole::Host)
        } else if constant_time_eq(h.as_bytes(), self.editor.as_bytes()) {
            Some(PeerRole::Editor)
        } else if constant_time_eq(h.as_bytes(), self.viewer.as_bytes()) {
            Some(PeerRole::Viewer)
        } else {
            None
        }
    }
}

/// Tudo que o Host embutido precisa para subir.
pub(crate) struct HostSetup {
    hashes: TokenHashes,
    editor_token: String,
    viewer_token: String,
    creds_key_b64: String,
    room_key: RoomKey,
    doc: CollabDoc,
    nonces: NonceGenerator,
    mode: CollabHostMode,
}

impl HostSetup {
    pub(crate) fn new(
        creds: &RoomCreds,
        doc: CollabDoc,
        nonces: NonceGenerator,
        mode: CollabHostMode,
    ) -> Self {
        Self {
            hashes: TokenHashes {
                room_id: creds.room_id.clone(),
                host: sha256_hex(&creds.host_token),
                editor: sha256_hex(&creds.editor_token),
                viewer: sha256_hex(&creds.viewer_token),
            },
            editor_token: creds.editor_token.clone(),
            viewer_token: creds.viewer_token.clone(),
            creds_key_b64: creds.key.to_base64url(),
            room_key: RoomKey::from_bytes(*creds.key.as_bytes()),
            doc,
            nonces,
            mode,
        }
    }

    fn invite(&self, base_url: &str, token: &str) -> String {
        collab::InviteLink {
            base_url: base_url.to_string(),
            room_id: self.hashes.room_id.clone(),
            token: token.to_string(),
            key: Some(self.creds_key_b64.clone()),
            relay: None,
        }
        .to_url()
    }
}

pub(crate) enum HostActorMsg {
    Join {
        role: PeerRole,
        display_name: String,
        writer: mpsc::Sender<HostOutbound>,
        reply: oneshot::Sender<Result<(PeerInfo, Vec<PeerInfo>), u16>>,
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

pub(crate) struct PeerEntry {
    pub info: PeerInfo,
    pub awareness: Option<PeerAwareness>,
    pub writer: mpsc::Sender<HostOutbound>,
    sync_limit: RateWindow,
    awareness_limit: RateWindow,
}

/// Estado do ator do Host: documento, peers e o último `seq` local incorporado.
pub(crate) struct HostRoom {
    pub room_id: String,
    pub doc: CollabDoc,
    pub room_key: RoomKey,
    pub nonces: NonceGenerator,
    pub peers: HashMap<String, PeerEntry>,
    next_index: usize,
    acked_seq: u64,
    pub sink: Arc<EventSink>,
}

impl HostRoom {
    pub(crate) fn new(
        room_id: String,
        doc: CollabDoc,
        room_key: RoomKey,
        nonces: NonceGenerator,
        sink: Arc<EventSink>,
    ) -> Self {
        Self {
            room_id,
            doc,
            room_key,
            nonces,
            peers: HashMap::new(),
            next_index: 0,
            acked_seq: 0,
            sink,
        }
    }

    fn encode_update(&self, update: &[u8]) -> Option<Vec<u8>> {
        encode_data_frame(
            FRAME_SYNC_UPDATE,
            &self.room_id,
            update,
            Some(&self.room_key),
            &self.nonces,
        )
        .ok()
    }

    /// Comando da UI; `true` = encerrar o Host.
    pub(crate) fn handle_cmd(&mut self, cmd: BridgeCommand) -> bool {
        match cmd {
            BridgeCommand::PushSource { base, next, seq } => {
                self.acked_seq = self.acked_seq.max(seq);
                if let Some(frame) =
                    apply_local_edit(&self.doc, &base, &next).and_then(|u| self.encode_update(&u))
                {
                    self.broadcast(None, &frame);
                }
                let text = self.doc.dbml_text();
                if text != next {
                    self.sink.emit(CollabEvent::RemoteDbml {
                        text,
                        acked_seq: self.acked_seq,
                    });
                }
                false
            }
            BridgeCommand::PushTablePos { table, x, y } => {
                if let Some(frame) =
                    local_table_pos(&self.doc, &table, x, y).and_then(|u| self.encode_update(&u))
                {
                    self.broadcast(None, &frame);
                }
                false
            }
            BridgeCommand::Stop { reason } => {
                if let Ok(closed) = encode_control_frame(&ControlMessage::RoomClosed { reason }) {
                    for entry in self.peers.values() {
                        let _ = entry.writer.try_send(HostOutbound::Binary(closed.clone()));
                        let _ = entry.writer.try_send(HostOutbound::Close {
                            code: WS_CLOSE_ROOM_CLOSED,
                            reason: COLLAB_REASON_ROOM_CLOSED,
                        });
                    }
                }
                true
            }
        }
    }

    pub(crate) fn handle_actor(&mut self, msg: HostActorMsg) {
        match msg {
            HostActorMsg::Join {
                role,
                display_name,
                writer,
                reply,
            } => {
                if self.peers.len() >= MAX_ROOM_PEERS {
                    let _ = reply.send(Err(WS_CLOSE_ROOM_FULL));
                    return;
                }
                let id = format!("peer-{}", self.next_index);
                let color = peer_color_for_index(self.next_index).to_string();
                self.next_index += 1;
                let info = PeerInfo {
                    peer_id: id.clone(),
                    display_name: clamp_display_name(&display_name),
                    color,
                    role,
                };
                let existing: Vec<PeerInfo> = self.peers.values().map(|e| e.info.clone()).collect();
                self.peers.insert(
                    id.clone(),
                    PeerEntry {
                        info: info.clone(),
                        awareness: None,
                        writer,
                        sync_limit: RateWindow::new(MAX_SYNC_PER_SEC),
                        awareness_limit: RateWindow::new(MAX_AWARENESS_PER_SEC),
                    },
                );
                if let Ok(joined) =
                    encode_control_frame(&ControlMessage::PeerJoined { peer: info.clone() })
                {
                    self.broadcast(Some(&id), &joined);
                }
                let _ = reply.send(Ok((info, existing)));
                self.emit_views();
            }
            HostActorMsg::Leave { peer_id } => {
                if self.peers.remove(&peer_id).is_some() {
                    if let Ok(left) = encode_control_frame(&ControlMessage::PeerLeft { peer_id }) {
                        self.broadcast(None, &left);
                    }
                    self.emit_views();
                }
            }
            HostActorMsg::Inbound { peer_id, bytes } => self.handle_inbound(&peer_id, bytes),
        }
    }

    fn handle_inbound(&mut self, peer_id: &str, bytes: Vec<u8>) {
        // envelope roteado cliente→Host: o Host é o único destino; trata como do remetente
        let bytes = if bytes.first() == Some(&FRAME_ROUTED) {
            match decode_routed_frame(&bytes) {
                Ok((_, inner)) => inner.to_vec(),
                Err(_) => return,
            }
        } else {
            bytes
        };
        let Some(entry) = self.peers.get_mut(peer_id) else {
            return;
        };
        let now = Instant::now();
        let allowed = match bytes.first().map(|t| t & !FRAME_ENCRYPTED_FLAG) {
            Some(FRAME_AWARENESS) => entry.awareness_limit.allow_at(now),
            Some(FRAME_SYNC_STEP1 | FRAME_SYNC_UPDATE) => entry.sync_limit.allow_at(now),
            _ => true,
        };
        if !allowed {
            return;
        }
        let role = entry.info.role;
        let Ok(decoded) = decode_frame(&bytes, &self.room_id, Some(&self.room_key)) else {
            return;
        };
        match decoded {
            DecodedFrame::SyncStep1(payload) => {
                if let Ok(step2) = self.doc.handle_sync_step1(&payload)
                    && let Some(frame) = self.encode_update(&step2)
                    && let Some(entry) = self.peers.get(peer_id)
                {
                    let _ = entry.writer.try_send(HostOutbound::Binary(frame));
                }
            }
            DecodedFrame::SyncUpdate(payload) => {
                if role.can_edit() && self.doc.apply_sync_update(&payload).is_ok() {
                    self.broadcast(Some(peer_id), &bytes);
                    self.sink.emit(CollabEvent::RemoteDbml {
                        text: self.doc.dbml_text(),
                        acked_seq: self.acked_seq,
                    });
                    self.sink
                        .emit(CollabEvent::RemoteLayout(self.doc.export_layout()));
                }
            }
            DecodedFrame::Awareness(aw) => self.relay_awareness(peer_id, aw, &bytes),
            DecodedFrame::Control(_) => {}
        }
    }

    /// Presença só vale para o próprio remetente; é repassada envelopada com a ORIGEM.
    fn relay_awareness(&mut self, peer_id: &str, aw: PeerAwareness, bytes: &[u8]) {
        if aw.peer_id != peer_id {
            return;
        }
        let Some(entry) = self.peers.get_mut(peer_id) else {
            return;
        };
        // anti-replay: descarta `seq` não estritamente crescente
        if entry
            .awareness
            .as_ref()
            .is_some_and(|prev| aw.seq <= prev.seq)
        {
            return;
        }
        entry.awareness = Some(aw);
        if let Ok(routed) = encode_routed_frame(peer_id, bytes) {
            // presença é descartável: peer lento só perde o pacote
            for (id, other) in &self.peers {
                if id != peer_id {
                    let _ = other.writer.try_send(HostOutbound::Binary(routed.clone()));
                }
            }
        }
        self.emit_views();
    }

    /// Envia `frame` a todos (menos `exclude`). Peer com fila cheia é desconectado e os demais
    /// recebem `PeerLeft` (o que pode derrubar outro peer lento: processa em cascata).
    pub(crate) fn broadcast(&mut self, exclude: Option<&str>, frame: &[u8]) {
        let mut pending = vec![(exclude.map(str::to_string), frame.to_vec())];
        let mut removed = false;
        while let Some((skip, frame)) = pending.pop() {
            let slow: Vec<String> = self
                .peers
                .iter()
                .filter(|(id, _)| skip.as_deref() != Some(id.as_str()))
                .filter(|(_, e)| {
                    e.writer
                        .try_send(HostOutbound::Binary(frame.clone()))
                        .is_err()
                })
                .map(|(id, _)| id.clone())
                .collect();
            for id in slow {
                if let Some(entry) = self.peers.remove(&id) {
                    removed = true;
                    let _ = entry.writer.try_send(HostOutbound::Close {
                        code: WS_CLOSE_SLOW_CONSUMER,
                        reason: COLLAB_REASON_SLOW_CONSUMER,
                    });
                    if let Ok(left) =
                        encode_control_frame(&ControlMessage::PeerLeft { peer_id: id })
                    {
                        pending.push((None, left));
                    }
                }
            }
        }
        if removed {
            self.emit_views();
        }
    }

    fn emit_views(&self) {
        let views = self
            .peers
            .values()
            .map(|e| RemotePeerView {
                info: e.info.clone(),
                awareness: e.awareness.clone(),
            })
            .collect();
        self.sink.emit(CollabEvent::PeersUpdated(views));
    }
}

#[derive(Clone)]
struct EmbeddedWsState {
    hashes: TokenHashes,
    actor_tx: mpsc::Sender<HostActorMsg>,
    ip_slots: IpSlots,
}

pub(crate) async fn run_embedded_host(
    setup: HostSetup,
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
    let editor_url = setup.invite(&base_url, &setup.editor_token);
    let viewer_url = setup.invite(&base_url, &setup.viewer_token);

    let (actor_tx, mut actor_rx) =
        mpsc::channel::<HostActorMsg>(MAX_ROOM_PEERS * COLLAB_ACTOR_QUEUE_PER_PEER);
    let ws_state = EmbeddedWsState {
        hashes: setup.hashes.clone(),
        actor_tx,
        ip_slots: IpSlots::default(),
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

    let mut room = HostRoom::new(
        setup.hashes.room_id,
        setup.doc,
        setup.room_key,
        setup.nonces,
        sink,
    );
    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => {
                let Some(cmd) = cmd else { break };
                if room.handle_cmd(cmd) {
                    break;
                }
            }
            msg = actor_rx.recv() => {
                let Some(msg) = msg else { break };
                room.handle_actor(msg);
            }
        }
    }
    let _ = shutdown_tx.send(());
}

async fn embedded_ws_handler(
    ws: WebSocketUpgrade,
    Path(room_id): Path<String>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    State(state): State<EmbeddedWsState>,
) -> Response {
    if room_id != state.hashes.room_id {
        return (StatusCode::NOT_FOUND, COLLAB_REASON_ROOM_NOT_FOUND).into_response();
    }
    let Some(slot) = IpSlot::acquire(&state.ip_slots, addr.ip()) else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    ws.max_message_size(MAX_ROUTED_FRAME_BYTES)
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
    let Ok(DecodedFrame::Control(ControlMessage::ClientHello {
        protocol_version,
        token,
        display_name,
    })) = decode_frame(&hello_bytes, &state.hashes.room_id, None)
    else {
        let _ = close_embedded(
            &mut socket,
            WS_CLOSE_UNAUTHORIZED,
            COLLAB_REASON_UNAUTHORIZED,
        )
        .await;
        return;
    };
    let Some(role) = (protocol_version == PROTOCOL_VERSION)
        .then(|| state.hashes.authenticate(&token))
        .flatten()
    else {
        let _ = close_embedded(
            &mut socket,
            WS_CLOSE_UNAUTHORIZED,
            COLLAB_REASON_UNAUTHORIZED,
        )
        .await;
        return;
    };

    let (writer_tx, mut writer_rx) = mpsc::channel::<HostOutbound>(PEER_SEND_QUEUE_CAPACITY);
    let (reply_tx, reply_rx) = oneshot::channel();
    if state
        .actor_tx
        .send(HostActorMsg::Join {
            role,
            display_name,
            writer: writer_tx,
            reply: reply_tx,
        })
        .await
        .is_err()
    {
        return;
    }
    let Ok(Ok((peer_info, existing))) = reply_rx.await else {
        let _ = close_embedded(&mut socket, WS_CLOSE_ROOM_FULL, COLLAB_REASON_ROOM_FULL).await;
        return;
    };

    let welcome = ControlMessage::Welcome {
        peer_id: peer_info.peer_id.clone(),
        role: peer_info.role,
        color: peer_info.color.clone(),
        room_id: state.hashes.room_id.clone(),
        peers: existing,
        host_connected: true,
    };
    if let Ok(frame) = encode_control_frame(&welcome)
        && socket.send(Message::Binary(frame.into())).await.is_err()
    {
        let _ = state
            .actor_tx
            .send(HostActorMsg::Leave {
                peer_id: peer_info.peer_id,
            })
            .await;
        return;
    }

    let (mut ws_tx, mut ws_rx) = socket.split();
    let writer_task = tokio::spawn(async move {
        while let Some(out) = writer_rx.recv().await {
            match out {
                HostOutbound::Binary(bytes) => {
                    if ws_tx.send(Message::Binary(bytes.into())).await.is_err() {
                        break;
                    }
                }
                HostOutbound::Close { code, reason } => {
                    let _ = ws_tx
                        .send(Message::Close(Some(CloseFrame {
                            code,
                            reason: reason.into(),
                        })))
                        .await;
                    break;
                }
            }
        }
    });

    while let Some(Ok(Message::Binary(bytes))) = ws_rx.next().await {
        if state
            .actor_tx
            .send(HostActorMsg::Inbound {
                peer_id: peer_info.peer_id.clone(),
                bytes: bytes.to_vec(),
            })
            .await
            .is_err()
        {
            break;
        }
    }

    writer_task.abort();
    let _ = state
        .actor_tx
        .send(HostActorMsg::Leave {
            peer_id: peer_info.peer_id,
        })
        .await;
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
