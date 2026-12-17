#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Sala direta hospedada pelo servidor local: endpoints de convite/resposta e admissão pelo
//! `ClientHello` do canal `sync` (UDP em loopback, sem relay nem WebSocket de convidado).

use std::time::Duration;

use axum::http::StatusCode;
use collab::constants::PROTOCOL_VERSION;
use collab::hub::{DeliveryChannel, FrameReliability, OutboundFrame, PeerSink as _};
use collab::{ControlMessage, DecodedFrame, InviteLink, PeerRole, RoomKey, decode_frame};
use collab_rtc::{CollabRtcError, DirectEvent, DirectGuestConnector, DirectRoomEvent, RtcWriter};

use super::direct_error_response;
use crate::constants::{
    DIRECT_ERR_INVITE_EXPIRED, DIRECT_ERR_INVITE_INVALID, DIRECT_ERR_INVITE_LIMIT,
    DIRECT_ERR_INVITE_USED, DIRECT_ERR_NO_ROOM, DIRECT_ROOM_CLOSED_REASON,
};
use crate::room::RoomHub;

const EVENT_TIMEOUT: Duration = Duration::from_secs(15);
const BASE_URL: &str = "http://127.0.0.1:3000";

#[test]
fn erros_da_sala_direta_viram_status_e_codigo_estaveis() {
    assert_eq!(
        direct_error_response(&CollabRtcError::DirectInviteAlreadyUsed),
        (StatusCode::CONFLICT, DIRECT_ERR_INVITE_USED)
    );
    assert_eq!(
        direct_error_response(&CollabRtcError::DirectInviteExpired),
        (StatusCode::GONE, DIRECT_ERR_INVITE_EXPIRED)
    );
    assert_eq!(
        direct_error_response(&CollabRtcError::CapacityExceeded),
        (StatusCode::TOO_MANY_REQUESTS, DIRECT_ERR_INVITE_LIMIT)
    );
    assert_eq!(
        direct_error_response(&CollabRtcError::Shutdown),
        (StatusCode::GONE, DIRECT_ERR_NO_ROOM)
    );
    assert_eq!(
        direct_error_response(&CollabRtcError::DirectInviteUnknown),
        (StatusCode::BAD_REQUEST, DIRECT_ERR_INVITE_INVALID)
    );
}

#[tokio::test]
async fn sem_sala_direta_nao_ha_runtime() {
    let hub = RoomHub::default();
    assert!(hub.direct_runtime().is_none());
}

#[tokio::test]
async fn sala_direta_emite_convite_de_uso_unico_e_admite_o_convidado_pelo_client_hello() {
    let hub = RoomHub::default();
    let info = hub
        .start_direct_room(BASE_URL, Vec::new())
        .await
        .expect("start");
    assert!(info.editor_url.starts_with(BASE_URL));
    assert!(!info.editor_url.contains("&o="), "sem oferta no link fixo");
    let runtime = hub.direct_runtime().expect("runtime");
    assert_eq!(runtime.room_id, info.room_id);
    assert!(
        hub.get_room(&info.room_id).is_some(),
        "WS local entra por aqui"
    );

    let invite = runtime
        .create_invite(PeerRole::Editor)
        .await
        .expect("invite");
    assert_eq!(invite.role, "editor");
    assert!(invite.expires_in_ms > 0);
    let link = InviteLink::parse(&invite.link).expect("link");
    assert!(link.offer.is_some() && link.offer_sig.is_some() && link.host_key.is_some());
    let editor_token = link.token.clone();

    let (mut guest, answer) = DirectGuestConnector::start(&link, Vec::new(), true)
        .await
        .expect("guest start");
    runtime
        .accept_answer(answer.code.clone())
        .await
        .expect("accept answer");

    // Mesma resposta de novo: convite de uso único.
    let reused = runtime.accept_answer(answer.code.clone()).await;
    assert!(
        matches!(
            reused,
            Err(CollabRtcError::DirectInviteAlreadyUsed | CollabRtcError::DirectInviteUnknown)
        ),
        "resposta repetida deve ser recusada: {reused:?}"
    );

    let key = RoomKey::from_base64url(&info.key).expect("key");
    let mut writer = None;
    let welcome = tokio::time::timeout(EVENT_TIMEOUT, async {
        loop {
            match guest.recv_event().await.expect("ator do convidado parou") {
                DirectRoomEvent::Open { writer: mut w, .. } => {
                    let hello = collab::encode_control_frame(&ControlMessage::ClientHello {
                        protocol_version: PROTOCOL_VERSION,
                        token: editor_token.clone(),
                        display_name: "Convidado".into(),
                        capabilities: Vec::new(),
                    })
                    .expect("hello");
                    w.try_send(OutboundFrame::Binary {
                        bytes: hello,
                        reliability: FrameReliability::Reliable,
                        channel: DeliveryChannel::Data,
                    })
                    .expect("enviar hello");
                    writer = Some(w);
                }
                DirectRoomEvent::Event(DirectEvent::Frame { bytes, .. }) => {
                    if let Ok(DecodedFrame::Control(msg @ ControlMessage::Welcome { .. })) =
                        decode_frame(&bytes, &info.room_id, Some(&key))
                    {
                        break msg;
                    }
                }
                _ => {}
            }
        }
    })
    .await
    .expect("Welcome pelo DataChannel");
    let ControlMessage::Welcome { role, .. } = welcome else {
        unreachable!()
    };
    assert_eq!(role, PeerRole::Editor);
    assert!(writer.is_some());

    guest.shutdown().await;
    assert!(hub.stop_room(&info.room_id, "fim do teste"));
    assert!(
        hub.direct_runtime().is_none(),
        "parar a sala limpa o runtime"
    );
}

/// Entra na sala direta como Editor e espera o `Welcome`; devolve o convidado e a chave da sala.
async fn entrar_como_editor(
    runtime: &super::DirectRuntime,
    room_id: &str,
    key_b64: &str,
) -> (DirectGuestConnector, RoomKey, RtcWriter) {
    let invite = runtime
        .create_invite(PeerRole::Editor)
        .await
        .expect("invite");
    let link = InviteLink::parse(&invite.link).expect("link");
    let editor_token = link.token.clone();
    let (mut guest, answer) = DirectGuestConnector::start(&link, Vec::new(), true)
        .await
        .expect("guest start");
    runtime
        .accept_answer(answer.code)
        .await
        .expect("accept answer");
    let key = RoomKey::from_base64url(key_b64).expect("key");
    let mut writer = None;
    tokio::time::timeout(EVENT_TIMEOUT, async {
        loop {
            match guest.recv_event().await.expect("ator do convidado parou") {
                DirectRoomEvent::Open { writer: mut w, .. } => {
                    let hello = collab::encode_control_frame(&ControlMessage::ClientHello {
                        protocol_version: PROTOCOL_VERSION,
                        token: editor_token.clone(),
                        display_name: "Convidado".into(),
                        capabilities: Vec::new(),
                    })
                    .expect("hello");
                    w.try_send(OutboundFrame::Binary {
                        bytes: hello,
                        reliability: FrameReliability::Reliable,
                        channel: DeliveryChannel::Data,
                    })
                    .expect("enviar hello");
                    // o escritor precisa continuar vivo: soltá-lo derruba o link
                    writer = Some(w);
                }
                DirectRoomEvent::Event(DirectEvent::Frame { bytes, .. }) => {
                    if let Ok(DecodedFrame::Control(ControlMessage::Welcome { .. })) =
                        decode_frame(&bytes, room_id, Some(&key))
                    {
                        break;
                    }
                }
                _ => {}
            }
        }
    })
    .await
    .expect("Welcome pelo DataChannel");
    (guest, key, writer.expect("link aberto"))
}

#[tokio::test]
async fn encerrar_a_sala_direta_avisa_o_convidado_pelo_canal_p2p() {
    let hub = RoomHub::default();
    let info = hub
        .start_direct_room(BASE_URL, Vec::new())
        .await
        .expect("start");
    let runtime = hub.direct_runtime().expect("runtime");
    let (mut guest, key, _writer) = entrar_como_editor(&runtime, &info.room_id, &info.key).await;

    assert!(hub.stop_room(&info.room_id, DIRECT_ROOM_CLOSED_REASON));

    // O convidado direto não tem WebSocket: o aviso "encerrada pelo Host" precisa vir pelo canal P2P,
    // senão a UI só vê a queda do link ("conexão perdida").
    let closed = tokio::time::timeout(EVENT_TIMEOUT, async {
        loop {
            match guest.recv_event().await {
                Some(DirectRoomEvent::Event(DirectEvent::Frame { bytes, .. })) => {
                    if let Ok(DecodedFrame::Control(ControlMessage::RoomClosed { reason })) =
                        decode_frame(&bytes, &info.room_id, Some(&key))
                    {
                        break Some(reason);
                    }
                }
                Some(_) => {}
                None => break None,
            }
        }
    })
    .await
    .expect("o convidado deve receber RoomClosed antes de o link cair");
    assert_eq!(closed.as_deref(), Some(DIRECT_ROOM_CLOSED_REASON));
    guest.shutdown().await;
}
