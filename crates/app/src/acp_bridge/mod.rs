//! Bridge between the Desktop GPUI shell and `acp_client` runtime.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use acp_client::{
    AcpError, AcpSessionHandle, AgentCommand, AgentEvent, AgentProfile, AuthMethodDto, CommandDto,
    ConfigOptionDto, ConnectionState, DiscoveredAgent, InstallProgressDto, PermissionDecision,
    PermissionOptionDto, PlanEntryDto, SavedAcpSession, SavedChatMessage, SchemaContext,
    SessionModeDto, ToolDiffDto, WorkspaceFileHooks, delete_saved_session, discover_agents_report,
    load_saved_sessions, now_unix_secs, spawn_acp_session, upsert_saved_session,
};
use tokio::sync::mpsc;

use crate::constants::{ACP_READ_ONLY_DOC_ERROR, ACP_RUNTIME_WORKER_THREADS};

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
    Tool {
        id: String,
        status: String,
    },
    Error,
    /// Aviso da própria interface (chave de i18n em `text`); nunca vai para o histórico salvo.
    Notice(&'static str),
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

/// Aba aberta com arquivo em disco, vista pelos callbacks `fs/*` do agente.
#[derive(Debug, Clone)]
pub struct OpenDoc {
    pub path: PathBuf,
    pub text: Arc<str>,
    /// Viewer de sala ao vivo: o agente recebe erro ao gravar.
    pub read_only: bool,
}

/// Shared buffer state allowing ACP `fs/*` callbacks to read/write the open `.dbml` tabs.
#[derive(Debug, Default)]
pub struct ActiveDocBuffer {
    pub docs: Vec<OpenDoc>,
    pub pending_writes: Vec<(PathBuf, String)>,
}

impl ActiveDocBuffer {
    fn find(&mut self, canonical_path: &Path) -> Option<&mut OpenDoc> {
        self.docs
            .iter_mut()
            .find(|d| std::fs::canonicalize(&d.path).ok().as_deref() == Some(canonical_path))
    }
}

/// [`WorkspaceFileHooks`] implementation routing open-tab file I/O to [`ActiveDocBuffer`].
pub struct HostBufferHooks {
    shared: Arc<Mutex<ActiveDocBuffer>>,
}

impl HostBufferHooks {
    pub fn new(shared: Arc<Mutex<ActiveDocBuffer>>) -> Self {
        Self { shared }
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, ActiveDocBuffer>, AcpError> {
        self.shared
            .lock()
            .map_err(|_| AcpError::Protocol("active buffer lock poisoned".to_owned()))
    }
}

impl WorkspaceFileHooks for HostBufferHooks {
    fn read_text_file(&self, canonical_path: &Path) -> Result<Option<String>, AcpError> {
        Ok(self
            .lock()?
            .find(canonical_path)
            .map(|d| d.text.to_string()))
    }

    fn write_text_file(&self, canonical_path: &Path, content: &str) -> Result<bool, AcpError> {
        let mut guard = self.lock()?;
        if let Some(doc) = guard.find(canonical_path) {
            if doc.read_only {
                return Err(AcpError::Protocol(ACP_READ_ONLY_DOC_ERROR.to_owned()));
            }
            doc.text = Arc::from(content);
            guard
                .pending_writes
                .push((canonical_path.to_path_buf(), content.to_owned()));
            return Ok(true);
        }
        drop(guard);
        write_to_disk(canonical_path, content)?;
        Ok(true)
    }
}

/// Arquivo sem aba aberta: gravação atômica (nunca deixa o arquivo pela metade).
pub(crate) fn write_to_disk(path: &Path, content: &str) -> Result<(), AcpError> {
    let io_err = |source| AcpError::Io {
        path: path.to_path_buf(),
        source,
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io_err)?;
    }
    atomic_write::atomic_write(path, content.as_bytes()).map_err(io_err)
}

/// Desktop ACP session controller and transcript state.
pub struct AcpBridge {
    pub state: ConnectionState,
    pub session_id: Option<String>,
    pub agent_name: Option<String>,
    pub discovered_agents: Vec<DiscoveredAgent>,
    /// Avisos da última busca de agentes (por exemplo, a configuração do Zed ilegível).
    pub agent_warnings: Vec<String>,
    pub install_progress: Option<InstallProgressDto>,
    pub saved_sessions: Vec<SavedAcpSession>,
    pub active_thread_id: Option<String>,
    pub active_agent_id: Option<String>,
    pub active_profile: Option<AgentProfile>,
    /// Id que o agente deu à conversa ativa (`session/new`), salvo para retomá-la com `session/load`.
    pub agent_session_id: Option<String>,
    pub modes: Vec<SessionModeDto>,
    pub current_mode_id: Option<String>,
    pub config_options: Vec<ConfigOptionDto>,
    pub messages: Vec<ChatEntry>,
    pub pending_permissions: Vec<PendingPermission>,
    /// Authentication methods the agent offered; empty when no login is pending.
    pub pending_auth: Vec<AuthMethodDto>,
    /// Plano do agente; cada atualização traz a lista inteira.
    pub plan: Vec<PlanEntryDto>,
    /// Comandos `/` que o agente anunciou.
    pub commands: Vec<CommandDto>,
    /// Diffs por ferramenta (id do tool call); só da sessão ao vivo, não vão para o histórico.
    pub tool_diffs: BTreeMap<String, Vec<ToolDiffDto>>,
    pub last_error: Option<String>,
    handle: Option<AcpSessionHandle>,
    events_rx: Option<mpsc::Receiver<AgentEvent>>,
    shared_doc: Arc<Mutex<ActiveDocBuffer>>,
    /// Geração da instalação mais recente: só o fim dela pode mexer na sessão.
    install_generation: u64,
    /// Cancelamento da instalação em andamento (`None` quando não há download).
    install_cancel: Option<Arc<AtomicBool>>,
}

impl Default for AcpBridge {
    fn default() -> Self {
        let found = discover_agents_report();
        Self {
            state: ConnectionState::Disconnected,
            session_id: None,
            agent_name: None,
            discovered_agents: found.agents,
            agent_warnings: found.warnings,
            install_progress: None,
            saved_sessions: load_saved_sessions(),
            active_thread_id: None,
            active_agent_id: None,
            active_profile: None,
            agent_session_id: None,
            modes: Vec::new(),
            current_mode_id: None,
            config_options: Vec::new(),
            messages: Vec::new(),
            pending_permissions: Vec::new(),
            pending_auth: Vec::new(),
            plan: Vec::new(),
            commands: Vec::new(),
            tool_diffs: BTreeMap::new(),
            last_error: None,
            handle: None,
            events_rx: None,
            shared_doc: Arc::new(Mutex::new(ActiveDocBuffer::default())),
            install_generation: 0,
            install_cancel: None,
        }
    }
}

impl AcpBridge {
    /// Replaces the open-tab snapshot exposed to ACP `fs/*` callbacks.
    pub fn sync_open_docs(&self, docs: Vec<OpenDoc>) {
        if let Ok(mut guard) = self.shared_doc.lock() {
            guard.docs = docs;
        }
    }

    /// `fs/*` callbacks bound to the open-tab snapshot.
    #[must_use]
    pub fn file_hooks(&self) -> HostBufferHooks {
        HostBufferHooks::new(Arc::clone(&self.shared_doc))
    }

    /// Drains any `.dbml` writes queued by the ACP agent for the open tabs.
    pub fn take_pending_writes(&self) -> Vec<(PathBuf, String)> {
        self.shared_doc
            .lock()
            .map(|mut guard| std::mem::take(&mut guard.pending_writes))
            .unwrap_or_default()
    }

    /// Starts a new ACP session using `profile` rooted at `workspace_root`.
    pub fn connect(
        &mut self,
        profile: &AgentProfile,
        workspace_root: &Path,
    ) -> Result<(), AcpError> {
        self.connect_with_history(profile, workspace_root, None, Vec::new(), None)
    }

    /// Connects to `profile`, optionally preserving an existing `thread_id` and `messages`.
    /// `resume_session_id` is the agent session id saved with the thread: the core asks the agent
    /// to load it, or opens a new session (and warns in the transcript) when it cannot.
    pub fn connect_with_history(
        &mut self,
        profile: &AgentProfile,
        workspace_root: &Path,
        thread_id: Option<String>,
        existing_messages: Vec<ChatEntry>,
        resume_session_id: Option<String>,
    ) -> Result<(), AcpError> {
        self.disconnect();
        self.messages = existing_messages;
        let rt = runtime()?;
        let _guard = rt.enter();
        let hooks = Arc::new(self.file_hooks());
        let (handle, rx) =
            spawn_acp_session(profile, workspace_root, hooks, resume_session_id.clone())?;
        self.handle = Some(handle);
        self.events_rx = Some(rx);
        self.state = ConnectionState::Connecting;
        self.active_profile = Some(profile.clone());
        self.agent_session_id = resume_session_id;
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

        let messages = saved_messages(&self.messages);

        upsert_saved_session(
            &mut self.saved_sessions,
            SavedAcpSession {
                id: id.clone(),
                title,
                profile: profile.clone(),
                updated_at_secs: now_unix_secs(),
                messages,
                agent_session_id: self.agent_session_id.clone(),
                agent_id: profile.id.clone(),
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
            self.agent_session_id = None;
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

    /// Starts tracking a new agent install, cancelling the previous one. The returned generation
    /// identifies this install; the flag stops its download (see [`Self::cancel_install`]).
    pub fn begin_install(&mut self) -> (u64, Arc<AtomicBool>) {
        self.cancel_install();
        self.install_generation += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.install_cancel = Some(Arc::clone(&cancel));
        (self.install_generation, cancel)
    }

    /// `true` while a download can still be cancelled (Stop is shown during Connecting).
    #[must_use]
    pub const fn is_installing(&self) -> bool {
        self.install_cancel.is_some()
    }

    /// `true` when `generation` is the latest install and nothing cancelled or replaced it.
    #[must_use]
    pub const fn is_current_install(&self, generation: u64) -> bool {
        self.install_generation == generation
    }

    /// The install ended on its own (success or failure): nothing left to cancel.
    pub fn finish_install(&mut self) {
        self.install_cancel = None;
    }

    /// Stops the running install, if any: the download ends at its next block and its
    /// generation stops being current, so its completion callback is ignored.
    pub fn cancel_install(&mut self) {
        if let Some(cancel) = self.install_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
            self.install_generation += 1;
            self.install_progress = None;
        }
    }

    /// Disconnects any active ACP session and clears pending permission prompts.
    pub fn disconnect(&mut self) {
        self.cancel_install();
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
        self.pending_auth.clear();
        self.clear_live_content();
    }

    /// Esquece o que só vale para a sessão viva: plano, comandos e diffs das ferramentas.
    pub(super) fn clear_live_content(&mut self) {
        self.plan.clear();
        self.commands.clear();
        self.tool_diffs.clear();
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
    pub fn cancel_turn(&mut self) {
        if let Some(handle) = &self.handle {
            let _ = handle.try_send(AgentCommand::CancelTurn);
        }
        // O núcleo responde `cancelled` às permissões pendentes; os cards somem já.
        self.pending_permissions.clear();
    }

    /// Sends the chosen authentication method; the card hides until a failure offers the methods again.
    pub fn authenticate(&mut self, method_id: String) {
        self.pending_auth.clear();
        if let Some(handle) = &self.handle {
            let _ = handle.try_send(AgentCommand::Authenticate { method_id });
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

/// Mensagens do transcript no formato salvo; avisos da interface não entram no histórico.
fn saved_messages(messages: &[ChatEntry]) -> Vec<SavedChatMessage> {
    messages
        .iter()
        .filter_map(|m| {
            let (role, tool_status) = match &m.role {
                ChatRole::User => ("user", None),
                ChatRole::Assistant => ("assistant", None),
                ChatRole::Thought => ("thought", None),
                ChatRole::Tool { status, .. } => ("tool", Some(status.clone())),
                ChatRole::Error => ("error", None),
                ChatRole::Notice(_) => return None,
            };
            Some(SavedChatMessage {
                role: role.to_owned(),
                text: m.text.clone(),
                tool_status,
            })
        })
        .collect()
}

mod events;

pub use events::{build_schema_context, extract_install_command, profile_from_settings};
