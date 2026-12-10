//! Sala direta sem servidor (D14) no Desktop: Host (convites de uso único + respostas coladas) e
//! convidado (consome o convite, devolve o código de resposta e fala só pelo `DataChannel`).
//!
//! Nenhum WebSocket, relay ou servidor HTTP participa: o hub embutido ([`HostRoom`]) admite cada
//! convidado pelo `ClientHello` do canal `sync` e o convidado reaproveita o [`ClientState`] da
//! sessão WebSocket (mesmos patches, presença e hidratação), trocando só o transporte.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use collab::constants::{PROTOCOL_VERSION, REASON_DIRECT_RECONNECT_EXHAUSTED, REASON_RTC_CLOSED};
use collab::hub::{DeliveryChannel, OutboundFrame, PeerSink as _, RoomTokenHashes, classify_frame};
use collab::{ControlMessage, InviteLink, PeerRole, RoomKey, encode_control_frame};
use collab_rtc::{
    CollabRtcError, DirectEvent, DirectGuestConnector, DirectGuestCore, DirectHostConfig,
    DirectHostHandle, DirectHostRoom, DirectRoomEvent, RtcWriter,
};
use tokio::sync::mpsc;

use super::client::{ClientConfig, ClientState, SessionEnd, decode_inbound};
use super::host::{HostRoom, HostSetup};
use super::p2p::sync_transport_status;
use super::{
    BridgeCommand, CollabEvent, CollabFailure, DirectErrorKind, DisconnectReason, EventSink,
    FailureKind, TransportStatus,
};
use crate::constants::COLLAB_DIRECT_INCLUDE_LOOPBACK;

/// Classifica um erro do transporte direto para a UI (os textos vivem em `collab_p2p`).
pub(crate) fn direct_error_kind(err: &CollabRtcError) -> DirectErrorKind {
    match err {
        CollabRtcError::DirectInviteAlreadyUsed => DirectErrorKind::InviteUsed,
        CollabRtcError::DirectInviteExpired => DirectErrorKind::InviteExpired,
        CollabRtcError::CapacityExceeded => DirectErrorKind::RoomFull,
        CollabRtcError::ChannelClosed | CollabRtcError::Shutdown => DirectErrorKind::ConnectionLost,
        CollabRtcError::DirectInviteUnknown
        | CollabRtcError::InvalidDirectInvite(_)
        | CollabRtcError::MissingP2pCredentials
        | CollabRtcError::InvalidRemoteSdp(_)
        | CollabRtcError::Collab(_)
        | CollabRtcError::Sdp(_) => DirectErrorKind::InviteInvalid,
        other => DirectErrorKind::Other(other.to_string()),
    }
}

/// Verifica o convite (campos obrigatórios + assinatura do Host sobre o offer) **sem** abrir
/// socket nem enviar pacote: um convite adulterado é recusado antes de qualquer E/S.
pub(crate) fn verify_invite(link: &InviteLink) -> Result<(), DirectErrorKind> {
    let core = DirectGuestCore::new(link).map_err(|e| direct_error_kind(&e))?;
    core.verify_offer()
        .map(|_| ())
        .map_err(|e| direct_error_kind(&e))
}

/// Envia um frame pelo `DataChannel` (a confiabilidade e o canal saem da tag do frame).
fn send_frame(writer: &mut RtcWriter, bytes: Vec<u8>) -> bool {
    let (reliability, _) = classify_frame(&bytes);
    writer
        .try_send(OutboundFrame::Binary {
            bytes,
            reliability,
            channel: DeliveryChannel::Data,
        })
        .is_ok()
}

/// Link completo de um convite direto para `role`, com `#o=`/`#os=` preenchidos.
struct InviteBuilder {
    room_id: String,
    key_b64: String,
    host_key_b64: String,
    editor_token: String,
    viewer_token: String,
}

impl InviteBuilder {
    fn link_for(&self, role: PeerRole, invite: &collab_rtc::DirectInvite) -> Option<String> {
        let token = match role {
            PeerRole::Editor => &self.editor_token,
            PeerRole::Viewer => &self.viewer_token,
            PeerRole::Host => return None,
        };
        let mut link = InviteLink {
            // só o fragmento: o convite direto não aponta para servidor nenhum
            base_url: String::new(),
            room_id: self.room_id.clone(),
            token: token.clone(),
            key: Some(self.key_b64.clone()),
            relay: None,
            host_key: Some(self.host_key_b64.clone()),
            offer: None,
            offer_sig: None,
        };
        invite.apply_to(&mut link);
        Some(link.to_url())
    }
}

/// Gera um convite em tarefa própria: o ator de E/S pode estar esperando o laço da sala drenar
/// eventos, então o laço nunca fica aguardando um comando.
fn spawn_create_invite(
    handle: DirectHostHandle,
    builder: Arc<InviteBuilder>,
    role: PeerRole,
    sink: Arc<EventSink>,
) {
    tokio::spawn(async move {
        match handle.create_invite().await {
            Ok(invite) => {
                let Some(link) = builder.link_for(role, &invite) else {
                    return;
                };
                let expires_in = invite.expires_at.saturating_duration_since(Instant::now());
                sink.emit(CollabEvent::DirectInvite {
                    upgrade_id: invite.upgrade_id,
                    link,
                    role,
                    expires_in_ms: u64::try_from(expires_in.as_millis()).unwrap_or(u64::MAX),
                });
            }
            Err(err) => sink.emit(CollabEvent::DirectFailed(direct_error_kind(&err))),
        }
    });
}

fn spawn_accept_answer(handle: DirectHostHandle, code: String, sink: Arc<EventSink>) {
    tokio::spawn(async move {
        match handle.accept_answer(code).await {
            Ok(_) => sink.emit(CollabEvent::DirectAccepted),
            Err(err) => sink.emit(CollabEvent::DirectFailed(direct_error_kind(&err))),
        }
    });
}

fn spawn_set_role(handle: DirectHostHandle, link_id: String, role: PeerRole) {
    tokio::spawn(async move {
        let _ = handle.set_role(link_id, role).await;
    });
}

fn spawn_close_link(handle: DirectHostHandle, link_id: String) {
    tokio::spawn(async move {
        let _ = handle.close_link(link_id, REASON_RTC_CLOSED).await;
    });
}

/// Estado do laço do Host da sala direta.
struct DirectHostLoop {
    room: HostRoom,
    hashes: RoomTokenHashes,
    handle: DirectHostHandle,
    sink: Arc<EventSink>,
    /// Links abertos aguardando o `ClientHello` (instante de abertura + escritor).
    waiting: HashMap<String, (Instant, RtcWriter)>,
    /// `link_id` → `peer_id` dos convidados admitidos.
    links: HashMap<String, String>,
}

impl DirectHostLoop {
    fn on_event(&mut self, ev: DirectRoomEvent) {
        match ev {
            DirectRoomEvent::Open {
                link_id,
                opened_at,
                writer,
            } => {
                self.waiting.insert(link_id, (opened_at, writer));
            }
            DirectRoomEvent::Event(DirectEvent::Frame { link_id, bytes }) => {
                self.on_frame(link_id, &bytes);
            }
            // Em retentativa, a sessão daquele convidado acabou: ao reabrir ele entra de novo
            // pelo `ClientHello`.
            DirectRoomEvent::Event(
                DirectEvent::LinkClosed { link_id, .. } | DirectEvent::Reconnecting { link_id, .. },
            ) => {
                self.waiting.remove(&link_id);
                if let Some(peer_id) = self.links.remove(&link_id) {
                    self.room.direct_link_closed(&peer_id);
                }
            }
            DirectRoomEvent::Event(DirectEvent::InviteExpired { upgrade_id }) => {
                self.sink
                    .emit(CollabEvent::DirectInviteExpired { upgrade_id });
            }
            // `LinkOpen` já virou `Open`; `IceDisconnected`/`IceRestarted` só importam ao convidado.
            DirectRoomEvent::Event(_) | _ => {}
        }
    }

    fn on_frame(&mut self, link_id: String, bytes: &[u8]) {
        if let Some((opened_at, writer)) = self.waiting.remove(&link_id) {
            match self
                .room
                .admit_direct_link(bytes, &self.hashes, opened_at, writer)
            {
                Ok((peer_id, role)) => {
                    spawn_set_role(self.handle.clone(), link_id.clone(), role);
                    self.links.insert(link_id, peer_id);
                }
                Err(err) => {
                    tracing::debug!(%err, "convidado direto recusado");
                    spawn_close_link(self.handle.clone(), link_id);
                }
            }
        } else if let Some(peer_id) = self.links.get(&link_id) {
            self.room.inbound_direct_frame(peer_id, bytes);
        }
    }
}

/// Host da sala direta: hub embutido + [`DirectHostRoom`] (socket UDP, STUN e convites).
pub(crate) async fn run_direct_host(
    mut setup: HostSetup,
    mut cmd_rx: mpsc::Receiver<BridgeCommand>,
    sink: Arc<EventSink>,
) {
    let Some(identity) = setup.identity.take() else {
        sink.emit(CollabEvent::Disconnected(DisconnectReason::Failed));
        return;
    };
    let builder = Arc::new(InviteBuilder {
        room_id: setup.room_id.clone(),
        key_b64: setup.creds_key_b64.clone(),
        host_key_b64: identity.public_key().to_base64url(),
        editor_token: setup.editor_token.clone(),
        viewer_token: setup.viewer_token.clone(),
    });
    let config = DirectHostConfig::new(
        setup.room_id.clone(),
        RoomKey::from_bytes(*setup.room_key.as_bytes()),
        identity,
    );
    let mut direct = match DirectHostRoom::bind(
        config,
        setup.stun_servers.clone(),
        COLLAB_DIRECT_INCLUDE_LOOPBACK,
    )
    .await
    {
        Ok(direct) => direct,
        Err(err) => {
            sink.emit(CollabEvent::Error(CollabFailure {
                kind: FailureKind::BindHost,
                detail: err.to_string(),
            }));
            sink.emit(CollabEvent::Disconnected(DisconnectReason::Failed));
            return;
        }
    };
    let handle = direct.handle();
    let room = HostRoom::new_with_p2p(
        setup.room_id,
        setup.doc,
        setup.room_key,
        setup.nonces,
        &setup.display_name,
        sink.clone(),
        false,
        None,
    )
    .with_direct_room();
    sink.emit(CollabEvent::Connected {
        role: PeerRole::Host,
        editor_url: None,
        viewer_url: None,
    });
    sink.emit(CollabEvent::TransportStatusChanged(
        TransportStatus::Connecting,
    ));

    let mut state = DirectHostLoop {
        room,
        hashes: setup.hashes,
        handle: handle.clone(),
        sink: sink.clone(),
        waiting: HashMap::new(),
        links: HashMap::new(),
    };
    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => {
                let Some(cmd) = cmd else { break };
                match cmd {
                    BridgeCommand::CreateDirectInvite { role } => {
                        spawn_create_invite(handle.clone(), builder.clone(), role, sink.clone());
                    }
                    BridgeCommand::AcceptDirectAnswer { code } => {
                        spawn_accept_answer(handle.clone(), code, sink.clone());
                    }
                    other => {
                        if state.room.handle_cmd(other) {
                            break;
                        }
                    }
                }
            }
            ev = direct.recv_event() => match ev {
                Some(ev) => state.on_event(ev),
                None => break,
            },
        }
    }
    direct.shutdown().await;
}

/// Entrega os frames de um [`super::client::Outcome`] pelo canal; `false` se o link recusou algum.
fn flush_frames(writer: &mut Option<RtcWriter>, frames: Vec<Vec<u8>>) -> bool {
    let Some(writer) = writer.as_mut() else {
        // ainda sem link: o texto continua no documento local e vai no estado completo
        return true;
    };
    frames.into_iter().all(|frame| send_frame(writer, frame))
}

/// Convidado da sala direta: devolve o código de resposta e fala só pelo `DataChannel`.
pub(crate) async fn run_direct_guest(
    link: InviteLink,
    cfg: ClientConfig,
    stun_servers: Vec<String>,
    mut cmd_rx: mpsc::Receiver<BridgeCommand>,
    sink: Arc<EventSink>,
) {
    let (mut connector, answer) = match DirectGuestConnector::start(
        &link,
        stun_servers,
        COLLAB_DIRECT_INCLUDE_LOOPBACK,
    )
    .await
    {
        Ok(started) => started,
        Err(err) => {
            sink.emit(CollabEvent::DirectFailed(direct_error_kind(&err)));
            sink.emit(CollabEvent::Disconnected(DisconnectReason::Failed));
            return;
        }
    };
    sink.emit(CollabEvent::DirectAnswer { code: answer.code });
    sink.emit(CollabEvent::TransportStatusChanged(
        TransportStatus::Connecting,
    ));
    let handle = connector.handle();
    let mut st = ClientState::new(cfg);
    let mut writer: Option<RtcWriter> = None;
    let mut status = TransportStatus::Connecting;
    let end = loop {
        tokio::select! {
            cmd = cmd_rx.recv() => match cmd {
                None => break SessionEnd::Stopped,
                // sala direta não tem relay para onde voltar
                Some(BridgeCommand::ForceRelay | BridgeCommand::SetP2pEnabled(_)) => {}
                Some(cmd) => {
                    let out = st.apply_cmd(cmd, &sink);
                    if !flush_frames(&mut writer, out.frames) {
                        break SessionEnd::Lost;
                    }
                    if let Some(end) = out.end {
                        break end;
                    }
                }
            },
            ev = connector.recv_event() => match ev {
                None => break SessionEnd::Lost,
                Some(DirectRoomEvent::Open { writer: mut w, .. }) => {
                    let hello = ControlMessage::ClientHello {
                        protocol_version: PROTOCOL_VERSION,
                        token: st.cfg.token.clone(),
                        display_name: st.cfg.display_name.clone(),
                        capabilities: Vec::new(),
                    };
                    let Ok(hello) = encode_control_frame(&hello) else {
                        break SessionEnd::Terminal(DisconnectReason::Failed);
                    };
                    if !send_frame(&mut w, hello) {
                        break SessionEnd::Lost;
                    }
                    writer = Some(w);
                    sync_transport_status(&mut status, TransportStatus::Rtc, &sink);
                }
                Some(DirectRoomEvent::Event(DirectEvent::Frame { bytes, .. })) => {
                    let Some((from, decoded)) =
                        decode_inbound(&bytes, &st.cfg.room_id, &st.cfg.room_key)
                    else {
                        continue;
                    };
                    let out = st.handle_decoded(decoded, from.as_deref(), &sink);
                    if !flush_frames(&mut writer, out.frames) {
                        break SessionEnd::Lost;
                    }
                    if let Some(end) = out.end {
                        break end;
                    }
                }
                Some(DirectRoomEvent::Event(DirectEvent::LinkClosed { reason, .. })) => {
                    if reason == REASON_DIRECT_RECONNECT_EXHAUSTED {
                        sink.emit(CollabEvent::DirectFailed(DirectErrorKind::ReconnectExhausted));
                        break SessionEnd::Terminal(DisconnectReason::Failed);
                    }
                    break SessionEnd::Lost;
                }
                Some(DirectRoomEvent::Event(DirectEvent::Reconnecting { attempt, max, .. })) => {
                    // o link é recriado com o material já trocado; ao reabrir, novo `ClientHello`
                    writer = None;
                    sync_transport_status(&mut status, TransportStatus::Connecting, &sink);
                    sink.emit(CollabEvent::DirectReconnecting { attempt, max });
                }
                Some(DirectRoomEvent::Event(DirectEvent::IceDisconnected { .. })) => {
                    // a rede mudou com o canal vivo: o ICE restart é sinalizado dentro do `sync`
                    let handle = handle.clone();
                    tokio::spawn(async move {
                        let _ = handle.restart_ice().await;
                    });
                }
                Some(_) => {}
            },
        }
    };
    connector.shutdown().await;
    match end {
        SessionEnd::Stopped => {}
        SessionEnd::RoomClosed => sink.emit(CollabEvent::RoomClosed),
        SessionEnd::Terminal(reason) => sink.emit(CollabEvent::Disconnected(reason)),
        SessionEnd::Lost => {
            sink.emit(CollabEvent::DirectFailed(DirectErrorKind::ConnectionLost));
            sink.emit(CollabEvent::Disconnected(DisconnectReason::Failed));
        }
    }
}
