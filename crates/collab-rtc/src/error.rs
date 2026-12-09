//! Typed error definitions for `crates/collab-rtc`.

use thiserror::Error;

/// Errors produced by WebRTC transport, UDP/STUN IO, SDP/ICE parsing, and `DataChannel` framing.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum CollabRtcError {
    /// Underlying `str0m` WebRTC engine error.
    #[error("WebRTC engine error: {0}")]
    Rtc(#[from] str0m::RtcError),

    /// SDP parsing or negotiation error from `str0m`.
    #[error("SDP error: {0}")]
    Sdp(#[from] str0m::error::SdpError),

    /// ICE candidate parsing or agent error from `str0m`.
    #[error("ICE error: {0}")]
    Ice(#[from] str0m::error::IceError),

    /// Network datagram parsing error from `str0m`.
    #[error("network packet error: {0}")]
    Net(#[from] str0m::error::NetError),

    /// UDP socket or DNS lookup IO error.
    #[error("UDP I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// Core collaborative protocol, crypto, signature, or chunking error.
    #[error("collaborative protocol error: {0}")]
    Collab(#[from] collab::CollabError),

    /// Malformed STUN packet, server URI, or STUN protocol failure.
    #[error("STUN error: {0}")]
    Stun(String),

    /// Invalid configuration parameter supplied to a Host or Guest RTC connector.
    #[error("invalid RTC configuration: {0}")]
    InvalidConfig(&'static str),

    /// OS cryptographic random number source failed.
    #[error("cryptographic RNG unavailable: {0}")]
    EntropyUnavailable(String),

    /// Missing `#k=` room key or `#h=` Host P-256 public key required for P2P (D4).
    #[error("missing room encryption key or Host P-256 public key")]
    MissingP2pCredentials,

    /// WebRTC upgrade or session aborted by peer or policy.
    #[error("WebRTC upgrade aborted: {0:?}")]
    Aborted(collab::AbortReason),

    /// Maximum peer or pending upgrade capacity exceeded.
    #[error("WebRTC capacity limit reached")]
    CapacityExceeded,

    /// Expected WebRTC `DataChannel` is closed or missing.
    #[error("WebRTC DataChannel is closed")]
    ChannelClosed,

    /// Remote SDP lacked required attributes or media lines.
    #[error("invalid remote SDP: {0}")]
    InvalidRemoteSdp(&'static str),

    /// `FRAME_CHUNK` (`0x06`) protocol violation on the `sync` `DataChannel`.
    #[error("DataChannel chunk protocol violation: {0}")]
    ChunkProtocol(&'static str),

    /// O `upgrade_id` da resposta não corresponde a nenhum convite direto pendente.
    #[error("convite desconhecido")]
    DirectInviteUnknown,

    /// O convite direto já foi consumido por uma resposta aceita (uso único).
    #[error("convite já usado")]
    DirectInviteAlreadyUsed,

    /// O convite direto passou de `DIRECT_INVITE_TTL_MS`; é preciso gerar um convite novo.
    #[error("convite expirado; gere um convite novo")]
    DirectInviteExpired,

    /// O link de convite não traz os campos da sala direta (`#o=`, `#os=`, `#h=` ou `#k=`).
    #[error("convite direto inválido: {0}")]
    InvalidDirectInvite(&'static str),

    /// Transport actor has already shut down.
    #[error("WebRTC transport shut down")]
    Shutdown,
}
