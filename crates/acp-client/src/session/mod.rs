//! ACP v1 client session runner, permission mediation, and workspace file callbacks.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    CancelNotification, ClientCapabilities, ContentBlock, FileSystemCapabilities, Implementation,
    InitializeRequest, NewSessionRequest, NewSessionResponse, PermissionOptionId, PromptRequest,
    ReadTextFileRequest, ReadTextFileResponse, RequestPermissionOutcome, RequestPermissionRequest,
    RequestPermissionResponse, SelectedPermissionOutcome, SessionId, SessionNotification,
    SetSessionConfigOptionRequest, SetSessionModeRequest, WriteTextFileRequest,
    WriteTextFileResponse,
};
use agent_client_protocol::{AcpAgent, AcpAgentConfig, Agent, Client, ConnectTo};
use tokio::sync::{Mutex, mpsc, oneshot};

use crate::constants::{
    CLIENT_NAME, COMMAND_CHANNEL_CAPACITY, EVENT_CHANNEL_CAPACITY, HANDSHAKE_TIMEOUT,
};
use crate::error::AcpError;
use crate::fs_guard::WorkspaceFsGuard;
use crate::protocol::{
    AgentCommand, AgentEvent, AgentProfile, ConnectionState, PermissionDecision,
    PermissionOptionDto, SchemaContext,
};

mod fs;
mod mapping;
#[cfg(test)]
mod tests;

use fs::{handle_read_text_file, handle_write_text_file};
use mapping::{map_config_options, map_mode_state, map_session_update, permission_kind_label};

/// Host-provided hooks for reading and writing workspace files (for example, routing
/// the active `.dbml` file through the editor buffer and undo stack).
pub trait WorkspaceFileHooks: Send + Sync + 'static {
    /// Optionally serves the current contents of `canonical_path` from an in-memory buffer.
    /// Returning `Ok(None)` falls back to reading from disk.
    ///
    /// # Errors
    ///
    /// Returns an [`AcpError`] if the host rejects or fails the read.
    fn read_text_file(&self, canonical_path: &Path) -> Result<Option<String>, AcpError> {
        let _ = canonical_path;
        Ok(None)
    }

    /// Optionally applies a write to `canonical_path` through the host buffer.
    /// Returning `Ok(true)` indicates the host handled the write; `Ok(false)` falls back
    /// to writing directly to disk.
    ///
    /// # Errors
    ///
    /// Returns an [`AcpError`] if the host rejects or fails the write.
    fn write_text_file(&self, canonical_path: &Path, content: &str) -> Result<bool, AcpError> {
        let _ = (canonical_path, content);
        Ok(false)
    }
}

/// Default [`WorkspaceFileHooks`] that delegates all reads and writes to disk.
#[derive(Debug, Default, Clone, Copy)]
pub struct DiskFileHooks;

impl WorkspaceFileHooks for DiskFileHooks {}

/// Handle for sending commands to a running ACP session task.
#[derive(Debug, Clone)]
pub struct AcpSessionHandle {
    cmd_tx: mpsc::Sender<AgentCommand>,
}

impl AcpSessionHandle {
    /// Sends a command to the active ACP session task.
    ///
    /// # Errors
    ///
    /// Returns [`AcpError::Disconnected`] if the session task has already terminated.
    pub async fn send(&self, command: AgentCommand) -> Result<(), AcpError> {
        self.cmd_tx
            .send(command)
            .await
            .map_err(|_| AcpError::Disconnected)
    }

    /// Attempts to send a command without awaiting.
    ///
    /// # Errors
    ///
    /// Returns [`AcpError::Disconnected`] if the channel is closed or full.
    pub fn try_send(&self, command: AgentCommand) -> Result<(), AcpError> {
        self.cmd_tx
            .try_send(command)
            .map_err(|_| AcpError::Disconnected)
    }
}

type PendingPermissions = Arc<Mutex<HashMap<String, oneshot::Sender<PermissionDecision>>>>;

/// Spawns an ACP v1 client session against an external agent executable described by `profile`.
///
/// # Errors
///
/// Returns [`AcpError::MissingCommand`] if `profile.command` is empty, or
/// [`AcpError::InvalidWorkspaceRoot`] if `workspace_root` cannot be canonicalized.
pub fn spawn_acp_session(
    profile: &AgentProfile,
    workspace_root: &Path,
    hooks: Arc<dyn WorkspaceFileHooks>,
) -> Result<(AcpSessionHandle, mpsc::Receiver<AgentEvent>), AcpError> {
    if !profile.is_configured() {
        return Err(AcpError::MissingCommand);
    }
    let mut config = AcpAgentConfig::new(profile.command.trim()).args(profile.args.iter().cloned());
    // Adapters such as `pi-acp` look for their own CLI on `PATH`.
    if let Some(path) = crate::path_env::user_path().and_then(|p| p.into_string().ok()) {
        config = config.env("PATH", path);
    }
    let agent = AcpAgent::new(config);
    spawn_acp_session_with_transport(agent, workspace_root, hooks)
}

/// Spawns an ACP v1 client session against any `ConnectTo<Client>` transport (used for
/// both subprocess agents and in-process mock agents in tests).
///
/// # Errors
///
/// Returns [`AcpError::InvalidWorkspaceRoot`] if `workspace_root` cannot be canonicalized.
pub fn spawn_acp_session_with_transport<T>(
    transport: T,
    workspace_root: &Path,
    hooks: Arc<dyn WorkspaceFileHooks>,
) -> Result<(AcpSessionHandle, mpsc::Receiver<AgentEvent>), AcpError>
where
    T: ConnectTo<Client> + Send + 'static,
{
    let fs_guard = Arc::new(WorkspaceFsGuard::new(workspace_root)?);
    let canonical_root = fs_guard.root().to_path_buf();
    let (cmd_tx, cmd_rx) = mpsc::channel(COMMAND_CHANNEL_CAPACITY);
    let (event_tx, event_rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);

    tokio::spawn(async move {
        run_session_loop(transport, canonical_root, fs_guard, hooks, cmd_rx, event_tx).await;
    });

    Ok((AcpSessionHandle { cmd_tx }, event_rx))
}

async fn run_session_loop<T>(
    transport: T,
    workspace_root: PathBuf,
    fs_guard: Arc<WorkspaceFsGuard>,
    hooks: Arc<dyn WorkspaceFileHooks>,
    mut cmd_rx: mpsc::Receiver<AgentCommand>,
    event_tx: mpsc::Sender<AgentEvent>,
) where
    T: ConnectTo<Client> + Send + 'static,
{
    let _ = event_tx
        .send(AgentEvent::StateChanged {
            state: ConnectionState::Connecting,
            session_id: None,
            agent_name: None,
        })
        .await;

    let pending_permissions: PendingPermissions = Arc::new(Mutex::new(HashMap::new()));
    let next_perm_id = Arc::new(AtomicU64::new(1));

    let notif_tx = event_tx.clone();
    let perm_tx = event_tx.clone();
    let perm_map = Arc::clone(&pending_permissions);
    let perm_counter = Arc::clone(&next_perm_id);

    let read_guard = Arc::clone(&fs_guard);
    let read_hooks = Arc::clone(&hooks);
    let write_guard = Arc::clone(&fs_guard);
    let write_hooks = Arc::clone(&hooks);

    let result = Client
        .v1()
        .name(CLIENT_NAME)
        .on_receive_notification(
            async move |notification: SessionNotification, _cx: ConnectionTo<Agent>| {
                if let Some(ev) = map_session_update(&notification.update) {
                    let _ = notif_tx.send(ev).await;
                }
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder, _cx: ConnectionTo<Agent>| {
                let id_num = perm_counter.fetch_add(1, Ordering::Relaxed);
                let request_id = format!("perm-{id_num}");
                let (title, options) = permission_prompt(&request);

                let (tx, rx) = oneshot::channel();
                perm_map.lock().await.insert(request_id.clone(), tx);

                let _ = perm_tx
                    .send(AgentEvent::PermissionRequested {
                        request_id: request_id.clone(),
                        title,
                        options,
                    })
                    .await;

                let perm_map_cleanup = Arc::clone(&perm_map);
                tokio::spawn(async move {
                    let outcome = permission_outcome(rx.await);
                    perm_map_cleanup.lock().await.remove(&request_id);
                    let _ = responder.respond(RequestPermissionResponse::new(outcome));
                });

                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: ReadTextFileRequest, responder, _cx: ConnectionTo<Agent>| {
                let response = handle_read_text_file(&read_guard, &*read_hooks, &request).await;
                match response {
                    Ok(content) => responder.respond(ReadTextFileResponse::new(content))?,
                    Err(err) => {
                        responder.respond_with_error(
                            agent_client_protocol::Error::invalid_params().data(err.to_string()),
                        )?;
                    }
                }
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: WriteTextFileRequest, responder, _cx: ConnectionTo<Agent>| {
                let response = handle_write_text_file(&write_guard, &*write_hooks, &request).await;
                match response {
                    Ok(()) => responder.respond(WriteTextFileResponse::new())?,
                    Err(err) => {
                        responder.respond_with_error(
                            agent_client_protocol::Error::invalid_params().data(err.to_string()),
                        )?;
                    }
                }
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(transport, async |cx: ConnectionTo<Agent>| {
            let (agent_name, session_res) = handshake(&cx, workspace_root.clone()).await?;
            let session = ActiveSession {
                cx: &cx,
                session_id_str: session_res.session_id.0.to_string(),
                session_id: session_res.session_id.clone(),
                agent_name,
                event_tx: &event_tx,
            };
            session.publish_ready(session_res).await;
            session
                .run_commands(&mut cmd_rx, &pending_permissions)
                .await;

            Ok(())
        })
        .await;

    if let Err(err) = result {
        tracing::warn!(error = %err, "ACP session terminated with error");
        let _ = event_tx
            .send(AgentEvent::Error {
                message: err.to_string(),
            })
            .await;
    }

    let _ = event_tx
        .send(AgentEvent::StateChanged {
            state: ConnectionState::Disconnected,
            session_id: None,
            agent_name: None,
        })
        .await;
}

/// Extrai título e opções exibíveis de um pedido de permissão do agente.
fn permission_prompt(request: &RequestPermissionRequest) -> (String, Vec<PermissionOptionDto>) {
    let title = request
        .tool_call
        .fields
        .title
        .clone()
        .unwrap_or_else(|| "Agent permission request".to_owned());
    let options = request
        .options
        .iter()
        .map(|opt| PermissionOptionDto {
            option_id: opt.option_id.0.to_string(),
            name: opt.name.clone(),
            kind: permission_kind_label(opt.kind).to_owned(),
        })
        .collect();
    (title, options)
}

/// `initialize` + `session/new` com [`HANDSHAKE_TIMEOUT`]; retorna o nome do agente e a sessão.
async fn handshake(
    cx: &ConnectionTo<Agent>,
    workspace_root: PathBuf,
) -> Result<(Option<String>, NewSessionResponse), agent_client_protocol::Error> {
    let init_req = InitializeRequest::new(ProtocolVersion::V1)
        .client_capabilities(
            ClientCapabilities::new().fs(FileSystemCapabilities::new()
                .read_text_file(true)
                .write_text_file(true)),
        )
        .client_info(Implementation::new(CLIENT_NAME, env!("CARGO_PKG_VERSION")));

    let init_response =
        tokio::time::timeout(HANDSHAKE_TIMEOUT, cx.send_request(init_req).block_task())
            .await
            .map_err(|_| {
                agent_client_protocol::Error::internal_error()
                    .data(AcpError::HandshakeTimeout.to_string())
            })??;

    let agent_name = init_response
        .agent_info
        .as_ref()
        .map(|info| info.title.clone().unwrap_or_else(|| info.name.clone()));

    let session_res = tokio::time::timeout(
        HANDSHAKE_TIMEOUT,
        cx.send_request(NewSessionRequest::new(workspace_root))
            .block_task(),
    )
    .await
    .map_err(|_| {
        agent_client_protocol::Error::internal_error().data(AcpError::HandshakeTimeout.to_string())
    })??;
    Ok((agent_name, session_res))
}

/// Sessão ACP estabelecida: despacha comandos da UI e publica eventos.
struct ActiveSession<'a> {
    cx: &'a ConnectionTo<Agent>,
    session_id: SessionId,
    session_id_str: String,
    agent_name: Option<String>,
    event_tx: &'a mpsc::Sender<AgentEvent>,
}

impl ActiveSession<'_> {
    async fn emit(&self, event: AgentEvent) {
        let _ = self.event_tx.send(event).await;
    }

    async fn emit_error(&self, message: String) {
        self.emit(AgentEvent::Error { message }).await;
    }

    /// Anuncia `Ready` e os modos/opções iniciais devolvidos por `session/new`.
    async fn publish_ready(&self, session_res: NewSessionResponse) {
        self.emit(AgentEvent::StateChanged {
            state: ConnectionState::Ready,
            session_id: Some(self.session_id_str.clone()),
            agent_name: self.agent_name.clone(),
        })
        .await;

        if let Some(modes_state) = session_res.modes {
            self.emit(map_mode_state(&modes_state)).await;
        }
        if let Some(config_opts) = session_res.config_options {
            let options = map_config_options(&config_opts);
            if !options.is_empty() {
                self.emit(AgentEvent::ConfigOptionsUpdated { options })
                    .await;
            }
        }
    }

    /// Laço de comandos até `Disconnect`/canal fechado; cancela permissões pendentes ao sair.
    async fn run_commands(
        &self,
        cmd_rx: &mut mpsc::Receiver<AgentCommand>,
        pending_permissions: &PendingPermissions,
    ) {
        let mut active_turn: Option<tokio::task::JoinHandle<()>> = None;

        while let Some(cmd) = cmd_rx.recv().await {
            match cmd {
                AgentCommand::Connect { .. }
                | AgentCommand::ListAgents
                | AgentCommand::InstallAndConnect { .. } => {}
                AgentCommand::Disconnect => {
                    if let Some(handle) = active_turn.take() {
                        handle.abort();
                    }
                    break;
                }
                AgentCommand::ResolvePermission {
                    request_id,
                    decision,
                } => {
                    if let Some(tx) = pending_permissions.lock().await.remove(&request_id) {
                        let _ = tx.send(decision);
                    }
                }
                AgentCommand::CancelTurn => {
                    let _ = self
                        .cx
                        .send_notification(CancelNotification::new(self.session_id.clone()));
                }
                AgentCommand::SetMode { mode_id } => self.set_mode(mode_id).await,
                AgentCommand::SetConfigOption { config_id, value } => {
                    self.set_config_option(config_id, value).await;
                }
                AgentCommand::SendPrompt { text, context } => {
                    active_turn = Some(self.start_prompt_turn(text, context).await);
                }
            }
        }

        // Cancel any pending permissions on disconnect.
        let mut pending = pending_permissions.lock().await;
        for (_, tx) in pending.drain() {
            let _ = tx.send(PermissionDecision::Cancelled);
        }
    }

    async fn set_mode(&self, mode_id: String) {
        let req = SetSessionModeRequest::new(self.session_id.clone(), mode_id.clone());
        match self.cx.send_request(req).block_task().await {
            Ok(_) => {
                self.emit(AgentEvent::ModesUpdated {
                    current_mode_id: mode_id,
                    modes: Vec::new(),
                })
                .await;
            }
            Err(err) => self.emit_error(err.to_string()).await,
        }
    }

    async fn set_config_option(&self, config_id: String, value: String) {
        let req =
            SetSessionConfigOptionRequest::new(self.session_id.clone(), config_id, value.as_str());
        match self.cx.send_request(req).block_task().await {
            Ok(resp) => {
                let options = map_config_options(&resp.config_options);
                self.emit(AgentEvent::ConfigOptionsUpdated { options })
                    .await;
            }
            Err(err) => self.emit_error(err.to_string()).await,
        }
    }

    /// Marca `Busy`, envia o prompt e devolve a tarefa que aguarda o fim do turno.
    async fn start_prompt_turn(
        &self,
        text: String,
        context: Option<SchemaContext>,
    ) -> tokio::task::JoinHandle<()> {
        let full_prompt = match context.and_then(|c| c.format_prompt_prefix()) {
            Some(prefix) => format!("{prefix}{text}"),
            None => text,
        };

        self.emit(AgentEvent::StateChanged {
            state: ConnectionState::Busy,
            session_id: Some(self.session_id_str.clone()),
            agent_name: self.agent_name.clone(),
        })
        .await;

        let prompt_req = PromptRequest::new(
            self.session_id.clone(),
            vec![ContentBlock::from(full_prompt)],
        );
        let sent = self.cx.send_request(prompt_req);
        let tx_done = self.event_tx.clone();
        let sid_done = self.session_id_str.clone();
        let name_done = self.agent_name.clone();

        tokio::spawn(async move {
            match sent.block_task().await {
                Ok(resp) => {
                    let _ = tx_done
                        .send(AgentEvent::TurnCompleted {
                            stop_reason: format!("{:?}", resp.stop_reason),
                        })
                        .await;
                }
                Err(err) => {
                    let _ = tx_done
                        .send(AgentEvent::Error {
                            message: err.to_string(),
                        })
                        .await;
                }
            }
            let _ = tx_done
                .send(AgentEvent::StateChanged {
                    state: ConnectionState::Ready,
                    session_id: Some(sid_done),
                    agent_name: name_done,
                })
                .await;
        })
    }
}

/// Converte a decisão da UI (ou o canal fechado) no desfecho ACP do pedido de permissão.
fn permission_outcome(
    decision: Result<PermissionDecision, oneshot::error::RecvError>,
) -> RequestPermissionOutcome {
    match decision {
        Ok(PermissionDecision::Selected { option_id }) => RequestPermissionOutcome::Selected(
            SelectedPermissionOutcome::new(PermissionOptionId::new(option_id)),
        ),
        Ok(PermissionDecision::Cancelled) | Err(_) => RequestPermissionOutcome::Cancelled,
    }
}
