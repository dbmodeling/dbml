//! Typed errors for the ACP client runtime.

use std::path::PathBuf;

/// Errors returned by the ACP client runtime and workspace guardrails.
#[derive(Debug, thiserror::Error)]
pub enum AcpError {
    /// No agent executable command was configured.
    #[error("no ACP agent command configured")]
    MissingCommand,

    /// The workspace root path could not be canonicalized.
    #[error("invalid workspace root `{path}`: {source}")]
    InvalidWorkspaceRoot {
        /// Path that failed canonicalization.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },

    /// A requested file path escaped the active workspace root.
    #[error("path `{path}` is outside the active workspace")]
    PathOutsideWorkspace {
        /// Rejected path.
        path: PathBuf,
    },

    /// A requested file path targeted a protected `.layout.json` sidecar file.
    #[error("access to layout sidecar `{path}` is forbidden")]
    ForbiddenSidecarAccess {
        /// Rejected sidecar path.
        path: PathBuf,
    },

    /// A file read or write exceeded the configured byte limit.
    #[error("file `{path}` exceeds maximum allowed size of {max_bytes} bytes")]
    FileTooLarge {
        /// Path of the oversized file.
        path: PathBuf,
        /// Configured limit in bytes.
        max_bytes: usize,
    },

    /// Underlying filesystem I/O failure.
    #[error("filesystem error for `{path}`: {source}")]
    Io {
        /// Path associated with the failure.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },

    /// The ACP session task has already exited or disconnected.
    #[error("ACP session is disconnected")]
    Disconnected,

    /// The ACP handshake timed out.
    #[error("ACP handshake timed out")]
    HandshakeTimeout,

    /// The user cancelled an agent installation in progress.
    #[error("agent installation cancelled")]
    Cancelled,

    /// Protocol or transport error from the ACP SDK.
    #[error("ACP protocol error: {0}")]
    Protocol(String),
}
