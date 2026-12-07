//! Bridge between the Desktop GPUI shell and `acp_client` runtime.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use acp_client::{
    AcpError, AcpSessionHandle, AgentCommand, AgentEvent, AgentProfile, ConfigOptionDto,
    ConnectionState, DiscoveredAgent, InstallProgressDto, PermissionDecision, PermissionOptionDto,
    SavedAcpSession, SavedChatMessage, SchemaContext, SessionModeDto, WorkspaceFileHooks,
    delete_saved_session, discover_agents, load_saved_sessions, now_unix_secs, spawn_acp_session,
    upsert_saved_session,
};
use tokio::sync::mpsc;

use crate::constants::ACP_RUNTIME_WORKER_THREADS;

static ACP_RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

fn runtime() -> Result<&'static tokio::runtime::Runtime, AcpError> {
    if let Some(rt) = ACP_RUNTIME.get() {
        return Ok(rt);
    }
    let built = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(ACP_RUNTIME_WORKER_THREADS)
        .enable_all()
        .build()
        .map_err(|err| AcpError::Protocol(format!("failed to start ACP runtime: {err}")))?;
    Ok(ACP_RUNTIME.get_or_init(|| built))
}

/// Role of a message rendered in the Desktop Agent Panel transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatRole {
    User,
    Assistant,
    Thought,
    Tool { id: String, status: String },
    Error,
}

/// Single entry in the Agent Panel conversation transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatEntry {
    pub role: ChatRole,
    pub text: String,
}

/// Pending ACP permission prompt awaiting user resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingPermission {
    pub request_id: String,
    pub title: String,
    pub options: Vec<PermissionOptionDto>,
    pub resolved: bool,
}

/// Shared buffer state allowing ACP `fs/*` callbacks to read/write the active `.dbml` buffer.
#[derive(Debug, Default)]
pub struct ActiveDocBuffer {
    pub canonical_path: Option<PathBuf>,
    pub text: String,
    pub pending_writes: Vec<(PathBuf, String)>,
}

/// [`WorkspaceFileHooks`] implementation routing active `.dbml` file I/O to [`ActiveDocBuffer`].
pub struct HostBufferHooks {
    shared: Arc<Mutex<ActiveDocBuffer>>,
}

impl HostBufferHooks {
    pub fn new(shared: Arc<Mutex<ActiveDocBuffer>>) -> Self {
        Self { shared }
    }
}

impl WorkspaceFileHooks for HostBufferHooks {
    fn read_text_file(&self, canonical_path: &Path) -> Result<Option<String>, AcpError> {
        let guard = self
            .shared
            .lock()
            .map_err(|_| AcpError::Protocol("active buffer lock poisoned".to_owned()))?;
        if guard.canonical_path.as_deref() == Some(canonical_path) {
            return Ok(Some(guard.text.clone()));
        }
        Ok(None)
    }

    fn write_text_file(&self, canonical_path: &Path, content: &str) -> Result<bool, AcpError> {
        let mut guard = self
            .shared
            .lock()
            .map_err(|_| AcpError::Protocol("active buffer lock poisoned".to_owned()))?;
        if guard.canonical_path.as_deref() == Some(canonical_path) {
            content.clone_into(&mut guard.text);
            guard
                .pending_writes
                .push((canonical_path.to_path_buf(), content.to_owned()));
            return Ok(true);
        }
        Ok(false)
    }
}

/// Desktop ACP session controller and transcript state.
pub struct AcpBridge {
    pub state: ConnectionState,
    pub session_id: Option<String>,
    pub agent_name: Option<String>,
    pub discovered_agents: Vec<DiscoveredAgent>,
    pub install_progress: Option<InstallProgressDto>,
    pub saved_sessions: Vec<SavedAcpSession>,
    pub active_thread_id: Option<String>,
    pub active_agent_id: Option<String>,
    pub active_profile: Option<AgentProfile>,
    pub modes: Vec<SessionModeDto>,
    pub current_mode_id: Option<String>,
    pub config_options: Vec<ConfigOptionDto>,
    pub messages: Vec<ChatEntry>,
    pub pending_permissions: Vec<PendingPermission>,
    pub last_error: Option<String>,
    handle: Option<AcpSessionHandle>,
    events_rx: Option<mpsc::Receiver<AgentEvent>>,
    shared_doc: Arc<Mutex<ActiveDocBuffer>>,
}

impl Default for AcpBridge {
    fn default() -> Self {
        Self {
            state: ConnectionState::Disconnected,
            session_id: None,
            agent_name: None,
            discovered_agents: discover_agents(),
            install_progress: None,
            saved_sessions: load_saved_sessions(),
            active_thread_id: None,
            active_agent_id: None,
            active_profile: None,
            modes: Vec::new(),
            current_mode_id: None,
            config_options: Vec::new(),
            messages: Vec::new(),
            pending_permissions: Vec::new(),
            last_error: None,
            handle: None,
            events_rx: None,
            shared_doc: Arc::new(Mutex::new(ActiveDocBuffer::default())),
        }
    }
}

impl AcpBridge {
    /// Updates the active document snapshot exposed to ACP `fs/read_text_file` callbacks.
    pub fn sync_active_doc(&self, path: Option<&Path>, text: &str) {
        let canonical = path.and_then(|p| std::fs::canonicalize(p).ok());
        if let Ok(mut guard) = self.shared_doc.lock() {
            guard.canonical_path = canonical;
            guard.text.clear();
            guard.text.push_str(text);
        }
    }

    /// Drains any `.dbml` writes queued by the ACP agent for the active document.
    pub fn take_pending_writes(&self) -> Vec<(PathBuf, String)> {
        self.shared_doc
            .lock()
            .map(|mut guard| std::mem::take(&mut guard.pending_writes))
            .unwrap_or_default()
    }

    /// Refreshes the list of installed / Zed-configured external ACP agents.
    pub fn refresh_discovered_agents(&mut self) {
        self.discovered_agents = discover_agents();
    }

    /// Starts a new ACP session using `profile` rooted at `workspace_root`.
    pub fn connect(
        &mut self,
        profile: &AgentProfile,
        workspace_root: &Path,
    ) -> Result<(), AcpError> {
        self.connect_with_history(profile, workspace_root, None, Vec::new())
    }

    /// Connects to `profile`, optionally preserving an existing `thread_id` and `messages`.
    pub fn connect_with_history(
        &mut self,
        profile: &AgentProfile,
        workspace_root: &Path,
        thread_id: Option<String>,
        existing_messages: Vec<ChatEntry>,
    ) -> Result<(), AcpError> {
        self.disconnect();
        self.messages = existing_messages;
        let rt = runtime()?;
        let _guard = rt.enter();
        let hooks = Arc::new(HostBufferHooks::new(Arc::clone(&self.shared_doc)));
        let (handle, rx) = spawn_acp_session(profile, workspace_root, hooks)?;
        self.handle = Some(handle);
        self.events_rx = Some(rx);
        self.state = ConnectionState::Connecting;
        self.active_profile = Some(profile.clone());
        self.active_thread_id =
            Some(thread_id.unwrap_or_else(|| format!("thread-{}", now_unix_secs())));
        self.agent_name = if profile.label.is_empty() {
            Some(profile.command.clone())
        } else {
            Some(profile.label.clone())
        };
        self.last_error = None;
        self.persist_active_session();
        Ok(())
    }

    /// Saves the active thread to `acp-sessions.json` so it can be resumed later.
    pub fn persist_active_session(&mut self) {
        let (Some(id), Some(profile)) = (&self.active_thread_id, &self.active_profile) else {
            return;
        };
        let title = self
            .messages
            .iter()
            .find(|m| m.role == ChatRole::User)
            .map(|m| {
                let first_line = m.text.lines().next().unwrap_or("").trim();
                let mut truncated: String = first_line.chars().take(48).collect();
                if first_line.chars().count() > 48 {
                    truncated.push('…');
                }
                truncated
            })
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| {
                let name = if profile.label.is_empty() {
                    profile.command.as_str()
                } else {
                    profile.label.as_str()
                };
                format!("New {name} Thread")
            });

        let messages = self
            .messages
            .iter()
            .map(|m| match &m.role {
                ChatRole::User => SavedChatMessage {
                    role: "user".to_owned(),
                    text: m.text.clone(),
                    tool_status: None,
                },
                ChatRole::Assistant => SavedChatMessage {
                    role: "assistant".to_owned(),
                    text: m.text.clone(),
                    tool_status: None,
                },
                ChatRole::Thought => SavedChatMessage {
                    role: "thought".to_owned(),
                    text: m.text.clone(),
                    tool_status: None,
                },
                ChatRole::Tool { status, .. } => SavedChatMessage {
                    role: "tool".to_owned(),
                    text: m.text.clone(),
                    tool_status: Some(status.clone()),
                },
                ChatRole::Error => SavedChatMessage {
                    role: "error".to_owned(),
                    text: m.text.clone(),
                    tool_status: None,
                },
            })
            .collect();

        upsert_saved_session(
            &mut self.saved_sessions,
            SavedAcpSession {
                id: id.clone(),
                title,
                profile: profile.clone(),
                updated_at_secs: now_unix_secs(),
                messages,
            },
        );
    }

    /// Removes a saved session from disk and memory.
    pub fn delete_session(&mut self, session_id: &str) {
        delete_saved_session(&mut self.saved_sessions, session_id);
        if self.active_thread_id.as_deref() == Some(session_id) {
            self.disconnect();
            self.messages.clear();
            self.active_thread_id = None;
            self.active_profile = None;
        }
    }

    /// Converts saved messages back into live [`ChatEntry`] items for resuming a thread.
    #[must_use]
    pub fn restore_messages(saved: &[SavedChatMessage]) -> Vec<ChatEntry> {
        saved
            .iter()
            .enumerate()
            .map(|(idx, m)| {
                let role = match m.role.as_str() {
                    "user" => ChatRole::User,
                    "thought" => ChatRole::Thought,
                    "tool" => ChatRole::Tool {
                        id: format!("saved-tool-{idx}"),
                        status: m.tool_status.clone().unwrap_or_default(),
                    },
                    "error" => ChatRole::Error,
                    _ => ChatRole::Assistant,
                };
                ChatEntry {
                    role,
                    text: m.text.clone(),
                }
            })
            .collect()
    }

    /// Disconnects any active ACP session and clears pending permission prompts.
    pub fn disconnect(&mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.try_send(AgentCommand::Disconnect);
        }
        self.events_rx = None;
        self.state = ConnectionState::Disconnected;
        self.session_id = None;
        self.agent_name = None;
        self.modes.clear();
        self.current_mode_id = None;
        self.config_options.clear();
        self.pending_permissions.clear();
    }

    /// Switches the active ACP session mode (`session/set_mode`).
    pub fn set_mode(&mut self, mode_id: String) {
        self.current_mode_id = Some(mode_id.clone());
        if let Some(handle) = &self.handle {
            let _ = handle.try_send(AgentCommand::SetMode { mode_id });
        }
    }

    /// Updates a session configuration option (`session/set_config_option`).
    pub fn set_config_option(&mut self, config_id: String, value: String) {
        if let Some(opt) = self.config_options.iter_mut().find(|o| o.id == config_id) {
            value.clone_into(&mut opt.current_value);
        }
        if let Some(handle) = &self.handle {
            let _ = handle.try_send(AgentCommand::SetConfigOption { config_id, value });
        }
    }

    /// Sends a user prompt with optional active schema context.
    pub fn send_prompt(
        &mut self,
        text: String,
        context: Option<SchemaContext>,
    ) -> Result<(), AcpError> {
        let Some(handle) = self.handle.clone() else {
            return Err(AcpError::Disconnected);
        };
        self.push_entry(ChatEntry {
            role: ChatRole::User,
            text: text.clone(),
        });
        self.persist_active_session();
        handle.try_send(AgentCommand::SendPrompt { text, context })
    }

    /// Cancels the in-flight prompt turn.
    pub fn cancel_turn(&self) {
        if let Some(handle) = &self.handle {
            let _ = handle.try_send(AgentCommand::CancelTurn);
        }
    }

    /// Resolves a pending permission prompt by ID.
    pub fn resolve_permission(&mut self, request_id: &str, decision: PermissionDecision) {
        if let Some(perm) = self
            .pending_permissions
            .iter_mut()
            .find(|p| p.request_id == request_id)
        {
            perm.resolved = true;
        }
        if let Some(handle) = &self.handle {
            let _ = handle.try_send(AgentCommand::ResolvePermission {
                request_id: request_id.to_owned(),
                decision,
            });
        }
    }

    /// Returns `true` when an ACP session channel is active and should be polled.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.events_rx.is_some()
    }

    /// Drains all currently queued `AgentEvent`s from the runtime without blocking.
    /// Returns `true` if at least one event was processed.
    pub fn drain_events(&mut self) -> bool {
        let mut drained = Vec::new();
        let mut disconnected = false;
        if let Some(rx) = &mut self.events_rx {
            loop {
                match rx.try_recv() {
                    Ok(ev) => drained.push(ev),
                    Err(mpsc::error::TryRecvError::Empty) => break,
                    Err(mpsc::error::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        let changed = !drained.is_empty() || disconnected;
        for ev in drained {
            self.apply_event(ev);
        }
        if disconnected {
            self.events_rx = None;
            self.handle = None;
            self.state = ConnectionState::Disconnected;
        }
        changed
    }
}

mod events;

pub use events::{build_schema_context, extract_install_command, profile_from_settings};
