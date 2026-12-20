//! ACP v1 client session runner, permission mediation, and workspace file callbacks.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

#[cfg(not(windows))]
use agent_client_protocol::AcpAgent;
use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    AuthMethod, AuthenticateRequest, CancelNotification, ClientCapabilities, ContentBlock,
    Error as ProtocolError, ErrorCode, FileSystemCapabilities, Implementation, InitializeRequest,
    LoadSessionRequest, NewSessionRequest, NewSessionResponse, PermissionOptionId, PromptRequest,
    PromptResponse, ReadTextFileRequest, ReadTextFileResponse, RequestPermissionOutcome,
    RequestPermissionRequest, RequestPermissionResponse, SelectedPermissionOutcome,
    SessionConfigOption, SessionId, SessionModeState, SessionNotification,
    SetSessionConfigOptionRequest, SetSessionModeRequest, WriteTextFileRequest,
    WriteTextFileResponse,
};
use agent_client_protocol::{AcpAgentConfig, Agent, Client, ConnectTo};
use tokio::sync::{Mutex, mpsc, oneshot};
use tokio::task::JoinSet;

use crate::constants::{
    AUTHENTICATE_TIMEOUT, CLIENT_NAME, COMMAND_CHANNEL_CAPACITY, EVENT_CHANNEL_CAPACITY,
    HANDSHAKE_TIMEOUT, HANDSHAKE_TIMEOUT_FIRST_RUN, PACKAGE_RUNNER_COMMANDS, SET_MODE_TIMEOUT,
    SET_MODE_TIMEOUT_MESSAGE, SHELL_PATH_TIMEOUT, TURN_ALREADY_ACTIVE_MESSAGE,
    UNKNOWN_AUTH_METHOD_MESSAGE, UNKNOWN_PERMISSION_MESSAGE, UNOFFERED_PERMISSION_OPTION_MESSAGE,
};
use crate::error::AcpError;
use crate::fs_guard::{WorkspaceFsGuard, display_path};
use crate::protocol::{
    AgentCommand, AgentEvent, AgentProfile, AuthMethodDto, ConnectionState, PermissionDecision,
    PermissionOptionDto, SchemaContext,
};
use crate::registry::{load_installed_agent_ids, resolve_executable};

mod fs;
#[cfg(windows)]
mod job;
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

/// Pedido de permissão esperando a UI: as opções que o agente ofereceu e o canal da resposta.
struct PendingPermission {
    option_ids: Vec<String>,
    reply: oneshot::Sender<PermissionDecision>,
}

type PendingPermissions = Arc<Mutex<HashMap<String, PendingPermission>>>;

/// Resposta pendente do `session/prompt` do turno ativo.
type TurnResponse =
    agent_client_protocol::BoxFuture<'static, Result<PromptResponse, agent_client_protocol::Error>>;

/// Spawns an ACP v1 client session against an external agent executable described by `profile`.
///
/// `resume_session_id` is the agent session id saved with a conversation being resumed: when the
/// agent announces `loadSession` the session is loaded and the history the agent replays is not
/// forwarded; otherwise (or if the load fails) a new session opens and
/// [`AgentEvent::ContextNotRestored`] is emitted.
///
/// # Errors
///
/// Returns [`AcpError::MissingCommand`] if `profile.command` is empty, or
/// [`AcpError::InvalidWorkspaceRoot`] if `workspace_root` cannot be canonicalized.
pub fn spawn_acp_session(
    profile: &AgentProfile,
    workspace_root: &Path,
    hooks: Arc<dyn WorkspaceFileHooks>,
    resume_session_id: Option<String>,
) -> Result<(AcpSessionHandle, mpsc::Receiver<AgentEvent>), AcpError> {
    if !profile.is_configured() {
        return Err(AcpError::MissingCommand);
    }
    let deadline = handshake_timeout(profile, &load_installed_agent_ids());
    let profile = profile.clone();
    // O PATH só é lido dentro da tarefa da sessão: ela espera a leitura em andamento (macOS) e relê
    // o registro (Windows) sem travar quem chamou.
    let transport = async move {
        let _ = tokio::task::spawn_blocking(prepare_path).await;
        agent_transport(&profile)
    };
    start_session(
        transport,
        workspace_root,
        hooks,
        deadline,
        resume_session_id,
    )
}

/// Deixa o PATH do usuário em dia antes de iniciar o agente.
fn prepare_path() {
    #[cfg(windows)]
    crate::path_env::refresh_user_path();
    crate::path_env::wait_for_refresh(SHELL_PATH_TIMEOUT);
}

/// No Windows o agente roda num Job Object (ver `job.rs`); nos demais, o SDK já mata o grupo de
/// processos.
#[cfg(windows)]
type AgentTransport = job::JobAgent;
#[cfg(not(windows))]
type AgentTransport = AcpAgent;

fn agent_transport(profile: &AgentProfile) -> AgentTransport {
    #[cfg(windows)]
    return job::JobAgent::new(agent_config(profile));
    #[cfg(not(windows))]
    AcpAgent::new(agent_config(profile))
}

/// Prazo de cada etapa do handshake: a primeira execução de um agente `npx`/`uvx` ainda baixa o
/// pacote antes de responder, então ganha [`HANDSHAKE_TIMEOUT_FIRST_RUN`]; `connected_before` são
/// os ids que já conectaram nesta máquina.
fn handshake_timeout(profile: &AgentProfile, connected_before: &HashSet<String>) -> Duration {
    let runner = Path::new(profile.command.trim())
        .file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| {
            PACKAGE_RUNNER_COMMANDS
                .iter()
                .any(|name| name.eq_ignore_ascii_case(stem))
        });
    let used = profile
        .id
        .as_ref()
        .is_some_and(|id| connected_before.contains(id));
    if runner && !used {
        HANDSHAKE_TIMEOUT_FIRST_RUN
    } else {
        HANDSHAKE_TIMEOUT
    }
}

/// Launch configuration of the agent process: resolved executable, arguments and environment.
fn agent_config(profile: &AgentProfile) -> AcpAgentConfig {
    let command = profile.command.trim();
    // The full path (`npx.cmd`), because the OS only completes `.exe`; keep the name for a clear error.
    let program = resolve_executable(command).unwrap_or_else(|| PathBuf::from(command));
    let mut config = AcpAgentConfig::new(program).args(profile.args.iter().cloned());
    // Adapters such as `pi-acp` look for their own CLI on `PATH`.
    if let Some(path) = crate::path_env::user_path().and_then(|p| p.into_string().ok()) {
        config = config.env("PATH", path);
    }
    // Last, so the registry can override: e.g. `VT_ACP_ENABLED=1` switches vtcode into ACP mode.
    config.envs(profile.env.iter())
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
    spawn_acp_session_with_transport_resuming(transport, workspace_root, hooks, None)
}

/// Like [`spawn_acp_session_with_transport`], resuming `resume_session_id` (see [`spawn_acp_session`]).
///
/// # Errors
///
/// Returns [`AcpError::InvalidWorkspaceRoot`] if `workspace_root` cannot be canonicalized.
pub fn spawn_acp_session_with_transport_resuming<T>(
    transport: T,
    workspace_root: &Path,
    hooks: Arc<dyn WorkspaceFileHooks>,
    resume_session_id: Option<String>,
) -> Result<(AcpSessionHandle, mpsc::Receiver<AgentEvent>), AcpError>
where
    T: ConnectTo<Client> + Send + 'static,
{
    start_session(
        std::future::ready(transport),
        workspace_root,
        hooks,
        HANDSHAKE_TIMEOUT,
        resume_session_id,
    )
}

/// `transport` resolve só dentro da tarefa da sessão (depois de `Connecting`).
fn start_session<T>(
    transport: impl Future<Output = T> + Send + 'static,
    workspace_root: &Path,
    hooks: Arc<dyn WorkspaceFileHooks>,
    handshake_timeout: Duration,
    resume_session_id: Option<String>,
) -> Result<(AcpSessionHandle, mpsc::Receiver<AgentEvent>), AcpError>
where
    T: ConnectTo<Client> + Send + 'static,
{
    let fs_guard = Arc::new(WorkspaceFsGuard::new(workspace_root)?);
    let canonical_root = fs_guard.root().to_path_buf();
    let (cmd_tx, cmd_rx) = mpsc::channel(COMMAND_CHANNEL_CAPACITY);
    let (event_tx, event_rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);

    tokio::spawn(async move {
        let setup = SessionSetup {
            workspace_root: canonical_root,
            fs_guard,
            hooks,
            handshake_timeout,
            resume_session_id,
        };
        run_session_loop(transport, setup, cmd_rx, event_tx).await;
    });

    Ok((AcpSessionHandle { cmd_tx }, event_rx))
}

/// Error answered to the agent for a failed `fs/*` callback; a missing file is `-32002`, so the
/// agent can tell "create it" from a bad request.
fn fs_error(err: &AcpError) -> agent_client_protocol::Error {
    match err {
        AcpError::Io { path, source } if source.kind() == std::io::ErrorKind::NotFound => {
            ProtocolError::resource_not_found(Some(path.display().to_string())).into()
        }
        _ => agent_client_protocol::Error::invalid_params().data(err.to_string()),
    }
}

/// O que a tarefa da sessão recebe de [`start_session`].
struct SessionSetup {
    workspace_root: PathBuf,
    fs_guard: Arc<WorkspaceFsGuard>,
    hooks: Arc<dyn WorkspaceFileHooks>,
    handshake_timeout: Duration,
    resume_session_id: Option<String>,
}

async fn run_session_loop<T>(
    transport: impl Future<Output = T>,
    setup: SessionSetup,
    mut cmd_rx: mpsc::Receiver<AgentCommand>,
    event_tx: mpsc::Sender<AgentEvent>,
) where
    T: ConnectTo<Client> + Send + 'static,
{
    let SessionSetup {
        workspace_root,
        fs_guard,
        hooks,
        handshake_timeout,
        resume_session_id,
    } = setup;
    let _ = event_tx
        .send(AgentEvent::StateChanged {
            state: ConnectionState::Connecting,
            session_id: None,
            agent_name: None,
        })
        .await;

    let transport = transport.await;
    let pending_permissions: PendingPermissions = Arc::new(Mutex::new(HashMap::new()));
    let next_perm_id = Arc::new(AtomicU64::new(1));

    // Ligado durante `session/load`: o agente reenvia a conversa antiga e o transcript já a tem.
    let replaying = Arc::new(AtomicBool::new(false));
    let notif_replaying = Arc::clone(&replaying);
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
                if !notif_replaying.load(Ordering::Acquire)
                    && let Some(ev) = map_session_update(&notification.update)
                {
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
                let rx = queue_permission(&request, &request_id, &perm_map, &perm_tx).await;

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
                    Err(err) => responder.respond_with_error(fs_error(&err))?,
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
                    Err(err) => responder.respond_with_error(fs_error(&err))?,
                }
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(transport, async |cx: ConnectionTo<Agent>| {
            let Some((agent_name, started)) = handshake(
                &cx,
                &workspace_root,
                handshake_timeout,
                resume_session_id,
                &replaying,
                &mut cmd_rx,
                &event_tx,
            )
            .await?
            else {
                return Ok(());
            };
            let session = ActiveSession {
                cx: &cx,
                session_id_str: started.session_id.0.to_string(),
                session_id: started.session_id.clone(),
                agent_name,
                event_tx: &event_tx,
            };
            session.publish_ready(started).await;
            session
                .run_commands(&mut cmd_rx, &pending_permissions)
                .await;

            Ok(())
        })
        .await;

    announce_end(result, &event_tx).await;
}

/// Reporta o erro que encerrou a sessão (se houve) e termina sempre em `Disconnected`.
async fn announce_end(
    result: Result<(), agent_client_protocol::Error>,
    event_tx: &mpsc::Sender<AgentEvent>,
) {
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

/// Guarda o pedido como pendente (com as opções oferecidas) e o anuncia à UI; a resposta chega
/// pelo canal devolvido.
async fn queue_permission(
    request: &RequestPermissionRequest,
    request_id: &str,
    pending_permissions: &PendingPermissions,
    event_tx: &mpsc::Sender<AgentEvent>,
) -> oneshot::Receiver<PermissionDecision> {
    let (title, options) = permission_prompt(request);
    let (tx, rx) = oneshot::channel();
    pending_permissions.lock().await.insert(
        request_id.to_owned(),
        PendingPermission {
            option_ids: options.iter().map(|opt| opt.option_id.clone()).collect(),
            reply: tx,
        },
    );
    let _ = event_tx
        .send(AgentEvent::PermissionRequested {
            request_id: request_id.to_owned(),
            title,
            options,
        })
        .await;
    rx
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

/// Sessão aberta pelo handshake, por `session/new` ou `session/load`.
struct StartedSession {
    session_id: SessionId,
    modes: Option<SessionModeState>,
    config_options: Option<Vec<SessionConfigOption>>,
}

impl From<NewSessionResponse> for StartedSession {
    fn from(res: NewSessionResponse) -> Self {
        Self {
            session_id: res.session_id,
            modes: res.modes,
            config_options: res.config_options,
        }
    }
}

/// Resultado do handshake: `None` quando o usuário desconectou antes de a sessão existir.
type HandshakeOutcome = Option<(Option<String>, StartedSession)>;

/// `initialize` + `session/new` (ou `session/load`) com `deadline` por etapa; retorna o nome do
/// agente e a sessão. Se o agente exige login, emite `AuthRequired` e espera `Authenticate` antes
/// de repetir o pedido.
///
/// Com `resume_session_id` e `loadSession` nas capacidades do agente, o pedido é `session/load` e
/// `replaying` fica ligado até a resposta, para a UI não receber o histórico reenviado. Sem o
/// suporte, ou se o load falha, abre `session/new` e emite [`AgentEvent::ContextNotRestored`].
async fn handshake(
    cx: &ConnectionTo<Agent>,
    workspace_root: &Path,
    deadline: Duration,
    mut resume_session_id: Option<String>,
    replaying: &AtomicBool,
    cmd_rx: &mut mpsc::Receiver<AgentCommand>,
    event_tx: &mpsc::Sender<AgentEvent>,
) -> Result<HandshakeOutcome, agent_client_protocol::Error> {
    let init_req = InitializeRequest::new(ProtocolVersion::V1)
        .client_capabilities(
            ClientCapabilities::new().fs(FileSystemCapabilities::new()
                .read_text_file(true)
                .write_text_file(true)),
        )
        .client_info(Implementation::new(CLIENT_NAME, env!("CARGO_PKG_VERSION")));

    let Some(init_response) =
        handshake_step(deadline, cx.send_request(init_req).block_task(), cmd_rx).await
    else {
        return Ok(None);
    };
    let init_response = init_response?;

    let agent_name = init_response
        .agent_info
        .as_ref()
        .map(|info| info.title.clone().unwrap_or_else(|| info.name.clone()));
    // `terminal` methods run the agent in a console, not through `authenticate`: not offered here.
    let methods: Vec<AuthMethodDto> = init_response
        .auth_methods
        .iter()
        .filter(|m| matches!(m, AuthMethod::Agent(_)))
        .map(|m| AuthMethodDto {
            id: m.id().0.to_string(),
            name: m.name().to_owned(),
            description: m.description().map(str::to_owned),
        })
        .collect();

    // O `cmd.exe` recusa `\\?\C:\...` como diretório atual: o agente recebe o caminho comum.
    let cwd = display_path(workspace_root);
    if resume_session_id.is_some() && !init_response.agent_capabilities.load_session {
        resume_session_id = None;
        let _ = event_tx.send(AgentEvent::ContextNotRestored).await;
    }
    loop {
        let session = if let Some(saved) = &resume_session_id {
            let load = cx
                .send_request(LoadSessionRequest::new(
                    SessionId::new(saved.as_str()),
                    cwd.clone(),
                ))
                .block_task();
            replaying.store(true, Ordering::Release);
            let outcome = handshake_step(deadline, load, cmd_rx).await;
            replaying.store(false, Ordering::Release);
            outcome.map(|res| {
                res.map(|loaded| StartedSession {
                    session_id: SessionId::new(saved.as_str()),
                    modes: loaded.modes,
                    config_options: loaded.config_options,
                })
            })
        } else {
            let new_session = cx
                .send_request(NewSessionRequest::new(cwd.clone()))
                .block_task();
            handshake_step(deadline, new_session, cmd_rx)
                .await
                .map(|res| res.map(StartedSession::from))
        };
        let Some(session) = session else {
            return Ok(None);
        };
        match session {
            Ok(started) => return Ok(Some((agent_name, started))),
            Err(err) if err.code == ErrorCode::AuthRequired && !methods.is_empty() => {
                let _ = event_tx
                    .send(AgentEvent::AuthRequired {
                        methods: methods.clone(),
                    })
                    .await;
                if !authenticate_with_user(cx, &methods, cmd_rx, event_tx).await {
                    return Ok(None);
                }
            }
            // O load falhou (sessão apagada pelo agente, prazo...): a conversa segue numa sessão nova.
            Err(err) if resume_session_id.is_some() => {
                tracing::warn!(error = %err, "session/load failed; opening a new session");
                resume_session_id = None;
                let _ = event_tx.send(AgentEvent::ContextNotRestored).await;
            }
            Err(err) => return Err(err),
        }
    }
}

/// Espera a resposta de uma etapa do handshake por até `deadline`. Devolve `None` se o usuário
/// desconectar antes (o agente pode levar minutos no primeiro `npx`); estourar o prazo vira erro.
async fn handshake_step<T>(
    deadline: Duration,
    request: impl Future<Output = Result<T, agent_client_protocol::Error>>,
    cmd_rx: &mut mpsc::Receiver<AgentCommand>,
) -> Option<Result<T, agent_client_protocol::Error>> {
    let request = tokio::time::timeout(deadline, request);
    tokio::pin!(request);
    loop {
        tokio::select! {
            outcome = &mut request => {
                return Some(outcome.unwrap_or_else(|_| {
                    Err(agent_client_protocol::Error::internal_error()
                        .data(AcpError::HandshakeTimeout.to_string()))
                }));
            }
            cmd = cmd_rx.recv() => {
                if matches!(cmd, None | Some(AgentCommand::Disconnect)) {
                    return None;
                }
            }
        }
    }
}

/// Espera o usuário escolher um método e chama `authenticate`. Falha vira `Error` e volta a
/// oferecer os métodos. Devolve `false` se o usuário desconectou (ou o canal fechou).
async fn authenticate_with_user(
    cx: &ConnectionTo<Agent>,
    methods: &[AuthMethodDto],
    cmd_rx: &mut mpsc::Receiver<AgentCommand>,
    event_tx: &mpsc::Sender<AgentEvent>,
) -> bool {
    loop {
        let method_id = loop {
            match cmd_rx.recv().await {
                None | Some(AgentCommand::Disconnect) => return false,
                Some(AgentCommand::Authenticate { method_id }) => {
                    if methods.iter().any(|m| m.id == method_id) {
                        break method_id;
                    }
                    let _ = event_tx
                        .send(AgentEvent::Error {
                            message: UNKNOWN_AUTH_METHOD_MESSAGE.to_owned(),
                        })
                        .await;
                }
                Some(_) => {}
            }
        };

        let request = tokio::time::timeout(
            AUTHENTICATE_TIMEOUT,
            cx.send_request(AuthenticateRequest::new(method_id))
                .block_task(),
        );
        tokio::pin!(request);
        let outcome = loop {
            tokio::select! {
                result = &mut request => break result,
                cmd = cmd_rx.recv() => {
                    if matches!(cmd, None | Some(AgentCommand::Disconnect)) {
                        return false;
                    }
                }
            }
        };
        match outcome {
            Ok(Ok(_)) => return true,
            Ok(Err(err)) => {
                let _ = event_tx
                    .send(AgentEvent::Error {
                        message: err.to_string(),
                    })
                    .await;
            }
            Err(_) => {
                let _ = event_tx
                    .send(AgentEvent::Error {
                        message: AcpError::HandshakeTimeout.to_string(),
                    })
                    .await;
            }
        }
        // Volta a oferecer os métodos depois da falha.
        let _ = event_tx
            .send(AgentEvent::AuthRequired {
                methods: methods.to_vec(),
            })
            .await;
    }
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
    async fn publish_ready(&self, session_res: StartedSession) {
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

    /// Laço de comandos até `Disconnect`, canal fechado ou o agente fechar a conexão; responde
    /// como canceladas as permissões pendentes ao sair. O fim do turno também passa por aqui,
    /// então `Ready` nunca é emitido por uma tarefa solta depois de `Disconnected`.
    async fn run_commands(
        &self,
        cmd_rx: &mut mpsc::Receiver<AgentCommand>,
        pending_permissions: &PendingPermissions,
    ) {
        let mut active_turn: Option<TurnResponse> = None;
        // Troca de modo/opção corre fora do laço: um agente mudo não pode travar Cancel nem Disconnect.
        let mut changes: JoinSet<AgentEvent> = JoinSet::new();

        loop {
            tokio::select! {
                cmd = cmd_rx.recv() => {
                    let Some(cmd) = cmd else { break };
                    match cmd {
                        AgentCommand::Connect { .. }
                        | AgentCommand::ListAgents
                        | AgentCommand::InstallAndConnect { .. }
                        | AgentCommand::Authenticate { .. } => {}
                        AgentCommand::Disconnect => break,
                        AgentCommand::ResolvePermission {
                            request_id,
                            decision,
                        } => {
                            if let Err(message) =
                                resolve_permission(pending_permissions, &request_id, decision).await
                            {
                                tracing::warn!(%request_id, "{message}");
                                self.emit_error(message.to_owned()).await;
                            }
                        }
                        AgentCommand::CancelTurn => {
                            let _ = self
                                .cx
                                .send_notification(CancelNotification::new(self.session_id.clone()));
                            // Sem resposta às permissões o agente não encerra o turno (ACP).
                            cancel_pending_permissions(pending_permissions).await;
                        }
                        AgentCommand::SetMode { mode_id } => {
                            changes.spawn(set_mode(self.cx.clone(), self.session_id.clone(), mode_id));
                        }
                        AgentCommand::SetConfigOption { config_id, value } => {
                            changes.spawn(set_config_option(
                                self.cx.clone(),
                                self.session_id.clone(),
                                config_id,
                                value,
                            ));
                        }
                        AgentCommand::SendPrompt { text, context } => {
                            if active_turn.is_some() {
                                self.emit_error(TURN_ALREADY_ACTIVE_MESSAGE.to_owned()).await;
                            } else {
                                active_turn = Some(self.start_prompt_turn(text, context).await);
                            }
                        }
                    }
                }
                result = async {
                    match active_turn.as_mut() {
                        Some(turn) => turn.await,
                        None => std::future::pending().await,
                    }
                } => {
                    active_turn = None;
                    if !self.finish_turn(result).await {
                        break;
                    }
                }
                Some(done) = changes.join_next(), if !changes.is_empty() => {
                    if let Ok(event) = done {
                        self.emit(event).await;
                    }
                }
                () = self.cx.incoming_closed() => break,
            }
        }

        cancel_pending_permissions(pending_permissions).await;
    }

    /// Anuncia o fim do turno e volta a `Ready`. Devolve `false` se o agente caiu no meio do turno:
    /// aí o laço encerra e `Disconnected` é o último estado emitido.
    async fn finish_turn(
        &self,
        result: Result<PromptResponse, agent_client_protocol::Error>,
    ) -> bool {
        match result {
            Ok(resp) => {
                self.emit(AgentEvent::TurnCompleted {
                    stop_reason: mapping::stop_reason_name(resp.stop_reason),
                })
                .await;
            }
            Err(err)
                if agent_client_protocol::is_incoming_transport_closed(&err)
                    || agent_client_protocol::is_connection_terminated(&err) =>
            {
                self.emit_error(AcpError::Disconnected.to_string()).await;
                return false;
            }
            Err(err) => self.emit_error(err.to_string()).await,
        }
        self.emit(AgentEvent::StateChanged {
            state: ConnectionState::Ready,
            session_id: Some(self.session_id_str.clone()),
            agent_name: self.agent_name.clone(),
        })
        .await;
        true
    }

    /// Marca `Busy`, envia o prompt e devolve a resposta do agente, aguardada pelo laço de comandos.
    async fn start_prompt_turn(
        &self,
        text: String,
        context: Option<SchemaContext>,
    ) -> TurnResponse {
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
        Box::pin(self.cx.send_request(prompt_req).block_task())
    }
}

/// `session/set_mode` com [`SET_MODE_TIMEOUT`]; devolve o evento a publicar.
async fn set_mode(cx: ConnectionTo<Agent>, session_id: SessionId, mode_id: String) -> AgentEvent {
    let req = SetSessionModeRequest::new(session_id, mode_id.clone());
    match tokio::time::timeout(SET_MODE_TIMEOUT, cx.send_request(req).block_task()).await {
        Ok(Ok(_)) => AgentEvent::ModesUpdated {
            current_mode_id: mode_id,
            modes: Vec::new(),
        },
        Ok(Err(err)) => AgentEvent::Error {
            message: err.to_string(),
        },
        Err(_) => AgentEvent::Error {
            message: SET_MODE_TIMEOUT_MESSAGE.to_owned(),
        },
    }
}

/// `session/set_config_option` com [`SET_MODE_TIMEOUT`]; devolve o evento a publicar.
async fn set_config_option(
    cx: ConnectionTo<Agent>,
    session_id: SessionId,
    config_id: String,
    value: String,
) -> AgentEvent {
    let req = SetSessionConfigOptionRequest::new(session_id, config_id, value.as_str());
    match tokio::time::timeout(SET_MODE_TIMEOUT, cx.send_request(req).block_task()).await {
        Ok(Ok(resp)) => AgentEvent::ConfigOptionsUpdated {
            options: map_config_options(&resp.config_options),
        },
        Ok(Err(err)) => AgentEvent::Error {
            message: err.to_string(),
        },
        Err(_) => AgentEvent::Error {
            message: SET_MODE_TIMEOUT_MESSAGE.to_owned(),
        },
    }
}

/// Responde como canceladas todas as permissões pendentes (cancelar o turno ou encerrar a sessão).
async fn cancel_pending_permissions(pending_permissions: &PendingPermissions) {
    for (_, pending) in pending_permissions.lock().await.drain() {
        let _ = pending.reply.send(PermissionDecision::Cancelled);
    }
}

/// Entrega a decisão da UI ao agente, se o pedido existe e a opção estava entre as oferecidas.
/// Uma recusa deixa o pedido pendente, para o usuário ainda poder responder.
async fn resolve_permission(
    pending_permissions: &PendingPermissions,
    request_id: &str,
    decision: PermissionDecision,
) -> Result<(), &'static str> {
    let mut pending_map = pending_permissions.lock().await;
    let Some(pending) = pending_map.get(request_id) else {
        return Err(UNKNOWN_PERMISSION_MESSAGE);
    };
    if let PermissionDecision::Selected { option_id } = &decision
        && !pending.option_ids.contains(option_id)
    {
        return Err(UNOFFERED_PERMISSION_OPTION_MESSAGE);
    }
    if let Some(pending) = pending_map.remove(request_id) {
        let _ = pending.reply.send(decision);
    }
    Ok(())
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
