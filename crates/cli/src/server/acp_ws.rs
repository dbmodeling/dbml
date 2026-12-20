//! Comandos do painel ACP recebidos pelo WebSocket e encaminhados ao `acp-client`.

use crate::acp_core::{AcpContext, handle_command};
use crate::constants::{ACP_PUBLIC_DEMO_DISABLED, WS_MSG_ACP_EVENT};
use crate::state::AppState;
use std::sync::Arc;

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

/// Sessão ACP de um socket (ver [`AcpSlot`]); fim do socket encerra o agente.
pub(super) use crate::acp_core::AcpSlot;

pub(super) async fn handle_acp_ws_command(
    state: &AppState,
    cmd: acp_client::AgentCommand,
    slot: &AcpSlot,
    reply_tx: &ReplyTx,
) {
    let tx = reply_tx.clone();
    let ctx = AcpContext {
        hooks: Arc::new(StateFileHooks {
            state: state.clone(),
        }),
        root: project_root(state),
        emit: Arc::new(move |event| emit_event(&tx, &event)),
    };
    if state.public_demo {
        (ctx.emit)(acp_client::AgentEvent::Error {
            message: ACP_PUBLIC_DEMO_DISABLED.to_owned(),
        });
        return;
    }
    handle_command(&ctx, cmd, slot).await;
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
