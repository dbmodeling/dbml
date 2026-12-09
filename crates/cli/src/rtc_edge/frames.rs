//! Helpers puros de quadros do protocolo de sala usados pelos papéis do edge. O edge não decifra os
//! quadros de aplicação (`sync`/`awareness`): só olha a tag e o envelope (`FRAME_ROUTED`).

use std::collections::HashMap;
use std::time::Instant;

use collab::constants::{
    FRAME_CONTROL, FRAME_ENCRYPTED_FLAG, FRAME_SIGNAL, FRAME_SIGNAL_ENCRYPTED,
    MAX_SIGNAL_FRAME_BYTES,
};
use collab::hub::PeerLimiters;

use crate::constants::PEER_LIMITS_SCALE;
use collab::signal::{decode_signal_frame, encode_signal_frame};
use collab::{
    ControlMessage, DecodedFrame, NonceGenerator, PeerRole, RoomKey, SignalMessage, decode_frame,
    encode_routed_frame,
};

/// Tag crua (sem a flag de cifra) do quadro, se houver ao menos um byte.
#[must_use]
pub fn raw_tag(inner: &[u8]) -> Option<u8> {
    inner.first().map(|&header| header & !FRAME_ENCRYPTED_FLAG)
}

/// `Some(msg)` quando `inner` é um quadro de controle em claro (`Welcome`, `PeerJoined`, ...).
#[must_use]
pub fn peek_control(inner: &[u8], room_id: &str) -> Option<ControlMessage> {
    if raw_tag(inner) != Some(FRAME_CONTROL) {
        return None;
    }
    match decode_frame(inner, room_id, None) {
        Ok(DecodedFrame::Control(msg)) => Some(msg),
        _ => None,
    }
}

/// Decifra um `FRAME_SIGNAL` cifrado (`0x85`); `None` se for em claro, grande demais ou inválido.
#[must_use]
pub fn open_signal(inner: &[u8], room_id: &str, key: &RoomKey) -> Option<SignalMessage> {
    if inner.first() != Some(&FRAME_SIGNAL_ENCRYPTED) || inner.len() > MAX_SIGNAL_FRAME_BYTES {
        return None;
    }
    decode_signal_frame(inner, room_id, key).ok()
}

/// Cifra `msg` como `0x85` e o envolve em `FRAME_ROUTED(target, ...)`.
#[must_use]
pub fn routed_signal(
    target: &str,
    msg: &SignalMessage,
    room_id: &str,
    key: &RoomKey,
    nonces: &NonceGenerator,
) -> Option<Vec<u8>> {
    let frame = encode_signal_frame(msg, room_id, key, nonces).ok()?;
    encode_routed_frame(target, &frame).ok()
}

/// `true` quando o quadro é de sinalização (`0x05`/`0x85`).
#[must_use]
pub fn is_signal(inner: &[u8]) -> bool {
    raw_tag(inner) == Some(FRAME_SIGNAL)
}

/// Registro de limitadores por peer do Host-ponte. A política (papel, tag, tamanho e taxa) é a do
/// hub compartilhado ([`PeerLimiters`]): aqui só se guarda um limitador por `peer_id`.
#[derive(Default)]
pub struct LimiterBook {
    peers: HashMap<String, PeerLimiters>,
}

impl LimiterBook {
    /// Admite (ou não) um quadro de sinalização vindo do WS para `peer_id`.
    pub fn allow_signal(&mut self, peer_id: &str, now: Instant) -> bool {
        self.entry(peer_id, now).allow_signal(now)
    }

    /// Esquece o peer (saiu da sala).
    pub fn remove(&mut self, peer_id: &str) {
        self.peers.remove(peer_id);
    }

    /// Esquece todos (reconexão ao relay).
    pub fn clear(&mut self) {
        self.peers.clear();
    }

    /// Aplica a política do hub a um quadro vindo do `DataChannel` de `peer_id`. Devolve a tag crua
    /// aceita, ou `None` se o quadro deve ser descartado.
    pub fn check_rtc_frame(
        &mut self,
        peer_id: &str,
        role: PeerRole,
        inner: &[u8],
        now: Instant,
    ) -> Option<u8> {
        self.entry(peer_id, now).check_frame(role, inner, now)
    }

    fn entry(&mut self, peer_id: &str, now: Instant) -> &mut PeerLimiters {
        self.peers
            .entry(peer_id.to_string())
            .or_insert_with(|| PeerLimiters::new(PEER_LIMITS_SCALE, now))
    }
}
