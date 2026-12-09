#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Sala direta completa (D14) sobre UDP em loopback: Host ↔ Convidado sem relay nem WebSocket,
//! com o hub real (`CollabHub::admit_direct_link`) fazendo a admissão pelo `ClientHello`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use collab::constants::{FRAME_SYNC_STEP1, PROTOCOL_VERSION, REASON_RTC_CLOSED};
use collab::hub::{
    CollabHub, DeliveryChannel, DirectAdmitError, FrameReliability, HostHubConfig, HubEvent,
    OutboundFrame, PeerSink, RoomTokenHashes, SinkError,
};
use collab::signal::HostIdentity;
use collab::{
    CollabDoc, ControlMessage, DecodedFrame, InviteLink, NonceGenerator, PeerRole, RoomKey,
    decode_frame, encode_control_frame, encode_data_frame,
};
use collab_rtc::{
    CollabRtcError, DirectEvent, DirectGuestConnector, DirectGuestHandle, DirectHostConfig,
    DirectHostHandle, DirectHostRoom, DirectRoomEvent, RtcWriter,
};

const ROOM: &str = "direct-loopback-room";
const EDITOR_TOKEN: &str = "editor-secret";
const VIEWER_TOKEN: &str = "viewer-secret";
const HOST_TOKEN: &str = "host-secret";
const INITIAL_DBML: &str = "Table users {\n  id int [pk]\n}\n";
const EVENT_TIMEOUT: Duration = Duration::from_secs(15);
const SHORT_TTL: Duration = Duration::from_millis(300);

/// Sink de WebSocket inerte: peers `rtc_only` nunca o usam.
struct InertWs;

impl PeerSink for InertWs {
    fn try_send(&mut self, _frame: OutboundFrame) -> Result<(), SinkError> {
        Err(SinkError::Closed)
    }
}

fn key() -> RoomKey {
    RoomKey::from_bytes([21; 32])
}

fn hello(token: &str) -> Vec<u8> {
    encode_control_frame(&ControlMessage::ClientHello {
        protocol_version: PROTOCOL_VERSION,
        token: token.into(),
        display_name: "Convidado".into(),
        capabilities: Vec::new(),
    })
    .expect("hello")
}

/// Host: ator da sala direta + hub real que admite cada link pelo primeiro frame.
struct HostSide {
    room: DirectHostRoom,
    handle: DirectHostHandle,
    hub: CollabHub<InertWs, RtcWriter>,
    tokens: RoomTokenHashes,
    waiting: HashMap<String, (Instant, RtcWriter)>,
    peers: HashMap<String, String>,
    identity: HostIdentity,
    admissions: Vec<Result<String, DirectAdmitError>>,
    seen: Vec<DirectEvent>,
}

impl HostSide {
    async fn start(ttl: Option<Duration>) -> Self {
        let identity = HostIdentity::generate().expect("identity");
        let mut config = DirectHostConfig::new(ROOM, key(), identity.clone());
        if let Some(ttl) = ttl {
            config.invite_ttl = ttl;
        }
        let room = DirectHostRoom::bind(config, Vec::new(), true)
            .await
            .expect("bind");
        let handle = room.handle();
        let doc = CollabDoc::from_initial(INITIAL_DBML, &collab::SidecarLayoutSnapshot::default())
            .expect("doc");
        let hub = CollabHub::new_host(
            HostHubConfig::cli(ROOM),
            doc,
            key(),
            NonceGenerator::new().expect("nonces"),
            Instant::now(),
        );
        Self {
            room,
            handle,
            hub,
            tokens: RoomTokenHashes::from_plaintext(HOST_TOKEN, EDITOR_TOKEN, VIEWER_TOKEN),
            waiting: HashMap::new(),
            peers: HashMap::new(),
            identity,
            admissions: Vec::new(),
            seen: Vec::new(),
        }
    }

    fn link_for(&self, token: &str, invite: &collab_rtc::DirectInvite) -> InviteLink {
        let mut link = InviteLink {
            base_url: String::new(),
            room_id: ROOM.into(),
            token: token.into(),
            key: Some(key().to_base64url()),
            relay: None,
            host_key: Some(self.identity.public_key().to_base64url()),
            offer: None,
            offer_sig: None,
        };
        invite.apply_to(&mut link);
        InviteLink::parse(&link.to_url()).expect("link roundtrip")
    }

    /// Processa um evento do ator como um adaptador real faria (admissão pelo primeiro frame).
    async fn handle_event(&mut self, ev: DirectRoomEvent) {
        match ev {
            DirectRoomEvent::Open {
                link_id,
                opened_at,
                writer,
            } => {
                self.waiting.insert(link_id, (opened_at, writer));
            }
            DirectRoomEvent::Event(DirectEvent::Frame { link_id, bytes }) => {
                if let Some((opened_at, writer)) = self.waiting.remove(&link_id) {
                    let admitted = self.hub.admit_direct_link(
                        &bytes,
                        &self.tokens,
                        opened_at,
                        Instant::now(),
                        InertWs,
                        writer,
                    );
                    match admitted {
                        Ok(out) => {
                            let peer = out.reply.peer_info.peer_id.clone();
                            self.handle
                                .set_role(link_id.clone(), out.reply.peer_info.role)
                                .await
                                .expect("role");
                            self.peers.insert(link_id, peer.clone());
                            self.admissions.push(Ok(peer));
                        }
                        Err(err) => {
                            self.admissions.push(Err(err));
                            self.handle
                                .close_link(link_id, REASON_RTC_CLOSED)
                                .await
                                .expect("close");
                        }
                    }
                } else if let Some(peer) = self.peers.get(&link_id).cloned() {
                    for hub_ev in self.hub.inbound_rtc_frame(&peer, &bytes, Instant::now()) {
                        if let HubEvent::CloseSlowPeer { .. } = hub_ev {
                            panic!("peer direto removido como lento");
                        }
                    }
                }
            }
            DirectRoomEvent::Event(other) => {
                if let DirectEvent::LinkClosed { link_id, .. } = &other
                    && let Some(peer) = self.peers.remove(link_id)
                {
                    self.hub
                        .detach_rtc_writer(&peer, REASON_RTC_CLOSED, Instant::now());
                }
                self.seen.push(other);
            }
            _ => {}
        }
    }

    /// Roda o laço do Host até `done` (ou estourar o tempo).
    async fn run_until(&mut self, done: impl Fn(&Self) -> bool) {
        let deadline = tokio::time::Instant::now() + EVENT_TIMEOUT;
        while !done(self) {
            let ev = tokio::time::timeout_at(deadline, self.room.recv_event())
                .await
                .expect("tempo esgotado esperando evento do Host")
                .expect("ator do Host parou");
            self.handle_event(ev).await;
        }
    }
}

/// Convidado: conector + escritor do link + decodificação dos frames recebidos.
struct GuestSide {
    connector: DirectGuestConnector,
    handle: DirectGuestHandle,
    writer: Option<RtcWriter>,
    frames: Vec<Vec<u8>>,
    seen: Vec<DirectEvent>,
}

impl GuestSide {
    async fn start(link: &InviteLink, host: &mut HostSide) -> (Self, String) {
        let (connector, answer) = DirectGuestConnector::start(link, Vec::new(), true)
            .await
            .expect("guest start");
        let handle = connector.handle();
        host.handle
            .accept_answer(answer.code.clone())
            .await
            .expect("accept answer");
        (
            Self {
                connector,
                handle,
                writer: None,
                frames: Vec::new(),
                seen: Vec::new(),
            },
            answer.code,
        )
    }

    async fn pump_once(&mut self, host: &mut HostSide) {
        // Alterna entre os dois lados para que nenhum fique sem ser servido.
        tokio::select! {
            ev = self.connector.recv_event() => {
                match ev.expect("ator do convidado parou") {
                    DirectRoomEvent::Open { writer, .. } => self.writer = Some(writer),
                    DirectRoomEvent::Event(DirectEvent::Frame { bytes, .. }) => self.frames.push(bytes),
                    DirectRoomEvent::Event(other) => self.seen.push(other),
                    _ => {}
                }
            }
            ev = host.room.recv_event() => {
                host.handle_event(ev.expect("ator do Host parou")).await;
            }
        }
    }

    async fn run_until(&mut self, host: &mut HostSide, done: impl Fn(&Self, &HostSide) -> bool) {
        let deadline = tokio::time::Instant::now() + EVENT_TIMEOUT;
        while !done(self, host) {
            tokio::time::timeout_at(deadline, self.pump_once(host))
                .await
                .unwrap_or_else(|_| {
                    panic!(
                        "tempo esgotado; guest.frames={} guest.seen={:?} host.seen={:?} admissions={:?}",
                        self.frames.len(),
                        self.seen,
                        host.seen,
                        host.admissions
                    )
                });
        }
    }

    fn send(&mut self, bytes: Vec<u8>) {
        self.writer
            .as_mut()
            .expect("link aberto")
            .try_send(OutboundFrame::Binary {
                bytes,
                reliability: FrameReliability::Reliable,
                channel: DeliveryChannel::Data,
            })
            .expect("enfileirar frame do convidado");
    }
}

fn as_welcome(bytes: &[u8]) -> Option<ControlMessage> {
    match decode_frame(bytes, ROOM, Some(&key())) {
        Ok(DecodedFrame::Control(msg @ ControlMessage::Welcome { .. })) => Some(msg),
        _ => None,
    }
}

#[tokio::test]
async fn direct_room_admits_guest_by_client_hello_syncs_document_and_survives_ice_restart() {
    let mut host = HostSide::start(None).await;
    let invite = host.handle.create_invite().await.expect("invite");
    assert!(invite.offer_b64.len() <= collab::constants::MAX_COMPACT_SDP_B64_CHARS);
    let link = host.link_for(EDITOR_TOKEN, &invite);

    let (mut guest, _code) = GuestSide::start(&link, &mut host).await;
    guest.run_until(&mut host, |g, _| g.writer.is_some()).await;

    // Primeiro frame do canal `sync`: ClientHello. O hub admite e responde Welcome pelo DC.
    guest.send(hello(EDITOR_TOKEN));
    guest
        .run_until(&mut host, |g, _| {
            g.frames.iter().any(|f| as_welcome(f).is_some())
        })
        .await;
    let welcome = guest
        .frames
        .iter()
        .find_map(|f| as_welcome(f))
        .expect("welcome");
    let ControlMessage::Welcome { role, peer_id, .. } = welcome else {
        unreachable!()
    };
    assert_eq!(role, PeerRole::Editor);
    assert_eq!(host.admissions, vec![Ok(peer_id.clone())]);
    assert_eq!(host.hub.peers().len(), 1);

    // SyncStep1 -> SyncStep2 pelo DataChannel: o convidado vê o documento da sala.
    let guest_doc = CollabDoc::with_client_id(77);
    let nonces = NonceGenerator::new().expect("nonces");
    let step1 = encode_data_frame(
        FRAME_SYNC_STEP1,
        ROOM,
        &guest_doc.encode_sync_step1(),
        Some(&key()),
        &nonces,
    )
    .expect("step1");
    guest.send(step1);
    guest
        .run_until(&mut host, |g, _| {
            g.frames.iter().any(|f| {
                matches!(
                    decode_frame(f, ROOM, Some(&key())),
                    Ok(DecodedFrame::SyncUpdate(_))
                )
            })
        })
        .await;
    for frame in &guest.frames {
        if let Ok(DecodedFrame::SyncUpdate(payload)) = decode_frame(frame, ROOM, Some(&key())) {
            guest_doc.apply_sync_update(&payload).expect("apply");
        }
    }
    assert_eq!(guest_doc.dbml_text(), INITIAL_DBML);

    // ICE restart sinalizado pelo próprio DataChannel (0x85), sem relay nem WebSocket.
    guest.handle.restart_ice().await.expect("restart");
    guest
        .run_until(&mut host, |g, h| {
            g.seen
                .iter()
                .any(|e| matches!(e, DirectEvent::IceRestarted { .. }))
                && h.seen
                    .iter()
                    .any(|e| matches!(e, DirectEvent::IceRestarted { .. }))
        })
        .await;

    // A sessão continua: um novo SyncStep1 ainda é respondido depois do restart.
    let before = guest.frames.len();
    let step1_again = encode_data_frame(
        FRAME_SYNC_STEP1,
        ROOM,
        &guest_doc.encode_sync_step1(),
        Some(&key()),
        &nonces,
    )
    .expect("step1");
    guest.send(step1_again);
    guest
        .run_until(&mut host, |g, _| g.frames.len() > before)
        .await;

    guest.connector.shutdown().await;
    host.room.shutdown().await;
}

#[tokio::test]
async fn reused_invite_is_refused_and_creates_no_second_connection() {
    let mut host = HostSide::start(None).await;
    let invite = host.handle.create_invite().await.expect("invite");
    let link = host.link_for(EDITOR_TOKEN, &invite);
    let (guest, code) = GuestSide::start(&link, &mut host).await;

    let err = host
        .handle
        .accept_answer(code)
        .await
        .expect_err("convite já consumido");
    assert!(matches!(err, CollabRtcError::DirectInviteAlreadyUsed));
    assert_eq!(err.to_string(), "convite já usado");

    guest.connector.shutdown().await;
    host.room.shutdown().await;
}

#[tokio::test]
async fn expired_invite_is_refused_with_clock_driven_ttl_and_notifies_the_adapter() {
    let mut host = HostSide::start(Some(SHORT_TTL)).await;
    let invite = host.handle.create_invite().await.expect("invite");
    let link = host.link_for(EDITOR_TOKEN, &invite);

    // O convidado responde a tempo, mas o usuário só cola o código depois do TTL.
    let (connector, answer) = DirectGuestConnector::start(&link, Vec::new(), true)
        .await
        .expect("guest start");
    tokio::time::sleep(SHORT_TTL + Duration::from_millis(250)).await;

    let err = host
        .handle
        .accept_answer(answer.code)
        .await
        .expect_err("expirado");
    assert!(
        matches!(err, CollabRtcError::DirectInviteExpired),
        "{err:?}"
    );
    assert!(err.to_string().contains("gere um convite novo"));
    host.run_until(|h| {
        h.seen
            .iter()
            .any(|e| matches!(e, DirectEvent::InviteExpired { .. }))
    })
    .await;
    assert!(host.hub.peers().is_empty());

    // Depois da expiração a vaga volta: um convite novo funciona.
    host.handle.create_invite().await.expect("convite novo");
    connector.shutdown().await;
    host.room.shutdown().await;
}

#[tokio::test]
async fn tampered_offer_is_refused_before_any_socket_is_opened() {
    let host = HostSide::start(None).await;
    let invite = host.handle.create_invite().await.expect("invite");
    let mut link = host.link_for(EDITOR_TOKEN, &invite);

    // Assinatura de outro Host.
    let impostor = HostIdentity::generate().expect("impostor");
    link.host_key = Some(impostor.public_key().to_base64url());
    let err = DirectGuestConnector::start(&link, Vec::new(), true)
        .await
        .expect_err("assinatura inválida");
    assert!(
        matches!(
            err,
            CollabRtcError::Collab(collab::CollabError::InvalidSignature)
        ),
        "{err:?}"
    );

    // Offer cifrado adulterado.
    let mut link = host.link_for(EDITOR_TOKEN, &invite);
    let mut chars: Vec<char> = link.offer.clone().expect("offer").chars().collect();
    let mid = chars.len() / 2;
    chars[mid] = if chars[mid] == 'A' { 'B' } else { 'A' };
    link.offer = Some(chars.into_iter().collect());
    assert!(
        DirectGuestConnector::start(&link, Vec::new(), true)
            .await
            .is_err()
    );
    host.room.shutdown().await;
}

#[tokio::test]
async fn wrong_token_or_host_token_in_client_hello_closes_the_link() {
    for (token, expected) in [
        ("nao-existe", DirectAdmitError::Unauthorized),
        (HOST_TOKEN, DirectAdmitError::HostRoleNotAllowed),
    ] {
        let mut host = HostSide::start(None).await;
        let invite = host.handle.create_invite().await.expect("invite");
        let link = host.link_for(EDITOR_TOKEN, &invite);
        let (mut guest, _) = GuestSide::start(&link, &mut host).await;
        guest.run_until(&mut host, |g, _| g.writer.is_some()).await;

        guest.send(hello(token));
        guest
            .run_until(&mut host, |g, h| {
                !h.admissions.is_empty()
                    && g.seen
                        .iter()
                        .any(|e| matches!(e, DirectEvent::LinkClosed { .. }))
            })
            .await;
        assert_eq!(host.admissions, vec![Err(expected)]);
        assert!(host.hub.peers().is_empty());
        guest.connector.shutdown().await;
        host.room.shutdown().await;
    }
}

#[tokio::test]
async fn viewer_over_direct_link_cannot_push_updates() {
    let mut host = HostSide::start(None).await;
    let invite = host.handle.create_invite().await.expect("invite");
    let link = host.link_for(VIEWER_TOKEN, &invite);
    let (mut guest, _) = GuestSide::start(&link, &mut host).await;
    guest.run_until(&mut host, |g, _| g.writer.is_some()).await;
    guest.send(hello(VIEWER_TOKEN));
    guest
        .run_until(&mut host, |g, _| {
            g.frames.iter().any(|f| as_welcome(f).is_some())
        })
        .await;

    // Um SyncUpdate (0x83) de Viewer é descartado pelo mesmo caminho do WebSocket.
    let doc = CollabDoc::with_client_id(5);
    let update = encode_data_frame(
        collab::constants::FRAME_SYNC_UPDATE,
        ROOM,
        &doc.apply_text_patch(0, 0, "-- hack\n", collab::constants::ORIGIN_LOCAL),
        Some(&key()),
        &NonceGenerator::new().expect("nonces"),
    )
    .expect("update");
    guest.send(update);
    let nonces = NonceGenerator::new().expect("nonces");
    let step1 = encode_data_frame(
        FRAME_SYNC_STEP1,
        ROOM,
        &CollabDoc::with_client_id(6).encode_sync_step1(),
        Some(&key()),
        &nonces,
    )
    .expect("step1");
    guest.send(step1);
    guest
        .run_until(&mut host, |g, _| {
            g.frames.iter().any(|f| {
                matches!(
                    decode_frame(f, ROOM, Some(&key())),
                    Ok(DecodedFrame::SyncUpdate(_))
                )
            })
        })
        .await;
    assert_eq!(host.hub.doc().expect("doc").dbml_text(), INITIAL_DBML);

    guest.connector.shutdown().await;
    host.room.shutdown().await;
}
