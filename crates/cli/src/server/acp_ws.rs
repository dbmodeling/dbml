//! Comandos do painel ACP recebidos pelo WebSocket e encaminhados ao `acp-client`.

use crate::constants::{ACP_PUBLIC_DEMO_DISABLED, WS_MSG_ACP_EVENT};
use crate::state::AppState;
use std::sync::Arc;

type AcpSession = (acp_client::AcpSessionHandle, tokio::task::JoinHandle<()>);
type ReplyTx = tokio::sync::mpsc::UnboundedSender<String>;

fn emit_event(reply_tx: &ReplyTx, event: &acp_client::AgentEvent) {
    let msg = serde_json::json!({
        "type": WS_MSG_ACP_EVENT,
        "payload": event,
    })
    .to_string();
    let _ = reply_tx.send(msg);
}

fn project_root(state: &AppState) -> std::path::PathBuf {
    state
        .project_dir
        .clone()
        .or_else(|| state.target_path.parent().map(std::path::PathBuf::from))
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

async fn disconnect(session: &mut Option<AcpSession>) {
    if let Some((handle, task)) = session.take() {
        let _ = handle.send(acp_client::AgentCommand::Disconnect).await;
        task.abort();
    }
}

fn start_session(
    profile: &acp_client::AgentProfile,
    root: &std::path::Path,
    reply_tx: &ReplyTx,
    session: &mut Option<AcpSession>,
) {
    match acp_client::spawn_acp_session(profile, root, Arc::new(acp_client::DiskFileHooks)) {
        Ok((handle, mut rx)) => {
            let tx = reply_tx.clone();
            let forward = tokio::spawn(async move {
                while let Some(event) = rx.recv().await {
                    let msg = serde_json::json!({
                        "type": WS_MSG_ACP_EVENT,
                        "payload": event,
                    })
                    .to_string();
                    if tx.send(msg).is_err() {
                        break;
                    }
                }
            });
            *session = Some((handle, forward));
        }
        Err(err) => emit_event(
            reply_tx,
            &acp_client::AgentEvent::Error {
                message: err.to_string(),
            },
        ),
    }
}

pub(super) async fn handle_acp_ws_command(
    state: &AppState,
    cmd: acp_client::AgentCommand,
    session: &mut Option<AcpSession>,
    reply_tx: &ReplyTx,
) {
    if state.public_demo {
        emit_event(
            reply_tx,
            &acp_client::AgentEvent::Error {
                message: ACP_PUBLIC_DEMO_DISABLED.to_owned(),
            },
        );
        return;
    }

    match cmd {
        acp_client::AgentCommand::ListAgents => {
            let tx = reply_tx.clone();
            tokio::spawn(async move {
                let agents = tokio::task::spawn_blocking(acp_client::discover_agents_with_registry)
                    .await
                    .unwrap_or_else(|_| acp_client::discover_agents());
                let msg = serde_json::json!({
                    "type": WS_MSG_ACP_EVENT,
                    "payload": acp_client::AgentEvent::AgentsUpdated { agents },
                })
                .to_string();
                let _ = tx.send(msg);
            });
        }
        acp_client::AgentCommand::InstallAndConnect { agent } => {
            disconnect(session).await;
            let tx = reply_tx.clone();
            let root = project_root(state);
            let installed_profile = tokio::task::spawn_blocking(move || {
                acp_client::ensure_agent_installed_with_progress(&agent, |prog| {
                    let msg = serde_json::json!({
                        "type": WS_MSG_ACP_EVENT,
                        "payload": acp_client::AgentEvent::InstallProgress(prog),
                    })
                    .to_string();
                    let _ = tx.send(msg);
                })
            })
            .await;

            match installed_profile {
                Ok(Ok(profile)) => {
                    start_session(&profile, &root, reply_tx, session);
                }
                Ok(Err(err)) => {
                    emit_event(
                        reply_tx,
                        &acp_client::AgentEvent::Error {
                            message: err.to_string(),
                        },
                    );
                }
                Err(err) => {
                    emit_event(
                        reply_tx,
                        &acp_client::AgentEvent::Error {
                            message: format!("install task failed: {err}"),
                        },
                    );
                }
            }
        }
        acp_client::AgentCommand::Connect { profile } => {
            disconnect(session).await;
            start_session(&profile, &project_root(state), reply_tx, session);
        }
        acp_client::AgentCommand::Disconnect => {
            disconnect(session).await;
            emit_event(
                reply_tx,
                &acp_client::AgentEvent::StateChanged {
                    state: acp_client::ConnectionState::Disconnected,
                    session_id: None,
                    agent_name: None,
                },
            );
        }
        other => {
            if let Some((handle, _)) = session.as_ref() {
                if let Err(err) = handle.send(other).await {
                    emit_event(
                        reply_tx,
                        &acp_client::AgentEvent::Error {
                            message: err.to_string(),
                        },
                    );
                }
            } else {
                emit_event(
                    reply_tx,
                    &acp_client::AgentEvent::Error {
                        message: acp_client::AcpError::Disconnected.to_string(),
                    },
                );
            }
        }
    }
}
