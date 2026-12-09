//! Live Collaborative Room hub, single-owner Tokio actors, WebSocket handler, and Stateless Relay.

pub mod actor;
pub mod http;
pub mod ws;

#[cfg(test)]
mod hardening_tests;
#[cfg(test)]
mod routing_tests;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::http::HeaderMap;
use collab::constants::{MAX_ROOM_PEERS, RECENT_FLUSH_HASH_CAP};
use collab::{
    CollabDoc, InviteLink, NonceGenerator, PeerInfo, PeerRole, RoomKey, SidecarLayoutSnapshot,
    constant_time_eq, generate_random_token, generate_room_id, sha256_hex,
};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot};

/// Outbound frame queued for a single peer's bounded writer task.
#[derive(Debug, Clone)]
pub enum OutboundFrame {
    /// Raw binary WebSocket frame (already encrypted if E2EE is active).
    Binary(Vec<u8>),
    /// Instructs the writer task to send a WebSocket Close frame and terminate.
    Close { code: u16, reason: &'static str },
}

/// Token hashes stored for authenticating `ClientHello` in constant time.
/// Plaintext tokens are never logged or retained in relay mode.
#[derive(Debug, Clone)]
pub struct RoomTokenHashes {
    pub host_hash: String,
    pub editor_hash: String,
    pub viewer_hash: String,
}

impl RoomTokenHashes {
    /// Creates hashed credentials from plaintext host, editor, and viewer tokens.
    #[must_use]
    pub fn from_plaintext(host: &str, editor: &str, viewer: &str) -> Self {
        Self {
            host_hash: sha256_hex(host),
            editor_hash: sha256_hex(editor),
            viewer_hash: sha256_hex(viewer),
        }
    }

    /// Resolves a presented plaintext bearer token to its [`PeerRole`] in constant time.
    #[must_use]
    pub fn authenticate(&self, token: &str) -> Option<PeerRole> {
        let presented = sha256_hex(token);
        if constant_time_eq(presented.as_bytes(), self.host_hash.as_bytes()) {
            Some(PeerRole::Host)
        } else if constant_time_eq(presented.as_bytes(), self.editor_hash.as_bytes()) {
            Some(PeerRole::Editor)
        } else if constant_time_eq(presented.as_bytes(), self.viewer_hash.as_bytes()) {
            Some(PeerRole::Viewer)
        } else {
            None
        }
    }
}

/// Persistence target for a Host room (absent in stateless Relay rooms).
#[derive(Debug, Clone)]
pub struct HostPersistence {
    pub dbml_path: PathBuf,
    pub layout_path: PathBuf,
    pub recent_hashes: Arc<RecentFlushRing>,
}

/// Bounded ring buffer of recently flushed `.dbml` content hashes (capacity 8)
/// so `watcher.rs` suppresses the Host's own atomic writes without dropping concurrent edits.
#[derive(Debug, Default)]
pub struct RecentFlushRing {
    hashes: Mutex<VecDeque<u64>>,
}

impl RecentFlushRing {
    /// Records `hash` **before** calling `atomic_write` to avoid any race with `notify`.
    pub fn record(&self, hash: u64) {
        let mut guard = self
            .hashes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.len() >= RECENT_FLUSH_HASH_CAP {
            guard.pop_front();
        }
        guard.push_back(hash);
    }

    /// Returns `true` if `hash` matches a recent Host self-write.
    #[must_use]
    pub fn contains(&self, hash: u64) -> bool {
        let guard = self
            .hashes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.contains(&hash)
    }
}

/// Result returned by a Room Actor after registering a newly authenticated peer.
#[derive(Debug, Clone)]
pub struct JoinReply {
    pub peer_info: PeerInfo,
    pub existing_peers: Vec<PeerInfo>,
    pub host_connected: bool,
}

/// Commands delivered to a single-owner Room Actor over its `mpsc` mailbox.
pub enum RoomCommand {
    /// Registers a newly authenticated peer.
    JoinPeer {
        role: PeerRole,
        display_name: String,
        writer: mpsc::Sender<OutboundFrame>,
        reply: oneshot::Sender<Result<JoinReply, u16>>,
    },
    /// Removes a disconnected peer from the room.
    LeavePeer { peer_id: String },
    /// Processes a raw binary wire frame sent by `peer_id`.
    InboundFrame { peer_id: String, bytes: Vec<u8> },
    /// Merges an external disk edit (from `watcher.rs` or local ACP) into the Host's `CollabDoc`.
    ExternalSourceUpdate { source: String },
    /// Queries current peer count and last-activity timestamp (used by Relay GC & `/api/room/status`).
    Snapshot {
        reply: oneshot::Sender<RoomActivitySnapshot>,
    },
    /// Intentionally closes the room, broadcasting `ControlMessage::RoomClosed` to all peers.
    CloseRoom { reason: String },
}

/// Lightweight activity snapshot returned by a Room Actor.
#[derive(Debug, Clone)]
pub struct RoomActivitySnapshot {
    pub peer_count: usize,
    pub host_connected: bool,
    pub last_activity: Instant,
    pub empty_since: Option<Instant>,
    pub peers: Vec<PeerInfo>,
}

/// Handle to a running Room Actor stored inside [`RoomHub`].
#[derive(Clone)]
pub struct RoomHandle {
    pub room_id: String,
    pub tokens: Arc<RoomTokenHashes>,
    pub tx: mpsc::Sender<RoomCommand>,
    pub is_relay: bool,
    pub recent_hashes: Option<Arc<RecentFlushRing>>,
    /// Arquivo `.dbml` que o actor Host grava (fixado ao iniciar a sala); `None` no relay.
    pub dbml_path: Option<PathBuf>,
}

/// Active Host room metadata returned to the local Host UI (`/api/room/start`, `/api/room/status`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostRoomInfo {
    pub room_id: String,
    pub editor_url: String,
    pub viewer_url: String,
    pub host_token: String,
    pub key: String,
    pub relay: Option<String>,
}

/// Shared registry of active rooms and per-IP WebSocket connection counts.
#[derive(Clone)]
pub struct RoomHub {
    rooms: Arc<Mutex<HashMap<String, RoomHandle>>>,
    ip_counts: Arc<Mutex<HashMap<IpAddr, usize>>>,
    active_host_room: Arc<Mutex<Option<HostRoomInfo>>>,
    max_rooms: usize,
    relay_secret: Option<Arc<str>>,
    trust_proxy: bool,
}

impl Default for RoomHub {
    fn default() -> Self {
        Self::new(crate::constants::DEFAULT_RELAY_MAX_ROOMS, None)
    }
}

impl RoomHub {
    /// Creates a new [`RoomHub`] with a maximum concurrent room cap and optional relay secret.
    #[must_use]
    pub fn new(max_rooms: usize, relay_secret: Option<String>) -> Self {
        Self {
            rooms: Arc::new(Mutex::new(HashMap::new())),
            ip_counts: Arc::new(Mutex::new(HashMap::new())),
            active_host_room: Arc::new(Mutex::new(None)),
            max_rooms: max_rooms.max(1),
            relay_secret: relay_secret.map(Arc::from),
            trust_proxy: false,
        }
    }

    /// Liga a confiança no `X-Forwarded-For` (relay atrás de proxy reverso; padrão desligado).
    #[must_use]
    pub const fn with_trust_proxy(mut self, trust_proxy: bool) -> Self {
        self.trust_proxy = trust_proxy;
        self
    }

    /// Resolve o IP do cliente: o último de `X-Forwarded-For` com `--trust-proxy`, senão o par TCP.
    #[must_use]
    pub fn resolve_client_ip(&self, headers: &HeaderMap, peer: IpAddr) -> IpAddr {
        if self.trust_proxy {
            forwarded_client_ip(headers).unwrap_or(peer)
        } else {
            peer
        }
    }

    /// Returns the optional Bearer secret protecting `POST /api/relay/rooms`.
    #[must_use]
    pub fn relay_secret(&self) -> Option<&str> {
        self.relay_secret.as_deref()
    }

    /// Looks up an active room handle by `room_id`.
    #[must_use]
    pub fn get_room(&self, room_id: &str) -> Option<RoomHandle> {
        let guard = self
            .rooms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.get(room_id).cloned()
    }

    /// Returns the currently active local Host room metadata, if any.
    #[must_use]
    pub fn active_host_info(&self) -> Option<HostRoomInfo> {
        let guard = self
            .active_host_room
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.clone()
    }

    /// Returns the active Host room's `RoomHandle`, if hosting locally.
    #[must_use]
    pub fn active_host_handle(&self) -> Option<RoomHandle> {
        let room_id = self.active_host_info()?.room_id;
        self.get_room(&room_id)
    }

    /// Starts a new local Host room seeded from `initial_dbml` and `initial_layout`.
    ///
    /// # Errors
    ///
    /// Returns an error if cryptographic entropy fails or room capacity is reached.
    pub fn start_host_room(
        &self,
        base_url: &str,
        initial_dbml: &str,
        initial_layout: &SidecarLayoutSnapshot,
        dbml_path: PathBuf,
        layout_path: PathBuf,
        relay: Option<String>,
    ) -> anyhow::Result<HostRoomInfo> {
        // Stop any existing host room first.
        if let Some(prev) = self.active_host_info() {
            self.stop_room(&prev.room_id, "Host started a new room");
        }

        let room_id = generate_room_id()?;
        let host_token = generate_random_token()?;
        let editor_token = generate_random_token()?;
        let viewer_token = generate_random_token()?;
        let room_key = RoomKey::generate()?;
        let key_b64 = room_key.to_base64url();

        let doc = CollabDoc::from_initial(initial_dbml, initial_layout)?;
        let nonces = NonceGenerator::new()?;
        let recent_hashes = Arc::new(RecentFlushRing::default());
        let persistence = HostPersistence {
            dbml_path,
            layout_path,
            recent_hashes: Arc::clone(&recent_hashes),
        };

        let tokens = Arc::new(RoomTokenHashes::from_plaintext(
            &host_token,
            &editor_token,
            &viewer_token,
        ));
        let (tx, rx) = mpsc::channel(MAX_ROOM_PEERS * 8);

        let handle = RoomHandle {
            room_id: room_id.clone(),
            tokens,
            tx,
            is_relay: false,
            recent_hashes: Some(recent_hashes),
            dbml_path: Some(persistence.dbml_path.clone()),
        };

        self.insert_room(handle)?;
        tokio::spawn(actor::run_host_room_actor(
            room_id.clone(),
            doc,
            room_key,
            nonces,
            persistence,
            rx,
        ));

        let editor_url = InviteLink {
            base_url: base_url.to_string(),
            room_id: room_id.clone(),
            token: editor_token,
            key: Some(key_b64.clone()),
            relay: relay.clone(),
        }
        .to_url();

        let viewer_url = InviteLink {
            base_url: base_url.to_string(),
            room_id: room_id.clone(),
            token: viewer_token,
            key: Some(key_b64.clone()),
            relay: relay.clone(),
        }
        .to_url();

        let info = HostRoomInfo {
            room_id,
            editor_url,
            viewer_url,
            host_token,
            key: key_b64,
            relay,
        };
        *self
            .active_host_room
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(info.clone());
        Ok(info)
    }

    /// Registers a stateless zero-knowledge Relay room (`POST /api/relay/rooms`).
    ///
    /// # Errors
    ///
    /// Returns an error if the relay has reached `max_rooms` or the `room_id` already exists.
    pub fn register_relay_room(
        &self,
        room_id: String,
        tokens: RoomTokenHashes,
    ) -> Result<(), &'static str> {
        let mut guard = self
            .rooms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.len() >= self.max_rooms {
            return Err("relay room capacity reached");
        }
        if guard.contains_key(&room_id) {
            return Err("room already exists");
        }
        let (tx, rx) = mpsc::channel(MAX_ROOM_PEERS * 8);
        let handle = RoomHandle {
            room_id: room_id.clone(),
            tokens: Arc::new(tokens),
            tx,
            is_relay: true,
            recent_hashes: None,
            dbml_path: None,
        };
        guard.insert(room_id.clone(), handle);
        drop(guard);
        tokio::spawn(actor::run_relay_room_actor(room_id, rx));
        Ok(())
    }

    /// Stops and removes `room_id`, sending `ControlMessage::RoomClosed` to connected peers.
    pub fn stop_room(&self, room_id: &str, reason: &str) -> bool {
        let removed = {
            let mut guard = self
                .rooms
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.remove(room_id)
        };
        let mut active = self
            .active_host_room
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if active.as_ref().is_some_and(|info| info.room_id == room_id) {
            *active = None;
        }
        drop(active);

        if let Some(handle) = removed {
            deliver_close_room(handle.tx, reason.to_string());
            true
        } else {
            false
        }
    }

    /// Acquires a per-IP WebSocket slot, returning `None` if `MAX_WS_PER_IP` is exceeded.
    #[must_use]
    pub fn acquire_ip_slot(&self, ip: IpAddr) -> Option<IpSlotGuard> {
        let mut guard = self
            .ip_counts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let count = guard.entry(ip).or_insert(0);
        if *count >= collab::constants::MAX_WS_PER_IP {
            return None;
        }
        *count += 1;
        Some(IpSlotGuard {
            ip,
            ip_counts: Arc::clone(&self.ip_counts),
        })
    }

    /// Runs one GC pass evicting empty or idle relay rooms past their configured thresholds.
    pub async fn sweep_idle_relay_rooms(&self, empty_grace_ms: u64, max_idle_ms: u64) -> usize {
        let candidates: Vec<(String, mpsc::Sender<RoomCommand>)> = {
            let guard = self
                .rooms
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard
                .values()
                .filter(|h| h.is_relay)
                .map(|h| (h.room_id.clone(), h.tx.clone()))
                .collect()
        };

        let now = Instant::now();
        let mut evicted = 0;
        for (room_id, tx) in candidates {
            let (reply_tx, reply_rx) = oneshot::channel();
            if tx
                .send(RoomCommand::Snapshot { reply: reply_tx })
                .await
                .is_err()
            {
                if self.stop_room(&room_id, "Room actor terminated") {
                    evicted += 1;
                }
                continue;
            }
            if let Ok(snap) = reply_rx.await {
                let empty_expired = snap.empty_since.is_some_and(|since| {
                    now.duration_since(since).as_millis() >= u128::from(empty_grace_ms)
                });
                let idle_expired =
                    now.duration_since(snap.last_activity).as_millis() >= u128::from(max_idle_ms);
                if (empty_expired || idle_expired)
                    && self.stop_room(&room_id, "Room expired due to inactivity")
                {
                    evicted += 1;
                }
            }
        }
        evicted
    }

    /// Returns the current number of active rooms tracked by the hub.
    #[must_use]
    pub fn room_count(&self) -> usize {
        self.rooms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    fn insert_room(&self, handle: RoomHandle) -> anyhow::Result<()> {
        let mut guard = self
            .rooms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        anyhow::ensure!(guard.len() < self.max_rooms, "room capacity reached");
        guard.insert(handle.room_id.clone(), handle);
        Ok(())
    }
}

/// Entrega `CloseRoom` ao actor sem perder o comando quando o mailbox está cheio: tenta o envio
/// imediato e, se a fila estiver cheia, espera vaga numa task (até `ROOM_CLOSE_SEND_TIMEOUT_MS`).
fn deliver_close_room(tx: mpsc::Sender<RoomCommand>, reason: String) {
    let command = RoomCommand::CloseRoom { reason };
    let command = match tx.try_send(command) {
        Ok(()) | Err(mpsc::error::TrySendError::Closed(_)) => return,
        Err(mpsc::error::TrySendError::Full(command)) => command,
    };
    if tokio::runtime::Handle::try_current().is_ok() {
        tokio::spawn(async move {
            let _ = tx
                .send_timeout(
                    command,
                    Duration::from_millis(crate::constants::ROOM_CLOSE_SEND_TIMEOUT_MS),
                )
                .await;
        });
    }
}

/// Se dois caminhos apontam para o mesmo arquivo: compara as formas canônicas dos dois lados
/// (caminho que não resolve, ex.: arquivo apagado, é comparado como veio).
pub async fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    let (canon_a, canon_b) = tokio::join!(tokio::fs::canonicalize(a), tokio::fs::canonicalize(b));
    canon_a.unwrap_or_else(|_| a.to_path_buf()) == canon_b.unwrap_or_else(|_| b.to_path_buf())
}

impl RoomHandle {
    /// Se a sala está presa ao arquivo `path` (comparação canônica; relay não tem arquivo).
    pub async fn is_bound_to(&self, path: &Path) -> bool {
        match &self.dbml_path {
            Some(room_path) => same_file(room_path, path).await,
            None => false,
        }
    }
}

/// Último IP do `X-Forwarded-For`: o acrescentado pelo proxy confiável imediato. As entradas
/// anteriores são controladas pelo cliente (falsificáveis) e por isso nunca são usadas.
#[must_use]
pub fn forwarded_client_ip(headers: &HeaderMap) -> Option<IpAddr> {
    headers
        .get(crate::constants::HEADER_X_FORWARDED_FOR)?
        .to_str()
        .ok()?
        .rsplit(',')
        .next()?
        .trim()
        .parse()
        .ok()
}

/// RAII guard decrementing the per-IP WebSocket counter on drop.
pub struct IpSlotGuard {
    ip: IpAddr,
    ip_counts: Arc<Mutex<HashMap<IpAddr, usize>>>,
}

impl Drop for IpSlotGuard {
    fn drop(&mut self) {
        let mut guard = self
            .ip_counts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(count) = guard.get_mut(&self.ip) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                guard.remove(&self.ip);
            }
        }
    }
}
