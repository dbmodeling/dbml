//! Comandos do painel ACP recebidos pelo WebSocket e encaminhados ao `acp-client`.

use crate::constants::{ACP_PUBLIC_DEMO_DISABLED, WS_MSG_ACP_EVENT};
use crate::state::AppState;
use std::sync::Arc;

pub(super) async fn handle_acp_ws_command(
    state: &AppState,
    cmd: acp_client::AgentCommand,
    session: &mut Option<(acp_client::AcpSessionHandle, tokio::task::JoinHandle<()>)>,
    reply_tx: &tokio::sync::mpsc::UnboundedSender<String>,
) {
    let emit_event = |ev: acp_client::AgentEvent| {
        let msg = serde_json::json!({
            "type": WS_MSG_ACP_EVENT,
            "payload": ev,
        })
        .to_string();
        let _ = reply_tx.send(msg);
    };

    if state.public_demo {
        emit_event(acp_client::AgentEvent::Error {
            message: ACP_PUBLIC_DEMO_DISABLED.to_owned(),
        });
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
            if let Some((old_handle, old_task)) = session.take() {
                let _ = old_handle.try_send(acp_client::AgentCommand::Disconnect);
                old_task.abort();
            }
            let tx = reply_tx.clone();
            let root = state
                .project_dir
                .clone()
                .or_else(|| state.target_path.parent().map(std::path::PathBuf::from))
                .unwrap_or_else(|| std::path::PathBuf::from("."));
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
                    match acp_client::spawn_acp_session(
                        &profile,
                        &root,
                        Arc::new(acp_client::DiskFileHooks),
                    ) {
                        Ok((handle, mut rx)) => {
                            let tx_ev = reply_tx.clone();
                            let forward = tokio::spawn(async move {
                                while let Some(ev) = rx.recv().await {
                                    let msg = serde_json::json!({
                                        "type": WS_MSG_ACP_EVENT,
                                        "payload": ev,
                                    })
                                    .to_string();
                                    if tx_ev.send(msg).is_err() {
                                        break;
                                    }
                                }
                            });
                            *session = Some((handle, forward));
                        }
                        Err(err) => {
                            emit_event(acp_client::AgentEvent::Error {
                                message: err.to_string(),
                            });
                        }
                    }
                }
                Ok(Err(err)) => {
                    emit_event(acp_client::AgentEvent::Error {
                        message: err.to_string(),
                    });
                }
                Err(err) => {
                    emit_event(acp_client::AgentEvent::Error {
                        message: format!("install task failed: {err}"),
                    });
                }
            }
        }
        acp_client::AgentCommand::Connect { profile } => {
            if let Some((old_handle, old_task)) = session.take() {
                let _ = old_handle.try_send(acp_client::AgentCommand::Disconnect);
                old_task.abort();
            }
            let root = state
                .project_dir
                .clone()
                .or_else(|| state.target_path.parent().map(std::path::PathBuf::from))
                .unwrap_or_else(|| std::path::PathBuf::from("."));
            match acp_client::spawn_acp_session(
                &profile,
                &root,
                Arc::new(acp_client::DiskFileHooks),
            ) {
                Ok((handle, mut rx)) => {
                    let tx = reply_tx.clone();
                    let forward = tokio::spawn(async move {
                        while let Some(ev) = rx.recv().await {
                            let msg = serde_json::json!({
                                "type": WS_MSG_ACP_EVENT,
                                "payload": ev,
                            })
                            .to_string();
                            if tx.send(msg).is_err() {
                                break;
                            }
                        }
                    });
                    *session = Some((handle, forward));
                }
                Err(err) => {
                    emit_event(acp_client::AgentEvent::Error {
                        message: err.to_string(),
                    });
                }
            }
        }
        acp_client::AgentCommand::Disconnect => {
            if let Some((handle, task)) = session.take() {
                let _ = handle.send(acp_client::AgentCommand::Disconnect).await;
                task.abort();
            }
            emit_event(acp_client::AgentEvent::StateChanged {
                state: acp_client::ConnectionState::Disconnected,
                session_id: None,
                agent_name: None,
            });
        }
        other => {
            if let Some((handle, _)) = session.as_ref() {
                if let Err(err) = handle.send(other).await {
                    emit_event(acp_client::AgentEvent::Error {
                        message: err.to_string(),
                    });
                }
            } else {
                emit_event(acp_client::AgentEvent::Error {
                    message: acp_client::AcpError::Disconnected.to_string(),
                });
            }
        }
    }
}
