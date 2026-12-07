//! Bridge between the Desktop GPUI shell and `acp_client` runtime.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use acp_client::{
    AcpError, AcpSessionHandle, AgentCommand, AgentEvent, AgentProfile, ConfigOptionDto,
    ConnectionState, DiscoveredAgent, InstallProgressDto, PermissionDecision, PermissionOptionDto,
    SavedAcpSession, SavedChatMessage, SchemaContext, SchemaDiagnostic, SessionModeDto,
    WorkspaceFileHooks, delete_saved_session, discover_agents, load_saved_sessions, now_unix_secs,
    spawn_acp_session, upsert_saved_session,
};
use dbml_analysis::{Diagnostic, Severity};
use tokio::sync::mpsc;

use crate::constants::{ACP_MAX_MESSAGES, ACP_RUNTIME_WORKER_THREADS};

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

    /// Applies a single [`AgentEvent`] to the local transcript and connection state.
    pub fn apply_event(&mut self, event: AgentEvent) {
        match event {
            AgentEvent::StateChanged {
                state,
                session_id,
                agent_name,
            } => {
                self.state = state;
                self.session_id = session_id;
                self.agent_name = agent_name;
                if state == ConnectionState::Disconnected {
                    self.pending_permissions.clear();
                }
                if state == ConnectionState::Ready {
                    self.install_progress = None;
                    if let Some(id) = &self.active_agent_id {
                        acp_client::mark_agent_installed(id);
                    }
                } else if state == ConnectionState::Disconnected {
                    self.install_progress = None;
                }
            }
            AgentEvent::TextDelta { text } => {
                if let Some(last) = self.messages.last_mut()
                    && last.role == ChatRole::Assistant
                {
                    last.text.push_str(&text);
                } else {
                    self.push_entry(ChatEntry {
                        role: ChatRole::Assistant,
                        text,
                    });
                }
            }
            AgentEvent::ThoughtDelta { text } => {
                if let Some(last) = self.messages.last_mut()
                    && last.role == ChatRole::Thought
                {
                    last.text.push_str(&text);
                } else {
                    self.push_entry(ChatEntry {
                        role: ChatRole::Thought,
                        text,
                    });
                }
            }
            AgentEvent::ToolCallUpdated {
                tool_call_id,
                title,
                status,
            } => {
                if let Some(existing) = self.messages.iter_mut().rev().find(
                    |entry| matches!(&entry.role, ChatRole::Tool { id, .. } if id == &tool_call_id),
                ) {
                    if !title.is_empty() {
                        existing.text = title;
                    }
                    if !status.is_empty() {
                        existing.role = ChatRole::Tool {
                            id: tool_call_id,
                            status,
                        };
                    }
                } else {
                    self.push_entry(ChatEntry {
                        role: ChatRole::Tool {
                            id: tool_call_id,
                            status,
                        },
                        text: title,
                    });
                }
            }
            AgentEvent::PermissionRequested {
                request_id,
                title,
                options,
            } => {
                self.pending_permissions.push(PendingPermission {
                    request_id,
                    title,
                    options,
                    resolved: false,
                });
            }
            AgentEvent::TurnCompleted { .. } => {
                self.pending_permissions.retain(|p| !p.resolved);
                self.persist_active_session();
            }
            AgentEvent::ModesUpdated {
                current_mode_id,
                modes,
            } => {
                self.current_mode_id = Some(current_mode_id);
                if !modes.is_empty() {
                    self.modes = modes;
                }
            }
            AgentEvent::ConfigOptionsUpdated { options } => {
                self.config_options = options;
            }
            AgentEvent::AgentsUpdated { agents } => {
                self.discovered_agents = agents;
            }
            AgentEvent::InstallProgress(progress) => {
                self.install_progress = Some(progress);
            }
            AgentEvent::Error { message } => {
                if self.state == ConnectionState::Connecting
                    && let Some(id) = &self.active_agent_id
                {
                    acp_client::unmark_agent_installed(id);
                }
                self.install_progress = None;
                let clean = format_acp_error(&message);
                self.last_error = Some(clean.clone());
                self.push_entry(ChatEntry {
                    role: ChatRole::Error,
                    text: clean,
                });
            }
        }
    }

    fn push_entry(&mut self, entry: ChatEntry) {
        if self.messages.len() >= ACP_MAX_MESSAGES {
            self.messages.remove(0);
        }
        self.messages.push(entry);
    }
}

/// Cleans raw JSON-RPC error wrappers (e.g. `Internal error: ...: { "code": "ENOENT" }`)
/// into readable product copy.
#[must_use]
pub fn format_acp_error(raw: &str) -> String {
    let trimmed = raw
        .trim()
        .strip_prefix("ACP protocol error: ")
        .unwrap_or(raw.trim());
    let trimmed = trimmed
        .strip_prefix("Internal error: ")
        .unwrap_or(trimmed)
        .trim_matches('"');
    // Strip trailing raw JSON object like `: {\n  "code": "ENOENT"\n}`.
    let without_json = if let Some(idx) = trimmed.rfind(": {")
        && trimmed.trim_end().ends_with('}')
    {
        &trimmed[..idx]
    } else {
        trimmed
    };
    without_json.trim().to_owned()
}

/// Extracts an install command (e.g. `npm install -g ...`) if mentioned in backticks in an error.
#[must_use]
pub fn extract_install_command(error_text: &str) -> Option<String> {
    let mut rest = error_text;
    while let Some(start) = rest.find('`') {
        rest = &rest[start + 1..];
        let Some(end) = rest.find('`') else {
            break;
        };
        let candidate = rest[..end].trim();
        if candidate.starts_with("npm install")
            || candidate.starts_with("brew install")
            || candidate.starts_with("cargo install")
            || candidate.starts_with("pip install")
            || candidate.starts_with("uv tool install")
        {
            return Some(candidate.to_owned());
        }
        rest = &rest[end + 1..];
    }
    None
}

/// Parses an [`AgentProfile`] from `Settings` fields.
#[must_use]
pub fn profile_from_settings(label: &str, command: &str, args: &str) -> AgentProfile {
    AgentProfile {
        label: label.trim().to_owned(),
        command: command.trim().to_owned(),
        args: args.split_whitespace().map(ToOwned::to_owned).collect(),
    }
}

/// Builds a [`SchemaContext`] from the active document's path, diagnostics, and selection.
#[must_use]
pub fn build_schema_context(
    dbml_path: Option<&Path>,
    selected_table: Option<String>,
    selected_group: Option<String>,
    diags: &[Diagnostic],
) -> SchemaContext {
    let diagnostics = diags
        .iter()
        .map(|d| SchemaDiagnostic {
            severity: match d.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
                Severity::Info => "info",
            }
            .to_owned(),
            message: d.message.clone(),
            line: None,
        })
        .collect();

    SchemaContext {
        dbml_path: dbml_path.map(|p| p.display().to_string()),
        selected_table,
        selected_group,
        diagnostics,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn apply_event_merges_assistant_deltas_and_tracks_tools() {
        let mut bridge = AcpBridge::default();
        bridge.apply_event(AgentEvent::StateChanged {
            state: ConnectionState::Ready,
            session_id: Some("s1".to_owned()),
            agent_name: Some("Claude".to_owned()),
        });
        bridge.apply_event(AgentEvent::TextDelta {
            text: "Hello ".to_owned(),
        });
        bridge.apply_event(AgentEvent::TextDelta {
            text: "world".to_owned(),
        });
        bridge.apply_event(AgentEvent::ToolCallUpdated {
            tool_call_id: "t1".to_owned(),
            title: "Write schema.dbml".to_owned(),
            status: "in_progress".to_owned(),
        });
        bridge.apply_event(AgentEvent::ToolCallUpdated {
            tool_call_id: "t1".to_owned(),
            title: String::new(),
            status: "completed".to_owned(),
        });

        assert_eq!(bridge.state, ConnectionState::Ready);
        assert_eq!(bridge.messages.len(), 2);
        assert_eq!(bridge.messages[0].text, "Hello world");
        assert_eq!(bridge.messages[1].text, "Write schema.dbml");
        assert_eq!(
            bridge.messages[1].role,
            ChatRole::Tool {
                id: "t1".to_owned(),
                status: "completed".to_owned(),
            }
        );
    }

    #[test]
    fn host_buffer_hooks_intercept_active_doc_read_and_write() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("app.dbml");
        std::fs::write(&file, "Table a { id int }").unwrap();
        let canonical = std::fs::canonicalize(&file).unwrap();

        let bridge = AcpBridge::default();
        bridge.sync_active_doc(Some(&file), "Table live { id int }");

        let hooks = HostBufferHooks::new(Arc::clone(&bridge.shared_doc));
        let read = hooks.read_text_file(&canonical).unwrap();
        assert_eq!(read.as_deref(), Some("Table live { id int }"));

        let handled = hooks
            .write_text_file(&canonical, "Table updated { id int }")
            .unwrap();
        assert!(handled);

        let writes = bridge.take_pending_writes();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].1, "Table updated { id int }");
    }

    #[test]
    fn profile_from_settings_splits_args_cleanly() {
        let profile = profile_from_settings("Gemini", "gemini", "--experimental-acp --verbose");
        assert_eq!(profile.label, "Gemini");
        assert_eq!(profile.command, "gemini");
        assert_eq!(profile.args, vec!["--experimental-acp", "--verbose"]);
    }
}
