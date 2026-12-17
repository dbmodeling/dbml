//! Cliente do relay externo (`dbml relay`) usado pelo Host da CLI web (#259).
//!
//! A sala hospedada pelo `dbml run` só existe no servidor local; para o convidado entrar pelo
//! relay, o Host registra os hashes dos tokens em `POST /api/relay/rooms` (o relay nunca vê os
//! tokens em claro). Espelha `crates/app/src/collab_bridge/relay.rs` do Desktop. As chamadas são
//! bloqueantes (`ureq`) e rodam em `spawn_blocking`.

use std::time::Duration;

use serde::Serialize;
use ureq::Agent;

use crate::constants::{
    AUTH_BEARER_PREFIX, CONTENT_TYPE_JSON, HEADER_AUTHORIZATION, HEADER_CONTENT_TYPE,
    HTTP_STATUS_CREATED, RELAY_HTTP_TIMEOUT_MS, RELAY_REGISTER_FAILED_REASON, RELAY_WS_ROOM_SUFFIX,
    ROUTE_API_RELAY_ROOMS, SCHEME_HTTP, SCHEME_HTTPS, SCHEME_WS, SCHEME_WSS,
};
use crate::room::{HostRoomInfo, RoomHub};

/// Corpo do `POST /api/relay/rooms` (só hashes dos tokens).
#[derive(Debug, Clone, Serialize)]
pub struct RelayRegistration {
    pub room_id: String,
    pub host_token_hash: String,
    pub editor_token_hash: String,
    pub viewer_token_hash: String,
}

/// Origem HTTP(S) de uma URL de relay (`wss://r/ws/room` -> `https://r`); espelha
/// `relayHttpOrigin` do TS e `relay_http_origin` do Desktop.
#[must_use]
pub fn relay_http_origin(relay: &str) -> String {
    let mut base = relay.trim().trim_end_matches('/').to_string();
    let lower = base.to_ascii_lowercase();
    if lower.starts_with(SCHEME_WSS) {
        base = format!("{SCHEME_HTTPS}{}", &base[SCHEME_WSS.len()..]);
    } else if lower.starts_with(SCHEME_WS) {
        base = format!("{SCHEME_HTTP}{}", &base[SCHEME_WS.len()..]);
    }
    if let Some(stripped) = base.strip_suffix(RELAY_WS_ROOM_SUFFIX) {
        base = stripped.to_string();
    }
    base.trim_end_matches('/').to_string()
}

fn agent() -> Agent {
    Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_millis(RELAY_HTTP_TIMEOUT_MS)))
        .build()
        .new_agent()
}

fn bearer(token: &str) -> String {
    format!("{AUTH_BEARER_PREFIX}{token}")
}

/// Registra a sala no relay (`Authorization: Bearer <secret>` quando ele roda com `--secret`).
fn register_blocking(
    origin: &str,
    body: &RelayRegistration,
    secret: Option<&str>,
) -> Result<(), String> {
    let json = serde_json::to_string(body).map_err(|e| e.to_string())?;
    let url = format!("{origin}{ROUTE_API_RELAY_ROOMS}");
    let mut req = agent()
        .post(&url)
        .header(HEADER_CONTENT_TYPE, CONTENT_TYPE_JSON);
    if let Some(secret) = secret.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.header(HEADER_AUTHORIZATION, bearer(secret));
    }
    let status = req.send(json).map_err(|e| e.to_string())?.status().as_u16();
    if status == HTTP_STATUS_CREATED {
        Ok(())
    } else {
        Err(format!("HTTP {status}"))
    }
}

/// Encerra a sala no relay (os peers recebem `RoomClosed`).
fn delete_blocking(origin: &str, room_id: &str, host_token: &str) -> Result<(), String> {
    let url = format!("{origin}{ROUTE_API_RELAY_ROOMS}/{room_id}");
    agent()
        .delete(&url)
        .header(HEADER_AUTHORIZATION, bearer(host_token))
        .call()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Registra no relay a sala recém-criada em `hub`. Sem relay na sala, não faz nada. Se o relay
/// recusar ou não responder, a sala local é desfeita e o `Err` traz o endereço do relay e o
/// motivo, para o painel do anfitrião mostrar.
///
/// # Errors
///
/// Relay inacessível, segredo recusado ou resposta diferente de `201`.
pub async fn register_host_room(
    hub: &RoomHub,
    info: &HostRoomInfo,
    secret: Option<String>,
) -> Result<(), String> {
    let Some(relay) = info.relay.as_deref().filter(|r| !r.trim().is_empty()) else {
        return Ok(());
    };
    let origin = relay_http_origin(relay);
    let tokens = hub
        .get_room(&info.room_id)
        .map(|room| room.tokens)
        .ok_or_else(|| format!("{origin}: room not found"))?;
    let body = RelayRegistration {
        room_id: info.room_id.clone(),
        host_token_hash: tokens.host_hash.clone(),
        editor_token_hash: tokens.editor_hash.clone(),
        viewer_token_hash: tokens.viewer_hash.clone(),
    };
    let target = origin.clone();
    let result =
        tokio::task::spawn_blocking(move || register_blocking(&target, &body, secret.as_deref()))
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
    result.map_err(|detail| {
        hub.stop_room(&info.room_id, RELAY_REGISTER_FAILED_REASON);
        format!("{origin}: {detail}")
    })
}

/// Fecha no relay a sala registrada por [`register_host_room`] (melhor esforço: a sala local já
/// foi encerrada, e o relay também a descarta quando fica ociosa).
pub async fn close_host_room(info: &HostRoomInfo) {
    let Some(relay) = info.relay.as_deref().filter(|r| !r.trim().is_empty()) else {
        return;
    };
    let origin = relay_http_origin(relay);
    let room_id = info.room_id.clone();
    let host_token = info.host_token.clone();
    let _ =
        tokio::task::spawn_blocking(move || delete_blocking(&origin, &room_id, &host_token)).await;
}
