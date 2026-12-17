//! Sala P2P direta (D14) hospedada pelo servidor local (`dbml run`).
//!
//! O servidor só liga o hub da sala à porta UDP: o navegador do Host entra pelo WebSocket local
//! (`/ws/room/{id}`) como o peer Host que guarda o documento, e cada convidado entra por um convite
//! de uso único (`#o=`/`#os=`) admitido pelo `ClientHello` do canal `sync`
//! (`CollabHub::admit_direct_link`). Convites e respostas passam por `/api/room/direct/*`.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use collab::constants::{DEFAULT_STUN_SERVERS, REASON_RTC_CLOSED, RTC_SHUTDOWN_GRACE_MS};
use collab::hub::{
    CollabHub, DeliveryChannel, FrameReliability, HubEvent, OutboundFrame as HubOutbound,
    PeerSink as _, RoomTokenHashes,
};
use collab::signal::HostIdentity;
use collab::{InviteLink, PeerRole, RoomKey, generate_random_token, generate_room_id};
use collab_rtc::{
    CollabRtcError, DirectEvent, DirectHostConfig, DirectHostHandle, DirectHostRoom,
    DirectRoomEvent, RtcWriter,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::mpsc;

use super::actor::{CliPeerSink, dispatch_events, handle_room_command};
use super::{RoomCommand, RoomHub};
use crate::constants::{
    DIRECT_ERR_INVITE_EXPIRED, DIRECT_ERR_INVITE_INVALID, DIRECT_ERR_INVITE_LIMIT,
    DIRECT_ERR_INVITE_USED, DIRECT_ERR_NO_ROOM, DIRECT_FALLBACK_HOST_PORT,
    DIRECT_INVITE_DEFAULT_ROLE, DIRECT_INVITE_VIEWER_ROLE, DIRECT_ROOM_CLOSED_REASON,
};
use crate::state::AppState;

/// Sala direta ativa: o que os endpoints de convite e resposta precisam.
#[derive(Clone)]
pub struct DirectRuntime {
    /// Identificador da sala.
    pub room_id: String,
    handle: DirectHostHandle,
    key_b64: String,
    host_key_b64: String,
    editor_token: String,
    viewer_token: String,
    base_url: String,
}

/// Resposta de `POST /api/room/direct/start` (a UI entra com `host_token` no WS local).
#[derive(Debug, Serialize)]
pub struct DirectRoomInfo {
    /// Identificador da sala.
    pub room_id: String,
    /// Token do Host (o navegador entra no WS local com ele).
    pub host_token: String,
    /// Chave E2EE (`#k=`).
    pub key: String,
    /// Chave pública P-256 do Host (`#h=`).
    pub host_key: String,
    /// Link de Editor sem oferta (a oferta vem por convite de uso único).
    pub editor_url: String,
    /// Link de Viewer sem oferta.
    pub viewer_url: String,
}

/// Corpo de `POST /api/room/direct/start`.
#[derive(Debug, Default, Deserialize)]
pub struct StartDirectRoomRequest {
    /// Origem HTTP(S) usada nos links (padrão: cabeçalho `Host`).
    pub base_url: Option<String>,
    /// STUN (`Some(vec![])` desliga; `None` usa o padrão).
    #[serde(default)]
    pub stun_servers: Option<Vec<String>>,
}

/// Corpo de `POST /api/room/direct/invite`.
#[derive(Debug, Default, Deserialize)]
pub struct DirectInviteRequest {
    /// `editor` (padrão) ou `viewer`.
    #[serde(default)]
    pub role: Option<String>,
}

/// Corpo de `POST /api/room/direct/accept`.
#[derive(Debug, Deserialize)]
pub struct DirectAcceptRequest {
    /// Código `dbml-answer:...` colado pelo Host.
    pub code: String,
}

/// Convite de uso único devolvido ao navegador.
#[derive(Debug, Serialize)]
pub struct DirectInviteInfo {
    /// Link completo com `#o=` e `#os=`.
    pub link: String,
    /// Identificador do convite.
    pub upgrade_id: String,
    /// Papel concedido.
    pub role: String,
    /// Tempo restante até expirar.
    pub expires_in_ms: u64,
}

impl RoomHub {
    /// Sala direta ativa, se houver.
    #[must_use]
    pub fn direct_runtime(&self) -> Option<DirectRuntime> {
        self.direct
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Inicia a sala direta: registra o hub, abre o UDP e sobe o actor. Encerra a sala anterior.
    ///
    /// # Errors
    ///
    /// Falha de entropia, capacidade de salas ou bind do socket UDP.
    pub async fn start_direct_room(
        &self,
        base_url: &str,
        stun_servers: Vec<String>,
    ) -> anyhow::Result<DirectRoomInfo> {
        if let Some(prev) = self.active_host_info() {
            self.stop_room(&prev.room_id, DIRECT_ROOM_CLOSED_REASON);
        }
        if let Some(prev) = self.direct_runtime() {
            self.stop_room(&prev.room_id, DIRECT_ROOM_CLOSED_REASON);
        }

        let room_id = generate_room_id()?;
        let (host_token, editor_token, viewer_token) = (
            generate_random_token()?,
            generate_random_token()?,
            generate_random_token()?,
        );
        let key = RoomKey::generate()?;
        let identity = HostIdentity::generate()?;
        let tokens = RoomTokenHashes::from_plaintext(&host_token, &editor_token, &viewer_token);
        let (room, mailbox) = self
            .register_room_with_mailbox(room_id.clone(), tokens)
            .map_err(|e| anyhow::anyhow!(e))?;
        let host_key_b64 = identity.public_key().to_base64url();
        let key_b64 = key.to_base64url();
        let config = DirectHostConfig::new(room_id.clone(), key, identity);
        let direct = match DirectHostRoom::bind(config, stun_servers, true).await {
            Ok(direct) => direct,
            Err(err) => {
                self.stop_room(&room_id, DIRECT_ROOM_CLOSED_REASON);
                anyhow::bail!("sala direta: {err}");
            }
        };
        let handle = direct.handle();
        tokio::spawn(run_actor(
            room_id.clone(),
            Arc::clone(&room.tokens),
            direct,
            handle.clone(),
            mailbox,
        ));
        let runtime = DirectRuntime {
            room_id: room_id.clone(),
            handle,
            key_b64: key_b64.clone(),
            host_key_b64: host_key_b64.clone(),
            editor_token: editor_token.clone(),
            viewer_token: viewer_token.clone(),
            base_url: base_url.to_string(),
        };
        let link = |token: String| {
            InviteLink {
                base_url: base_url.to_string(),
                room_id: room_id.clone(),
                token,
                key: Some(key_b64.clone()),
                relay: None,
                host_key: Some(host_key_b64.clone()),
                offer: None,
                offer_sig: None,
            }
            .to_url()
        };
        let info = DirectRoomInfo {
            room_id: room_id.clone(),
            host_token,
            key: key_b64.clone(),
            host_key: host_key_b64.clone(),
            editor_url: link(editor_token),
            viewer_url: link(viewer_token),
        };
        *self
            .direct
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(runtime);
        Ok(info)
    }
}

impl DirectRuntime {
    /// Cria um convite de uso único para `role` (`Editor` ou `Viewer`).
    ///
    /// # Errors
    ///
    /// Limite de convites pendentes ou actor parado.
    pub async fn create_invite(&self, role: PeerRole) -> Result<DirectInviteInfo, CollabRtcError> {
        let (token, role_name) = if role == PeerRole::Viewer {
            (&self.viewer_token, DIRECT_INVITE_VIEWER_ROLE)
        } else {
            (&self.editor_token, DIRECT_INVITE_DEFAULT_ROLE)
        };
        let invite = self.handle.create_invite().await?;
        let mut link = InviteLink {
            base_url: self.base_url.clone(),
            room_id: self.room_id.clone(),
            token: token.clone(),
            key: Some(self.key_b64.clone()),
            relay: None,
            host_key: Some(self.host_key_b64.clone()),
            offer: None,
            offer_sig: None,
        };
        invite.apply_to(&mut link);
        let expires_in = invite.expires_at.saturating_duration_since(Instant::now());
        Ok(DirectInviteInfo {
            link: link.to_url(),
            upgrade_id: invite.upgrade_id,
            role: role_name.to_string(),
            expires_in_ms: u64::try_from(expires_in.as_millis()).unwrap_or(u64::MAX),
        })
    }

    /// Consome o código de resposta e devolve o `link_id`.
    ///
    /// # Errors
    ///
    /// Convite usado, expirado, desconhecido ou resposta adulterada.
    pub async fn accept_answer(&self, code: String) -> Result<String, CollabRtcError> {
        self.handle.accept_answer(code).await
    }
}

/// `(status, code)` HTTP para um erro da sala direta.
#[must_use]
pub fn direct_error_response(err: &CollabRtcError) -> (StatusCode, &'static str) {
    match err {
        CollabRtcError::DirectInviteAlreadyUsed => (StatusCode::CONFLICT, DIRECT_ERR_INVITE_USED),
        CollabRtcError::DirectInviteExpired => (StatusCode::GONE, DIRECT_ERR_INVITE_EXPIRED),
        CollabRtcError::CapacityExceeded => {
            (StatusCode::TOO_MANY_REQUESTS, DIRECT_ERR_INVITE_LIMIT)
        }
        CollabRtcError::Shutdown => (StatusCode::GONE, DIRECT_ERR_NO_ROOM),
        _ => (StatusCode::BAD_REQUEST, DIRECT_ERR_INVITE_INVALID),
    }
}

fn error_json(status: StatusCode, code: &str) -> Response {
    (status, Json(json!({ "code": code }))).into_response()
}

fn resolve_base_url(requested: Option<String>, headers: &HeaderMap) -> String {
    requested.unwrap_or_else(|| {
        let host = headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .unwrap_or(DIRECT_FALLBACK_HOST_PORT);
        format!("http://{host}")
    })
}

/// Host-only `POST /api/room/direct/start`.
pub async fn start_direct_room_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<StartDirectRoomRequest>,
) -> Response {
    let base_url = resolve_base_url(req.base_url, &headers);
    let stun = req.stun_servers.unwrap_or_else(|| {
        DEFAULT_STUN_SERVERS
            .iter()
            .map(|s| (*s).to_string())
            .collect()
    });
    match state.rooms.start_direct_room(&base_url, stun).await {
        Ok(info) => (StatusCode::OK, Json(info)).into_response(),
        Err(err) => (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response(),
    }
}

/// Host-only `POST /api/room/direct/invite`.
pub async fn direct_invite_handler(
    State(state): State<AppState>,
    Json(req): Json<DirectInviteRequest>,
) -> Response {
    let Some(runtime) = state.rooms.direct_runtime() else {
        return error_json(StatusCode::NOT_FOUND, DIRECT_ERR_NO_ROOM);
    };
    let role = match req.role.as_deref().unwrap_or(DIRECT_INVITE_DEFAULT_ROLE) {
        DIRECT_INVITE_DEFAULT_ROLE => PeerRole::Editor,
        DIRECT_INVITE_VIEWER_ROLE => PeerRole::Viewer,
        _ => return error_json(StatusCode::BAD_REQUEST, DIRECT_ERR_INVITE_INVALID),
    };
    match runtime.create_invite(role).await {
        Ok(info) => (StatusCode::OK, Json(info)).into_response(),
        Err(err) => {
            let (status, code) = direct_error_response(&err);
            error_json(status, code)
        }
    }
}

/// Host-only `POST /api/room/direct/accept`.
pub async fn direct_accept_handler(
    State(state): State<AppState>,
    Json(req): Json<DirectAcceptRequest>,
) -> Response {
    let Some(runtime) = state.rooms.direct_runtime() else {
        return error_json(StatusCode::NOT_FOUND, DIRECT_ERR_NO_ROOM);
    };
    match runtime.accept_answer(req.code).await {
        Ok(link_id) => (StatusCode::OK, Json(json!({ "link_id": link_id }))).into_response(),
        Err(err) => {
            let (status, code) = direct_error_response(&err);
            error_json(status, code)
        }
    }
}

/// Sink de WebSocket inerte: convidados diretos nunca o usam.
fn inert_sink() -> CliPeerSink {
    let (tx, _rx) = mpsc::channel(1);
    CliPeerSink(tx)
}

/// Actor da sala direta: o hub em modo relay (o Host é o peer do WS local) mais os links RTC.
async fn run_actor(
    room_id: String,
    tokens: Arc<RoomTokenHashes>,
    mut direct: DirectHostRoom,
    handle: DirectHostHandle,
    mut mailbox: mpsc::Receiver<RoomCommand>,
) {
    let mut hub: CollabHub<CliPeerSink, RtcWriter> = CollabHub::new_relay(room_id, Instant::now());
    let mut waiting: HashMap<String, (Instant, RtcWriter)> = HashMap::new();
    let mut links: HashMap<String, String> = HashMap::new();
    let mut closing = false;
    loop {
        tokio::select! {
            cmd = mailbox.recv() => match cmd {
                None => break,
                Some(RoomCommand::CloseRoom { reason }) => {
                    let mut events = hub.close_room(&reason, Instant::now());
                    announce_room_closed(&mut events);
                    dispatch_events(events, None);
                    closing = true;
                    break;
                }
                Some(RoomCommand::ExternalSourceUpdate { .. }) => {}
                Some(other) => {
                    handle_room_command(&mut hub, other, None);
                }
            },
            ev = direct.recv_event() => match ev {
                None => break,
                Some(ev) => on_direct_event(ev, &mut hub, &tokens, &handle, &mut waiting, &mut links),
            },
        }
    }
    if closing {
        flush_closing_links(&mut direct, &mut links).await;
    }
    direct.shutdown().await;
}

/// O desligamento do ator RTC tem prioridade sobre a fila de saída: sem esperar, o `RoomClosed` e o
/// fechamento já enfileirados morreriam na fila. Espera os links admitidos fecharem (limitado).
async fn flush_closing_links(direct: &mut DirectHostRoom, links: &mut HashMap<String, String>) {
    let grace = Duration::from_millis(RTC_SHUTDOWN_GRACE_MS);
    let _ = tokio::time::timeout(grace, async {
        while !links.is_empty() {
            match direct.recv_event().await {
                Some(DirectRoomEvent::Event(
                    DirectEvent::LinkClosed { link_id, .. }
                    | DirectEvent::Reconnecting { link_id, .. },
                )) => {
                    links.remove(&link_id);
                }
                Some(_) => {}
                None => break,
            }
        }
    })
    .await;
}

/// Convidados diretos não têm WebSocket (o `sink` é inerte), então o aviso `RoomClosed` precisa ir
/// pelo canal P2P antes do fechamento do link; senão o convidado só vê a queda ("conexão perdida").
fn announce_room_closed(events: &mut [HubEvent<CliPeerSink, RtcWriter>]) {
    for ev in events {
        if let HubEvent::CloseRoomPeer {
            rtc_writer: Some(rtc),
            room_closed_frame: Some(frame),
            ..
        } = ev
        {
            let _ = rtc.try_send(HubOutbound::Binary {
                bytes: frame.clone(),
                reliability: FrameReliability::Reliable,
                channel: DeliveryChannel::Data,
            });
        }
    }
}

/// Define o papel do link em tarefa própria: o ator de E/S pode estar bloqueado em
/// `events_tx.send()` esperando este laço drenar eventos, então o laço nunca aguarda um comando.
pub(crate) fn spawn_set_role(handle: DirectHostHandle, link_id: String, role: PeerRole) {
    tokio::spawn(async move {
        let _ = handle.set_role(link_id, role).await;
    });
}

/// Encerra o link em tarefa própria (mesmo motivo de [`spawn_set_role`]).
pub(crate) fn spawn_close_link(handle: DirectHostHandle, link_id: String) {
    tokio::spawn(async move {
        let _ = handle.close_link(link_id, REASON_RTC_CLOSED).await;
    });
}

fn on_direct_event(
    ev: DirectRoomEvent,
    hub: &mut CollabHub<CliPeerSink, RtcWriter>,
    tokens: &RoomTokenHashes,
    handle: &DirectHostHandle,
    waiting: &mut HashMap<String, (Instant, RtcWriter)>,
    links: &mut HashMap<String, String>,
) {
    match ev {
        DirectRoomEvent::Open {
            link_id,
            opened_at,
            writer,
        } => {
            waiting.insert(link_id, (opened_at, writer));
        }
        DirectRoomEvent::Event(DirectEvent::Frame { link_id, bytes }) => {
            if let Some((opened_at, writer)) = waiting.remove(&link_id) {
                let admitted = hub.admit_direct_link(
                    &bytes,
                    tokens,
                    opened_at,
                    Instant::now(),
                    inert_sink(),
                    writer,
                );
                match admitted {
                    Ok(outcome) => {
                        dispatch_events(outcome.events, None);
                        let role = outcome.reply.peer_info.role;
                        spawn_set_role(handle.clone(), link_id.clone(), role);
                        links.insert(link_id, outcome.reply.peer_info.peer_id);
                    }
                    Err(_) => {
                        spawn_close_link(handle.clone(), link_id);
                    }
                }
            } else if let Some(peer_id) = links.get(&link_id) {
                dispatch_events(hub.inbound_rtc_frame(peer_id, &bytes, Instant::now()), None);
            }
        }
        // Em retentativa, a sessão daquele convidado acabou: ao reabrir ele entra de novo pelo
        // `ClientHello` (o navegador como convidado não recria o link; ver docs da sala direta).
        DirectRoomEvent::Event(
            DirectEvent::LinkClosed { link_id, .. } | DirectEvent::Reconnecting { link_id, .. },
        ) => {
            waiting.remove(&link_id);
            if let Some(peer_id) = links.remove(&link_id) {
                dispatch_events(
                    hub.detach_rtc_writer(&peer_id, REASON_RTC_CLOSED, Instant::now()),
                    None,
                );
            }
        }
        _ => {}
    }
}

#[cfg(test)]
#[path = "direct_tests.rs"]
mod tests;
