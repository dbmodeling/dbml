//! Named constants for the ACP client runtime.

use std::time::Duration;

/// Maximum time to wait for an external ACP agent to complete `initialize` + `session/new`.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);

/// Handshake deadline for the first run of an `npx`/`uvx` agent: the runner still downloads
/// the package before the agent answers `initialize`.
pub const HANDSHAKE_TIMEOUT_FIRST_RUN: Duration = Duration::from_secs(180);

/// Commands that download the agent package on first use (see [`HANDSHAKE_TIMEOUT_FIRST_RUN`]).
pub const PACKAGE_RUNNER_COMMANDS: [&str; 2] = ["npx", "uvx"];

/// Prefix Windows puts on canonicalized paths (`\\?\C:\...`).
pub const VERBATIM_PREFIX: &str = r"\\?\";

/// Maximum time an agent may take to finish `authenticate`: the user logs in on a browser page,
/// so it is much longer than [`HANDSHAKE_TIMEOUT`].
pub const AUTHENTICATE_TIMEOUT: Duration = Duration::from_secs(300);

/// Maximum time to wait for the agent to answer `session/set_mode` or `session/set_config_option`.
pub const SET_MODE_TIMEOUT: Duration = Duration::from_secs(10);

/// Error shown when `Authenticate` names a method the agent did not offer.
pub const UNKNOWN_AUTH_METHOD_MESSAGE: &str = "The agent did not offer that authentication method.";

/// Error shown when a permission answer names a request that is not pending (already answered,
/// cancelled, or never asked).
pub const UNKNOWN_PERMISSION_MESSAGE: &str = "Esse pedido de permissão não está mais pendente.";

/// Error shown when a permission answer picks an option the agent did not offer.
pub const UNOFFERED_PERMISSION_OPTION_MESSAGE: &str =
    "A opção escolhida não estava entre as oferecidas pelo agente.";

/// `kind` of a permission option that allows the action once.
pub const PERMISSION_KIND_ALLOW_ONCE: &str = "allow_once";
/// `kind` of a permission option that allows the action from now on.
pub const PERMISSION_KIND_ALLOW_ALWAYS: &str = "allow_always";
/// `kind` of a permission option that refuses the action once.
pub const PERMISSION_KIND_REJECT_ONCE: &str = "reject_once";
/// `kind` of a permission option that refuses the action from now on.
pub const PERMISSION_KIND_REJECT_ALWAYS: &str = "reject_always";
/// `kind` of a permission option the client does not recognize.
pub const PERMISSION_KIND_OTHER: &str = "other";

/// Error shown when a mode or option change gets no answer within [`SET_MODE_TIMEOUT`].
pub const SET_MODE_TIMEOUT_MESSAGE: &str = "The agent did not answer the change in time.";

/// Grace period before forcefully terminating a child ACP process on shutdown.
pub const SHUTDOWN_GRACE_TIMEOUT: Duration = Duration::from_secs(3);

/// Capacity of the command channel from host UI to the ACP session task.
pub const COMMAND_CHANNEL_CAPACITY: usize = 64;

/// Capacity of the event channel from the ACP session task to the host UI.
pub const EVENT_CHANNEL_CAPACITY: usize = 256;

/// Error shown when a prompt is sent while another turn is still running (ACP allows one at a time).
pub const TURN_ALREADY_ACTIVE_MESSAGE: &str =
    "A reply is still in progress: wait for it to finish or cancel it first.";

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

/// Maximum time to open the connection to the download server.
pub const ACP_INSTALL_CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// Maximum time a download read may wait for more data. The download itself has no total
/// deadline (a slow link may take minutes); it only fails when the server stops sending.
pub const ACP_INSTALL_READ_TIMEOUT: Duration = Duration::from_secs(60);

/// Maximum archive size (in bytes) accepted when installing a binary ACP agent (1 GiB).
/// The largest agent in the registry today is 391 MiB; the margin absorbs growth.
pub const ACP_INSTALL_MAX_BYTES: u64 = 1024 * 1024 * 1024;

/// Size of the buffer used while streaming a download to disk.
pub const ACP_DOWNLOAD_CHUNK_BYTES: usize = 32 * 1024;

/// Name the downloaded file gets before its format is detected from the content.
pub const ACP_DOWNLOAD_FILE: &str = "archive.download";

/// Suffix of the directory an agent is installed into before the final rename; a leftover one
/// is an interrupted install and is deleted on the next attempt.
pub const ACP_PARTIAL_SUFFIX: &str = ".partial";

/// How deep below the install directory to look for the agent executable.
pub const ACP_FIND_BINARY_MAX_DEPTH: usize = 4;

/// Leading bytes of a zip archive.
pub const MAGIC_ZIP: &[u8] = b"PK\x03\x04";
/// Leading bytes of gzip, bzip2 and xz streams (a tar archive compressed with one of them).
pub const MAGIC_TAR_COMPRESSED: [&[u8]; 3] =
    [&[0x1F, 0x8B], b"BZh", &[0xFD, b'7', b'z', b'X', b'Z']];

/// Subdirectory under the OS cache dir where downloaded ACP agent binaries are extracted.
pub const ACP_CACHE_SUBDIR: &str = "acp-agents";

/// Manifest file recording ACP agent IDs that were already downloaded or prepared.
pub const ACP_INSTALLED_MANIFEST: &str = "installed.json";

/// File name under the OS config directory storing persisted ACP conversation sessions.
pub const ACP_SESSIONS_FILE: &str = "acp-sessions.json";

/// Infix of the name an unreadable `acp-sessions.json` is renamed to (followed by a Unix timestamp).
pub const ACP_SESSIONS_CORRUPT_INFIX: &str = ".corrupt-";

/// Maximum number of persisted ACP sessions kept in history.
pub const MAX_SAVED_SESSIONS: usize = 50;

/// Maximum time to wait for the user's shell to report its `PATH`.
pub const SHELL_PATH_TIMEOUT: Duration = Duration::from_secs(5);

/// Shell used to read `PATH` when `$SHELL` is not set.
pub const SHELL_FALLBACK: &str = "/bin/sh";

/// Registry keys holding the machine and user `PATH`, read again so a Node installed while the
/// app was open is found without restarting it (Windows).
pub const WINDOWS_PATH_REGISTRY_KEYS: [&str; 2] = [
    r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
    r"HKCU\Environment",
];

/// Registry value that holds the `PATH` list.
pub const WINDOWS_PATH_VALUE: &str = "Path";

/// Separator between the entries of a Windows `PATH`.
pub const WINDOWS_PATH_SEPARATOR: char = ';';

/// Bytes of the agent's stderr kept to explain why it died before the handshake (Windows).
#[cfg(windows)]
pub const STDERR_TAIL_BYTES: usize = 4096;

/// Size of each read while collecting the agent's stderr (Windows).
#[cfg(windows)]
pub const STDERR_READ_CHUNK_BYTES: usize = 1024;

/// Markers around the `PATH` printed by the user's shell (rc files may print other text).
pub const SHELL_PATH_START: &str = "__DBM_PATH_START__";
/// End marker matching [`SHELL_PATH_START`].
pub const SHELL_PATH_END: &str = "__DBM_PATH_END__";

/// Extensions `CreateProcess` can start, in lookup order (`.cmd` is how npm installs shims).
#[cfg(windows)]
pub const WINDOWS_EXECUTABLE_EXTENSIONS: [&str; 3] = ["exe", "cmd", "bat"];

/// Marker shown in the transcript for an image block the panel cannot render.
pub const IMAGE_BLOCK_PLACEHOLDER: &str = "[imagem]";

/// Marker shown in the transcript for an audio block the panel cannot play.
pub const AUDIO_BLOCK_PLACEHOLDER: &str = "[áudio]";

/// Plan entry status: the task has not started.
pub const STATUS_PENDING: &str = "pending";

/// Plan entry and tool call status: the task is running.
pub const STATUS_IN_PROGRESS: &str = "in_progress";

/// Plan entry and tool call status: the task finished.
pub const STATUS_COMPLETED: &str = "completed";
