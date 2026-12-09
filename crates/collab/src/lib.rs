#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Transport-agnostic Yjs v1 wire-compatible CRDT and `AES-256-GCM` E2EE core for DB Modeling Live Rooms.
//!
//! This crate is strictly free of UI, async runtime, and OS API dependencies (ADR-0005).

pub mod chunk;
pub mod compact_sdp;
pub mod constants;
pub mod crypto;
pub mod doc;
pub mod error;
pub mod hub;
pub mod protocol;
pub mod signal;
pub mod upgrade;

#[cfg(any(test, feature = "conformance"))]
pub mod conformance;

pub use chunk::{Chunker, Reassembler, chunk_frame};
pub use compact_sdp::{
    CandidateKind, CompactCandidate, CompactIp, CompactSdp, CompactSetup, DirectAnswer,
    DirectOffer, SdpKind, derive_direct_upgrade_id, sealed_b64_len,
};
pub use crypto::{
    NonceGenerator, RoomKey, build_aad, constant_time_eq, generate_js_safe_client_id,
    generate_random_token, generate_room_id, nonce_from_parts, sha256_hex,
};
pub use doc::{
    AppliedSync, CollabDoc, GroupLayout, SidecarLayoutSnapshot, TablePos, normalize_eol,
};
pub use error::CollabError;
pub use hub::{
    AuthenticatedHello, CollabHub, DeliveryChannel, DirectAdmitError, FrameReliability,
    HostAwarenessUpdate, HostHubConfig, HubEvent, JoinOutcome, JoinReply, JoinRequest, NoRtcSink,
    OutboundFrame, PeerLimiters, PeerSink, PeerSlot, RateWindow, RoomActivitySnapshot,
    RoomTokenHashes, SinkError, TransportPath, authenticate_client_hello, check_peer_frame_policy,
    classify_frame, split_routed,
};
pub use protocol::{
    ControlMessage, DecodedFrame, InviteLink, PeerAwareness, PeerCursor, PeerInfo, PeerRole,
    PeerViewport, TransportVia, clamp_display_name, decode_forwarded_frame, decode_frame,
    decode_routed_frame, encode_awareness_frame, encode_control_frame, encode_data_frame,
    encode_forwarded_frame, encode_routed_frame, max_bytes_for_tag, peer_color_for_index,
    sanitize_capabilities,
};
pub use signal::{
    AbortReason, HostIdentity, HostPublicKey, SignalMessage, decode_signal_frame,
    encode_signal_frame, generate_upgrade_id, sign_answer, sign_direct_offer, verify_answer,
    verify_direct_offer,
};
pub use upgrade::{
    GuestAction, GuestEvent, GuestUpgrade, GuestUpgradeConfig, GuestUpgradeState, HostAction,
    HostEvent, HostUpgrade, HostUpgradeConfig,
};

#[cfg(test)]
mod tests;
