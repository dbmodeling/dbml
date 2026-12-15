//! WebSocket `/ws`: mensagens do cliente, upgrade com limite de conexões e laços de
//! envio/recepção de cada socket.

use super::{MAX_WS_PAYLOAD_BYTES, acp_ws::handle_acp_ws_command};
use crate::constants::{
    WS_AUTH_TIMEOUT_MS, WS_CLOSE_UNAUTHORIZED, WS_MSG_AUTH, WS_REASON_UNAUTHORIZED,
};
use crate::state::{AppState, StaleVersion};
use axum::{
    extract::{
        State,
        ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade},
    },
    http::StatusCode,
    response::{IntoResponse, Response},
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;

#[derive(Deserialize)]
struct AuthMessage {
    #[serde(rename = "type")]
    kind: String,
    payload: AuthPayload,
}

#[derive(Deserialize)]
struct AuthPayload {
    token: String,
}

#[derive(Deserialize, Debug)]
#[serde(tag = "type", content = "payload")]
enum ClientMessage {
    #[serde(rename = "auth")]
    Auth {
        #[expect(
            dead_code,
            reason = "payload field accepted if sent in --public-demo mode"
        )]
        token: String,
    },
    #[serde(rename = "apply_patch")]
    ApplyPatch {
        /// Versão do documento em que o patch foi calculado (obrigatória).
        base_version: u64,
        byte_start: usize,
        byte_end: usize,
        new_text: String,
        expected_source: String,
        expected_file: String,
    },
    #[serde(rename = "save_layout")]
    SaveLayout {
        layout: serde_json::Value,
        expected_file: String,
    },
    #[serde(rename = "save_document")]
    SaveDocument {
        base_version: u64,
        expected_source: String,
        expected_file: String,
    },
    #[serde(rename = "open_file")]
    OpenFile(String),
    /// Modo Comparar: pede o conteúdo do arquivo ativo no `HEAD` do git. Somente leitura.
    #[serde(rename = "git_base")]
    GitBase { expected_file: String },
    /// Comandos do painel ACP encaminhados para `acp-client`.
    #[serde(rename = "acp_command")]
    AcpCommand(acp_client::AgentCommand),
}

pub(super) async fn ws_handler(ws: WebSocketUpgrade, State(state): State<AppState>) -> Response {
    let Some(slot) = state
        .lifecycle
        .try_acquire_connection(state.max_ws_connections)
    else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            format!(
                "too many open connections (limit {}); close another tab",
                state.max_ws_connections
            ),
        )
            .into_response();
    };
    ws.max_message_size(MAX_WS_PAYLOAD_BYTES)
        .max_frame_size(MAX_WS_PAYLOAD_BYTES)
        .on_upgrade(move |socket| async move {
            // A conexão roda numa task rastreada: o encerramento do servidor a espera terminar.
            // A vaga só volta quando a task termina.
            let lifecycle = std::sync::Arc::clone(&state.lifecycle);
            lifecycle.spawn(async move {
                handle_socket(socket, state).await;
                drop(slot);
            });
        })
}

/// Exige a primeira mensagem JSON `{"type":"auth","payload":{"token":"..."}}` dentro de
/// [`WS_AUTH_TIMEOUT_MS`] antes de enviar qualquer estado do documento. Em `--public-demo`, libera
/// imediatamente.
async fn authenticate_socket(
    socket: &mut WebSocket,
    state: &AppState,
    shutdown: &mut tokio::sync::watch::Receiver<bool>,
) -> bool {
    if state.public_demo {
        return true;
    }
    let timeout = Duration::from_millis(WS_AUTH_TIMEOUT_MS);
    let auth_fut = async {
        while let Some(frame) = socket.recv().await {
            let Ok(frame) = frame else {
                return false;
            };
            let text = match frame {
                Message::Text(text) => text,
                Message::Ping(_) | Message::Pong(_) => continue,
                Message::Close(_) | Message::Binary(_) => return false,
            };
            if text.len() > MAX_WS_PAYLOAD_BYTES {
                return false;
            }
            let Ok(msg) = serde_json::from_str::<AuthMessage>(&text) else {
                return false;
            };
            return msg.kind == WS_MSG_AUTH
                && super::auth::token_matches(state.token(), &msg.payload.token);
        }
        false
    };
    tokio::select! {
        ok = tokio::time::timeout(timeout, auth_fut) => ok.unwrap_or(false),
        _ = shutdown.changed() => false,
    }
}

async fn handle_socket(mut socket: WebSocket, state: AppState) {
    let mut shutdown = state.lifecycle.subscribe();
    if *shutdown.borrow() {
        return;
    }
    if !authenticate_socket(&mut socket, &state, &mut shutdown).await {
        let _ = socket
            .send(Message::Close(Some(CloseFrame {
                code: WS_CLOSE_UNAUTHORIZED,
                reason: WS_REASON_UNAUTHORIZED.into(),
            })))
            .await;
        return;
    }

    let (mut sender, mut receiver) = socket.split();

    // Subscribe before reading the initial snapshot so file changes are not missed.
    let mut rx = state.tx.subscribe();
    let init_msg = state.init_message().await;
    if sender.send(Message::Text(init_msg.into())).await.is_err() {
        return;
    }

    let (reply_tx, mut reply_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let send_loop = async {
        loop {
            let msg: Arc<str> = tokio::select! {
                outcome = rx.recv() => match outcome {
                    Ok(msg) => msg,
                    // Cliente atrasado: perdeu mensagens, então reenvia o documento atual e segue.
                    Err(RecvError::Lagged(_)) => {
                        let doc = state.doc.read().await;
                        state.document_message("update", &doc).await.into()
                    }
                    Err(RecvError::Closed) => break,
                },
                Some(msg) = reply_rx.recv() => msg.into(),
                else => break,
            };
            if sender
                .send(Message::Text(msg.as_ref().into()))
                .await
                .is_err()
            {
                break;
            }
        }
    };

    // Recebe mensagens enviadas pelo navegador (patches e layout). As gravações rodam em tasks
    // próprias (ver `AppState::apply_patch`), então abandonar este loop não as interrompe.
    let mut acp_session: Option<(acp_client::AcpSessionHandle, tokio::task::JoinHandle<()>)> = None;
    let recv_loop = async {
        while let Some(Ok(frame)) = receiver.next().await {
            let text = match frame {
                Message::Text(text) => text,
                Message::Close(_) => break,
                _ => continue,
            };
            if text.len() > MAX_WS_PAYLOAD_BYTES {
                eprintln!(
                    "Ignoring oversized WebSocket payload ({} bytes)",
                    text.len()
                );
                break;
            }
            let envelope: serde_json::Value = match serde_json::from_str(&text) {
                Ok(value) => value,
                Err(_) => continue,
            };
            let id = envelope
                .get("id")
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            let client_msg = match serde_json::from_value::<ClientMessage>(envelope) {
                Ok(msg) => msg,
                Err(err) => {
                    let _ = reply_tx.send(serde_json::json!({"type": "result", "id": id, "error": format!("Invalid request: {err}")}).to_string());
                    continue;
                }
            };
            // `auth` já foi validada na abertura (ou dispensada em `--public-demo`).
            if matches!(client_msg, ClientMessage::Auth { .. }) {
                continue;
            }
            // Pedido de leitura com resposta própria (`git_base_result`), sem `result`/versão.
            if let ClientMessage::GitBase { expected_file } = &client_msg {
                let _ = reply_tx.send(state.git_base_message(&id, expected_file).await);
                continue;
            }
            if let ClientMessage::AcpCommand(cmd) = client_msg {
                handle_acp_ws_command(&state, cmd, &mut acp_session, &reply_tx).await;
                continue;
            }
            let result = handle_client_message(&state, client_msg).await;
            // Versão velha: primeiro o estado atual (só para quem errou), depois o erro do pedido.
            if let Some(stale) = result
                .as_ref()
                .err()
                .and_then(|e| e.downcast_ref::<StaleVersion>())
            {
                let _ = reply_tx.send(stale.rejection.clone());
            }
            let (version, error) = match result {
                Ok(version) => (version, None),
                Err(err) => (None, Some(format!("{err:#}"))),
            };
            let _ = reply_tx.send(
                serde_json::json!({"type": "result", "id": id, "error": error, "version": version})
                    .to_string(),
            );
        }
    };

    // O que terminar primeiro (cliente saiu, envio falhou ou servidor encerrando) derruba o resto.
    let closing_gracefully = tokio::select! {
        () = send_loop => false,
        () = recv_loop => false,
        _ = shutdown.changed() => true,
    };
    if let Some((handle, task)) = acp_session.take() {
        let _ = handle.try_send(acp_client::AgentCommand::Disconnect);
        task.abort();
    }
    if closing_gracefully {
        let _ = sender.send(Message::Close(None)).await;
    }
}

/// Trata um pedido do cliente; devolve a versão do documento quando o pedido a muda ou confirma.
async fn handle_client_message(
    state: &AppState,
    msg: ClientMessage,
) -> anyhow::Result<Option<u64>> {
    match msg {
        ClientMessage::ApplyPatch {
            base_version,
            byte_start,
            byte_end,
            new_text,
            expected_file,
            expected_source,
        } => state
            .apply_patch(
                &expected_file,
                base_version,
                &expected_source,
                byte_start,
                byte_end,
                &new_text,
            )
            .await
            .map(Some),
        ClientMessage::SaveLayout {
            layout,
            expected_file,
        } => {
            let layout = serde_json::to_string_pretty(&layout)?;
            state.save_layout_for(&expected_file, layout).await?;
            Ok(None)
        }
        ClientMessage::SaveDocument {
            base_version,
            expected_source,
            expected_file,
        } => state
            .verify_document(&expected_file, base_version, &expected_source)
            .await
            .map(Some),
        ClientMessage::OpenFile(path) => {
            state.switch_file(std::path::PathBuf::from(path)).await?;
            Ok(None)
        }
        // Tratado antes, em `handle_socket` (resposta própria / autenticação).
        ClientMessage::Auth { .. }
        | ClientMessage::GitBase { .. }
        | ClientMessage::AcpCommand(_) => Ok(None),
    }
}
