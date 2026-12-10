#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! WebRTC `DataChannel` transport layer for DB Modeling Live Collaborative Rooms.
//!
//! Built on sans-IO `str0m` (`rust-crypto`) and Tokio UDP sockets with:
//! - Single dual-stack UDP socket per Host (`[::]:0` with `IPV6_V6ONLY = false` and IPv4 fallback)
//! - Multi-`Rtc` packet demultiplexing (`Rtc::accepts` + `ufrag` / `SocketAddr` fast paths)
//! - Minimal RFC 5389 STUN Binding Request / `XOR-MAPPED-ADDRESS` `srflx` discovery
//! - Browser mDNS `.local` ICE candidate filtering
//! - Sala direta sem servidor (D14): [`DirectHostRoom`] / [`DirectGuestConnector`] sobre os núcleos sans-IO
//!   [`DirectHostCore`] / [`DirectGuestCore`] (convite de uso único, TTL, keepalive STUN, ICE restart no `sync`)
//! - [`RtcHostAcceptor`] & [`RtcGuestConnector`] integrated with `collab::upgrade` and ECDSA P-256 verification
//! - [`RtcWriter`] & [`DataChannelPipe`] with `buffered_amount` backpressure and 16 KiB `FRAME_CHUNK` framing

pub mod constants;
pub mod direct;
pub mod direct_io;
mod dtls_provider;
pub mod error;
pub mod guest;
pub mod host;
mod rtc_util;
pub mod socket;
pub mod stun;
pub mod writer;

pub use direct::{
    DirectEvent, DirectGuestAnswer, DirectGuestCore, DirectHostConfig, DirectHostCore,
    DirectInvite, DirectInviteBook, LocalCandidates,
};
pub use direct_io::{
    DirectGuestConnector, DirectGuestHandle, DirectHandle, DirectHostHandle, DirectHostRoom,
    DirectRoomEvent,
};
pub use error::CollabRtcError;
pub use guest::{
    GuestRtcCommand, GuestRtcConfig, GuestRtcEvent, GuestRtcHandle, RtcGuestConnector,
};
pub use host::{HostRtcCommand, HostRtcConfig, HostRtcEvent, HostRtcHandle, RtcHostAcceptor};
pub use rtc_util::{extract_sdp_ice_ufrag, is_mdns_local_candidate, parse_remote_candidate};
pub use socket::{DualStackUdpSocket, canonicalize_addr};
pub use stun::{
    PendingStunQueries, StunHeader, StunTxId, build_binding_request, extract_stun_local_ufrag,
    generate_tx_id, is_stun_packet, parse_binding_response, parse_stun_header,
    parse_stun_server_host_port,
};
pub use writer::{DataChannelPipe, RtcWriter};

#[cfg(test)]
mod tests;
