//! Papel `direct-host` do edge: Host da **sala direta sem servidor** (D14).
//!
//! O edge roda o hub compartilhado (`CollabHub`) em modo relay: a extensão entra pelo WS local como
//! o peer Host (guarda o documento) e cada convidado entra por um link RTC admitido pelo
//! `ClientHello` do canal `sync` (`CollabHub::admit_direct_link`). O Host da sala direta emite convites
//! de uso único e aceita códigos de resposta pelo canal de controle (stdin/stdout).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use collab::constants::REASON_RTC_CLOSED;
use collab::hub::{CollabHub, RoomTokenHashes};
use collab::signal::HostIdentity;
use collab::{InviteLink, PeerRole, RoomKey};
use collab_rtc::{
    DirectEvent, DirectHostConfig, DirectHostHandle, DirectHostRoom, DirectRoomEvent, RtcWriter,
};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::control::{EdgeEvent, EdgeEvents, RoomTokens};
use crate::constants::{
    RTC_EDGE_ERR_DIRECT_FAILED, RTC_EDGE_ERR_DIRECT_REFUSED, RTC_EDGE_ERR_INVITE_EXPIRED,
};
use crate::room::actor::{CliPeerSink, dispatch_events, handle_room_command};
use crate::room::direct::{spawn_close_link, spawn_set_role};
use crate::room::{RoomCommand, RoomHandle, RoomHub};

/// Parâmetros fixos do Host da sala direta.
pub struct DirectHostSetup {
    /// Sala.
    pub room_id: String,
    /// Chave E2EE.
    pub room_key: RoomKey,
    /// Identidade P-256 que assina os convites.
    pub identity: HostIdentity,
    /// Tokens por papel.
    pub tokens: RoomTokens,
    /// Servidores STUN.
    pub stun: Vec<String>,
    /// Origem dos links de convite (vazia gera só o fragmento).
    pub base_url: String,
}

/// Host da sala direta em execução.
pub struct DirectHost {
    /// Handle da sala registrada no hub local (o WS local entra por aqui).
    pub room: RoomHandle,
    /// Hub de salas (só tem esta sala; fornece o limite de conexões por IP).
    pub hub: RoomHub,
    /// Controle de convites e respostas.
    pub control: DirectHostControl,
    /// Task do actor (termina com `CloseRoom`).
    pub task: JoinHandle<()>,
}

/// Emite convites e aceita respostas (chamado pelo canal de controle do stdin).
#[derive(Clone)]
pub struct DirectHostControl {
    handle: DirectHostHandle,
    room_id: String,
    key_b64: String,
    host_key_b64: String,
    tokens: Arc<RoomTokens>,
    base_url: String,
    events: EdgeEvents,
}

impl DirectHostControl {
    /// Cria um convite de uso único para `role` e emite `direct_invite`.
    pub async fn create_invite(&self, role: PeerRole) {
        let token = match role {
            PeerRole::Editor => &self.tokens.editor,
            PeerRole::Viewer => &self.tokens.viewer,
            PeerRole::Host => {
                self.events.emit(EdgeEvent::error(
                    RTC_EDGE_ERR_DIRECT_FAILED,
                    "convite direto não concede papel de Host",
                ));
                return;
            }
        };
        match self.handle.create_invite().await {
            Ok(invite) => {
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
                self.events.emit(EdgeEvent::DirectInvite {
                    link: link.to_url(),
                    upgrade_id: invite.upgrade_id,
                    role,
                    expires_in_ms: u64::try_from(expires_in.as_millis()).unwrap_or(u64::MAX),
                });
            }
            Err(err) => self.events.emit(EdgeEvent::error(
                RTC_EDGE_ERR_DIRECT_FAILED,
                err.to_string(),
            )),
        }
    }

    /// Consome o código de resposta e emite `direct_accepted`.
    pub async fn accept_answer(&self, code: String) {
        match self.handle.accept_answer(code).await {
            Ok(link_id) => self.events.emit(EdgeEvent::DirectAccepted { link_id }),
            Err(err) => self.events.emit(EdgeEvent::error(
                RTC_EDGE_ERR_DIRECT_FAILED,
                err.to_string(),
            )),
        }
    }
}

/// Sobe o socket UDP, o hub local e o actor da sala.
///
/// # Errors
///
/// Falha ao registrar a sala ou abrir o socket UDP.
pub async fn start(setup: DirectHostSetup, events: EdgeEvents) -> anyhow::Result<DirectHost> {
    let tokens = RoomTokenHashes::from_plaintext(
        &setup.tokens.host,
        &setup.tokens.editor,
        &setup.tokens.viewer,
    );
    let hub = RoomHub::new(1, None);
    let (room, rx) = hub
        .register_room_with_mailbox(setup.room_id.clone(), tokens)
        .map_err(|e| anyhow::anyhow!(e))?;
    let host_key_b64 = setup.identity.public_key().to_base64url();
    let key_b64 = setup.room_key.to_base64url();
    let config = DirectHostConfig::new(
        setup.room_id.clone(),
        setup.room_key.clone(),
        setup.identity.clone(),
    );
    let direct = DirectHostRoom::bind(config, setup.stun.clone(), true)
        .await
        .map_err(|e| anyhow::anyhow!("sala direta: {e}"))?;
    let handle = direct.handle();
    let control = DirectHostControl {
        handle: handle.clone(),
        room_id: setup.room_id.clone(),
        key_b64,
        host_key_b64,
        tokens: Arc::new(setup.tokens),
        base_url: setup.base_url,
        events: events.clone(),
    };
    let task = tokio::spawn(run_actor(
        setup.room_id,
        Arc::clone(&room.tokens),
        direct,
        handle,
        rx,
        events,
    ));
    Ok(DirectHost {
        room,
        hub,
        control,
        task,
    })
}

/// Sink de WebSocket inerte: convidados `rtc_only` nunca o usam.
fn inert_sink() -> CliPeerSink {
    let (tx, _rx) = mpsc::channel(1);
    CliPeerSink(tx)
}

async fn run_actor(
    room_id: String,
    tokens: Arc<RoomTokenHashes>,
    mut direct: DirectHostRoom,
    handle: DirectHostHandle,
    mut rx: mpsc::Receiver<RoomCommand>,
    events: EdgeEvents,
) {
    let mut hub: CollabHub<CliPeerSink, RtcWriter> = CollabHub::new_relay(room_id, Instant::now());
    let mut waiting: HashMap<String, (Instant, RtcWriter)> = HashMap::new();
    let mut links: HashMap<String, String> = HashMap::new();
    loop {
        tokio::select! {
            cmd = rx.recv() => match cmd {
                None => break,
                Some(RoomCommand::CloseRoom { reason }) => {
                    dispatch_events(hub.close_room(&reason, Instant::now()), None);
                    break;
                }
                Some(RoomCommand::ExternalSourceUpdate { .. }) => {}
                Some(other) => {
                    handle_room_command(&mut hub, other, None);
                }
            },
            ev = direct.recv_event() => match ev {
                None => break,
                Some(ev) => on_direct_event(ev, &mut hub, &tokens, &handle, &mut waiting, &mut links, &events),
            },
        }
    }
    direct.shutdown().await;
}

fn on_direct_event(
    ev: DirectRoomEvent,
    hub: &mut CollabHub<CliPeerSink, RtcWriter>,
    tokens: &RoomTokenHashes,
    handle: &DirectHostHandle,
    waiting: &mut HashMap<String, (Instant, RtcWriter)>,
    links: &mut HashMap<String, String>,
    events: &EdgeEvents,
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
                    Err(err) => {
                        events.emit(EdgeEvent::error(
                            RTC_EDGE_ERR_DIRECT_REFUSED,
                            err.to_string(),
                        ));
                        spawn_close_link(handle.clone(), link_id);
                    }
                }
            } else if let Some(peer_id) = links.get(&link_id) {
                dispatch_events(hub.inbound_rtc_frame(peer_id, &bytes, Instant::now()), None);
            }
        }
        // Em retentativa, a sessão do convidado acabou; ao reabrir, ele entra de novo pelo
        // `ClientHello`. O aviso "Tentando de novo" é do convidado (o Host só vê o participante
        // sair e voltar).
        DirectRoomEvent::Event(
            DirectEvent::LinkClosed { link_id, .. } | DirectEvent::Reconnecting { link_id, .. },
        ) => {
            detach_link(hub, &link_id, waiting, links);
        }
        DirectRoomEvent::Event(DirectEvent::InviteExpired { upgrade_id }) => {
            events.emit(EdgeEvent::error(RTC_EDGE_ERR_INVITE_EXPIRED, upgrade_id));
        }
        DirectRoomEvent::Event(_) | _ => {}
    }
}

fn detach_link(
    hub: &mut CollabHub<CliPeerSink, RtcWriter>,
    link_id: &str,
    waiting: &mut HashMap<String, (Instant, RtcWriter)>,
    links: &mut HashMap<String, String>,
) {
    waiting.remove(link_id);
    if let Some(peer_id) = links.remove(link_id) {
        dispatch_events(
            hub.detach_rtc_writer(&peer_id, REASON_RTC_CLOSED, Instant::now()),
            None,
        );
    }
}

/// Folga para a task do actor terminar depois do `CloseRoom`.
pub async fn join_actor(task: JoinHandle<()>, wait: Duration) {
    let _ = tokio::time::timeout(wait, task).await;
}
