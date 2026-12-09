//! Single-owner Tokio Room Actors for local Host rooms and stateless E2EE Relay rooms.
//!
//! No locks are ever held across `.await`. Slow consumers are disconnected with `4008`
//! via non-blocking `try_send` on their bounded per-peer writer queues.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use collab::constants::{
    FRAME_AWARENESS, FRAME_ENCRYPTED_FLAG, FRAME_ROUTED, FRAME_SYNC_STEP1, FRAME_SYNC_UPDATE,
    HOST_FLUSH_DEBOUNCE_MS, MAX_AWARENESS_PER_SEC, MAX_ROOM_PEERS, MAX_SYNC_PER_SEC,
    WS_CLOSE_ROOM_CLOSED, WS_CLOSE_ROOM_FULL, WS_CLOSE_SLOW_CONSUMER,
};
use collab::{
    CollabDoc, ControlMessage, DecodedFrame, NonceGenerator, PeerInfo, PeerRole, RoomKey,
    clamp_display_name, decode_frame, decode_routed_frame, encode_control_frame, encode_data_frame,
    encode_routed_frame, max_bytes_for_tag, peer_color_for_index,
};
use tokio::sync::mpsc;

use crate::constants::SLOW_CONSUMER_CLOSE_TIMEOUT_MS;
use crate::room::{HostPersistence, JoinReply, OutboundFrame, RoomActivitySnapshot, RoomCommand};
use crate::state::{atomic_write, compute_hash};

/// Per-second fixed-window rate limiter for a single peer.
struct RateWindow {
    window_start: Instant,
    count: u32,
    limit: u32,
}

impl RateWindow {
    fn new(limit: u32) -> Self {
        Self {
            window_start: Instant::now(),
            count: 0,
            limit,
        }
    }

    fn allow(&mut self) -> bool {
        let now = Instant::now();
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

struct PeerEntry {
    info: PeerInfo,
    writer: mpsc::Sender<OutboundFrame>,
    sync_limiter: RateWindow,
    awareness_limiter: RateWindow,
}

/// Runs a single-owner Host Room Actor owning `CollabDoc`, `RoomKey`, and debounced disk flushes.
pub async fn run_host_room_actor(
    room_id: String,
    doc: CollabDoc,
    room_key: RoomKey,
    nonces: NonceGenerator,
    persistence: HostPersistence,
    mut rx: mpsc::Receiver<RoomCommand>,
) {
    let mut state = RoomState::new(room_id, true);
    let mut dirty = false;
    let mut flush_deadline: Option<tokio::time::Instant> = None;

    loop {
        tokio::select! {
            cmd = rx.recv() => {
                let Some(cmd) = cmd else { break };
                match cmd {
                    RoomCommand::CloseRoom { reason } => {
                        if dirty {
                            flush_host_to_disk(&doc, &persistence).await;
                        }
                        state.close_all(&reason);
                        break;
                    }
                    RoomCommand::ExternalSourceUpdate { source } => {
                        if let Some(update_payload) = doc.sync_external_source(&source)
                            && let Ok(frame) = encode_data_frame(
                                FRAME_SYNC_UPDATE,
                                &state.room_id,
                                &update_payload,
                                Some(&room_key),
                                &nonces,
                            )
                        {
                            state.broadcast_reliable(None, &frame);
                        }
                    }
                    other => {
                        let mutated = handle_host_command(
                            &mut state,
                            &doc,
                            &room_key,
                            &nonces,
                            other,
                        );
                        if mutated {
                            dirty = true;
                            flush_deadline = Some(
                                tokio::time::Instant::now()
                                    + Duration::from_millis(HOST_FLUSH_DEBOUNCE_MS),
                            );
                        }
                    }
                }
            }
            () = sleep_until_opt(flush_deadline), if flush_deadline.is_some() => {
                flush_deadline = None;
                if dirty {
                    dirty = false;
                    flush_host_to_disk(&doc, &persistence).await;
                }
            }
        }
    }
}

/// Runs a single-owner stateless E2EE Relay Room Actor (zero disk writes, zero plaintext access).
pub async fn run_relay_room_actor(room_id: String, mut rx: mpsc::Receiver<RoomCommand>) {
    let mut state = RoomState::new(room_id, false);
    while let Some(cmd) = rx.recv().await {
        match cmd {
            RoomCommand::CloseRoom { reason } => {
                state.close_all(&reason);
                break;
            }
            RoomCommand::ExternalSourceUpdate { .. } => {}
            other => handle_relay_command(&mut state, other),
        }
    }
}

struct RoomState {
    room_id: String,
    is_host_embedded: bool,
    peers: HashMap<String, PeerEntry>,
    next_peer_seq: usize,
    last_activity: Instant,
    empty_since: Option<Instant>,
}

impl RoomState {
    fn new(room_id: String, is_host_embedded: bool) -> Self {
        let now = Instant::now();
        Self {
            room_id,
            is_host_embedded,
            peers: HashMap::new(),
            next_peer_seq: 0,
            last_activity: now,
            empty_since: Some(now),
        }
    }

    fn host_connected(&self) -> bool {
        self.is_host_embedded || self.peers.values().any(|p| p.info.role == PeerRole::Host)
    }

    fn peer_list(&self) -> Vec<PeerInfo> {
        self.peers.values().map(|p| p.info.clone()).collect()
    }

    fn join_peer(
        &mut self,
        role: PeerRole,
        display_name: &str,
        writer: mpsc::Sender<OutboundFrame>,
    ) -> Result<JoinReply, u16> {
        if self.peers.len() >= MAX_ROOM_PEERS {
            return Err(WS_CLOSE_ROOM_FULL);
        }
        let seq = self.next_peer_seq;
        self.next_peer_seq += 1;
        let peer_id = format!("peer-{seq}");
        let info = PeerInfo {
            peer_id: peer_id.clone(),
            display_name: clamp_display_name(display_name),
            color: peer_color_for_index(seq).to_string(),
            role,
        };

        let existing = self.peer_list();
        let was_host_connected = self.host_connected();

        self.peers.insert(
            peer_id,
            PeerEntry {
                info: info.clone(),
                writer,
                sync_limiter: RateWindow::new(MAX_SYNC_PER_SEC),
                awareness_limiter: RateWindow::new(MAX_AWARENESS_PER_SEC),
            },
        );
        self.last_activity = Instant::now();
        self.empty_since = None;

        if let Ok(joined) = encode_control_frame(&ControlMessage::PeerJoined { peer: info.clone() })
        {
            self.broadcast_reliable(Some(&info.peer_id), &joined);
        }
        if !self.is_host_embedded
            && role == PeerRole::Host
            && !was_host_connected
            && let Ok(reconnected) = encode_control_frame(&ControlMessage::HostReconnected)
        {
            self.broadcast_reliable(Some(&info.peer_id), &reconnected);
        }

        Ok(JoinReply {
            peer_info: info,
            existing_peers: existing,
            host_connected: self.host_connected(),
        })
    }

    fn leave_peer(&mut self, peer_id: &str) {
        let Some(removed) = self.peers.remove(peer_id) else {
            return;
        };
        self.last_activity = Instant::now();
        if self.peers.is_empty() {
            self.empty_since = Some(self.last_activity);
        }
        if let Ok(left) = encode_control_frame(&ControlMessage::PeerLeft {
            peer_id: peer_id.to_string(),
        }) {
            self.broadcast_reliable(None, &left);
        }
        if !self.is_host_embedded
            && removed.info.role == PeerRole::Host
            && !self.host_connected()
            && let Ok(host_disc) = encode_control_frame(&ControlMessage::HostDisconnected)
        {
            self.broadcast_reliable(None, &host_disc);
        }
    }

    fn snapshot(&self) -> RoomActivitySnapshot {
        RoomActivitySnapshot {
            peer_count: self.peers.len(),
            host_connected: self.host_connected(),
            last_activity: self.last_activity,
            empty_since: self.empty_since,
            peers: self.peer_list(),
        }
    }

    fn send_unicast_reliable(&mut self, peer_id: &str, bytes: Vec<u8>) {
        let mut slow = false;
        if let Some(peer) = self.peers.get(peer_id)
            && peer.writer.try_send(OutboundFrame::Binary(bytes)).is_err()
        {
            slow = true;
        }
        if slow {
            self.disconnect_slow_peer(peer_id);
        }
    }

    fn broadcast_reliable(&mut self, exclude_peer_id: Option<&str>, bytes: &[u8]) {
        let mut slow_peers = Vec::new();
        for (id, peer) in &self.peers {
            if exclude_peer_id == Some(id.as_str()) {
                continue;
            }
            if peer
                .writer
                .try_send(OutboundFrame::Binary(bytes.to_owned()))
                .is_err()
            {
                slow_peers.push(id.clone());
            }
        }
        for id in slow_peers {
            self.disconnect_slow_peer(&id);
        }
    }

    /// Repassa a awareness de `origin_peer_id` aos demais SEMPRE dentro de um envelope
    /// `FRAME_ROUTED` com a origem real (contrato C1): o cliente só aceita awareness envelopada
    /// cujo `peer_id` interno bate com a origem, então um peer não consegue se passar por outro.
    fn broadcast_awareness(&mut self, origin_peer_id: &str, inner: &[u8]) {
        let Ok(envelope) = encode_routed_frame(origin_peer_id, inner) else {
            return;
        };
        for (id, peer) in &self.peers {
            if id == origin_peer_id {
                continue;
            }
            // Drop excess awareness frames silently rather than disconnecting slow peers.
            let _ = peer
                .writer
                .try_send(OutboundFrame::Binary(envelope.clone()));
        }
    }

    fn disconnect_slow_peer(&mut self, peer_id: &str) {
        if let Some(peer) = self.peers.remove(peer_id) {
            let close = OutboundFrame::Close {
                code: WS_CLOSE_SLOW_CONSUMER,
                reason: "Slow consumer",
            };
            // A fila de um consumidor lento está cheia: `try_send` falharia e o `4008` nunca seria
            // entregue. Entrega em tarefa à parte (com prazo) para não bloquear o actor.
            if let Err(mpsc::error::TrySendError::Full(close)) = peer.writer.try_send(close) {
                let writer = peer.writer;
                tokio::spawn(async move {
                    let deadline = Duration::from_millis(SLOW_CONSUMER_CLOSE_TIMEOUT_MS);
                    let _ = tokio::time::timeout(deadline, writer.send(close)).await;
                });
            }
            if self.peers.is_empty() {
                self.empty_since = Some(Instant::now());
            }
            if let Ok(left) = encode_control_frame(&ControlMessage::PeerLeft {
                peer_id: peer_id.to_string(),
            }) {
                self.broadcast_reliable(None, &left);
            }
        }
    }

    fn close_all(&mut self, reason: &str) {
        let frame = encode_control_frame(&ControlMessage::RoomClosed {
            reason: reason.to_string(),
        })
        .ok();
        for (_, peer) in self.peers.drain() {
            if let Some(ref bytes) = frame {
                let _ = peer.writer.try_send(OutboundFrame::Binary(bytes.clone()));
            }
            let _ = peer.writer.try_send(OutboundFrame::Close {
                code: WS_CLOSE_ROOM_CLOSED,
                reason: "Room closed",
            });
        }
    }
}

fn handle_host_command(
    state: &mut RoomState,
    doc: &CollabDoc,
    room_key: &RoomKey,
    nonces: &NonceGenerator,
    cmd: RoomCommand,
) -> bool {
    match cmd {
        RoomCommand::JoinPeer {
            role,
            display_name,
            writer,
            reply,
        } => {
            let _ = reply.send(state.join_peer(role, &display_name, writer));
            false
        }
        RoomCommand::LeavePeer { peer_id } => {
            state.leave_peer(&peer_id);
            false
        }
        RoomCommand::Snapshot { reply } => {
            let _ = reply.send(state.snapshot());
            false
        }
        RoomCommand::InboundFrame { peer_id, bytes } => {
            handle_host_inbound_frame(state, doc, room_key, nonces, &peer_id, &bytes)
        }
        RoomCommand::CloseRoom { .. } | RoomCommand::ExternalSourceUpdate { .. } => false,
    }
}

fn handle_host_inbound_frame(
    state: &mut RoomState,
    doc: &CollabDoc,
    room_key: &RoomKey,
    nonces: &NonceGenerator,
    peer_id: &str,
    bytes: &[u8],
) -> bool {
    // Compatibilidade: envelope roteado é desembrulhado e o interno tratado como vindo do
    // remetente (o Host embutido é quem responde, então o destino é irrelevante).
    let Some((_target, bytes)) = split_routed(bytes) else {
        return false;
    };
    let Some((raw_tag, role)) = check_peer_frame_policy(state, peer_id, bytes) else {
        return false;
    };
    state.last_activity = Instant::now();

    if raw_tag == FRAME_AWARENESS {
        // O Host embutido decifra: valida autenticidade, coordenadas e que o `peer_id` declarado
        // é o do remetente antes de repassar (envelopado com a origem).
        if let Ok(DecodedFrame::Awareness(aw)) = decode_frame(bytes, &state.room_id, Some(room_key))
            && aw.peer_id == peer_id
        {
            state.broadcast_awareness(peer_id, bytes);
        }
        return false;
    }

    let Ok(decoded) = decode_frame(bytes, &state.room_id, Some(room_key)) else {
        return false;
    };

    match decoded {
        DecodedFrame::SyncStep1(payload) => {
            if let Ok(step2) = doc.handle_sync_step1(&payload)
                && let Ok(frame) = encode_data_frame(
                    FRAME_SYNC_UPDATE,
                    &state.room_id,
                    &step2,
                    Some(room_key),
                    nonces,
                )
            {
                state.send_unicast_reliable(peer_id, frame);
            }
            false
        }
        DecodedFrame::SyncUpdate(payload) => {
            if !role.can_edit() {
                return false;
            }
            if doc.apply_sync_update(&payload).is_ok() {
                state.broadcast_reliable(Some(peer_id), bytes);
                true
            } else {
                false
            }
        }
        DecodedFrame::Awareness(_) | DecodedFrame::Control(_) => false,
    }
}

fn handle_relay_command(state: &mut RoomState, cmd: RoomCommand) {
    match cmd {
        RoomCommand::JoinPeer {
            role,
            display_name,
            writer,
            reply,
        } => {
            let _ = reply.send(state.join_peer(role, &display_name, writer));
        }
        RoomCommand::LeavePeer { peer_id } => state.leave_peer(&peer_id),
        RoomCommand::Snapshot { reply } => {
            let _ = reply.send(state.snapshot());
        }
        RoomCommand::InboundFrame { peer_id, bytes } => {
            handle_relay_inbound_frame(state, &peer_id, &bytes);
        }
        RoomCommand::CloseRoom { .. } | RoomCommand::ExternalSourceUpdate { .. } => {}
    }
}

/// Relay zero-knowledge: aplica a política sobre a tag (interna, se roteado) e encaminha.
///
/// `SyncStep1` direto vira envelope roteado com a ORIGEM, para que a resposta (`SyncStep2`)
/// volte em unicast via `FRAME_ROUTED` em vez de ser difundida a todos.
fn handle_relay_inbound_frame(state: &mut RoomState, peer_id: &str, bytes: &[u8]) {
    let Some((target, inner)) = split_routed(bytes) else {
        return;
    };
    let Some((raw_tag, role)) = check_peer_frame_policy(state, peer_id, inner) else {
        return;
    };
    state.last_activity = Instant::now();

    if let Some(target) = target {
        if target == peer_id || !state.peers.contains_key(&target) {
            return;
        }
        if let Ok(frame) = encode_routed_frame(peer_id, inner) {
            state.send_unicast_reliable(&target, frame);
        }
        return;
    }

    match raw_tag {
        // Zero-knowledge: não decifra, mas a origem do envelope é o remetente autenticado.
        FRAME_AWARENESS => state.broadcast_awareness(peer_id, bytes),
        FRAME_SYNC_STEP1 => {
            let Ok(envelope) = encode_routed_frame(peer_id, bytes) else {
                return;
            };
            // Encaminha o pedido ao Host se conectado; senão aos demais (quem puder responde).
            if let Some(host_id) = state
                .peers
                .iter()
                .find(|(id, p)| p.info.role == PeerRole::Host && id.as_str() != peer_id)
                .map(|(id, _)| id.clone())
            {
                state.send_unicast_reliable(&host_id, envelope);
            } else {
                state.broadcast_reliable(Some(peer_id), &envelope);
            }
        }
        FRAME_SYNC_UPDATE if role.can_edit() => state.broadcast_reliable(Some(peer_id), bytes),
        _ => {}
    }
}

/// Separa um envelope `FRAME_ROUTED` em `(Some(peer_id), interno)`; frames diretos passam
/// como `(None, bytes)`. Envelopes malformados devolvem `None` (descartar).
fn split_routed(bytes: &[u8]) -> Option<(Option<String>, &[u8])> {
    if bytes.first() == Some(&FRAME_ROUTED) {
        let (peer_id, inner) = decode_routed_frame(bytes).ok()?;
        Some((Some(peer_id), inner))
    } else {
        Some((None, bytes))
    }
}

/// Validates frame size, split-tag Viewer role enforcement, and per-peer rate limits.
fn check_peer_frame_policy(
    state: &mut RoomState,
    peer_id: &str,
    bytes: &[u8],
) -> Option<(u8, PeerRole)> {
    let header = *bytes.first()?;
    let raw_tag = header & !FRAME_ENCRYPTED_FLAG;
    let max_bytes = max_bytes_for_tag(raw_tag).ok()?;
    if bytes.len() > max_bytes {
        return None;
    }

    let peer = state.peers.get_mut(peer_id)?;
    let role = peer.info.role;

    // Split-tag Viewer enforcement: drop FRAME_SYNC_UPDATE (0x03 / 0x83) from Viewers.
    if raw_tag == FRAME_SYNC_UPDATE && !role.can_edit() {
        return None;
    }

    let allowed = match raw_tag {
        FRAME_AWARENESS => peer.awareness_limiter.allow(),
        FRAME_SYNC_STEP1 | FRAME_SYNC_UPDATE => peer.sync_limiter.allow(),
        _ => false,
    };
    allowed.then_some((raw_tag, role))
}

async fn flush_host_to_disk(doc: &CollabDoc, persistence: &HostPersistence) {
    let dbml_text = doc.dbml_text();
    let hash = compute_hash(&dbml_text);
    // Record hash BEFORE atomic_write so watcher.rs never misclassifies our own rename.
    persistence.recent_hashes.record(hash);
    let _ = atomic_write(&persistence.dbml_path, &dbml_text).await;

    let layout = doc.export_layout();
    if let Ok(json) = layout.to_json_pretty() {
        let _ = atomic_write(&persistence.layout_path, &json).await;
    }
}

async fn sleep_until_opt(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}
