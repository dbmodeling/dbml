//! Cliente WebSocket (`tokio-tungstenite`) de uma sala Host/Relay, com reconexão por backoff.
//!
//! Terminal em 4401 (não autorizado), 4409 (sala cheia) e 4410 (sala encerrada); demais quedas
//! tentam de novo até [`COLLAB_RECONNECT_MAX_ATTEMPTS`]. Edições feitas offline vão para o
//! documento local e são empurradas com o estado completo assim que o `Welcome` chega.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use collab::constants::{
    AUTH_HANDSHAKE_TIMEOUT_MS, FRAME_ROUTED, FRAME_SYNC_STEP1, FRAME_SYNC_UPDATE, PROTOCOL_VERSION,
    WS_CLOSE_ROOM_CLOSED, WS_CLOSE_ROOM_FULL, WS_CLOSE_UNAUTHORIZED,
};
use collab::{
    CollabDoc, ControlMessage, DecodedFrame, NonceGenerator, PeerAwareness, PeerRole, RoomKey,
    decode_frame, decode_routed_frame, encode_control_frame, encode_data_frame,
    encode_routed_frame,
};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message as WsMsg;

use super::relay::{RelayAdmin, delete_room};
use super::sync::apply_local_edit;
use super::{
    BridgeCommand, CollabEvent, DisconnectReason, EventSink, RemotePeerView, full_state_update,
    local_table_pos,
};
use crate::constants::{
    COLLAB_DEFAULT_WS_ORIGIN, COLLAB_RECONNECT_BASE_MS, COLLAB_RECONNECT_MAX_ATTEMPTS,
    COLLAB_RECONNECT_MAX_MS, COLLAB_SCHEME_HTTP, COLLAB_SCHEME_HTTPS, COLLAB_SCHEME_WS,
    COLLAB_SCHEME_WSS, COLLAB_WS_ROOM_PREFIX, COLLAB_WS_ROOM_SUFFIX,
};

/// Tudo que a sessão de cliente possui.
pub(crate) struct ClientConfig {
    pub ws_url: String,
    pub room_id: String,
    pub token: String,
    pub display_name: String,
    pub room_key: RoomKey,
    pub nonces: NonceGenerator,
    pub doc: CollabDoc,
    /// Papel presumido antes do `Welcome` (Host via relay; convidado começa como Viewer).
    pub role: PeerRole,
    /// Host semeado = já hidratado; convidado só depois do primeiro `SyncStep2`.
    pub hydrated: bool,
    /// Links (Editor, Viewer) anunciados em `Connected` quando hospedando via relay.
    pub invite: Option<(String, String)>,
    /// Presente quando este cliente é o Host de uma sala no relay (encerra com `DELETE`).
    pub relay_admin: Option<RelayAdmin>,
}

/// Como uma sessão WebSocket terminou.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SessionEnd {
    /// Pedido local (Sair/Encerrar) ou a UI descartou a ponte.
    Stopped,
    /// O Host encerrou a sala.
    RoomClosed,
    /// Encerramento sem volta.
    Terminal(DisconnectReason),
    /// Queda de rede: tentar de novo.
    Lost,
}

/// Classifica o código de fechamento recebido do servidor.
pub(crate) fn close_end(code: Option<u16>) -> SessionEnd {
    match code {
        Some(WS_CLOSE_ROOM_CLOSED) => SessionEnd::RoomClosed,
        Some(WS_CLOSE_UNAUTHORIZED) => SessionEnd::Terminal(DisconnectReason::Unauthorized),
        Some(WS_CLOSE_ROOM_FULL) => SessionEnd::Terminal(DisconnectReason::RoomFull),
        _ => SessionEnd::Lost,
    }
}

/// Atraso da tentativa `attempt` (0, 1, ...): `BASE * 2^attempt`, limitado a `MAX`.
pub(crate) fn backoff_delay(attempt: u32) -> Duration {
    let factor = 1u64.checked_shl(attempt).unwrap_or(u64::MAX);
    Duration::from_millis(
        COLLAB_RECONNECT_BASE_MS
            .saturating_mul(factor)
            .min(COLLAB_RECONNECT_MAX_MS),
    )
}

fn to_ws_scheme(url: &str) -> String {
    let lower = url.to_ascii_lowercase();
    if lower.starts_with(COLLAB_SCHEME_HTTPS) {
        format!("{COLLAB_SCHEME_WSS}{}", &url[COLLAB_SCHEME_HTTPS.len()..])
    } else if lower.starts_with(COLLAB_SCHEME_HTTP) {
        format!("{COLLAB_SCHEME_WS}{}", &url[COLLAB_SCHEME_HTTP.len()..])
    } else {
        url.to_string()
    }
}

/// URL `ws(s)://.../ws/room/<id>`: o relay (aceita `.../ws/room` no fim) ou a origem do convite.
pub(crate) fn room_ws_url(room_id: &str, relay: Option<&str>, base_url: &str) -> String {
    if let Some(relay) = relay.filter(|r| !r.is_empty()) {
        let base = to_ws_scheme(relay.trim());
        let trimmed = base.trim_end_matches('/');
        if trimmed.ends_with(COLLAB_WS_ROOM_SUFFIX) {
            return format!("{trimmed}/{room_id}");
        }
        return format!("{trimmed}{COLLAB_WS_ROOM_PREFIX}{room_id}");
    }
    let origin = if base_url.is_empty() {
        COLLAB_DEFAULT_WS_ORIGIN.to_string()
    } else {
        to_ws_scheme(base_url)
    };
    format!(
        "{}{COLLAB_WS_ROOM_PREFIX}{room_id}",
        origin.trim_end_matches('/')
    )
}

/// Decodifica um frame recebido, desembrulhando `FRAME_ROUTED` (devolve a ORIGEM).
pub(crate) fn decode_inbound(
    bytes: &[u8],
    room_id: &str,
    room_key: &RoomKey,
) -> Option<(Option<String>, DecodedFrame)> {
    if bytes.first() == Some(&FRAME_ROUTED) {
        let (from, inner) = decode_routed_frame(bytes).ok()?;
        let decoded = decode_frame(inner, room_id, Some(room_key)).ok()?;
        Some((Some(from), decoded))
    } else {
        decode_frame(bytes, room_id, Some(room_key))
            .ok()
            .map(|decoded| (None, decoded))
    }
}

/// Resultado de processar um frame ou comando: frames a enviar e, talvez, o fim da sessão.
#[derive(Default)]
pub(crate) struct Outcome {
    pub frames: Vec<Vec<u8>>,
    pub end: Option<SessionEnd>,
}

impl Outcome {
    fn send(frame: Option<Vec<u8>>) -> Self {
        Self {
            frames: frame.into_iter().collect(),
            end: None,
        }
    }

    fn end(end: SessionEnd) -> Self {
        Self {
            frames: Vec::new(),
            end: Some(end),
        }
    }
}

/// Estado vivo do cliente, preservado entre reconexões.
pub(crate) struct ClientState {
    pub cfg: ClientConfig,
    pub peers: HashMap<String, RemotePeerView>,
    /// Último `seq` de edição local já incorporado ao documento.
    pub acked_seq: u64,
    welcomed: bool,
}

impl ClientState {
    pub(crate) fn new(cfg: ClientConfig) -> Self {
        Self {
            cfg,
            peers: HashMap::new(),
            acked_seq: 0,
            welcomed: false,
        }
    }

    fn can_publish(&self) -> bool {
        self.cfg.role.can_edit() && self.cfg.hydrated
    }

    fn encode(&self, tag: u8, payload: &[u8]) -> Option<Vec<u8>> {
        encode_data_frame(
            tag,
            &self.cfg.room_id,
            payload,
            Some(&self.cfg.room_key),
            &self.cfg.nonces,
        )
        .ok()
    }

    fn emit_text(&self, sink: &EventSink) {
        sink.emit(CollabEvent::RemoteDbml {
            text: self.cfg.doc.dbml_text(),
            acked_seq: self.acked_seq,
        });
    }

    fn emit_peers(&self, sink: &EventSink) {
        sink.emit(CollabEvent::PeersUpdated(
            self.peers.values().cloned().collect(),
        ));
    }

    /// Aplica um comando da UI ao documento; o frame só é enviado se houver conexão.
    pub(crate) fn apply_cmd(&mut self, cmd: BridgeCommand, sink: &EventSink) -> Outcome {
        match cmd {
            BridgeCommand::PushSource { base, next, seq } => {
                self.acked_seq = self.acked_seq.max(seq);
                if !self.can_publish() {
                    return Outcome::default();
                }
                let update = apply_local_edit(&self.cfg.doc, &base, &next);
                if self.cfg.doc.dbml_text() != next {
                    // havia edição remota que o editor não viu: devolve o texto mesclado
                    self.emit_text(sink);
                }
                Outcome::send(update.and_then(|u| self.encode(FRAME_SYNC_UPDATE, &u)))
            }
            BridgeCommand::PushTablePos { table, x, y } if self.can_publish() => Outcome::send(
                local_table_pos(&self.cfg.doc, &table, x, y)
                    .and_then(|u| self.encode(FRAME_SYNC_UPDATE, &u)),
            ),
            BridgeCommand::PushTablePos { .. } => Outcome::default(),
            BridgeCommand::Stop { .. } => Outcome::end(SessionEnd::Stopped),
        }
    }

    /// Trata um frame recebido do servidor.
    pub(crate) fn handle_decoded(
        &mut self,
        decoded: DecodedFrame,
        from: Option<&str>,
        sink: &EventSink,
    ) -> Outcome {
        match decoded {
            DecodedFrame::Control(ControlMessage::Welcome {
                role,
                peers: initial,
                ..
            }) => {
                self.cfg.role = role;
                self.welcomed = true;
                self.peers = initial
                    .into_iter()
                    .map(|p| {
                        (
                            p.peer_id.clone(),
                            RemotePeerView {
                                info: p,
                                awareness: None,
                            },
                        )
                    })
                    .collect();
                let (editor_url, viewer_url) = self.cfg.invite.clone().unzip();
                sink.emit(CollabEvent::Connected {
                    role,
                    editor_url,
                    viewer_url,
                });
                self.emit_peers(sink);
                let mut frames: Vec<Vec<u8>> = self
                    .encode(FRAME_SYNC_STEP1, &self.cfg.doc.encode_sync_step1())
                    .into_iter()
                    .collect();
                // reconexão (ou Host semeado): empurra o estado completo, inclusive o offline
                if self.can_publish()
                    && let Some(frame) = full_state_update(&self.cfg.doc)
                        .and_then(|u| self.encode(FRAME_SYNC_UPDATE, &u))
                {
                    frames.push(frame);
                }
                Outcome { frames, end: None }
            }
            DecodedFrame::Control(ControlMessage::PeerJoined { peer }) => {
                self.peers.insert(
                    peer.peer_id.clone(),
                    RemotePeerView {
                        info: peer,
                        awareness: None,
                    },
                );
                self.emit_peers(sink);
                Outcome::default()
            }
            DecodedFrame::Control(ControlMessage::PeerLeft { peer_id }) => {
                self.peers.remove(&peer_id);
                self.emit_peers(sink);
                Outcome::default()
            }
            DecodedFrame::Control(ControlMessage::HostDisconnected) => {
                sink.emit(CollabEvent::HostDisconnected);
                Outcome::default()
            }
            DecodedFrame::Control(ControlMessage::HostReconnected) => {
                sink.emit(CollabEvent::HostReconnected);
                Outcome::default()
            }
            DecodedFrame::Control(ControlMessage::RoomClosed { .. }) => {
                Outcome::end(SessionEnd::RoomClosed)
            }
            DecodedFrame::SyncUpdate(payload) => {
                if self.cfg.doc.apply_sync_update(&payload).is_ok() {
                    self.cfg.hydrated = true;
                    self.emit_text(sink);
                    sink.emit(CollabEvent::RemoteLayout(self.cfg.doc.export_layout()));
                }
                Outcome::default()
            }
            DecodedFrame::SyncStep1(payload) if self.can_publish() => Outcome::send(
                self.cfg
                    .doc
                    .handle_sync_step1(&payload)
                    .ok()
                    .and_then(|s2| self.encode(FRAME_SYNC_UPDATE, &s2))
                    // pedido roteado pelo relay: responde em unicast para a origem
                    .and_then(|frame| match from {
                        Some(origin) => encode_routed_frame(origin, &frame).ok(),
                        None => Some(frame),
                    }),
            ),
            DecodedFrame::Awareness(aw) => {
                if accept_awareness(&mut self.peers, from, aw) {
                    self.emit_peers(sink);
                }
                Outcome::default()
            }
            _ => Outcome::default(),
        }
    }
}

/// Aceita presença só via envelope roteado, com `aw.peer_id` igual à origem, de um peer já
/// conhecido e com `seq` estritamente crescente (anti-replay). Devolve `true` se aceitou.
pub(crate) fn accept_awareness(
    peers: &mut HashMap<String, RemotePeerView>,
    from: Option<&str>,
    aw: PeerAwareness,
) -> bool {
    if from != Some(aw.peer_id.as_str()) {
        return false;
    }
    let Some(entry) = peers.get_mut(&aw.peer_id) else {
        return false;
    };
    if entry
        .awareness
        .as_ref()
        .is_some_and(|prev| aw.seq <= prev.seq)
    {
        return false;
    }
    entry.awareness = Some(aw);
    true
}

/// Laço principal: sessões com reconexão por backoff até um fim terminal.
pub(crate) async fn run_ws_client(
    cfg: ClientConfig,
    mut cmd_rx: mpsc::Receiver<BridgeCommand>,
    sink: Arc<EventSink>,
) {
    let mut st = ClientState::new(cfg);
    let mut attempt: u32 = 0;
    let end = loop {
        st.welcomed = false;
        let end = run_session(&mut st, &mut cmd_rx, &sink).await;
        if end != SessionEnd::Lost {
            break end;
        }
        if st.welcomed {
            attempt = 0;
        }
        if attempt >= COLLAB_RECONNECT_MAX_ATTEMPTS {
            break SessionEnd::Terminal(DisconnectReason::GaveUp);
        }
        let delay = backoff_delay(attempt);
        attempt += 1;
        sink.emit(CollabEvent::Reconnecting { attempt });
        if wait_offline(&mut st, delay, &mut cmd_rx, &sink).await {
            break SessionEnd::Stopped;
        }
    };
    match end {
        SessionEnd::Stopped => {
            if let Some(admin) = st.cfg.relay_admin.take() {
                let _ = tokio::task::spawn_blocking(move || delete_room(&admin)).await;
            }
        }
        SessionEnd::RoomClosed => sink.emit(CollabEvent::RoomClosed),
        SessionEnd::Terminal(reason) => sink.emit(CollabEvent::Disconnected(reason)),
        SessionEnd::Lost => sink.emit(CollabEvent::Disconnected(DisconnectReason::GaveUp)),
    }
}

/// Espera o backoff ainda atendendo a UI: edições vão para o documento (offline). `true` = parar.
async fn wait_offline(
    st: &mut ClientState,
    delay: Duration,
    cmd_rx: &mut mpsc::Receiver<BridgeCommand>,
    sink: &EventSink,
) -> bool {
    let sleep = tokio::time::sleep(delay);
    tokio::pin!(sleep);
    loop {
        tokio::select! {
            () = &mut sleep => return false,
            cmd = cmd_rx.recv() => {
                let Some(cmd) = cmd else { return true };
                if st.apply_cmd(cmd, sink).end.is_some() {
                    return true;
                }
            }
        }
    }
}

async fn run_session(
    st: &mut ClientState,
    cmd_rx: &mut mpsc::Receiver<BridgeCommand>,
    sink: &EventSink,
) -> SessionEnd {
    let connect = tokio_tungstenite::connect_async(st.cfg.ws_url.as_str());
    let Ok(Ok((ws, _))) =
        tokio::time::timeout(Duration::from_millis(AUTH_HANDSHAKE_TIMEOUT_MS), connect).await
    else {
        return SessionEnd::Lost;
    };
    let (mut ws_tx, mut ws_rx) = ws.split();
    let hello = ControlMessage::ClientHello {
        protocol_version: PROTOCOL_VERSION,
        token: st.cfg.token.clone(),
        display_name: st.cfg.display_name.clone(),
    };
    let Ok(hello) = encode_control_frame(&hello) else {
        return SessionEnd::Terminal(DisconnectReason::Failed);
    };
    if ws_tx.send(WsMsg::Binary(hello.into())).await.is_err() {
        return SessionEnd::Lost;
    }
    loop {
        let outcome = tokio::select! {
            cmd = cmd_rx.recv() => match cmd {
                Some(cmd) => st.apply_cmd(cmd, sink),
                None => Outcome::end(SessionEnd::Stopped),
            },
            inbound = ws_rx.next() => match inbound {
                Some(Ok(WsMsg::Binary(bytes))) => {
                    match decode_inbound(&bytes, &st.cfg.room_id, &st.cfg.room_key) {
                        Some((from, decoded)) => st.handle_decoded(decoded, from.as_deref(), sink),
                        None => Outcome::default(),
                    }
                }
                Some(Ok(WsMsg::Close(frame))) => {
                    Outcome::end(close_end(frame.map(|f| u16::from(f.code))))
                }
                Some(Ok(_)) => Outcome::default(),
                Some(Err(_)) | None => Outcome::end(SessionEnd::Lost),
            },
        };
        for frame in outcome.frames {
            if ws_tx.send(WsMsg::Binary(frame.into())).await.is_err() {
                return SessionEnd::Lost;
            }
        }
        if let Some(end) = outcome.end {
            if end == SessionEnd::Stopped {
                let _ = ws_tx.close().await;
            }
            return end;
        }
    }
}
