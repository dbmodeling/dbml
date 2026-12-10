//! Papel `direct-guest` do edge: convidado da sala direta. Consome o convite (verificando a
//! assinatura do Host antes de abrir qualquer socket), emite o código de resposta e, quando o Host o
//! aceita, liga o WS local da extensão ao `DataChannel` `sync` (todo o protocolo de sala, inclusive
//! `ClientHello`/`Welcome`, passa pelo canal; não há WebSocket nem fallback).

use std::collections::VecDeque;

use collab::InviteLink;
use collab::hub::{DeliveryChannel, OutboundFrame, PeerSink as _, classify_frame};
use collab_rtc::{DirectEvent, DirectGuestConnector, DirectRoomEvent, RtcWriter};
use tokio::sync::{oneshot, watch};

use super::control::{EdgeEvent, EdgeEvents, TransportStatus};
use super::io::LocalWs;
use crate::constants::{
    RTC_EDGE_CLOSE_DIRECT_LOST, RTC_EDGE_DIRECT_STOPPED_REASON, RTC_EDGE_ERR_INVALID_INVITE,
    RTC_EDGE_PENDING_LOCAL_FRAMES,
};

/// Verifica o convite, abre o socket e emite `direct_answer`. Devolve o conector para a sessão local.
///
/// # Errors
///
/// Convite inválido (assinatura, offer adulterado) ou falha de E/S; o evento `error` já foi emitido.
pub async fn start(
    invite: &InviteLink,
    stun: Vec<String>,
    events: &EdgeEvents,
) -> anyhow::Result<DirectGuestConnector> {
    match DirectGuestConnector::start(invite, stun, true).await {
        Ok((connector, answer)) => {
            events.emit(EdgeEvent::DirectAnswer {
                code: answer.code,
                upgrade_id: answer.upgrade_id,
            });
            Ok(connector)
        }
        Err(err) => {
            events.emit(EdgeEvent::error(
                RTC_EDGE_ERR_INVALID_INVITE,
                err.to_string(),
            ));
            Err(anyhow::anyhow!("convite direto recusado: {err}"))
        }
    }
}

/// Sessão local única: bombeia quadros entre o WS local e o `DataChannel`.
pub async fn run_session(
    pending_connector: oneshot::Receiver<DirectGuestConnector>,
    mut local: LocalWs,
    events: &EdgeEvents,
    mut shutdown: watch::Receiver<bool>,
) {
    let connector = tokio::select! {
        ready = pending_connector => ready.ok(),
        _ = shutdown.changed() => None,
    };
    let Some(mut connector) = connector else {
        return;
    };
    let handle = connector.handle();
    let mut writer: Option<RtcWriter> = None;
    let mut pending: VecDeque<Vec<u8>> = VecDeque::new();
    // Primeiro quadro da extensão (o `ClientHello`): reenviado quando uma retentativa reabre o
    // link, porque o Host recomeça a sessão daquele convidado.
    let mut hello: Option<Vec<u8>> = None;
    let mut reopening = false;
    loop {
        tokio::select! {
            _ = shutdown.changed() => break,
            frame = local.recv() => match frame {
                Some(bytes) => {
                    if hello.is_none() {
                        hello = Some(bytes.clone());
                    }
                    match writer.as_mut() {
                        Some(w) => send(w, bytes),
                        None if pending.len() < RTC_EDGE_PENDING_LOCAL_FRAMES => pending.push_back(bytes),
                        None => {}
                    }
                }
                None => break,
            },
            ev = connector.recv_event() => match ev {
                None => {
                    events.emit(EdgeEvent::DirectClosed { reason: RTC_EDGE_DIRECT_STOPPED_REASON.to_string() });
                    local.close(RTC_EDGE_CLOSE_DIRECT_LOST, RTC_EDGE_DIRECT_STOPPED_REASON).await;
                    return;
                }
                Some(DirectRoomEvent::Open { writer: mut w, .. }) => {
                    let reopened = std::mem::take(&mut reopening);
                    if reopened && let Some(hello) = hello.clone() {
                        send(&mut w, hello);
                    }
                    while let Some(bytes) = pending.pop_front() {
                        send(&mut w, bytes);
                    }
                    writer = Some(w);
                    events.emit(EdgeEvent::Transport { via: TransportStatus::Rtc });
                    if reopened {
                        // quadros em trânsito na queda se perderam: a extensão reconcilia o Y.Doc
                        events.emit(EdgeEvent::Reconcile);
                    }
                }
                Some(DirectRoomEvent::Event(DirectEvent::Reconnecting { attempt, max, .. })) => {
                    writer = None;
                    reopening = true;
                    events.emit(EdgeEvent::DirectReconnecting { attempt, max });
                    events.emit(EdgeEvent::Transport { via: TransportStatus::Connecting });
                }
                Some(DirectRoomEvent::Event(DirectEvent::Frame { bytes, .. })) => {
                    if !local.send(bytes).await {
                        break;
                    }
                }
                Some(DirectRoomEvent::Event(DirectEvent::LinkClosed { reason, .. })) => {
                    events.emit(EdgeEvent::DirectClosed { reason: reason.to_string() });
                    local.close(RTC_EDGE_CLOSE_DIRECT_LOST, reason).await;
                    connector.shutdown().await;
                    return;
                }
                Some(DirectRoomEvent::Event(DirectEvent::IceDisconnected { .. })) => {
                    let handle = handle.clone();
                    tokio::spawn(async move {
                        let _ = handle.restart_ice().await;
                    });
                }
                Some(_) => {}
            },
        }
    }
    connector.shutdown().await;
}

/// Todo quadro (inclusive o `ClientHello`) segue pelo canal de dados; só a confiabilidade varia.
fn send(writer: &mut RtcWriter, bytes: Vec<u8>) {
    let (reliability, _) = classify_frame(&bytes);
    let _ = writer.try_send(OutboundFrame::Binary {
        bytes,
        reliability,
        channel: DeliveryChannel::Data,
    });
}
