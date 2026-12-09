//! Servidor HTTP/WebSocket local: roteador, saúde, assets estáticos e avisos de exposição.
//! A autenticação fica em [`auth`], o WebSocket em [`ws`] e o painel ACP em [`acp_ws`].

mod acp_ws;
mod auth;
mod ws;

pub use auth::{allowed_hosts, allowed_hosts_with_extra, request_allowed};

use crate::assets::static_handler;
use crate::constants::{
    CONTENT_TYPE_JSON, HEALTH_BODY_OK, HEALTH_ROUTE, ROUTE_API_ROOM_DIRECT_ACCEPT,
    ROUTE_API_ROOM_DIRECT_INVITE, ROUTE_API_ROOM_DIRECT_START, ROUTE_API_ROOM_START,
    ROUTE_API_ROOM_STATUS, ROUTE_API_ROOM_STOP, ROUTE_WS_ROOM,
};
use crate::state::AppState;
use axum::{
    Router,
    extract::DefaultBodyLimit,
    http::{StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
};

/// Tamanho máximo de uma mensagem/frame WebSocket (aplicado pelo protocolo, antes da alocação).
pub const MAX_WS_PAYLOAD_BYTES: usize = 16 * 1024 * 1024;

/// Aviso exibido no terminal quando o servidor escuta fora do loopback: qualquer máquina da rede
/// que conheça o token de sessão consegue editar os arquivos do workspace.
#[must_use]
pub fn non_loopback_warning(ip: std::net::IpAddr) -> Option<String> {
    if ip.is_loopback() {
        return None;
    }
    Some(format!(
        "O servidor escuta em {ip}, acessível pela rede. Quem tiver a URL com o token de sessão \
         pode ler e editar os arquivos do workspace. Use apenas em redes confiáveis."
    ))
}

/// Aviso do `--public-demo`: sem token, o acesso é aberto a quem alcançar o servidor.
pub const PUBLIC_DEMO_WARNING: &str = "token de sessão desativado. Qualquer pessoa que alcance \
    este servidor lê e grava o workspace e pode usar a conexão com banco de dados. Use apenas \
    com pasta sem dados reais.";

/// Corpo máximo das rotas `/api/*` (formulários de conexão; o `DefaultBodyLimit` do Axum é
/// aplicado antes de ler o corpo inteiro).
pub const MAX_API_BODY_BYTES: usize = 1024 * 1024;

async fn health_handler() -> Response {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, CONTENT_TYPE_JSON)],
        HEALTH_BODY_OK,
    )
        .into_response()
}

/// Roteador sem `ConnectInfo` (testes com `oneshot`/`axum::serve(listener, app)`): o WebSocket da
/// sala trata todos os clientes como loopback. O servidor real usa [`create_router_with_connect_info`].
pub fn create_router(state: AppState, allowed: Vec<String>) -> Router {
    build_router(state, allowed, false)
}

/// Roteador para servir com `into_make_service_with_connect_info::<SocketAddr>()`: o limite de
/// conexões por IP da sala usa o IP real do cliente.
pub fn create_router_with_connect_info(state: AppState, allowed: Vec<String>) -> Router {
    build_router(state, allowed, true)
}

fn build_router(state: AppState, allowed: Vec<String>, use_connect_info: bool) -> Router {
    let protected = Router::new()
        .route("/ws", get(ws::ws_handler))
        .route(
            ROUTE_API_ROOM_START,
            post(crate::room::http::start_room_handler),
        )
        .route(
            ROUTE_API_ROOM_STOP,
            post(crate::room::http::stop_room_handler),
        )
        .route(
            ROUTE_API_ROOM_DIRECT_START,
            post(crate::room::direct::start_direct_room_handler),
        )
        .route(
            ROUTE_API_ROOM_DIRECT_INVITE,
            post(crate::room::direct::direct_invite_handler),
        )
        .route(
            ROUTE_API_ROOM_DIRECT_ACCEPT,
            post(crate::room::direct::direct_accept_handler),
        )
        .route(
            ROUTE_API_ROOM_STATUS,
            get(crate::room::http::room_status_handler),
        )
        .route(
            "/api/introspect",
            post(crate::introspect_api::handler).layer(DefaultBodyLimit::max(MAX_API_BODY_BYTES)),
        )
        .route(
            "/api/introspect/test",
            post(crate::introspect_api::test_handler)
                .layer(DefaultBodyLimit::max(MAX_API_BODY_BYTES)),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_token,
        ));

    // Room WebSocket authenticates via first-message `ClientHello` bearer token (not CLI session token).
    let room_ws_route = if use_connect_info {
        get(crate::room::ws::room_ws_handler)
    } else {
        get(crate::room::ws::room_ws_handler_no_ip)
    };
    let room_ws_router = Router::new()
        .route(ROUTE_WS_ROOM, room_ws_route)
        .with_state(state.rooms.clone());

    let app = Router::new()
        .merge(protected)
        .merge(room_ws_router)
        .fallback(static_handler)
        .layer(middleware::from_fn_with_state(
            std::sync::Arc::new(allowed),
            auth::guard,
        ))
        .with_state(state);
    Router::new()
        .route(HEALTH_ROUTE, get(health_handler))
        .merge(app)
}

/// Máximo padrão de conexões WebSocket simultâneas (configurável); além disso o upgrade é recusado com `503`.
pub const MAX_WS_CONNECTIONS: usize = 256;
