//! Comandos do painel ACP recebidos pelo WebSocket e encaminhados ao `acp-client`.

use crate::constants::{ACP_PUBLIC_DEMO_DISABLED, WS_MSG_ACP_EVENT};
use crate::state::AppState;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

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

/// Leitura e escrita do agente pelo documento ativo em memória (com as edições ainda não
/// gravadas), nunca direto no disco: o flush do debounce não desfaz a escrita do agente e o
/// canvas a recebe sem depender do watcher. Outros arquivos seguem para o disco.
struct StateFileHooks {
    state: AppState,
}

impl StateFileHooks {
    /// Os hooks são síncronos e chamados de dentro do runtime; o documento fica sob um lock async.
    /// shortcut: exige runtime multi-thread (o do servidor), troque o trait por async se mudar.
    fn block_on<T>(work: impl std::future::Future<Output = T>) -> T {
        tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(work))
    }
}

impl acp_client::WorkspaceFileHooks for StateFileHooks {
    fn read_text_file(
        &self,
        canonical_path: &std::path::Path,
    ) -> Result<Option<String>, acp_client::AcpError> {
        Ok(Self::block_on(self.state.read_active(canonical_path)))
    }

    fn write_text_file(
        &self,
        canonical_path: &std::path::Path,
        content: &str,
    ) -> Result<bool, acp_client::AcpError> {
        Ok(Self::block_on(
            self.state.write_active(canonical_path, content),
        ))
    }
}

/// Instalação de agente em andamento: o download roda numa tarefa própria, sem prender o laço de
/// mensagens do socket (patches, `save_layout`, `disconnect` seguem sendo atendidos).
struct Install {
    cancel: Arc<AtomicBool>,
    task: tokio::task::JoinHandle<()>,
}

#[derive(Default)]
struct SlotInner {
    session: Option<AcpSession>,
    install: Option<Install>,
}

/// Sessão ACP e instalação de um socket. Compartilhada com a tarefa de instalação, que inicia a
/// sessão quando o download termina (a menos que tenha sido cancelada).
#[derive(Clone, Default)]
pub(super) struct AcpSlot(Arc<Mutex<SlotInner>>);

impl AcpSlot {
    fn lock(&self) -> MutexGuard<'_, SlotInner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Cancela a instalação (o download para no próximo bloco) e entrega a sessão ativa.
    fn take(&self) -> Option<AcpSession> {
        let mut inner = self.lock();
        if let Some(install) = inner.install.take() {
            install.cancel.store(true, Ordering::Relaxed);
            install.task.abort();
        }
        inner.session.take()
    }

    /// Fim do socket: nada fica rodando em nome dele.
    pub(super) fn shutdown(&self) {
        if let Some((handle, task)) = self.take() {
            let _ = handle.try_send(acp_client::AgentCommand::Disconnect);
            task.abort();
        }
    }
}

/// Encerra a instalação e a sessão ativas e avisa o cliente. O encaminhamento de eventos da sessão
/// antiga termina antes do aviso, para nenhum evento dela chegar depois do `Disconnected`.
async fn disconnect(slot: &AcpSlot, reply_tx: &ReplyTx) {
    if let Some((handle, task)) = slot.take() {
        let _ = handle.send(acp_client::AgentCommand::Disconnect).await;
        task.abort();
        let _ = task.await;
    }
    emit_event(
        reply_tx,
        &acp_client::AgentEvent::StateChanged {
            state: acp_client::ConnectionState::Disconnected,
            session_id: None,
            agent_name: None,
        },
    );
}

fn start_session(
    state: &AppState,
    profile: &acp_client::AgentProfile,
    root: &std::path::Path,
    reply_tx: &ReplyTx,
    session: &mut Option<AcpSession>,
) {
    let hooks = Arc::new(StateFileHooks {
        state: state.clone(),
    });
    match acp_client::spawn_acp_session(profile, root, hooks) {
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

/// Baixa o agente (se preciso) e inicia a sessão. Cancelado (`cancel`), não emite nada: quem
/// cancelou já avisou o cliente.
async fn install_and_start(
    state: AppState,
    agent: acp_client::DiscoveredAgent,
    slot: AcpSlot,
    cancel: Arc<AtomicBool>,
    reply_tx: ReplyTx,
) {
    let root = project_root(&state);
    let (tx, flag) = (reply_tx.clone(), Arc::clone(&cancel));
    let installed = tokio::task::spawn_blocking(move || {
        acp_client::ensure_agent_installed_cancellable(&agent, &flag, |prog| {
            // O download pode demorar a notar o cancelamento: não mostra progresso depois dele.
            if !flag.load(Ordering::Relaxed) {
                emit_event(&tx, &acp_client::AgentEvent::InstallProgress(prog));
            }
        })
    })
    .await;

    let message = match installed {
        Ok(Ok(profile)) => {
            let mut inner = slot.lock();
            if !cancel.load(Ordering::Relaxed) {
                inner.install = None;
                start_session(&state, &profile, &root, &reply_tx, &mut inner.session);
            }
            return;
        }
        Ok(Err(acp_client::AcpError::Cancelled)) => return,
        Ok(Err(err)) => err.to_string(),
        Err(err) => format!("install task failed: {err}"),
    };
    if !cancel.load(Ordering::Relaxed) {
        emit_event(&reply_tx, &acp_client::AgentEvent::Error { message });
    }
}

pub(super) async fn handle_acp_ws_command(
    state: &AppState,
    cmd: acp_client::AgentCommand,
    slot: &AcpSlot,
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
            disconnect(slot, reply_tx).await;
            let cancel = Arc::new(AtomicBool::new(false));
            let task = tokio::spawn(install_and_start(
                state.clone(),
                agent,
                slot.clone(),
                Arc::clone(&cancel),
                reply_tx.clone(),
            ));
            slot.lock().install = Some(Install { cancel, task });
        }
        acp_client::AgentCommand::Connect { profile } => {
            disconnect(slot, reply_tx).await;
            let root = project_root(state);
            start_session(state, &profile, &root, reply_tx, &mut slot.lock().session);
        }
        acp_client::AgentCommand::Disconnect => disconnect(slot, reply_tx).await,
        other => {
            let handle = slot
                .lock()
                .session
                .as_ref()
                .map(|(handle, _)| handle.clone());
            let error = match handle {
                Some(handle) => handle.send(other).await.err(),
                None => Some(acp_client::AcpError::Disconnected),
            };
            if let Some(err) = error {
                emit_event(
                    reply_tx,
                    &acp_client::AgentEvent::Error {
                        message: err.to_string(),
                    },
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::StateFileHooks;
    use crate::state::AppState;
    use acp_client::WorkspaceFileHooks;
    use std::time::Duration;

    async fn state_with_file(name: &str) -> (AppState, std::path::PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("dbml_acp_hooks_{name}_{}", std::process::id()));
        let _ = tokio::fs::remove_dir_all(&dir).await;
        tokio::fs::create_dir_all(&dir).await.unwrap();
        let file = dir.join("schema.dbml");
        tokio::fs::write(&file, "Table a { id int }\n")
            .await
            .unwrap();
        let state = AppState::new(file).await.unwrap();
        let path = state.doc.read().await.file_path.clone();
        (state, path)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn agent_reads_pending_edits_and_its_write_reaches_clients_and_disk() {
        let (state, file) = state_with_file("rw").await;
        let hooks = StateFileHooks {
            state: state.clone(),
        };
        let mut rx = state.tx.subscribe();

        // Edição do usuário ainda em memória (sem flush).
        let (version, source) = {
            let doc = state.doc.read().await;
            (doc.version, doc.content.clone())
        };
        state
            .apply_patch(&file.to_string_lossy(), version, &source, 0, 0, "// user\n")
            .await
            .unwrap();

        // O agente lê a memória, não o disco.
        let read = hooks.read_text_file(&file).unwrap().unwrap();
        assert!(read.starts_with("// user\n"), "{read}");

        // Escrita do agente: aplicada, difundida (sem watcher) e gravada no flush.
        let written = format!("{read}Table b {{ id int }}\n");
        assert!(hooks.write_text_file(&file, &written).unwrap());
        let msg = tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("a escrita do agente não foi difundida")
            .unwrap();
        assert!(
            msg.contains("external_change") && msg.contains("Table b"),
            "{msg}"
        );
        state.flush().await.unwrap();
        assert_eq!(tokio::fs::read_to_string(&file).await.unwrap(), written);
        assert!(state.doc.read().await.version > version + 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn other_files_fall_back_to_the_disk() {
        let (state, file) = state_with_file("other").await;
        let hooks = StateFileHooks { state };
        let other = file.with_file_name("other.dbml");
        assert_eq!(hooks.read_text_file(&other).unwrap(), None);
        assert!(!hooks.write_text_file(&other, "x").unwrap());
    }
}
