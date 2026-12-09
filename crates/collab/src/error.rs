//! Error types for the collaborative CRDT, E2EE, and wire protocol layer.

use thiserror::Error;

/// Errors returned by `crates/collab` operations.
#[derive(Debug, Error)]
pub enum CollabError {
    /// OS cryptographic random source failed.
    #[error("cryptographic random generator unavailable: {0}")]
    EntropyUnavailable(String),

    /// Base64url E2EE room key is malformed or not 32 bytes.
    #[error("invalid room key: {0}")]
    InvalidKey(String),

    /// AES-256-GCM encryption failed.
    #[error("failed to encrypt frame")]
    EncryptFailed,

    /// AES-256-GCM decryption or authentication tag verification failed.
    #[error("failed to decrypt or authenticate frame")]
    DecryptFailed,

    /// An unencrypted sync or awareness frame arrived while E2EE is active.
    #[error("unencrypted frame (tag 0x{0:02x}) rejected while E2EE is active")]
    UnencryptedFrameRejected(u8),

    /// An encrypted frame arrived when no E2EE key is configured.
    #[error("encrypted frame (tag 0x{0:02x}) received without an active room key")]
    UnexpectedEncryptedFrame(u8),

    /// Wire frame is empty or shorter than required header/nonce/tag bytes.
    #[error("invalid frame length: {0} bytes")]
    InvalidFrameLength(usize),

    /// Wire frame exceeded the maximum permitted byte size for its type.
    #[error("frame exceeds maximum size ({actual} > {max} bytes)")]
    FrameTooLarge {
        /// Actual byte length received.
        actual: usize,
        /// Maximum permitted byte length.
        max: usize,
    },

    /// Wire frame header byte is not a known protocol tag.
    #[error("unknown frame tag: 0x{0:02x}")]
    InvalidFrameTag(u8),

    /// Envelope `FRAME_ROUTED` malformado (`peer_id` inválido ou frame interno proibido).
    #[error("invalid routed frame: {0}")]
    InvalidRoutedFrame(&'static str),

    /// A `FRAME_SYNC_STEP1` carried a non-`SyncStep1` payload, or vice versa.
    #[error("unexpected Yjs sync message variant for frame tag 0x{0:02x}")]
    UnexpectedSyncMessage(u8),

    /// A read-only Viewer attempted a mutating sync operation.
    #[error("viewer role is read-only and cannot emit document updates")]
    ReadOnlyViewer,

    /// A cursor, viewport, or table coordinate was `NaN`, `Infinity`, or non-positive zoom.
    #[error("non-finite or invalid coordinate: {0}")]
    NonFiniteCoordinate(&'static str),

    /// Invite link URL or `#room=...` fragment is missing required parameters.
    #[error("invalid invite link: {0}")]
    InvalidInviteLink(String),

    /// JSON serialization or deserialization failed.
    #[error("JSON serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    /// Failed to decode a `lib0` / Yjs v1 binary payload.
    #[error("Yjs binary decode error: {0}")]
    YrsDecode(String),
}
