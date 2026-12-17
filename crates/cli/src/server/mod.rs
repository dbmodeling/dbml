//! Servidor HTTP/WebSocket local: roteador, saúde, assets estáticos e avisos de exposição.
//! A autenticação fica em [`auth`], o WebSocket em [`ws`] e o painel ACP em [`acp_ws`].

mod acp_ws;
mod auth;
mod ws;

pub use auth::{allowed_hosts, allowed_hosts_with_extra, request_allowed};

use crate::assets::{demo_static_handler, static_handler};
use crate::constants::{
    CONTENT_TYPE_JSON, HEALTH_BODY_OK, HEALTH_ROUTE, ROUTE_API_CONNECTION,
    ROUTE_API_CONNECTION_GROUP, ROUTE_API_CONNECTION_GROUPS, ROUTE_API_CONNECTION_RESTORE,
    ROUTE_API_CONNECTIONS, ROUTE_API_INTROSPECT, ROUTE_API_INTROSPECT_TEST,
    ROUTE_API_ROOM_DIRECT_ACCEPT, ROUTE_API_ROOM_DIRECT_INVITE, ROUTE_API_ROOM_DIRECT_START,
    ROUTE_API_ROOM_START, ROUTE_API_ROOM_STATUS, ROUTE_API_ROOM_STOP, ROUTE_WS_CLASSIC,
    ROUTE_WS_ROOM,
};
use crate::state::AppState;
use axum::{
    Router,
    extract::DefaultBodyLimit,
    http::{StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, patch, post},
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

/// Returns `true` only when the server is strictly local: bound to a loopback IP, with no extra
/// `DBML_ALLOWED_HOSTS` entries, and not running in `--public-demo` mode.
#[must_use]
pub fn connections_api_allowed(
    bind_ip: std::net::IpAddr,
    extra_allowed_hosts: &[String],
    public_demo: bool,
) -> bool {
    let has_extra = extra_allowed_hosts.iter().any(|s| !s.trim().is_empty());
    bind_ip.is_loopback() && !has_extra && !public_demo
}

fn host_entry_is_loopback(entry: &str) -> bool {
    let lower = entry.trim().to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix('[') {
        let Some(end) = rest.find(']') else {
            return false;
        };
        return rest[..end]
            .parse::<std::net::Ipv6Addr>()
            .is_ok_and(|ip| ip.is_loopback());
    }
    let host = lower.split(':').next().unwrap_or("");
    if host == "localhost" {
        return true;
    }
    host.parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback())
}

fn allowed_hosts_are_loopback_only(allowed: &[String]) -> bool {
    !allowed.is_empty() && allowed.iter().all(|h| host_entry_is_loopback(h))
}

fn build_router(state: AppState, allowed: Vec<String>, use_connect_info: bool) -> Router {
    let mount_connections = state.connections.api_enabled()
        && !state.public_demo
        && allowed_hosts_are_loopback_only(&allowed);
    let state = state.with_connections_api_enabled(mount_connections);

    let mut protected = Router::new()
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
            ROUTE_API_INTROSPECT,
            post(crate::introspect_api::handler).layer(DefaultBodyLimit::max(MAX_API_BODY_BYTES)),
        )
        .route(
            ROUTE_API_INTROSPECT_TEST,
            post(crate::introspect_api::test_handler)
                .layer(DefaultBodyLimit::max(MAX_API_BODY_BYTES)),
        );

    if mount_connections {
        protected = protected
            .route(
                ROUTE_API_CONNECTIONS,
                get(crate::connections::http::list_connections)
                    .post(crate::connections::http::create_connection)
                    .layer(DefaultBodyLimit::max(MAX_API_BODY_BYTES)),
            )
            .route(
                ROUTE_API_CONNECTION,
                patch(crate::connections::http::update_connection)
                    .delete(crate::connections::http::delete_connection)
                    .layer(DefaultBodyLimit::max(MAX_API_BODY_BYTES)),
            )
            .route(
                ROUTE_API_CONNECTION_RESTORE,
                post(crate::connections::http::restore_connection)
                    .layer(DefaultBodyLimit::max(MAX_API_BODY_BYTES)),
            )
            .route(
                ROUTE_API_CONNECTION_GROUPS,
                post(crate::connections::http::create_group)
                    .layer(DefaultBodyLimit::max(MAX_API_BODY_BYTES)),
            )
            .route(
                ROUTE_API_CONNECTION_GROUP,
                patch(crate::connections::http::update_group)
                    .delete(crate::connections::http::delete_group)
                    .layer(DefaultBodyLimit::max(MAX_API_BODY_BYTES)),
            );
    }

    let protected = protected.route_layer(middleware::from_fn_with_state(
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

    // `/ws` autentica na primeira mensagem JSON (`auth`) em `ws::handle_socket`, mantendo aqui o
    // `auth::guard` de `Host`/`Origin` contra CSRF.
    let app = Router::new()
        .route(ROUTE_WS_CLASSIC, get(ws::ws_handler))
        .merge(protected)
        .merge(room_ws_router);
    let app = if state.public_demo {
        app.fallback(demo_static_handler)
    } else {
        app.fallback(static_handler)
    };
    let app = app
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
