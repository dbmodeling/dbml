//! Servidor WebSocket local do edge: só loopback, porta efêmera e token efêmero obrigatório.
//!
//! **Autenticação do edge:** o token vai no parâmetro de query `edge_token` do upgrade (o
//! `WsCollabTransport` da extensão só recebe uma URL, então header ou primeiro frame exigiriam mudar
//! o protocolo de sala; o primeiro frame, aliás, já é o `ClientHello` da sala). A comparação é em
//! tempo constante sobre o SHA-256 dos dois lados (mesmo tamanho sempre). Token ausente ou errado
//! recusa o upgrade com `401` antes de qualquer sessão existir.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use collab::constants::MAX_ROUTED_FRAME_BYTES;
use collab::{constant_time_eq, sha256_hex};
use collab_rtc::DirectGuestConnector;
use tokio::net::TcpListener;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot, watch};

use super::control::EdgeEvents;
use super::guest::{GuestSetup, SessionCmd};
use super::host::HostSetup;
use super::io::LocalWs;
use super::{direct_guest, guest, host};
use crate::constants::{
    RTC_EDGE_BIND_IP, RTC_EDGE_CLOSE_PROTOCOL, RTC_EDGE_REASON_BUSY, RTC_EDGE_REASON_TOO_MANY,
    RTC_EDGE_REASON_USED, RTC_EDGE_TOKEN_QUERY_PARAM,
};
use crate::room::{RoomHandle, RoomHub, ws};

/// Capacidade da caixa de comandos de controle entregues à sessão ativa.
const SESSION_CMD_QUEUE: usize = 8;

/// Sessão única de um papel proxy (convidado ou Host-ponte) e canal de comandos dela.
pub struct ProxyCtl {
    lock: Arc<Semaphore>,
    cmd: Mutex<Option<mpsc::Sender<SessionCmd>>>,
}

impl ProxyCtl {
    /// Cria o controle sem sessão ativa.
    #[must_use]
    pub fn new() -> Self {
        Self {
            lock: Arc::new(Semaphore::new(1)),
            cmd: Mutex::new(None),
        }
    }

    /// Entrega `cmd` à sessão ativa (ignora se não houver).
    pub async fn send(&self, cmd: SessionCmd) {
        let tx = self
            .cmd
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(tx) = tx {
            let _ = tx.send(cmd).await;
        }
    }

    fn begin(&self) -> Option<(OwnedSemaphorePermit, mpsc::Receiver<SessionCmd>)> {
        let permit = Arc::clone(&self.lock).try_acquire_owned().ok()?;
        let (tx, rx) = mpsc::channel(SESSION_CMD_QUEUE);
        *self
            .cmd
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(tx);
        Some((permit, rx))
    }

    fn end(&self) {
        *self
            .cmd
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}

impl Default for ProxyCtl {
    fn default() -> Self {
        Self::new()
    }
}

/// O que cada modo faz com o WS local aceito.
pub enum Backend {
    /// Proxy convidado.
    Guest(Arc<GuestSetup>, Arc<ProxyCtl>),
    /// Proxy Host.
    Host(Arc<HostSetup>, Arc<ProxyCtl>),
    /// Hub local da sala direta (a extensão entra como peer Host).
    DirectHost {
        /// Sala registrada no hub local.
        room: RoomHandle,
        /// Hub (limite de conexões por IP).
        hub: RoomHub,
    },
    /// Pipe único para o `DataChannel` da sala direta.
    DirectGuest(Mutex<Option<oneshot::Receiver<DirectGuestConnector>>>),
}

/// Estado compartilhado pelas conexões locais.
pub struct Shared {
    token_hash: String,
    backend: Backend,
    events: EdgeEvents,
    shutdown: watch::Receiver<bool>,
    alive: mpsc::Sender<()>,
}

impl Shared {
    /// Monta o estado; `alive` é segurado por cada sessão para o encerramento saber esperar.
    #[must_use]
    pub fn new(
        token: &str,
        backend: Backend,
        events: EdgeEvents,
        shutdown: watch::Receiver<bool>,
        alive: mpsc::Sender<()>,
    ) -> Self {
        Self {
            token_hash: sha256_hex(token),
            backend,
            events,
            shutdown,
            alive,
        }
    }

    fn token_matches(&self, presented: &str) -> bool {
        constant_time_eq(sha256_hex(presented).as_bytes(), self.token_hash.as_bytes())
    }
}

/// Abre o listener em loopback (porta efêmera) e devolve a porta real.
///
/// # Errors
///
/// Falha de bind.
pub async fn bind() -> anyhow::Result<(TcpListener, u16)> {
    let listener = TcpListener::bind(SocketAddr::new(RTC_EDGE_BIND_IP, 0)).await?;
    let port = listener.local_addr()?.port();
    Ok((listener, port))
}

/// Roteador: qualquer caminho aceita o upgrade (a extensão monta a URL como a do relay).
pub fn router(shared: Arc<Shared>) -> Router {
    Router::new().fallback(ws_entry).with_state(shared)
}

async fn ws_entry(
    State(shared): State<Arc<Shared>>,
    Query(params): Query<HashMap<String, String>>,
    upgrade: WebSocketUpgrade,
) -> Response {
    let authorized = params
        .get(RTC_EDGE_TOKEN_QUERY_PARAM)
        .is_some_and(|presented| shared.token_matches(presented));
    if !authorized {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    upgrade
        .max_message_size(MAX_ROUTED_FRAME_BYTES)
        .max_frame_size(MAX_ROUTED_FRAME_BYTES)
        .on_upgrade(move |socket| serve(shared, socket))
}

async fn serve(shared: Arc<Shared>, socket: axum::extract::ws::WebSocket) {
    let _alive = shared.alive.clone();
    let local = LocalWs::new(socket);
    let events = &shared.events;
    let shutdown = shared.shutdown.clone();
    match &shared.backend {
        Backend::Guest(setup, ctl) => {
            let Some((_permit, cmds)) = ctl.begin() else {
                local
                    .close(RTC_EDGE_CLOSE_PROTOCOL, RTC_EDGE_REASON_BUSY)
                    .await;
                return;
            };
            guest::run_session(setup, local, cmds, events, shutdown).await;
            ctl.end();
        }
        Backend::Host(setup, ctl) => {
            let Some((_permit, cmds)) = ctl.begin() else {
                local
                    .close(RTC_EDGE_CLOSE_PROTOCOL, RTC_EDGE_REASON_BUSY)
                    .await;
                return;
            };
            host::run_session(setup, local, cmds, events, shutdown).await;
            ctl.end();
        }
        Backend::DirectHost { room, hub } => {
            let Some(ip_guard) = hub.acquire_ip_slot(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST))
            else {
                local
                    .close(RTC_EDGE_CLOSE_PROTOCOL, RTC_EDGE_REASON_TOO_MANY)
                    .await;
                return;
            };
            // `handle_room_socket` consome o socket axum: reabre o `WebSocket` do `LocalWs`.
            ws::handle_room_socket(local.into_inner(), room.clone(), ip_guard).await;
        }
        Backend::DirectGuest(slot) => {
            let pending = slot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            let Some(pending) = pending else {
                local
                    .close(RTC_EDGE_CLOSE_PROTOCOL, RTC_EDGE_REASON_USED)
                    .await;
                return;
            };
            direct_guest::run_session(pending, local, events, shutdown).await;
        }
    }
}
