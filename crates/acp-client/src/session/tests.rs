use std::sync::Mutex as StdMutex;

use agent_client_protocol::v1::schema::{
    AgentCapabilities, AuthMethodAgent, AuthenticateResponse, ContentChunk, InitializeResponse,
    LoadSessionRequest, LoadSessionResponse, NewSessionResponse, PermissionOption,
    PermissionOptionKind, PromptResponse, SessionUpdate, StopReason, ToolCallId, ToolCallUpdate,
    ToolCallUpdateFields,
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

/// Script do agente simulado durante um turno: delta de texto, pedido de permissão,
/// leitura e escrita do DBML pelos callbacks de fs do ACP.
async fn run_mock_turn(cx: &ConnectionTo<Client>, sid: SessionId, target_path: PathBuf) {
    // 1. Stream a text delta.
    cx.send_notification(SessionNotification::new(
        sid.clone(),
        SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::from(
            "Updating schema...",
        ))),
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
        .send_request(ReadTextFileRequest::new(sid.clone(), target_path.clone()))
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
                    run_mock_turn(&cx, req.session_id.clone(), target_path).await;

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

#[test]
fn profile_env_reaches_the_agent_process() {
    let profile = AgentProfile {
        command: "vtcode".to_owned(),
        env: [("VT_ACP_ENABLED".to_owned(), "1".to_owned())].into(),
        ..AgentProfile::default()
    };
    let config = agent_config(&profile);
    assert_eq!(config.environment()["VT_ACP_ENABLED"], "1");
}

#[test]
fn missing_file_maps_to_resource_not_found() {
    use agent_client_protocol::v1::schema::ErrorCode;

    let io = |kind| AcpError::Io {
        path: PathBuf::from("nope.dbml"),
        source: std::io::Error::from(kind),
    };
    let missing = fs_error(&io(std::io::ErrorKind::NotFound));
    assert_eq!(missing.code, ErrorCode::ResourceNotFound);
    let other = fs_error(&io(std::io::ErrorKind::PermissionDenied));
    assert_eq!(other.code, ErrorCode::InvalidParams);
}

/// Agente simulado só com handshake; cada teste encadeia o handler de `session/prompt`.
macro_rules! mock_agent {
    ($prompt:expr) => {
        Agent
            .v1()
            .name("mock-acp-agent")
            .on_receive_request(
                async move |_req: InitializeRequest, responder, _cx: ConnectionTo<Client>| {
                    responder.respond(InitializeResponse::new(ProtocolVersion::V1))?;
                    Ok(())
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |_req: NewSessionRequest, responder, _cx: ConnectionTo<Client>| {
                    responder.respond(NewSessionResponse::new("sess-1"))?;
                    Ok(())
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request($prompt, agent_client_protocol::on_receive_request!())
    };
}

/// Espera (com prazo) um evento que satisfaça `pred`, descartando os anteriores.
async fn wait_event(
    events: &mut mpsc::Receiver<AgentEvent>,
    pred: impl Fn(&AgentEvent) -> bool,
) -> AgentEvent {
    let wait = async {
        while let Some(ev) = events.recv().await {
            if pred(&ev) {
                return ev;
            }
        }
        panic!("event channel closed before the expected event");
    };
    tokio::time::timeout(std::time::Duration::from_secs(5), wait)
        .await
        .expect("timed out waiting for the expected event")
}

fn is_state(ev: &AgentEvent, wanted: ConnectionState) -> bool {
    matches!(ev, AgentEvent::StateChanged { state, .. } if *state == wanted)
}

fn send_prompt(text: &str) -> AgentCommand {
    AgentCommand::SendPrompt {
        text: text.to_owned(),
        context: None,
    }
}

#[tokio::test]
async fn cancel_resolves_pending_permissions_as_cancelled() {
    let dir = tempdir().unwrap();
    // Desfecho que o agente recebeu do pedido de permissão (`true` = cancelado).
    let outcomes = Arc::new(StdMutex::new(Vec::<bool>::new()));
    let seen = Arc::clone(&outcomes);
    let agent = mock_agent!(async move |req: PromptRequest,
                                        responder,
                                        cx: ConnectionTo<Client>| {
        let seen = Arc::clone(&seen);
        tokio::spawn(async move {
            let perm = RequestPermissionRequest::new(
                req.session_id.clone(),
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
            let resp = cx.send_request(perm).block_task().await.unwrap();
            let cancelled = matches!(resp.outcome, RequestPermissionOutcome::Cancelled);
            seen.lock().unwrap().push(cancelled);
            let reason = if cancelled {
                StopReason::Cancelled
            } else {
                StopReason::EndTurn
            };
            responder.respond(PromptResponse::new(reason)).unwrap();
        });
        Ok(())
    });
    let (handle, mut events) =
        spawn_acp_session_with_transport(agent, dir.path(), Arc::new(DiskFileHooks)).unwrap();
    wait_event(&mut events, |e| is_state(e, ConnectionState::Ready)).await;

    handle.send(send_prompt("go")).await.unwrap();
    wait_event(&mut events, |e| {
        matches!(e, AgentEvent::PermissionRequested { .. })
    })
    .await;
    handle.send(AgentCommand::CancelTurn).await.unwrap();

    // O turno termina sem ninguém clicar no card antigo.
    wait_event(&mut events, |e| {
        matches!(e, AgentEvent::TurnCompleted { .. })
    })
    .await;
    wait_event(&mut events, |e| is_state(e, ConnectionState::Ready)).await;
    assert_eq!(*outcomes.lock().unwrap(), vec![true]);
    handle.send(AgentCommand::Disconnect).await.unwrap();
}

#[tokio::test]
async fn second_prompt_during_active_turn_is_refused() {
    let dir = tempdir().unwrap();
    let prompts = Arc::new(AtomicU64::new(0));
    let counted = Arc::clone(&prompts);
    // O agente nunca responde: o turno fica ativo até o teste desconectar.
    let agent = mock_agent!(async move |_req: PromptRequest,
                                        responder,
                                        _cx: ConnectionTo<Client>| {
        counted.fetch_add(1, Ordering::SeqCst);
        std::mem::forget(responder);
        Ok(())
    });
    let (handle, mut events) =
        spawn_acp_session_with_transport(agent, dir.path(), Arc::new(DiskFileHooks)).unwrap();
    wait_event(&mut events, |e| is_state(e, ConnectionState::Ready)).await;

    handle.send(send_prompt("first")).await.unwrap();
    wait_event(&mut events, |e| is_state(e, ConnectionState::Busy)).await;
    handle.send(send_prompt("second")).await.unwrap();
    wait_event(&mut events, |e| matches!(e, AgentEvent::Error { .. })).await;

    // Dá tempo de um segundo `session/prompt` indevido chegar ao agente.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(prompts.load(Ordering::SeqCst), 1);
    handle.send(AgentCommand::Disconnect).await.unwrap();
}

#[tokio::test]
async fn agent_dying_mid_turn_ends_in_disconnected() {
    let dir = tempdir().unwrap();
    let agent = mock_agent!(async move |_req: PromptRequest,
                                        responder,
                                        _cx: ConnectionTo<Client>| {
        std::mem::forget(responder);
        Ok(())
    });
    // O agente roda numa tarefa própria: abortá-la fecha o transporte, como o processo morrendo.
    let (client_side, agent_side) = agent_client_protocol::Channel::duplex();
    let agent_task = tokio::spawn(agent.connect_to(agent_side));
    let (handle, mut events) =
        spawn_acp_session_with_transport(client_side, dir.path(), Arc::new(DiskFileHooks)).unwrap();
    wait_event(&mut events, |e| is_state(e, ConnectionState::Ready)).await;

    handle.send(send_prompt("go")).await.unwrap();
    wait_event(&mut events, |e| is_state(e, ConnectionState::Busy)).await;
    agent_task.abort();

    let mut last_state = None;
    let drain = async {
        while let Some(ev) = events.recv().await {
            if let AgentEvent::StateChanged { state, .. } = ev {
                last_state = Some(state);
            }
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(5), drain)
        .await
        .expect("the session did not end after the agent died");
    assert_eq!(last_state, Some(ConnectionState::Disconnected));
}

/// Agente que só aceita `session/new` depois de `authenticate`; `fail_login` faz o login falhar.
fn auth_agent(
    fail_login: bool,
    logins: Arc<StdMutex<Vec<String>>>,
) -> impl ConnectTo<Client> + 'static {
    let authenticated = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let on_login = Arc::clone(&authenticated);
    Agent
        .v1()
        .name("mock-acp-agent")
        .on_receive_request(
            async move |_req: InitializeRequest, responder, _cx: ConnectionTo<Client>| {
                responder.respond(InitializeResponse::new(ProtocolVersion::V1).auth_methods(
                    vec![AuthMethod::Agent(
                        AuthMethodAgent::new("oauth", "Log in").description("Browser"),
                    )],
                ))?;
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: AuthenticateRequest, responder, _cx: ConnectionTo<Client>| {
                logins.lock().unwrap().push(req.method_id.0.to_string());
                if fail_login {
                    responder.respond_with_error(agent_client_protocol::Error::internal_error())?;
                } else {
                    on_login.store(true, Ordering::SeqCst);
                    responder.respond(AuthenticateResponse::new())?;
                }
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |_req: NewSessionRequest, responder, _cx: ConnectionTo<Client>| {
                if authenticated.load(Ordering::SeqCst) {
                    responder.respond(NewSessionResponse::new("sess-auth"))?;
                } else {
                    responder.respond_with_error(agent_client_protocol::Error::auth_required())?;
                }
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        )
}

fn authenticate(method_id: &str) -> AgentCommand {
    AgentCommand::Authenticate {
        method_id: method_id.to_owned(),
    }
}

#[tokio::test]
async fn auth_required_offers_methods_then_authenticates_and_reaches_ready() {
    let dir = tempdir().unwrap();
    let logins = Arc::new(StdMutex::new(Vec::new()));
    let agent = auth_agent(false, Arc::clone(&logins));
    let (handle, mut events) =
        spawn_acp_session_with_transport(agent, dir.path(), Arc::new(DiskFileHooks)).unwrap();

    let AgentEvent::AuthRequired { methods } = wait_event(&mut events, |e| {
        matches!(e, AgentEvent::AuthRequired { .. })
    })
    .await
    else {
        unreachable!()
    };
    assert_eq!(
        methods,
        vec![AuthMethodDto {
            id: "oauth".to_owned(),
            name: "Log in".to_owned(),
            description: Some("Browser".to_owned()),
        }]
    );

    handle.send(authenticate("oauth")).await.unwrap();
    wait_event(&mut events, |e| is_state(e, ConnectionState::Ready)).await;
    assert_eq!(*logins.lock().unwrap(), vec!["oauth".to_owned()]);
    handle.send(AgentCommand::Disconnect).await.unwrap();
}

#[tokio::test]
async fn failed_authentication_shows_the_error_and_offers_the_methods_again() {
    let dir = tempdir().unwrap();
    let agent = auth_agent(true, Arc::default());
    let (handle, mut events) =
        spawn_acp_session_with_transport(agent, dir.path(), Arc::new(DiskFileHooks)).unwrap();

    wait_event(&mut events, |e| {
        matches!(e, AgentEvent::AuthRequired { .. })
    })
    .await;
    handle.send(authenticate("oauth")).await.unwrap();
    wait_event(&mut events, |e| matches!(e, AgentEvent::Error { .. })).await;
    wait_event(&mut events, |e| {
        matches!(e, AgentEvent::AuthRequired { .. })
    })
    .await;
    handle.send(AgentCommand::Disconnect).await.unwrap();
    wait_event(&mut events, |e| is_state(e, ConnectionState::Disconnected)).await;
}

#[tokio::test]
async fn unknown_auth_method_is_refused_without_calling_the_agent() {
    let dir = tempdir().unwrap();
    let logins = Arc::new(StdMutex::new(Vec::new()));
    let agent = auth_agent(false, Arc::clone(&logins));
    let (handle, mut events) =
        spawn_acp_session_with_transport(agent, dir.path(), Arc::new(DiskFileHooks)).unwrap();

    wait_event(&mut events, |e| {
        matches!(e, AgentEvent::AuthRequired { .. })
    })
    .await;
    handle.send(authenticate("other")).await.unwrap();
    wait_event(&mut events, |e| matches!(e, AgentEvent::Error { .. })).await;
    assert!(logins.lock().unwrap().is_empty());
    handle.send(AgentCommand::Disconnect).await.unwrap();
    wait_event(&mut events, |e| is_state(e, ConnectionState::Disconnected)).await;
}

#[tokio::test]
async fn set_mode_without_answer_does_not_block_disconnect() {
    let dir = tempdir().unwrap();
    let agent =
        mock_agent!(
            async move |_req: PromptRequest, _responder, _cx: ConnectionTo<Client>| { Ok(()) }
        )
        .on_receive_request(
            async move |_req: SetSessionModeRequest, responder, _cx: ConnectionTo<Client>| {
                // O agente nunca responde à troca de modo.
                std::mem::forget(responder);
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        );
    let (handle, mut events) =
        spawn_acp_session_with_transport(agent, dir.path(), Arc::new(DiskFileHooks)).unwrap();
    wait_event(&mut events, |e| is_state(e, ConnectionState::Ready)).await;

    handle
        .send(AgentCommand::SetMode {
            mode_id: "code".to_owned(),
        })
        .await
        .unwrap();
    handle.send(AgentCommand::Disconnect).await.unwrap();

    let drain = async { while events.recv().await.is_some() {} };
    tokio::time::timeout(crate::constants::SHUTDOWN_GRACE_TIMEOUT, drain)
        .await
        .expect("Disconnect was stuck behind the mode change");
}

#[test]
fn first_run_of_a_package_runner_gets_the_long_handshake_deadline() {
    use crate::constants::HANDSHAKE_TIMEOUT_FIRST_RUN;

    let profile = |command: &str, id: Option<&str>| AgentProfile {
        id: id.map(str::to_owned),
        command: command.to_owned(),
        ..AgentProfile::default()
    };
    let used: std::collections::HashSet<String> = ["claude-agent".to_owned()].into();

    // Nunca conectou (ou sem id): 180 s.
    assert_eq!(
        handshake_timeout(&profile("npx", Some("codex")), &used),
        HANDSHAKE_TIMEOUT_FIRST_RUN
    );
    assert_eq!(
        handshake_timeout(&profile("uvx", None), &used),
        HANDSHAKE_TIMEOUT_FIRST_RUN
    );
    assert_eq!(
        handshake_timeout(&profile("C:/node/NPX.CMD", Some("codex")), &used),
        HANDSHAKE_TIMEOUT_FIRST_RUN
    );
    // Já conectou, ou não é um runner de pacotes: 30 s.
    assert_eq!(
        handshake_timeout(&profile("npx", Some("claude-agent")), &used),
        HANDSHAKE_TIMEOUT
    );
    assert_eq!(
        handshake_timeout(&profile("gemini", Some("codex")), &used),
        HANDSHAKE_TIMEOUT
    );
}

/// Agente cru: responde ao primeiro pedido (`initialize`) direto no fio, sem passar pela
/// negociação de versão do SDK, como faria um processo real.
fn raw_agent_answering(result: serde_json::Value) -> impl ConnectTo<Client> + 'static {
    let (request_tx, request_rx) = mpsc::unbounded_channel::<String>();
    let outgoing = futures_util::sink::unfold(request_tx, |tx, line: String| async move {
        let _ = tx.send(line);
        Ok::<_, std::io::Error>(tx)
    });
    let incoming = futures_util::stream::unfold(request_rx, move |mut rx| {
        let result = result.clone();
        async move {
            let line = rx.recv().await?;
            let id = serde_json::from_str::<serde_json::Value>(&line).ok()?["id"].clone();
            let reply = serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": result });
            Some((Ok(reply.to_string()), rx))
        }
    });
    agent_client_protocol::Lines::new(outgoing, incoming)
}

#[tokio::test]
async fn agent_with_another_protocol_version_is_refused() {
    let dir = tempdir().unwrap();
    let agent = raw_agent_answering(serde_json::json!({ "protocolVersion": 2 }));
    let (_handle, mut events) =
        spawn_acp_session_with_transport(agent, dir.path(), Arc::new(DiskFileHooks)).unwrap();

    let AgentEvent::Error { message } =
        wait_event(&mut events, |e| matches!(e, AgentEvent::Error { .. })).await
    else {
        unreachable!()
    };
    // O SDK já recusa a versão no fio, citando a nossa (1) e a do agente (2).
    assert!(
        message.contains("version 1") && message.contains("negotiated 2"),
        "{message}"
    );
    // Nunca chega a Ready: termina em Disconnected.
    wait_event(&mut events, |e| is_state(e, ConnectionState::Disconnected)).await;
}

#[tokio::test]
async fn session_new_gets_the_workspace_without_the_verbatim_prefix() {
    let dir = tempdir().unwrap();
    let cwds = Arc::new(StdMutex::new(Vec::<PathBuf>::new()));
    let seen = Arc::clone(&cwds);
    let agent = Agent
        .v1()
        .name("mock-acp-agent")
        .on_receive_request(
            async move |_req: InitializeRequest, responder, _cx: ConnectionTo<Client>| {
                responder.respond(InitializeResponse::new(ProtocolVersion::V1))?;
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: NewSessionRequest, responder, _cx: ConnectionTo<Client>| {
                seen.lock().unwrap().push(req.cwd);
                responder.respond(NewSessionResponse::new("sess-1"))?;
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        );
    let (handle, mut events) =
        spawn_acp_session_with_transport(agent, dir.path(), Arc::new(DiskFileHooks)).unwrap();
    wait_event(&mut events, |e| is_state(e, ConnectionState::Ready)).await;

    {
        let cwds = cwds.lock().unwrap();
        assert_eq!(cwds.len(), 1);
        assert!(
            !cwds[0].to_string_lossy().starts_with(r"\\?\"),
            "{:?}",
            cwds[0]
        );
    }
    handle.send(AgentCommand::Disconnect).await.unwrap();
}

#[tokio::test]
async fn disconnect_during_the_handshake_ends_the_session() {
    let dir = tempdir().unwrap();
    // O agente nunca responde ao `initialize`: sem isso, o laço esperaria o prazo do handshake.
    let agent = Agent.v1().name("mock-acp-agent").on_receive_request(
        async move |_req: InitializeRequest, responder, _cx: ConnectionTo<Client>| {
            std::mem::forget(responder);
            Ok(())
        },
        agent_client_protocol::on_receive_request!(),
    );
    let (handle, mut events) =
        spawn_acp_session_with_transport(agent, dir.path(), Arc::new(DiskFileHooks)).unwrap();
    wait_event(&mut events, |e| is_state(e, ConnectionState::Connecting)).await;

    handle.send(AgentCommand::Disconnect).await.unwrap();
    wait_event(&mut events, |e| is_state(e, ConnectionState::Disconnected)).await;
}

#[tokio::test]
async fn permission_answer_with_an_option_the_agent_did_not_offer_is_refused() {
    let dir = tempdir().unwrap();
    // Desfechos que o agente recebeu: ids escolhidos (`None` = cancelado).
    let outcomes = Arc::new(StdMutex::new(Vec::<Option<String>>::new()));
    let seen = Arc::clone(&outcomes);
    let agent = mock_agent!(async move |req: PromptRequest,
                                        responder,
                                        cx: ConnectionTo<Client>| {
        let seen = Arc::clone(&seen);
        tokio::spawn(async move {
            let perm = RequestPermissionRequest::new(
                req.session_id.clone(),
                ToolCallUpdate::new(
                    ToolCallId::new("tc-1"),
                    ToolCallUpdateFields::new().title("Write schema.dbml"),
                ),
                vec![
                    PermissionOption::new(
                        PermissionOptionId::new("allow-once"),
                        "Allow once",
                        PermissionOptionKind::AllowOnce,
                    ),
                    PermissionOption::new(
                        PermissionOptionId::new("reject-once"),
                        "Reject",
                        PermissionOptionKind::RejectOnce,
                    ),
                ],
            );
            let resp = cx.send_request(perm).block_task().await.unwrap();
            let chosen = match resp.outcome {
                RequestPermissionOutcome::Selected(sel) => Some(sel.option_id.0.to_string()),
                _ => None,
            };
            seen.lock().unwrap().push(chosen);
            responder
                .respond(PromptResponse::new(StopReason::EndTurn))
                .unwrap();
        });
        Ok(())
    });
    let (handle, mut events) =
        spawn_acp_session_with_transport(agent, dir.path(), Arc::new(DiskFileHooks)).unwrap();
    wait_event(&mut events, |e| is_state(e, ConnectionState::Ready)).await;
    handle.send(send_prompt("go")).await.unwrap();
    let AgentEvent::PermissionRequested { request_id, .. } = wait_event(&mut events, |e| {
        matches!(e, AgentEvent::PermissionRequested { .. })
    })
    .await
    else {
        unreachable!()
    };

    handle
        .send(AgentCommand::ResolvePermission {
            request_id: request_id.clone(),
            decision: PermissionDecision::Selected {
                option_id: "invented".to_owned(),
            },
        })
        .await
        .unwrap();
    wait_event(&mut events, |e| matches!(e, AgentEvent::Error { .. })).await;
    assert!(
        outcomes.lock().unwrap().is_empty(),
        "the agent got the invented option"
    );

    // O pedido continua pendente: uma opção oferecida ainda o resolve.
    handle
        .send(AgentCommand::ResolvePermission {
            request_id,
            decision: PermissionDecision::Selected {
                option_id: "reject-once".to_owned(),
            },
        })
        .await
        .unwrap();
    wait_event(&mut events, |e| {
        matches!(e, AgentEvent::TurnCompleted { .. })
    })
    .await;
    assert_eq!(
        *outcomes.lock().unwrap(),
        vec![Some("reject-once".to_owned())]
    );
    handle.send(AgentCommand::Disconnect).await.unwrap();
}

/// O que o agente simulado de retomada viu e como se comporta.
#[derive(Default)]
struct ResumeLog {
    loaded: StdMutex<Vec<String>>,
    created: AtomicU64,
}

/// Agente que anuncia (ou não) `loadSession`; ao carregar, reenvia `replay` antes de responder
/// (ou responde com erro, se `fail_load`). No prompt devolve o texto "novo".
fn resumable_agent(
    log: &Arc<ResumeLog>,
    can_load: bool,
    fail_load: bool,
    replay: &'static [&'static str],
) -> impl ConnectTo<Client> + 'static {
    let created = Arc::clone(log);
    let loaded = Arc::clone(log);
    Agent
        .v1()
        .name("mock-acp-agent")
        .on_receive_request(
            async move |_req: InitializeRequest, responder, _cx: ConnectionTo<Client>| {
                responder.respond(
                    InitializeResponse::new(ProtocolVersion::V1)
                        .agent_capabilities(AgentCapabilities::new().load_session(can_load)),
                )?;
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |_req: NewSessionRequest, responder, _cx: ConnectionTo<Client>| {
                created.created.fetch_add(1, Ordering::SeqCst);
                responder.respond(NewSessionResponse::new("fresh-sess"))?;
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: LoadSessionRequest, responder, cx: ConnectionTo<Client>| {
                loaded
                    .loaded
                    .lock()
                    .unwrap()
                    .push(req.session_id.0.to_string());
                if fail_load {
                    responder.respond_with_error(agent_client_protocol::Error::internal_error())?;
                    return Ok(());
                }
                for text in replay {
                    cx.send_notification(SessionNotification::new(
                        req.session_id.clone(),
                        SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::from(
                            *text,
                        ))),
                    ))?;
                }
                responder.respond(LoadSessionResponse::new())?;
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: PromptRequest, responder, cx: ConnectionTo<Client>| {
                cx.send_notification(SessionNotification::new(
                    req.session_id.clone(),
                    SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::from("novo"))),
                ))?;
                responder.respond(PromptResponse::new(StopReason::EndTurn))?;
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        )
}

/// Tudo que a UI recebe até o fim do primeiro turno, depois de pedir a retomada de `saved-sess`.
async fn events_of_a_resumed_turn(agent: impl ConnectTo<Client> + 'static) -> Vec<AgentEvent> {
    let dir = tempdir().unwrap();
    let (handle, mut events) = spawn_acp_session_with_transport_resuming(
        agent,
        dir.path(),
        Arc::new(DiskFileHooks),
        Some("saved-sess".to_owned()),
    )
    .unwrap();
    // Guarda tudo, inclusive o que chega antes de `Ready`: é onde um replay vazaria.
    let mut seen = Vec::new();
    loop {
        let ev = wait_event(&mut events, |_| true).await;
        let ready = is_state(&ev, ConnectionState::Ready);
        seen.push(ev);
        if ready {
            break;
        }
    }
    handle.send(send_prompt("go")).await.unwrap();
    loop {
        let ev = wait_event(&mut events, |_| true).await;
        let done = matches!(ev, AgentEvent::TurnCompleted { .. });
        seen.push(ev);
        if done {
            break;
        }
    }
    handle.send(AgentCommand::Disconnect).await.unwrap();
    seen
}

fn texts(events: &[AgentEvent]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::TextDelta { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn resume_loads_the_saved_session_and_hides_the_replay() {
    let log = Arc::new(ResumeLog::default());
    let agent = resumable_agent(&log, true, false, &["velho 1", "velho 2"]);
    let events = events_of_a_resumed_turn(agent).await;

    assert_eq!(*log.loaded.lock().unwrap(), vec!["saved-sess".to_owned()]);
    assert_eq!(log.created.load(Ordering::SeqCst), 0);
    // Só o que veio depois do load chega à UI, e a sessão segue com o id salvo.
    assert_eq!(texts(&events), vec!["novo"]);
    assert!(events.iter().any(|e| matches!(
        e,
        AgentEvent::StateChanged { state: ConnectionState::Ready, session_id: Some(id), .. }
            if id == "saved-sess"
    )));
    assert!(!events.contains(&AgentEvent::ContextNotRestored));
}

#[tokio::test]
async fn resume_without_load_support_opens_a_new_session_and_warns() {
    let log = Arc::new(ResumeLog::default());
    let agent = resumable_agent(&log, false, false, &["velho"]);
    let dir = tempdir().unwrap();
    let (handle, mut events) = spawn_acp_session_with_transport_resuming(
        agent,
        dir.path(),
        Arc::new(DiskFileHooks),
        Some("saved-sess".to_owned()),
    )
    .unwrap();

    // O aviso chega antes de `Ready`, que traz o id da sessão nova.
    wait_event(&mut events, |e| *e == AgentEvent::ContextNotRestored).await;
    let ready = wait_event(&mut events, |e| is_state(e, ConnectionState::Ready)).await;
    assert!(matches!(
        ready,
        AgentEvent::StateChanged { session_id: Some(id), .. } if id == "fresh-sess"
    ));
    assert!(log.loaded.lock().unwrap().is_empty());
    assert_eq!(log.created.load(Ordering::SeqCst), 1);
    handle.send(AgentCommand::Disconnect).await.unwrap();
}

#[tokio::test]
async fn failed_load_falls_back_to_a_new_session_and_warns() {
    let log = Arc::new(ResumeLog::default());
    let agent = resumable_agent(&log, true, true, &[]);
    let dir = tempdir().unwrap();
    let (handle, mut events) = spawn_acp_session_with_transport_resuming(
        agent,
        dir.path(),
        Arc::new(DiskFileHooks),
        Some("saved-sess".to_owned()),
    )
    .unwrap();

    wait_event(&mut events, |e| *e == AgentEvent::ContextNotRestored).await;
    wait_event(&mut events, |e| is_state(e, ConnectionState::Ready)).await;
    assert_eq!(log.loaded.lock().unwrap().len(), 1);
    assert_eq!(log.created.load(Ordering::SeqCst), 1);
    handle.send(AgentCommand::Disconnect).await.unwrap();
}

#[tokio::test]
async fn a_fresh_connection_never_calls_load_or_warns() {
    let log = Arc::new(ResumeLog::default());
    let agent = resumable_agent(&log, true, false, &["velho"]);
    let dir = tempdir().unwrap();
    let (handle, mut events) =
        spawn_acp_session_with_transport(agent, dir.path(), Arc::new(DiskFileHooks)).unwrap();

    let ready = wait_event(&mut events, |e| is_state(e, ConnectionState::Ready)).await;
    assert!(matches!(
        ready,
        AgentEvent::StateChanged { session_id: Some(id), .. } if id == "fresh-sess"
    ));
    assert!(log.loaded.lock().unwrap().is_empty());
    handle.send(AgentCommand::Disconnect).await.unwrap();
}
