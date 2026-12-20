//! Núcleo comum dos comandos do agente ACP: o painel do WebSocket (`server::acp_ws`) e o processo
//! `dbml acp-bridge` (VS Code) o usam. Não conhece WebSocket, stdio nem `AppState`: recebe os
//! hooks de arquivo, a raiz do workspace e um destino para os eventos.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use acp_client::{
    AcpError, AcpSessionHandle, AgentCommand, AgentDiscovery, AgentEvent, AgentProfile,
    ConnectionState, DiscoveredAgent, WorkspaceFileHooks,
};

type AcpSession = (AcpSessionHandle, tokio::task::JoinHandle<()>);

/// Destino dos eventos do agente (um por linha no stdio, uma mensagem no WebSocket).
pub type EventSink = Arc<dyn Fn(AgentEvent) + Send + Sync>;

/// O que um comando precisa do anfitrião: arquivos, raiz do workspace e saída de eventos.
#[derive(Clone)]
pub struct AcpContext {
    /// Leitura e escrita de arquivos do agente (buffer do anfitrião antes do disco).
    pub hooks: Arc<dyn WorkspaceFileHooks>,
    /// Raiz do workspace que o agente pode acessar.
    pub root: PathBuf,
    /// Para onde vão os eventos.
    pub emit: EventSink,
}

impl AcpContext {
    fn emit_error(&self, message: String) {
        (self.emit)(AgentEvent::Error { message });
    }
}

/// Instalação de agente em andamento: o download roda numa tarefa própria, sem prender o laço de
/// comandos (patches, `save_layout`, `disconnect` seguem sendo atendidos).
struct Install {
    cancel: Arc<AtomicBool>,
    task: tokio::task::JoinHandle<()>,
}

#[derive(Default)]
struct SlotInner {
    session: Option<AcpSession>,
    install: Option<Install>,
}

/// Sessão ACP e instalação de uma conexão. Compartilhada com a tarefa de instalação, que inicia a
/// sessão quando o download termina (a menos que tenha sido cancelada).
#[derive(Clone, Default)]
pub struct AcpSlot(Arc<Mutex<SlotInner>>);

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

    /// Fim da conexão: nada fica rodando em nome dela.
    pub fn shutdown(&self) {
        if let Some((handle, task)) = self.take() {
            let _ = handle.try_send(AgentCommand::Disconnect);
            task.abort();
        }
    }

    /// Como [`AcpSlot::shutdown`], mas espera o agente receber o `Disconnect` (o processo auxiliar
    /// só pode sair depois, senão o agente fica órfão).
    pub async fn shutdown_and_wait(&self) {
        if let Some((handle, task)) = self.take() {
            let _ = handle.send(AgentCommand::Disconnect).await;
            // O encaminhador termina quando a sessão fecha o canal de eventos.
            let _ = task.await;
        }
    }
}

/// Encerra a instalação e a sessão ativas e avisa o cliente. O encaminhamento de eventos da sessão
/// antiga termina antes do aviso, para nenhum evento dela chegar depois do `Disconnected`.
async fn disconnect(ctx: &AcpContext, slot: &AcpSlot) {
    if let Some((handle, task)) = slot.take() {
        let _ = handle.send(AgentCommand::Disconnect).await;
        task.abort();
        let _ = task.await;
    }
    (ctx.emit)(AgentEvent::StateChanged {
        state: ConnectionState::Disconnected,
        session_id: None,
        agent_name: None,
    });
}

fn start_session(
    ctx: &AcpContext,
    profile: &AgentProfile,
    resume_session_id: Option<String>,
    session: &mut Option<AcpSession>,
) {
    match acp_client::spawn_acp_session(
        profile,
        &ctx.root,
        Arc::clone(&ctx.hooks),
        resume_session_id,
    ) {
        Ok((handle, mut rx)) => {
            let emit = Arc::clone(&ctx.emit);
            let forward = tokio::spawn(async move {
                while let Some(event) = rx.recv().await {
                    emit(event);
                }
            });
            *session = Some((handle, forward));
        }
        Err(err) => ctx.emit_error(err.to_string()),
    }
}

/// Baixa o agente (se preciso) e inicia a sessão. Cancelado (`cancel`), não emite nada: quem
/// cancelou já avisou o cliente.
async fn install_and_start(
    ctx: AcpContext,
    agent: DiscoveredAgent,
    slot: AcpSlot,
    cancel: Arc<AtomicBool>,
) {
    let (emit, flag) = (Arc::clone(&ctx.emit), Arc::clone(&cancel));
    let installed = tokio::task::spawn_blocking(move || {
        acp_client::ensure_agent_installed_cancellable(&agent, &flag, |prog| {
            // O download pode demorar a notar o cancelamento: não mostra progresso depois dele.
            if !flag.load(Ordering::Relaxed) {
                emit(AgentEvent::InstallProgress(prog));
            }
        })
    })
    .await;

    let message = match installed {
        Ok(Ok(profile)) => {
            let mut inner = slot.lock();
            if !cancel.load(Ordering::Relaxed) {
                inner.install = None;
                start_session(&ctx, &profile, None, &mut inner.session);
            }
            return;
        }
        Ok(Err(AcpError::Cancelled)) => return,
        Ok(Err(err)) => err.to_string(),
        Err(err) => format!("install task failed: {err}"),
    };
    if !cancel.load(Ordering::Relaxed) {
        ctx.emit_error(message);
    }
}

/// Atende um comando do painel: lista, instala, conecta, desconecta ou repassa à sessão ativa.
pub async fn handle_command(ctx: &AcpContext, cmd: AgentCommand, slot: &AcpSlot) {
    match cmd {
        AgentCommand::ListAgents => {
            let emit = Arc::clone(&ctx.emit);
            tokio::spawn(async move {
                let AgentDiscovery { agents, warnings } =
                    tokio::task::spawn_blocking(acp_client::discover_agents_with_registry_report)
                        .await
                        .unwrap_or_else(|_| acp_client::discover_agents_report());
                emit(AgentEvent::AgentsUpdated { agents, warnings });
            });
        }
        AgentCommand::InstallAndConnect { agent } => {
            disconnect(ctx, slot).await;
            let cancel = Arc::new(AtomicBool::new(false));
            let task = tokio::spawn(install_and_start(
                ctx.clone(),
                agent,
                slot.clone(),
                Arc::clone(&cancel),
            ));
            slot.lock().install = Some(Install { cancel, task });
        }
        AgentCommand::Connect {
            profile,
            resume_session_id,
        } => {
            disconnect(ctx, slot).await;
            start_session(ctx, &profile, resume_session_id, &mut slot.lock().session);
        }
        AgentCommand::Disconnect => disconnect(ctx, slot).await,
        other => {
            let handle = slot
                .lock()
                .session
                .as_ref()
                .map(|(handle, _)| handle.clone());
            let error = match handle {
                Some(handle) => handle.send(other).await.err(),
                None => Some(AcpError::Disconnected),
            };
            if let Some(err) = error {
                ctx.emit_error(err.to_string());
            }
        }
    }
}
