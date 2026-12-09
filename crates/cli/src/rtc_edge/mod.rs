//! `dbml rtc-edge`: sidecar WebRTC do VS Code desktop (ADR-0014, design §10.1).
//!
//! A extensão sobe este processo pela CLI instalada, pede o WebRTC (que a extensão não faz) e fala
//! com ele pelo **protocolo de sala inalterado** num WebSocket em `127.0.0.1:<porta efêmera>`
//! (`WsCollabTransport` sem mudanças). Um processo por sessão.
//!
//! ## Isolamento
//! - **Segredos só por stdin** (uma linha JSON, [`control::EdgeConfig`]); nada por argv nem env.
//! - **Só loopback** (`127.0.0.1:0`) e **token efêmero** obrigatório no upgrade (`?edge_token=`,
//!   comparado em tempo constante; ver [`server`]).
//! - **Morre com a extensão:** EOF no stdin encerra o processo em até `RTC_SHUTDOWN_GRACE_MS`.
//!
//! ## Canal de controle (JSON de uma linha)
//! - stdin, linha 1: configuração. Linhas seguintes: [`control::EdgeCommand`].
//! - stdout: [`control::EdgeEvent`]. O primeiro evento é `listening` com a porta. Diagnósticos vão
//!   ao stderr.
//!
//! ## Papéis ([`control::EdgeMode`])
//! `guest` e `host` são proxies finos (sem documento): o edge só mexe no `ClientHello` (anuncia
//! `p2p-v1`), na sinalização `0x85` e no caminho dos quadros de dados, e pede à extensão a
//! reconciliação (`reconcile`) a cada troca de caminho. `direct-host` roda o hub da sala direta e
//! `direct-guest` liga o WS local ao `DataChannel`.

pub mod control;
mod direct_guest;
mod direct_host;
mod frames;
mod guest;
mod host;
mod io;
mod server;

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use collab::constants::RTC_SHUTDOWN_GRACE_MS;
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt,
};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use control::{EdgeCommand, EdgeConfig, EdgeEvent, EdgeEvents, ResolvedConfig};
use direct_host::{DirectHostControl, DirectHostSetup};
use guest::{GuestSetup, SessionCmd};
use host::HostSetup;
use server::{Backend, ProxyCtl, Shared};

use crate::constants::{
    RTC_EDGE_CONFIG_TIMEOUT_MS, RTC_EDGE_DEFAULT_INVITE_ROLE, RTC_EDGE_ERR_BAD_COMMAND,
    RTC_EDGE_STDIN_LINE_MAX_BYTES, RTC_SHUTDOWN_JOIN_SLACK_MS,
};

/// Roda o edge sobre o stdin/stdout reais do processo.
///
/// # Errors
///
/// Configuração inválida ou falha ao subir o servidor local.
pub async fn run_stdio() -> anyhow::Result<()> {
    run(
        tokio::io::BufReader::new(tokio::io::stdin()),
        tokio::io::stdout(),
    )
    .await
}

/// Lê uma linha de no máximo `RTC_EDGE_STDIN_LINE_MAX_BYTES`; `None` no EOF.
async fn read_line<R: AsyncRead + AsyncBufRead + Unpin>(
    input: &mut R,
) -> anyhow::Result<Option<String>> {
    let mut line = String::new();
    let mut limited = (&mut *input).take(RTC_EDGE_STDIN_LINE_MAX_BYTES as u64 + 1);
    let read = limited.read_line(&mut line).await?;
    anyhow::ensure!(
        line.len() <= RTC_EDGE_STDIN_LINE_MAX_BYTES,
        "linha do stdin acima de {RTC_EDGE_STDIN_LINE_MAX_BYTES} bytes"
    );
    Ok((read > 0).then_some(line))
}

/// Task que serializa os eventos no `output`, uma linha por evento, com flush a cada um.
fn spawn_event_writer<W: AsyncWrite + Unpin + Send + 'static>(
    mut output: W,
    mut rx: mpsc::UnboundedReceiver<EdgeEvent>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        while let Some(event) = rx.recv().await {
            let Ok(mut line) = serde_json::to_string(&event) else {
                continue;
            };
            line.push('\n');
            if output.write_all(line.as_bytes()).await.is_err() || output.flush().await.is_err() {
                break;
            }
        }
    })
}

/// Comandos de controle por modo.
enum Controls {
    Proxy(Arc<ProxyCtl>),
    DirectHost(DirectHostControl),
    None,
}

/// Núcleo do edge, parametrizado nos canais para os testes dirigirem o processo em memória.
///
/// # Errors
///
/// Configuração inválida (o evento `error` já foi emitido) ou falha ao subir o servidor local.
pub async fn run<R, W>(mut input: R, output: W) -> anyhow::Result<()>
where
    R: AsyncRead + AsyncBufRead + Unpin + Send,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (events, events_rx) = EdgeEvents::channel();
    let writer = spawn_event_writer(output, events_rx);
    let outcome = run_inner(&mut input, &events).await;
    if let Err(err) = &outcome {
        events.emit(EdgeEvent::bad_config(err.to_string()));
    }
    drop(events);
    let _ = writer.await;
    outcome
}

async fn run_inner<R>(input: &mut R, events: &EdgeEvents) -> anyhow::Result<()>
where
    R: AsyncRead + AsyncBufRead + Unpin + Send,
{
    let first = tokio::time::timeout(
        Duration::from_millis(RTC_EDGE_CONFIG_TIMEOUT_MS),
        read_line(input),
    )
    .await
    .map_err(|_| anyhow::anyhow!("a linha de configuração não chegou a tempo"))??
    .ok_or_else(|| anyhow::anyhow!("stdin fechou antes da configuração"))?;
    let config: EdgeConfig = serde_json::from_str(first.trim())
        .map_err(|_| anyhow::anyhow!("a linha de configuração não é JSON válido"))?;
    let edge_token = config.edge_token.clone();
    let mode = config.mode;
    let resolved = config.resolve()?;
    let host_key = resolved.host_public_key();

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let (alive_tx, mut alive_rx) = mpsc::channel::<()>(1);
    let (listener, port) = server::bind().await?;

    let mut tasks: Vec<JoinHandle<()>> = Vec::new();
    let (backend, controls) = build_backend(resolved, events, &shutdown_tx, &mut tasks).await?;
    let direct_room = match &backend {
        Backend::DirectHost { room, .. } => Some(room.tx.clone()),
        _ => None,
    };
    let shared = Arc::new(Shared::new(
        &edge_token,
        backend,
        events.clone(),
        shutdown_rx,
        alive_tx,
    ));
    let serve = tokio::spawn({
        let app = server::router(shared);
        async move {
            let _ = axum::serve(listener, app).await;
        }
    });
    events.emit(EdgeEvent::Listening {
        port,
        mode,
        host_key,
    });

    let mut stop = shutdown_tx.subscribe();
    loop {
        tokio::select! {
            _ = stop.changed() => break,
            line = read_line(input) => match line {
                Ok(Some(line)) => dispatch(&line, &controls, events).await,
                Ok(None) | Err(_) => break,
            },
        }
    }

    // Encerramento: avisa as sessões, espera até `RTC_SHUTDOWN_GRACE_MS` e derruba o resto.
    let _ = shutdown_tx.send(true);
    serve.abort();
    let _ = serve.await;
    if let Some(tx) = direct_room {
        let _ = tx
            .send(crate::room::RoomCommand::CloseRoom {
                reason: String::new(),
            })
            .await;
    }
    let grace = Duration::from_millis(RTC_SHUTDOWN_GRACE_MS + RTC_SHUTDOWN_JOIN_SLACK_MS);
    let _ = tokio::time::timeout(grace, alive_rx.recv()).await;
    for task in tasks {
        direct_host::join_actor(task, grace).await;
    }
    Ok(())
}

async fn build_backend(
    resolved: ResolvedConfig,
    events: &EdgeEvents,
    shutdown_tx: &watch::Sender<bool>,
    tasks: &mut Vec<JoinHandle<()>>,
) -> anyhow::Result<(Backend, Controls)> {
    match resolved {
        ResolvedConfig::Guest {
            ws_url,
            room_id,
            room_key,
            host_key,
            stun,
            allow_p2p,
        } => {
            let ctl = Arc::new(ProxyCtl::new());
            let setup = Arc::new(GuestSetup {
                ws_url,
                room_id,
                room_key,
                host_key,
                stun,
                allow_p2p,
            });
            Ok((
                Backend::Guest(setup, Arc::clone(&ctl)),
                Controls::Proxy(ctl),
            ))
        }
        ResolvedConfig::Host {
            ws_url,
            room_id,
            room_key,
            identity,
            stun,
        } => {
            let ctl = Arc::new(ProxyCtl::new());
            let setup = Arc::new(HostSetup {
                ws_url,
                room_id,
                room_key,
                identity,
                stun,
            });
            Ok((Backend::Host(setup, Arc::clone(&ctl)), Controls::Proxy(ctl)))
        }
        ResolvedConfig::DirectHost {
            room_id,
            room_key,
            identity,
            tokens,
            stun,
            base_url,
        } => {
            let direct = direct_host::start(
                DirectHostSetup {
                    room_id,
                    room_key,
                    identity,
                    tokens,
                    stun,
                    base_url,
                },
                events.clone(),
            )
            .await?;
            tasks.push(direct.task);
            Ok((
                Backend::DirectHost {
                    room: direct.room,
                    hub: direct.hub,
                },
                Controls::DirectHost(direct.control),
            ))
        }
        ResolvedConfig::DirectGuest { invite, stun } => {
            let (tx, rx) = oneshot::channel();
            let events = events.clone();
            let shutdown_tx = shutdown_tx.clone();
            // O conector sobe em segundo plano: o evento `listening` não espera o STUN. Se o
            // convite for recusado o edge encerra (o evento `error` já foi emitido).
            tasks.push(tokio::spawn(async move {
                match direct_guest::start(&invite, stun, &events).await {
                    Ok(connector) => {
                        let _ = tx.send(connector);
                    }
                    Err(_) => {
                        let _ = shutdown_tx.send(true);
                    }
                }
            }));
            Ok((
                Backend::DirectGuest(std::sync::Mutex::new(Some(rx))),
                Controls::None,
            ))
        }
    }
}

async fn dispatch(line: &str, controls: &Controls, events: &EdgeEvents) {
    let line = line.trim();
    if line.is_empty() {
        return;
    }
    let Ok(cmd) = serde_json::from_str::<EdgeCommand>(line) else {
        events.emit(EdgeEvent::error(
            RTC_EDGE_ERR_BAD_COMMAND,
            "comando inválido",
        ));
        return;
    };
    match (cmd, controls) {
        (EdgeCommand::CreateDirectInvite { role }, Controls::DirectHost(direct)) => {
            direct
                .create_invite(role.unwrap_or(RTC_EDGE_DEFAULT_INVITE_ROLE))
                .await;
        }
        (EdgeCommand::AcceptAnswer { code }, Controls::DirectHost(direct)) => {
            direct.accept_answer(code).await;
        }
        (EdgeCommand::ForceRelay, Controls::Proxy(ctl)) => ctl.send(SessionCmd::ForceRelay).await,
        (EdgeCommand::SetP2pEnabled { enabled }, Controls::Proxy(ctl)) => {
            ctl.send(SessionCmd::SetP2p(enabled)).await;
        }
        _ => events.emit(EdgeEvent::error(
            RTC_EDGE_ERR_BAD_COMMAND,
            "comando não suportado neste modo",
        )),
    }
}
