use std::sync::Mutex as StdMutex;

use agent_client_protocol::v1::schema::{
    ContentChunk, InitializeResponse, NewSessionResponse, PermissionOption, PermissionOptionKind,
    PromptResponse, SessionUpdate, StopReason, ToolCallId, ToolCallUpdate, ToolCallUpdateFields,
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
