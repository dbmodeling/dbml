//! ACP v1 client session runner, permission mediation, and workspace file callbacks.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    CancelNotification, ClientCapabilities, ContentBlock, FileSystemCapabilities, Implementation,
    InitializeRequest, NewSessionRequest, PermissionOptionId, PermissionOptionKind, PromptRequest,
    ReadTextFileRequest, ReadTextFileResponse, RequestPermissionOutcome, RequestPermissionRequest,
    RequestPermissionResponse, SelectedPermissionOutcome, SessionConfigKind, SessionConfigOption,
    SessionConfigSelectOptions, SessionId, SessionModeState, SessionNotification, SessionUpdate,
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
    AgentCommand, AgentEvent, AgentProfile, ConfigChoiceDto, ConfigOptionDto, ConnectionState,
    PermissionDecision, PermissionOptionDto, SessionModeDto,
};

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
    let config = AcpAgentConfig::new(profile.command.trim()).args(profile.args.iter().cloned());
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
                    let outcome = match rx.await {
                        Ok(PermissionDecision::Selected { option_id }) => {
                            RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(
                                PermissionOptionId::new(option_id),
                            ))
                        }
                        Ok(PermissionDecision::Cancelled) | Err(_) => {
                            RequestPermissionOutcome::Cancelled
                        }
                    };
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
                cx.send_request(NewSessionRequest::new(workspace_root.clone()))
                    .block_task(),
            )
            .await
            .map_err(|_| {
                agent_client_protocol::Error::internal_error()
                    .data(AcpError::HandshakeTimeout.to_string())
            })??;

            let session_id: SessionId = session_res.session_id;
            let session_id_str = session_id.0.to_string();

            let _ = event_tx
                .send(AgentEvent::StateChanged {
                    state: ConnectionState::Ready,
                    session_id: Some(session_id_str.clone()),
                    agent_name: agent_name.clone(),
                })
                .await;

            if let Some(modes_state) = session_res.modes {
                let _ = event_tx.send(map_mode_state(&modes_state)).await;
            }
            if let Some(config_opts) = session_res.config_options {
                let options = map_config_options(&config_opts);
                if !options.is_empty() {
                    let _ = event_tx
                        .send(AgentEvent::ConfigOptionsUpdated { options })
                        .await;
                }
            }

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
                        let _ = cx.send_notification(CancelNotification::new(session_id.clone()));
                    }
                    AgentCommand::SetMode { mode_id } => {
                        let req = SetSessionModeRequest::new(session_id.clone(), mode_id.clone());
                        match cx.send_request(req).block_task().await {
                            Ok(_) => {
                                let _ = event_tx
                                    .send(AgentEvent::ModesUpdated {
                                        current_mode_id: mode_id,
                                        modes: Vec::new(),
                                    })
                                    .await;
                            }
                            Err(err) => {
                                let _ = event_tx
                                    .send(AgentEvent::Error {
                                        message: err.to_string(),
                                    })
                                    .await;
                            }
                        }
                    }
                    AgentCommand::SetConfigOption { config_id, value } => {
                        let req = SetSessionConfigOptionRequest::new(
                            session_id.clone(),
                            config_id,
                            value.as_str(),
                        );
                        match cx.send_request(req).block_task().await {
                            Ok(resp) => {
                                let options = map_config_options(&resp.config_options);
                                let _ = event_tx
                                    .send(AgentEvent::ConfigOptionsUpdated { options })
                                    .await;
                            }
                            Err(err) => {
                                let _ = event_tx
                                    .send(AgentEvent::Error {
                                        message: err.to_string(),
                                    })
                                    .await;
                            }
                        }
                    }
                    AgentCommand::SendPrompt { text, context } => {
                        let full_prompt = match context.and_then(|c| c.format_prompt_prefix()) {
                            Some(prefix) => format!("{prefix}{text}"),
                            None => text,
                        };

                        let _ = event_tx
                            .send(AgentEvent::StateChanged {
                                state: ConnectionState::Busy,
                                session_id: Some(session_id_str.clone()),
                                agent_name: agent_name.clone(),
                            })
                            .await;

                        let prompt_req = PromptRequest::new(
                            session_id.clone(),
                            vec![ContentBlock::from(full_prompt)],
                        );
                        let sent = cx.send_request(prompt_req);
                        let tx_done = event_tx.clone();
                        let sid_done = session_id_str.clone();
                        let name_done = agent_name.clone();

                        active_turn = Some(tokio::spawn(async move {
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
                        }));
                    }
                }
            }

            // Cancel any pending permissions on disconnect.
            let mut pending = pending_permissions.lock().await;
            for (_, tx) in pending.drain() {
                let _ = tx.send(PermissionDecision::Cancelled);
            }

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

async fn handle_read_text_file(
    guard: &WorkspaceFsGuard,
    hooks: &dyn WorkspaceFileHooks,
    request: &ReadTextFileRequest,
) -> Result<String, AcpError> {
    let canonical = guard.resolve_path(&request.path)?;
    let raw = match hooks.read_text_file(&canonical)? {
        Some(buf) => buf,
        None => tokio::fs::read_to_string(&canonical)
            .await
            .map_err(|source| AcpError::Io {
                path: canonical.clone(),
                source,
            })?,
    };
    guard.check_size(&canonical, raw.len())?;
    Ok(slice_lines(&raw, request.line, request.limit))
}

async fn handle_write_text_file(
    guard: &WorkspaceFsGuard,
    hooks: &dyn WorkspaceFileHooks,
    request: &WriteTextFileRequest,
) -> Result<(), AcpError> {
    let canonical = guard.resolve_path(&request.path)?;
    guard.check_size(&canonical, request.content.len())?;

    if hooks.write_text_file(&canonical, &request.content)? {
        return Ok(());
    }

    if let Some(parent) = canonical.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|source| AcpError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
    }

    tokio::fs::write(&canonical, &request.content)
        .await
        .map_err(|source| AcpError::Io {
            path: canonical,
            source,
        })
}

fn slice_lines(content: &str, start_line: Option<u32>, limit: Option<u32>) -> String {
    if start_line.is_none() && limit.is_none() {
        return content.to_owned();
    }
    let skip = start_line.unwrap_or(1).saturating_sub(1) as usize;
    let iter = content.lines().skip(skip);
    let collected: Vec<&str> = match limit {
        Some(max) => iter.take(max as usize).collect(),
        None => iter.collect(),
    };
    collected.join("\n")
}

fn map_session_update(update: &SessionUpdate) -> Option<AgentEvent> {
    match update {
        SessionUpdate::AgentMessageChunk(chunk) => {
            extract_text(&chunk.content).map(|text| AgentEvent::TextDelta {
                text: text.to_owned(),
            })
        }
        SessionUpdate::AgentThoughtChunk(chunk) => {
            extract_text(&chunk.content).map(|text| AgentEvent::ThoughtDelta {
                text: text.to_owned(),
            })
        }
        SessionUpdate::ToolCall(tc) => Some(AgentEvent::ToolCallUpdated {
            tool_call_id: tc.tool_call_id.0.to_string(),
            title: tc.title.clone(),
            status: format!("{:?}", tc.status).to_ascii_lowercase(),
        }),
        SessionUpdate::ToolCallUpdate(tc) => Some(AgentEvent::ToolCallUpdated {
            tool_call_id: tc.tool_call_id.0.to_string(),
            title: tc.fields.title.clone().unwrap_or_default(),
            status: tc
                .fields
                .status
                .map_or_else(String::new, |s| format!("{s:?}").to_ascii_lowercase()),
        }),
        SessionUpdate::CurrentModeUpdate(upd) => Some(AgentEvent::ModesUpdated {
            current_mode_id: upd.current_mode_id.0.to_string(),
            modes: Vec::new(),
        }),
        SessionUpdate::ConfigOptionUpdate(upd) => Some(AgentEvent::ConfigOptionsUpdated {
            options: map_config_options(&upd.config_options),
        }),
        _ => None,
    }
}

fn map_mode_state(state: &SessionModeState) -> AgentEvent {
    AgentEvent::ModesUpdated {
        current_mode_id: state.current_mode_id.0.to_string(),
        modes: state
            .available_modes
            .iter()
            .map(|m| SessionModeDto {
                id: m.id.0.to_string(),
                name: m.name.clone(),
                description: m.description.clone(),
            })
            .collect(),
    }
}

fn map_config_options(options: &[SessionConfigOption]) -> Vec<ConfigOptionDto> {
    options
        .iter()
        .filter_map(|opt| match &opt.kind {
            SessionConfigKind::Select(sel) => {
                let choices = match &sel.options {
                    SessionConfigSelectOptions::Ungrouped(items) => items
                        .iter()
                        .map(|i| ConfigChoiceDto {
                            value: i.value.0.to_string(),
                            name: i.name.clone(),
                        })
                        .collect(),
                    SessionConfigSelectOptions::Grouped(groups) => groups
                        .iter()
                        .flat_map(|g| {
                            g.options.iter().map(|i| ConfigChoiceDto {
                                value: i.value.0.to_string(),
                                name: i.name.clone(),
                            })
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                Some(ConfigOptionDto {
                    id: opt.id.0.to_string(),
                    name: opt.name.clone(),
                    category: opt
                        .category
                        .as_ref()
                        .map(|c| format!("{c:?}").to_ascii_lowercase()),
                    current_value: sel.current_value.0.to_string(),
                    choices,
                })
            }
            _ => None,
        })
        .collect()
}

fn extract_text(block: &ContentBlock) -> Option<&str> {
    match block {
        ContentBlock::Text(text) => Some(text.text.as_str()),
        _ => None,
    }
}

const fn permission_kind_label(kind: PermissionOptionKind) -> &'static str {
    match kind {
        PermissionOptionKind::AllowOnce => "allow_once",
        PermissionOptionKind::AllowAlways => "allow_always",
        PermissionOptionKind::RejectOnce => "reject_once",
        PermissionOptionKind::RejectAlways => "reject_always",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex as StdMutex;

    use agent_client_protocol::v1::schema::{
        ContentChunk, InitializeResponse, NewSessionResponse, PermissionOption, PromptResponse,
        StopReason, ToolCallId, ToolCallUpdate, ToolCallUpdateFields,
    };
    use tempfile::tempdir;

    use super::*;

    struct RecordingHooks {
        writes: StdMutex<Vec<(PathBuf, String)>>,
    }

    impl WorkspaceFileHooks for RecordingHooks {
        fn write_text_file(&self, canonical_path: &Path, content: &str) -> Result<bool, AcpError> {
            self.writes
                .lock()
                .unwrap()
                .push((canonical_path.to_path_buf(), content.to_owned()));
            Ok(true)
        }
    }

    #[tokio::test]
    async fn full_acp_handshake_prompt_permission_and_fs_hooks() {
        let dir = tempdir().unwrap();
        let dbml_path = dir.path().join("schema.dbml");
        std::fs::write(&dbml_path, "Table users { id int [pk] }\n").unwrap();

        let hooks = Arc::new(RecordingHooks {
            writes: StdMutex::new(Vec::new()),
        });

        let target_path = dbml_path.clone();
        let mock_agent = Agent
            .v1()
            .name("mock-acp-agent")
            .on_receive_request(
                async move |_req: InitializeRequest, responder, _cx: ConnectionTo<Client>| {
                    responder.respond(
                        InitializeResponse::new(ProtocolVersion::V1)
                            .agent_info(Implementation::new("mock-agent", "0.1.0")),
                    )?;
                    Ok(())
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |_req: NewSessionRequest, responder, _cx: ConnectionTo<Client>| {
                    responder.respond(NewSessionResponse::new("sess-42"))?;
                    Ok(())
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |req: PromptRequest, responder, cx: ConnectionTo<Client>| {
                    let target_path = target_path.clone();
                    tokio::spawn(async move {
                        let sid = req.session_id.clone();
                        // 1. Stream a text delta.
                        cx.send_notification(SessionNotification::new(
                            sid.clone(),
                            SessionUpdate::AgentMessageChunk(ContentChunk::new(
                                ContentBlock::from("Updating schema..."),
                            )),
                        ))
                        .unwrap();

                        // 2. Request permission from client.
                        let perm_req = RequestPermissionRequest::new(
                            sid.clone(),
                            ToolCallUpdate::new(
                                ToolCallId::new("tc-1"),
                                ToolCallUpdateFields::new().title("Write schema.dbml"),
                            ),
                            vec![PermissionOption::new(
                                PermissionOptionId::new("allow-once"),
                                "Allow once",
                                PermissionOptionKind::AllowOnce,
                            )],
                        );
                        let perm_response = cx.send_request(perm_req).block_task().await.unwrap();
                        assert!(matches!(
                            perm_response.outcome,
                            RequestPermissionOutcome::Selected(_)
                        ));

                        // 3. Read & write the DBML file via ACP fs callbacks.
                        let read_res = cx
                            .send_request(ReadTextFileRequest::new(
                                sid.clone(),
                                target_path.clone(),
                            ))
                            .block_task()
                            .await
                            .unwrap();
                        assert!(read_res.content.contains("Table users"));

                        cx.send_request(WriteTextFileRequest::new(
                            sid,
                            target_path,
                            "Table users { id int [pk] }\nTable orders { id int [pk] }\n",
                        ))
                        .block_task()
                        .await
                        .unwrap();

                        responder
                            .respond(PromptResponse::new(StopReason::EndTurn))
                            .unwrap();
                    });
                    Ok(())
                },
                agent_client_protocol::on_receive_request!(),
            );

        let (handle, mut events) = spawn_acp_session_with_transport(
            mock_agent,
            dir.path(),
            Arc::clone(&hooks) as Arc<dyn WorkspaceFileHooks>,
        )
        .unwrap();

        // Wait for Ready state.
        let mut saw_ready = false;
        while let Some(ev) = events.recv().await {
            if let AgentEvent::StateChanged {
                state: ConnectionState::Ready,
                session_id,
                agent_name,
            } = ev
            {
                assert_eq!(session_id.as_deref(), Some("sess-42"));
                assert_eq!(agent_name.as_deref(), Some("mock-agent"));
                saw_ready = true;
                break;
            }
        }
        assert!(saw_ready);

        // Send a prompt.
        handle
            .send(AgentCommand::SendPrompt {
                text: "Add orders table".to_owned(),
                context: None,
            })
            .await
            .unwrap();

        let mut saw_delta = false;
        let mut saw_completed = false;
        while let Some(ev) = events.recv().await {
            match ev {
                AgentEvent::TextDelta { text } => {
                    assert_eq!(text, "Updating schema...");
                    saw_delta = true;
                }
                AgentEvent::PermissionRequested {
                    request_id,
                    options,
                    ..
                } => {
                    handle
                        .send(AgentCommand::ResolvePermission {
                            request_id,
                            decision: PermissionDecision::Selected {
                                option_id: options[0].option_id.clone(),
                            },
                        })
                        .await
                        .unwrap();
                }
                AgentEvent::TurnCompleted { .. } => {
                    saw_completed = true;
                    break;
                }
                AgentEvent::Error { message } => panic!("unexpected ACP error: {message}"),
                _ => {}
            }
        }
        assert!(saw_delta);
        assert!(saw_completed);

        {
            let writes = hooks.writes.lock().unwrap();
            assert_eq!(writes.len(), 1);
            assert!(writes[0].1.contains("Table orders"));
        }

        handle.send(AgentCommand::Disconnect).await.unwrap();
    }
}
