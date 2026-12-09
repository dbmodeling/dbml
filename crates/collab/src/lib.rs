#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Transport-agnostic Yjs v1 wire-compatible CRDT and `AES-256-GCM` E2EE core for DB Modeling Live Rooms.
//!
//! This crate is strictly free of UI, async runtime, and OS API dependencies (ADR-0005).

pub mod constants;
pub mod crypto;
pub mod doc;
pub mod error;
pub mod protocol;

pub use crypto::{
    NonceGenerator, RoomKey, build_aad, constant_time_eq, generate_js_safe_client_id,
    generate_random_token, generate_room_id, nonce_from_parts, sha256_hex,
};
pub use doc::{
    AppliedSync, CollabDoc, GroupLayout, SidecarLayoutSnapshot, TablePos, normalize_eol,
};
pub use error::CollabError;
pub use protocol::{
    ControlMessage, DecodedFrame, InviteLink, PeerAwareness, PeerCursor, PeerInfo, PeerRole,
    PeerViewport, clamp_display_name, decode_frame, decode_routed_frame, encode_awareness_frame,
    encode_control_frame, encode_data_frame, encode_routed_frame, max_bytes_for_tag,
    peer_color_for_index,
};

#[cfg(test)]
mod tests;
