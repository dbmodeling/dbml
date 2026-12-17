//! HTTP API endpoints for local Host room control (`/api/room/*`) and Stateless Relay (`dbml relay`).

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use collab::constants::{RELAY_EMPTY_ROOM_GRACE_MS, RELAY_MAX_ROOM_IDLE_MS};
use collab::{SidecarLayoutSnapshot, constant_time_eq, sha256_hex};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

use crate::constants::{
    AUTH_BEARER_PREFIX, CONTENT_TYPE_JSON, HEALTH_BODY_OK, HEALTH_ROUTE,
    RELAY_MAX_ROOM_CREATES_PER_IP_PER_MIN, RELAY_ROOM_CLOSE_UNAUTHORIZED_MSG,
    RELAY_ROOM_CLOSED_BY_HOST_REASON, RELAY_ROOM_CREATE_LIMITER_PRUNE_THRESHOLD,
    RELAY_ROOM_CREATE_RATE_LIMITED_MSG, RELAY_ROOM_CREATE_WINDOW_SECS, RELAY_ROOM_NOT_FOUND_MSG,
    ROUTE_API_RELAY_ROOM, ROUTE_API_RELAY_ROOMS, ROUTE_WS_CLASSIC, ROUTE_WS_ROOM,
};
use crate::room::{
    HostRoomInfo, HostRoomOptions, RoomCommand, RoomHub, RoomOrigin, RoomTokenHashes, relay_client,
    ws,
};
use crate::state::AppState;

const MAX_RELAY_REGISTER_BODY: usize = 8 * 1024;
const RELAY_GC_INTERVAL_SECS: u64 = 15;

/// Limitador de janela fixa para criação de salas por IP no relay sem `--secret`.
#[derive(Debug)]
pub struct RoomCreateLimiter {
    max_per_window: u32,
    window: Duration,
    entries: Mutex<HashMap<IpAddr, (Instant, u32)>>,
}

impl RoomCreateLimiter {
    /// Cria um limitador com `max_per_window` criações por `window` e por IP.
    #[must_use]
    pub fn new(max_per_window: u32, window: Duration) -> Self {
        Self {
            max_per_window,
            window,
            entries: Mutex::new(HashMap::new()),
        }
    }

    /// Registra uma tentativa de `ip` em `now`.
    ///
    /// # Errors
    ///
    /// Devolve o tempo restante até a janela do IP reiniciar quando o limite foi excedido.
    pub fn check(&self, ip: IpAddr, now: Instant) -> Result<(), Duration> {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if entries.len() >= RELAY_ROOM_CREATE_LIMITER_PRUNE_THRESHOLD {
            let window = self.window;
            entries.retain(|_, (start, _)| now.duration_since(*start) < window);
        }
        let entry = entries.entry(ip).or_insert((now, 0));
        if now.duration_since(entry.0) >= self.window {
            *entry = (now, 0);
        }
        if entry.1 >= self.max_per_window {
            return Err(self.window.saturating_sub(now.duration_since(entry.0)));
        }
        entry.1 += 1;
        Ok(())
    }
}

impl Default for RoomCreateLimiter {
    fn default() -> Self {
        Self::new(
            RELAY_MAX_ROOM_CREATES_PER_IP_PER_MIN,
            Duration::from_secs(RELAY_ROOM_CREATE_WINDOW_SECS),
        )
    }
}

/// Request payload for `POST /api/room/start` (Host-only).
#[derive(Debug, Default, Deserialize)]
pub struct StartRoomRequest {
    /// Base HTTP(S) origin used to format invite URLs (defaults to request `Host` header).
    pub base_url: Option<String>,
    /// Optional external relay WebSocket URL.
    pub relay: Option<String>,
    /// Opt-in P2P WebRTC `DataChannel` transport (D15: defaults to `false`).
    #[serde(default)]
    pub p2p: bool,
    /// Optional custom STUN server URIs (`Some(vec![])` disables STUN; `None` uses defaults).
    #[serde(default)]
    pub stun_servers: Option<Vec<String>>,
    /// Optional Host display name.
    #[serde(default)]
    pub host_display_name: Option<String>,
    /// Segredo (`Bearer`) do relay externo, quando ele roda com `--secret`.
    #[serde(default)]
    pub relay_secret: Option<String>,
}

/// Response payload for `GET /api/room/status`.
#[derive(Debug, Serialize)]
pub struct RoomStatusResponse {
    pub active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room: Option<HostRoomInfo>,
    pub peer_count: usize,
}

/// Request payload for `POST /api/relay/rooms` on `dbml relay`.
#[derive(Debug, Deserialize)]
pub struct RegisterRelayRoomRequest {
    pub room_id: String,
    pub host_token_hash: String,
    pub editor_token_hash: String,
    pub viewer_token_hash: String,
}

/// Host-only `POST /api/room/start`: starts a live E2EE room for the active document.
pub async fn start_room_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<StartRoomRequest>,
) -> Response {
    let base_url = req.base_url.unwrap_or_else(|| {
        let host = headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("127.0.0.1:3000");
        format!("http://{host}")
    });

    let (dbml, layout_snap, dbml_path, layout_path) = {
        let doc = state.doc.read().await;
        let snap = doc
            .layout
            .as_deref()
            .and_then(|raw| SidecarLayoutSnapshot::from_json_str(raw).ok())
            .unwrap_or_default();
        (
            doc.content.clone(),
            snap,
            doc.file_path.clone(),
            doc.layout_path.clone(),
        )
    };

    let stun_servers = req.stun_servers.unwrap_or_else(|| {
        collab::constants::DEFAULT_STUN_SERVERS
            .iter()
            .map(|s| (*s).to_string())
            .collect()
    });
    let relay_secret = req.relay_secret;
    let options = HostRoomOptions {
        relay: req.relay.filter(|r| !r.trim().is_empty()),
        p2p: req.p2p,
        stun_servers,
        host_display_name: req.host_display_name,
        origin: RoomOrigin::Ui,
    };

    match state.rooms.start_host_room_with_options(
        &base_url,
        &dbml,
        &layout_snap,
        dbml_path,
        layout_path,
        options,
    ) {
        Ok(info) => {
            // #259: com relay externo a sala só existe para o convidado se o relay a registrar.
            match relay_client::register_host_room(&state.rooms, &info, relay_secret).await {
                Ok(()) => (StatusCode::OK, Json(info)).into_response(),
                Err(detail) => (StatusCode::BAD_GATEWAY, detail).into_response(),
            }
        }
        Err(err) => (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response(),
    }
}

/// Host-only `POST /api/room/stop`: stops the active live room and notifies connected peers.
pub async fn stop_room_handler(State(state): State<AppState>) -> Response {
    if let Some(info) = state.rooms.active_host_info() {
        relay_client::close_host_room(&info).await;
        state
            .rooms
            .stop_room(&info.room_id, "Host stopped the room");
    }
    if let Some(direct) = state.rooms.direct_runtime() {
        state
            .rooms
            .stop_room(&direct.room_id, "Host stopped the room");
    }
    StatusCode::NO_CONTENT.into_response()
}

/// Host-only `GET /api/room/status`: returns active room metadata and connected peer count.
pub async fn room_status_handler(State(state): State<AppState>) -> Response {
    let Some(info) = state.rooms.active_host_info() else {
        return Json(RoomStatusResponse {
            active: false,
            room: None,
            peer_count: 0,
        })
        .into_response();
    };
    let peer_count = match state.rooms.get_room(&info.room_id) {
        Some(handle) => {
            let (tx, rx) = oneshot::channel();
            if handle
                .tx
                .send(RoomCommand::Snapshot { reply: tx })
                .await
                .is_ok()
            {
                rx.await.map_or(0, |s| s.peer_count)
            } else {
                0
            }
        }
        None => 0,
    };
    Json(RoomStatusResponse {
        active: true,
        room: Some(info),
        peer_count,
    })
    .into_response()
}

/// Stateless Relay `POST /api/relay/rooms`: registers room token hashes in memory.
pub async fn register_relay_room_handler(
    State(hub): State<RoomHub>,
    Extension(limiter): Extension<Arc<RoomCreateLimiter>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<RegisterRelayRoomRequest>,
) -> Response {
    let client_ip = hub.resolve_client_ip(&headers, addr.ip());
    register_relay_room(&hub, &limiter, client_ip, &headers, req)
}

/// Variante sem `ConnectInfo` (testes / `oneshot`): trata o chamador como loopback.
pub async fn register_relay_room_handler_no_ip(
    State(hub): State<RoomHub>,
    Extension(limiter): Extension<Arc<RoomCreateLimiter>>,
    headers: HeaderMap,
    Json(req): Json<RegisterRelayRoomRequest>,
) -> Response {
    register_relay_room(
        &hub,
        &limiter,
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        &headers,
        req,
    )
}

/// Núcleo do registro: sem `--secret` limita criações por IP (429); com secret exige o Bearer.
pub fn register_relay_room(
    hub: &RoomHub,
    limiter: &RoomCreateLimiter,
    client_ip: IpAddr,
    headers: &HeaderMap,
    req: RegisterRelayRoomRequest,
) -> Response {
    if hub.relay_secret().is_none()
        && let Err(retry_after) = limiter.check(client_ip, Instant::now())
    {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [(
                header::RETRY_AFTER,
                retry_after.as_secs().max(1).to_string(),
            )],
            RELAY_ROOM_CREATE_RATE_LIMITED_MSG,
        )
            .into_response();
    }
    if let Some(secret) = hub.relay_secret() {
        let expected = format!("{AUTH_BEARER_PREFIX}{secret}");
        let presented = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if !constant_time_eq(presented.as_bytes(), expected.as_bytes()) {
            return (StatusCode::UNAUTHORIZED, "Invalid relay secret").into_response();
        }
    }

    if req.room_id.is_empty()
        || req.host_token_hash.len() != 64
        || req.editor_token_hash.len() != 64
        || req.viewer_token_hash.len() != 64
    {
        return (
            StatusCode::BAD_REQUEST,
            "Invalid room_id or SHA-256 token hashes",
        )
            .into_response();
    }

    let tokens = RoomTokenHashes {
        host_hash: req.host_token_hash,
        editor_hash: req.editor_token_hash,
        viewer_hash: req.viewer_token_hash,
    };

    match hub.register_relay_room(req.room_id, tokens) {
        Ok(()) => StatusCode::CREATED.into_response(),
        Err(reason) => (StatusCode::CONFLICT, reason).into_response(),
    }
}

/// Stateless Relay `DELETE /api/relay/rooms/{room_id}`: o Host encerra a sala com o `host_token`.
///
/// `204` fecha a sala (peers recebem `RoomClosed` + close `4410`), `401` token inválido e `404`
/// sala inexistente. O token é comparado em tempo constante contra o hash registrado.
pub async fn close_relay_room_handler(
    State(hub): State<RoomHub>,
    Path(room_id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(room) = hub.get_room(&room_id) else {
        return (StatusCode::NOT_FOUND, RELAY_ROOM_NOT_FOUND_MSG).into_response();
    };
    let presented = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix(AUTH_BEARER_PREFIX))
        .unwrap_or("");
    let presented_hash = sha256_hex(presented);
    if !constant_time_eq(presented_hash.as_bytes(), room.tokens.host_hash.as_bytes()) {
        return (StatusCode::UNAUTHORIZED, RELAY_ROOM_CLOSE_UNAUTHORIZED_MSG).into_response();
    }
    hub.stop_room(&room_id, RELAY_ROOM_CLOSED_BY_HOST_REASON);
    StatusCode::NO_CONTENT.into_response()
}

/// `/ws` clássico não existe no relay: responde `404` limpo em vez do HTML do shell (o shell
/// servido pelo relay só usa `/ws/room/{room_id}`).
async fn relay_classic_ws_not_served() -> Response {
    StatusCode::NOT_FOUND.into_response()
}

/// Builds the Axum router for the standalone stateless E2EE Relay (`dbml relay`).
///
/// Além da API e do WebSocket da sala, serve o shell web embutido (o mesmo do `dbml run`).
pub fn create_relay_router(hub: RoomHub, use_connect_info: bool) -> Router {
    let (ws_route, register_route) = if use_connect_info {
        (get(ws::room_ws_handler), post(register_relay_room_handler))
    } else {
        (
            get(ws::room_ws_handler_no_ip),
            post(register_relay_room_handler_no_ip),
        )
    };
    Router::new()
        .route(HEALTH_ROUTE, get(relay_health_handler))
        .route(
            ROUTE_API_RELAY_ROOMS,
            register_route.layer(DefaultBodyLimit::max(MAX_RELAY_REGISTER_BODY)),
        )
        .route(ROUTE_API_RELAY_ROOM, delete(close_relay_room_handler))
        .route(ROUTE_WS_ROOM, ws_route)
        .route(ROUTE_WS_CLASSIC, get(relay_classic_ws_not_served))
        // Shell web estático embutido: convidados de navegador abrem `http://relay/#room=...`.
        .fallback(crate::assets::static_handler)
        .layer(Extension(Arc::new(RoomCreateLimiter::default())))
        .with_state(hub)
}

async fn relay_health_handler() -> Response {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, CONTENT_TYPE_JSON)],
        HEALTH_BODY_OK,
    )
        .into_response()
}

/// Runs the standalone `dbml relay` server with periodic idle/empty room garbage collection.
///
/// # Errors
///
/// Returns an error if binding the TCP listener or serving Axum fails.
pub async fn run_relay_server(
    host: &str,
    port: u16,
    secret: Option<String>,
    max_rooms: usize,
    trust_proxy: bool,
) -> anyhow::Result<()> {
    let hub = RoomHub::new(max_rooms, secret).with_trust_proxy(trust_proxy);
    let gc_hub = hub.clone();
    let gc_task = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(RELAY_GC_INTERVAL_SECS));
        loop {
            interval.tick().await;
            let _ = gc_hub
                .sweep_idle_relay_rooms(RELAY_EMPTY_ROOM_GRACE_MS, RELAY_MAX_ROOM_IDLE_MS)
                .await;
        }
    });

    let listener = crate::net::bind_with_retry(host, port).await?;
    let addr = listener.local_addr()?;
    println!("DB Modeling Stateless E2EE Relay listening on http://{addr}");
    println!("  Register rooms: POST http://{addr}{ROUTE_API_RELAY_ROOMS}");
    println!("  WebSocket:      ws://{addr}/ws/room/{{room_id}}");

    let app = create_relay_router(hub, true);
    let serve_result = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await;

    gc_task.abort();
    serve_result?;
    Ok(())
}
