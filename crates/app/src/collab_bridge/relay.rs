//! HTTP do relay sem estado: registro da sala (`POST /api/relay/rooms`, só hashes dos tokens) e
//! encerramento pelo Host (`DELETE /api/relay/rooms/{room_id}` com `Bearer <host_token>`).
//! Chamadas bloqueantes (`ureq`): rodar em `spawn_blocking`.

use std::time::Duration;

use serde::Serialize;
use ureq::Agent;
use ureq::tls::TlsConfig;

use crate::constants::{
    COLLAB_API_RELAY_ROOMS, COLLAB_HTTP_AUTHORIZATION, COLLAB_HTTP_BEARER_PREFIX,
    COLLAB_HTTP_CONTENT_TYPE, COLLAB_HTTP_JSON, COLLAB_HTTP_STATUS_CREATED,
    COLLAB_RELAY_HTTP_TIMEOUT_MS, COLLAB_SCHEME_HTTP, COLLAB_SCHEME_HTTPS, COLLAB_SCHEME_WS,
    COLLAB_SCHEME_WSS, COLLAB_WS_ROOM_SUFFIX,
};

/// Corpo do `POST /api/relay/rooms` (o relay nunca vê os tokens em claro).
#[derive(Debug, Clone, Serialize)]
pub(crate) struct RelayRegistration {
    pub room_id: String,
    pub host_token_hash: String,
    pub editor_token_hash: String,
    pub viewer_token_hash: String,
}

/// O que o Host precisa para encerrar a sala no relay.
#[derive(Debug, Clone)]
pub(crate) struct RelayAdmin {
    pub http_origin: String,
    pub room_id: String,
    pub host_token: String,
}

/// Origem HTTP(S) de uma URL de relay (`wss://r/ws/room` → `https://r`); espelha
/// `relayHttpOrigin` do TS.
pub(crate) fn relay_http_origin(relay: &str) -> String {
    let mut base = relay.trim().trim_end_matches('/').to_string();
    let lower = base.to_ascii_lowercase();
    if lower.starts_with(COLLAB_SCHEME_WSS) {
        base = format!("{COLLAB_SCHEME_HTTPS}{}", &base[COLLAB_SCHEME_WSS.len()..]);
    } else if lower.starts_with(COLLAB_SCHEME_WS) {
        base = format!("{COLLAB_SCHEME_HTTP}{}", &base[COLLAB_SCHEME_WS.len()..]);
    }
    if let Some(stripped) = base.strip_suffix(COLLAB_WS_ROOM_SUFFIX) {
        base = stripped.to_string();
    }
    base.trim_end_matches('/').to_string()
}

fn agent() -> Agent {
    let builder = Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_millis(COLLAB_RELAY_HTTP_TIMEOUT_MS)));
    // raízes do sistema para `https`; sem elas o relay `http` local continua funcionando
    match updater_net::ureq_transport::system_roots() {
        Ok(roots) => builder
            .tls_config(TlsConfig::builder().root_certs(roots).build())
            .build()
            .new_agent(),
        Err(_) => builder.build().new_agent(),
    }
}

/// Valor do cabeçalho `Authorization` do registro: `Bearer <secret>` quando o relay roda com
/// `--secret`; `None` sem segredo (vazio conta como ausente).
pub(crate) fn registration_auth_header(secret: Option<&str>) -> Option<String> {
    secret
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("{COLLAB_HTTP_BEARER_PREFIX}{s}"))
}

/// Registra a sala no relay (com `Authorization: Bearer <secret>` se houver segredo). `Err` traz
/// o status/erro para a UI.
pub(crate) fn register_room(
    origin: &str,
    body: &RelayRegistration,
    secret: Option<&str>,
) -> Result<(), String> {
    let json = serde_json::to_string(body).map_err(|e| e.to_string())?;
    let url = format!("{origin}{COLLAB_API_RELAY_ROOMS}");
    let mut req = agent()
        .post(&url)
        .header(COLLAB_HTTP_CONTENT_TYPE, COLLAB_HTTP_JSON);
    if let Some(auth) = registration_auth_header(secret) {
        req = req.header(COLLAB_HTTP_AUTHORIZATION, auth);
    }
    let res = req.send(json).map_err(|e| e.to_string())?;
    let status = res.status().as_u16();
    if status == COLLAB_HTTP_STATUS_CREATED {
        Ok(())
    } else {
        Err(format!("HTTP {status}"))
    }
}

/// Encerra a sala no relay (os peers recebem `RoomClosed`). Melhor esforço.
pub(crate) fn delete_room(admin: &RelayAdmin) -> Result<(), String> {
    let url = format!(
        "{}{COLLAB_API_RELAY_ROOMS}/{}",
        admin.http_origin, admin.room_id
    );
    agent()
        .delete(&url)
        .header(
            COLLAB_HTTP_AUTHORIZATION,
            format!("{COLLAB_HTTP_BEARER_PREFIX}{}", admin.host_token),
        )
        .call()
        .map(|_| ())
        .map_err(|e| e.to_string())
}
