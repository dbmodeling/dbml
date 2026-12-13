//! Named constants for the ACP client runtime.

use std::time::Duration;

/// Maximum time to wait for an external ACP agent to complete `initialize` + `session/new`.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);

/// Grace period before forcefully terminating a child ACP process on shutdown.
pub const SHUTDOWN_GRACE_TIMEOUT: Duration = Duration::from_secs(3);

/// Capacity of the command channel from host UI to the ACP session task.
pub const COMMAND_CHANNEL_CAPACITY: usize = 64;

/// Capacity of the event channel from the ACP session task to the host UI.
pub const EVENT_CHANNEL_CAPACITY: usize = 256;

/// Client name advertised during the ACP `initialize` handshake.
pub const CLIENT_NAME: &str = "db-modeling";

/// Sidecar filename suffix that ACP agents are forbidden from reading or writing (ADR-0002).
pub const LAYOUT_SIDECAR_SUFFIX: &str = ".layout.json";

/// Maximum file size (in bytes) served or accepted via ACP `fs/*` callbacks (4 MiB).
pub const MAX_FS_FILE_BYTES: usize = 4 * 1024 * 1024;

/// Official ACP Registry CDN index URL (`agentclientprotocol/registry`).
pub const ACP_REGISTRY_URL: &str =
    "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";

/// Fallback GitHub Releases URL for the ACP Registry index.
pub const ACP_REGISTRY_FALLBACK_URL: &str =
    "https://github.com/agentclientprotocol/registry/releases/latest/download/registry.json";

/// HTTP timeout when fetching the ACP Registry index.
pub const ACP_REGISTRY_TIMEOUT: Duration = Duration::from_secs(10);

/// Maximum size (in bytes) accepted for the ACP Registry JSON payload (2 MiB).
pub const ACP_REGISTRY_MAX_BYTES: u64 = 2 * 1024 * 1024;

/// HTTP timeout when downloading an ACP agent archive from the registry.
pub const ACP_INSTALL_TIMEOUT: Duration = Duration::from_secs(120);

/// Maximum archive size (in bytes) accepted when installing a binary ACP agent (256 MiB).
pub const ACP_INSTALL_MAX_BYTES: u64 = 256 * 1024 * 1024;

/// Subdirectory under the OS cache dir where downloaded ACP agent binaries are extracted.
pub const ACP_CACHE_SUBDIR: &str = "acp-agents";

/// Manifest file recording ACP agent IDs that were already downloaded or prepared.
pub const ACP_INSTALLED_MANIFEST: &str = "installed.json";

/// File name under the OS config directory storing persisted ACP conversation sessions.
pub const ACP_SESSIONS_FILE: &str = "acp-sessions.json";

/// Maximum number of persisted ACP sessions kept in history.
pub const MAX_SAVED_SESSIONS: usize = 50;

/// Maximum time to wait for the user's shell to report its `PATH`.
pub const SHELL_PATH_TIMEOUT: Duration = Duration::from_secs(5);

/// Shell used to read `PATH` when `$SHELL` is not set.
pub const SHELL_FALLBACK: &str = "/bin/sh";

/// Markers around the `PATH` printed by the user's shell (rc files may print other text).
pub const SHELL_PATH_START: &str = "__DBM_PATH_START__";
/// End marker matching [`SHELL_PATH_START`].
pub const SHELL_PATH_END: &str = "__DBM_PATH_END__";
