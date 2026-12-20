//! `dbml acp-bridge`: o agente ACP da extensão VS Code (ADR 0015).
//!
//! A extensão não tem cliente ACP próprio: ela inicia este processo, que roda o `acp-client`
//! (mesmo núcleo do Desktop e da CLI Web), e fala com ele por **JSON de uma linha** no stdio.
//!
//! ## stdin (extensão -> bridge)
//! - `AgentCommand` (`{"type":"connect",...}`, `listAgents`, `sendPrompt`, `resolvePermission`...).
//! - Respostas de arquivo: `{"type":"fsReadResult","id":1,"content":"..."|null,"error"?:"..."}` e
//!   `{"type":"fsWriteResult","id":2,"handled":true|false,"error"?:"..."}`.
//!
//! ## stdout (bridge -> extensão)
//! - `AgentEvent` (`{"type":"stateChanged",...}`, `permissionRequested`...).
//! - Pedidos de arquivo do agente: `{"type":"fsRead","id":1,"path":"..."}` e
//!   `{"type":"fsWrite","id":2,"path":"...","content":"..."}`. A extensão atende pelo buffer aberto
//!   (com desfazer do VS Code); `content: null`/`handled: false` mandam o bridge para o disco.
//!
//! O diagnóstico vai ao stderr. EOF no stdin encerra o agente e o processo.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::Duration;

use acp_client::{AcpError, AgentCommand, AgentEvent, WorkspaceFileHooks};
use serde::{Deserialize, Serialize};
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt,
};
use tokio::sync::mpsc as tokio_mpsc;

use crate::acp_core::{AcpContext, AcpSlot, handle_command};
use crate::constants::{
    ACP_BRIDGE_BAD_LINE, ACP_BRIDGE_FS_TIMEOUT_MS, ACP_BRIDGE_FS_UNANSWERED,
    ACP_BRIDGE_LINE_MAX_BYTES, ACP_BRIDGE_SHUTDOWN_MS,
};

/// Pedido de arquivo que o bridge faz à extensão.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum FsRequest<'a> {
    FsRead {
        id: u64,
        path: &'a str,
    },
    FsWrite {
        id: u64,
        path: &'a str,
        content: &'a str,
    },
}

/// Resposta da extensão a um [`FsRequest`].
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum FsReply {
    FsReadResult {
        id: u64,
        #[serde(default)]
        content: Option<String>,
        #[serde(default)]
        error: Option<String>,
    },
    FsWriteResult {
        id: u64,
        #[serde(default)]
        handled: bool,
        #[serde(default)]
        error: Option<String>,
    },
}

impl FsReply {
    const fn id(&self) -> u64 {
        match self {
            Self::FsReadResult { id, .. } | Self::FsWriteResult { id, .. } => *id,
        }
    }
}

/// Uma linha do stdin: resposta de arquivo ou comando do painel.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Inbound {
    Fs(FsReply),
    Command(AgentCommand),
}

type OutTx = tokio_mpsc::UnboundedSender<String>;
type Pending = Mutex<HashMap<u64, mpsc::Sender<FsReply>>>;

/// Leitura e escrita de arquivo do agente pela extensão, que usa o buffer aberto no editor.
struct BridgeFileHooks {
    out: OutTx,
    pending: Arc<Pending>,
    next_id: AtomicU64,
    timeout: Duration,
}

impl BridgeFileHooks {
    /// Os hooks são síncronos e rodam dentro do runtime; esperar a resposta bloqueia a thread, por
    /// isso `block_in_place` (exige o runtime multi-thread do `#[tokio::main]`).
    fn ask(&self, path: &Path, build: impl FnOnce(u64) -> String) -> Result<FsReply, AcpError> {
        let unanswered = |reason: &str| AcpError::Io {
            path: path.to_path_buf(),
            source: std::io::Error::other(reason.to_owned()),
        };
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, tx);
        if self.out.send(build(id)).is_err() {
            self.forget(id);
            return Err(unanswered(ACP_BRIDGE_FS_UNANSWERED));
        }
        let reply = tokio::task::block_in_place(|| rx.recv_timeout(self.timeout));
        self.forget(id);
        reply.map_err(|_| unanswered(ACP_BRIDGE_FS_UNANSWERED))
    }

    fn forget(&self, id: u64) {
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
    }
}

/// Caminho que a extensão entende (sem o prefixo `\\?\` do Windows).
fn wire_path(path: &Path) -> String {
    acp_client::fs_guard::display_path(path)
        .to_string_lossy()
        .into_owned()
}

fn host_error(path: &Path, message: String) -> AcpError {
    AcpError::Io {
        path: path.to_path_buf(),
        source: std::io::Error::other(message),
    }
}

impl WorkspaceFileHooks for BridgeFileHooks {
    fn read_text_file(&self, canonical_path: &Path) -> Result<Option<String>, AcpError> {
        let path = wire_path(canonical_path);
        let reply = self.ask(canonical_path, |id| {
            to_line(&FsRequest::FsRead { id, path: &path })
        })?;
        match reply {
            FsReply::FsReadResult { error: Some(e), .. } => Err(host_error(canonical_path, e)),
            FsReply::FsReadResult { content, .. } => Ok(content),
            FsReply::FsWriteResult { .. } => Ok(None),
        }
    }

    fn write_text_file(&self, canonical_path: &Path, content: &str) -> Result<bool, AcpError> {
        let path = wire_path(canonical_path);
        let reply = self.ask(canonical_path, |id| {
            to_line(&FsRequest::FsWrite {
                id,
                path: &path,
                content,
            })
        })?;
        match reply {
            FsReply::FsWriteResult { error: Some(e), .. } => Err(host_error(canonical_path, e)),
            FsReply::FsWriteResult { handled, .. } => Ok(handled),
            FsReply::FsReadResult { .. } => Ok(false),
        }
    }
}

fn to_line<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

/// Lê uma linha de no máximo `ACP_BRIDGE_LINE_MAX_BYTES`; `None` no EOF.
async fn read_line<R: AsyncRead + AsyncBufRead + Unpin>(
    input: &mut R,
) -> anyhow::Result<Option<String>> {
    let mut line = String::new();
    let mut limited = (&mut *input).take(ACP_BRIDGE_LINE_MAX_BYTES as u64 + 1);
    let read = limited.read_line(&mut line).await?;
    anyhow::ensure!(
        line.len() <= ACP_BRIDGE_LINE_MAX_BYTES,
        "linha do stdin acima de {ACP_BRIDGE_LINE_MAX_BYTES} bytes"
    );
    Ok((read > 0).then_some(line))
}

/// Task que grava as linhas no `output`, com flush a cada uma.
fn spawn_writer<W: AsyncWrite + Unpin + Send + 'static>(
    mut output: W,
    mut rx: tokio_mpsc::UnboundedReceiver<String>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        while let Some(mut line) = rx.recv().await {
            line.push('\n');
            if output.write_all(line.as_bytes()).await.is_err() || output.flush().await.is_err() {
                break;
            }
        }
    })
}

/// Roda o bridge sobre o stdin/stdout reais do processo.
///
/// # Errors
///
/// Falha de leitura do stdin (linha acima do teto ou erro de E/S).
pub async fn run_stdio(root: PathBuf) -> anyhow::Result<()> {
    run(
        tokio::io::BufReader::new(tokio::io::stdin()),
        tokio::io::stdout(),
        root,
    )
    .await
}

/// Núcleo do bridge, parametrizado nos canais para os testes o dirigirem em memória.
///
/// # Errors
///
/// Falha de leitura do `input` (linha acima do teto ou erro de E/S).
pub async fn run<R, W>(mut input: R, output: W, root: PathBuf) -> anyhow::Result<()>
where
    R: AsyncRead + AsyncBufRead + Unpin + Send,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (out, out_rx) = tokio_mpsc::unbounded_channel::<String>();
    let writer = spawn_writer(output, out_rx);
    let pending = Arc::new(Pending::default());
    let hooks = Arc::new(BridgeFileHooks {
        out: out.clone(),
        pending: Arc::clone(&pending),
        next_id: AtomicU64::new(1),
        timeout: Duration::from_millis(ACP_BRIDGE_FS_TIMEOUT_MS),
    });
    let sink_out = out.clone();
    let ctx = AcpContext {
        hooks,
        root,
        emit: Arc::new(move |event| {
            let _ = sink_out.send(to_line(&event));
        }),
    };
    let slot = AcpSlot::default();

    // Os comandos rodam numa task própria, em ordem: o laço de leitura nunca espera um
    // `connect` e segue entregando as respostas de arquivo de que o agente depende.
    let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel::<AgentCommand>();
    let worker = tokio::spawn({
        let (ctx, slot) = (ctx.clone(), slot.clone());
        async move {
            while let Some(cmd) = cmd_rx.recv().await {
                handle_command(&ctx, cmd, &slot).await;
            }
        }
    });

    let outcome = loop {
        match read_line(&mut input).await {
            Ok(Some(line)) => dispatch(line.trim(), &pending, &cmd_tx, &ctx),
            Ok(None) => break Ok(()),
            Err(err) => break Err(err),
        }
    };

    // Fim do stdin (a extensão fechou ou morreu): ninguém mais responde pedidos de arquivo.
    pending
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();
    drop(cmd_tx);
    let _ = worker.await;
    let grace = Duration::from_millis(ACP_BRIDGE_SHUTDOWN_MS);
    let _ = tokio::time::timeout(grace, slot.shutdown_and_wait()).await;
    drop(ctx);
    drop(out);
    let _ = tokio::time::timeout(grace, writer).await;
    outcome
}

fn dispatch(
    line: &str,
    pending: &Pending,
    commands: &tokio_mpsc::UnboundedSender<AgentCommand>,
    ctx: &AcpContext,
) {
    if line.is_empty() {
        return;
    }
    match serde_json::from_str::<Inbound>(line) {
        Ok(Inbound::Fs(reply)) => {
            let waiter = pending
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&reply.id());
            if let Some(waiter) = waiter {
                let _ = waiter.send(reply);
            }
        }
        Ok(Inbound::Command(cmd)) => {
            let _ = commands.send(cmd);
        }
        Err(err) => (ctx.emit)(AgentEvent::Error {
            message: format!("{ACP_BRIDGE_BAD_LINE}: {err}"),
        }),
    }
}

#[cfg(test)]
mod tests;
