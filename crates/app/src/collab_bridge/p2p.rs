//! Helpers compartilhados de transporte P2P (`collab-rtc`) para Host embutido, Host via relay e convidado.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use collab::constants::{
    FRAME_ENCRYPTED_FLAG, FRAME_SIGNAL, FRAME_SIGNAL_ENCRYPTED, HOST_PEER_ID,
    MAX_SIGNAL_FRAME_BYTES, SIGNAL_RATE_PER_SEC,
};
use collab::hub::{
    DeliveryChannel, FrameReliability, OutboundFrame, PeerLimiters, PeerSink, RateWindow,
    split_routed,
};
use collab::upgrade::GuestUpgradeState;
use collab::{
    NonceGenerator, PeerRole, RoomKey, SignalMessage, encode_routed_frame, encode_signal_frame,
};
use collab_rtc::{HostRtcHandle, RtcWriter};

use super::{CollabEvent, EventSink, TransportStatus};
use crate::constants::{COLLAB_PEER_LIMITS_SCALE, COLLAB_RTC_SHUTDOWN_WAIT_MS};

/// Converte o estado sans-IO do conector WebRTC do convidado para o status exposto à UI.
pub(crate) const fn map_guest_state_to_status(state: GuestUpgradeState) -> TransportStatus {
    match state {
        GuestUpgradeState::Connected => TransportStatus::Rtc,
        GuestUpgradeState::Offering
        | GuestUpgradeState::WaitingAnswer
        | GuestUpgradeState::Connecting
        | GuestUpgradeState::Restarting => TransportStatus::Connecting,
        GuestUpgradeState::Idle | GuestUpgradeState::Fallback | GuestUpgradeState::Disabled => {
            TransportStatus::Ws
        }
    }
}

/// Atualiza `last` e emite [`CollabEvent::TransportStatusChanged`] somente quando o status muda.
pub(crate) fn sync_transport_status(
    last: &mut TransportStatus,
    next: TransportStatus,
    sink: &EventSink,
) {
    if *last != next {
        *last = next;
        sink.emit(CollabEvent::TransportStatusChanged(next));
    }
}

/// Aguarda o encerramento gracioso da task `collab-rtc` dentro de [`COLLAB_RTC_SHUTDOWN_WAIT_MS`].
pub(crate) async fn await_rtc_shutdown(task: tokio::task::JoinHandle<()>) {
    let _ = tokio::time::timeout(Duration::from_millis(COLLAB_RTC_SHUTDOWN_WAIT_MS), task).await;
}

/// Cifra `msg` como `FRAME_SIGNAL` (`0x85`) e o envolve em `FRAME_ROUTED(peer_id, ...)`.
pub(crate) fn encode_routed_signal(
    peer_id: &str,
    msg: &SignalMessage,
    room_id: &str,
    room_key: &RoomKey,
    nonces: &NonceGenerator,
) -> Option<Vec<u8>> {
    let signal_frame = encode_signal_frame(msg, room_id, room_key, nonces).ok()?;
    encode_routed_frame(peer_id, &signal_frame).ok()
}

/// `true` quando o frame (cru ou dentro de `FRAME_ROUTED`) carrega a tag `FRAME_SIGNAL` (`0x05`/`0x85`).
pub(crate) fn is_signal_frame(bytes: &[u8]) -> bool {
    let Some((_, inner)) = split_routed(bytes) else {
        return false;
    };
    inner
        .first()
        .is_some_and(|&header| (header & !FRAME_ENCRYPTED_FLAG) == FRAME_SIGNAL)
}

/// Extrai o payload cifrado `0x85` de um envelope direcionado ao Host embutido (`None` ou `"host"`).
pub(crate) fn extract_host_signal_bytes(bytes: &[u8]) -> Option<&[u8]> {
    let (target, inner) = split_routed(bytes)?;
    if target.is_some() && target.as_deref() != Some(HOST_PEER_ID) {
        return None;
    }
    let &header = inner.first()?;
    if header != FRAME_SIGNAL_ENCRYPTED || inner.len() > MAX_SIGNAL_FRAME_BYTES {
        return None;
    }
    Some(inner)
}

/// Limitadores por peer para sinalização WebRTC no Host embutido.
#[derive(Default)]
pub(crate) struct PeerSignalLimiters {
    windows: HashMap<String, RateWindow>,
}

impl PeerSignalLimiters {
    pub(crate) fn allow(&mut self, peer_id: &str, now: Instant) -> bool {
        self.windows
            .entry(peer_id.to_string())
            .or_insert_with(|| RateWindow::new(SIGNAL_RATE_PER_SEC, now))
            .allow(now)
    }

    pub(crate) fn remove(&mut self, peer_id: &str) {
        self.windows.remove(peer_id);
    }
}

/// Estado WebRTC do Host quando a sala é hospedada através de um relay externo (`enable_p2p: true`).
pub(crate) struct RelayHostRtc {
    pub handle: HostRtcHandle,
    rtc_writers: HashMap<String, RtcWriter>,
    limiters: HashMap<String, PeerLimiters>,
    last_status: TransportStatus,
}

impl RelayHostRtc {
    pub(crate) fn new(handle: HostRtcHandle) -> Self {
        Self {
            handle,
            rtc_writers: HashMap::new(),
            limiters: HashMap::new(),
            last_status: TransportStatus::Ws,
        }
    }

    pub(crate) fn attach_writer(&mut self, peer_id: String, writer: RtcWriter, sink: &EventSink) {
        self.rtc_writers.insert(peer_id, writer);
        self.sync_status(sink);
    }

    pub(crate) fn detach_writer(&mut self, peer_id: &str, sink: &EventSink) -> Option<RtcWriter> {
        let removed = self.rtc_writers.remove(peer_id);
        self.sync_status(sink);
        removed
    }

    pub(crate) fn remove_peer(&mut self, peer_id: &str, sink: &EventSink) {
        self.rtc_writers.remove(peer_id);
        self.limiters.remove(peer_id);
        self.sync_status(sink);
    }

    /// Reinicia o mapa de escritores RTC ao reconectar no relay WS; devolve os `peer_id`s antigos.
    pub(crate) fn take_all_peers(&mut self, sink: &EventSink) -> Vec<String> {
        let ids: Vec<String> = self.rtc_writers.keys().cloned().collect();
        self.rtc_writers.clear();
        self.limiters.clear();
        self.sync_status(sink);
        ids
    }

    pub(crate) fn check_ws_signal_policy(&mut self, peer_id: &str, now: Instant) -> bool {
        self.limiters
            .entry(peer_id.to_string())
            .or_insert_with(|| PeerLimiters::new(COLLAB_PEER_LIMITS_SCALE, now))
            .allow_signal(now)
    }

    /// Aplica a política do hub (`PeerLimiters::check_frame`: papel, tamanho, tag e taxa).
    pub(crate) fn check_rtc_frame_policy(
        &mut self,
        peer_id: &str,
        role: PeerRole,
        inner: &[u8],
        now: Instant,
    ) -> Option<u8> {
        self.limiters
            .entry(peer_id.to_string())
            .or_insert_with(|| PeerLimiters::new(COLLAB_PEER_LIMITS_SCALE, now))
            .check_frame(role, inner, now)
    }

    /// Envia um frame unicast via `DataChannel` para `peer_id`; `false` se não houver canal ou se a fila falhar.
    pub(crate) fn send_unicast(
        &mut self,
        peer_id: &str,
        bytes: Vec<u8>,
        reliability: FrameReliability,
        sink: &EventSink,
    ) -> bool {
        let Some(writer) = self.rtc_writers.get_mut(peer_id) else {
            return false;
        };
        let frame = OutboundFrame::Binary {
            bytes,
            reliability,
            channel: DeliveryChannel::Data,
        };
        if writer.try_send(frame).is_ok() {
            return true;
        }
        self.rtc_writers.remove(peer_id);
        self.sync_status(sink);
        false
    }

    /// Difunde `bytes` para todos os peers RTC exceto `exclude_peer_id`.
    /// Retorna os `peer_id`s cujo `RtcWriter` falhou (devem cair para WS com `SyncStep1`).
    pub(crate) fn broadcast_except(
        &mut self,
        exclude_peer_id: Option<&str>,
        bytes: &[u8],
        reliability: FrameReliability,
        sink: &EventSink,
    ) -> Vec<String> {
        let mut failed = Vec::new();
        for (peer_id, writer) in &mut self.rtc_writers {
            if exclude_peer_id == Some(peer_id.as_str()) {
                continue;
            }
            let frame = OutboundFrame::Binary {
                bytes: bytes.to_vec(),
                reliability,
                channel: DeliveryChannel::Data,
            };
            if writer.try_send(frame).is_err() {
                failed.push(peer_id.clone());
            }
        }
        for peer_id in &failed {
            self.rtc_writers.remove(peer_id);
        }
        if !failed.is_empty() {
            self.sync_status(sink);
        }
        failed
    }

    fn sync_status(&mut self, sink: &EventSink) {
        let next = if self.rtc_writers.is_empty() {
            TransportStatus::Ws
        } else {
            TransportStatus::Rtc
        };
        sync_transport_status(&mut self.last_status, next, sink);
    }
}
