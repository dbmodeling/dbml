#![forbid(unsafe_code)]

mod commands;

use clap::Parser;
use colored::Colorize;
use dbml_cli::args::{Cli, RunConfig};
use dbml_cli::net;
use dbml_cli::server;
use dbml_cli::state::AppState;
use dbml_cli::watcher;
use std::net::SocketAddr;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    if cli.command.as_ref().is_some_and(commands::is_standalone)
        && let Some(command) = cli.command
    {
        return commands::run(command).await;
    }
    run_server(cli.resolve_config()?).await
}

/// Sobe o servidor web local (`dbml run`/`dbml <alvo>`) e bloqueia até o encerramento gracioso.
async fn run_server(config: RunConfig) -> anyhow::Result<()> {
    let mut state = AppState::new(config.file.clone()).await?;
    if let Some(token) = &config.exposure.token {
        state = state.with_token(token);
    }
    state = state.with_public_demo(config.exposure.public_demo);
    if let Some(max) = config.exposure.max_connections {
        state = state.with_max_ws_connections(max);
    }

    // Resolve o host (nome ou IP) e tenta a porta pedida, subindo se estiver ocupada
    let listener = net::bind_with_retry(&config.host, config.port).await?;
    let local_addr = listener.local_addr()?;
    let url = net::browser_url(local_addr, state.token());

    let connections_enabled = server::connections_api_allowed(
        local_addr.ip(),
        &config.exposure.allowed_hosts,
        config.exposure.public_demo,
    );
    state = state.with_connections_api_enabled(connections_enabled);

    // Inicia o observador de arquivos no disco se não desativado
    if !config.no_watch {
        watcher::start_file_watcher(state.clone())?;
        if connections_enabled && let Err(err) = watcher::start_connections_watcher(state.clone()) {
            tracing::warn!("Failed to start connections.json watcher: {err:#}");
        }
    }

    if config.share.share {
        let base_origin = format!("http://{local_addr}");
        let (dbml, layout_snap, dbml_path, layout_path) = {
            let doc = state.doc.read().await;
            let snap = doc
                .layout
                .as_deref()
                .and_then(|raw| collab::SidecarLayoutSnapshot::from_json_str(raw).ok())
                .unwrap_or_default();
            (
                doc.content.clone(),
                snap,
                doc.file_path.clone(),
                doc.layout_path.clone(),
            )
        };
        let room_options = dbml_cli::room::HostRoomOptions {
            relay: config.share.relay.clone(),
            p2p: config.share.p2p,
            stun_servers: config.share.resolved_stun_servers(),
            host_display_name: config.share.room_name.clone(),
        };
        if let Ok(room_info) = state.rooms.start_host_room_with_options(
            &base_origin,
            &dbml,
            &layout_snap,
            dbml_path,
            layout_path,
            room_options,
        ) {
            // #259: com `--relay`, o convidado só entra se o relay registrar a sala.
            if let Err(detail) =
                dbml_cli::room::relay_client::register_host_room(&state.rooms, &room_info, None)
                    .await
            {
                eprintln!(
                    "  {} {detail}",
                    dbml_cli::constants::SHARE_RELAY_REGISTER_FAILED.red()
                );
            } else {
                println!("  {} {}", "Live Room:".bold(), room_info.room_id.cyan());
                println!("  {} {}", "Editor:   ".bold(), room_info.editor_url.green());
                println!(
                    "  {} {}",
                    "Viewer:   ".bold(),
                    room_info.viewer_url.yellow()
                );
                if room_info.p2p {
                    println!(
                        "  {} {}",
                        "P2P:      ".bold(),
                        dbml_cli::constants::P2P_IP_EXPOSURE_NOTICE.yellow()
                    );
                }
            }
        }
    }

    print_banner(&state, &url, local_addr, config.exposure.public_demo).await;

    // Abre o navegador padrão automaticamente
    if !config.no_open {
        let open_url = url.clone();
        tokio::spawn(async move {
            tokio::time::sleep(tokio::time::Duration::from_millis(200)).await;
            let _ = opener::open(&open_url);
        });
    }

    let app = server::create_router_with_connect_info(
        state.clone(),
        server::allowed_hosts_with_extra(
            &config.host,
            local_addr.port(),
            &config.exposure.allowed_hosts,
        ),
    );
    let shutdown_state = state.clone();

    // Encerramento gracioso com Ctrl+C ou SIGTERM (ex.: `docker stop`)
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        shutdown_signal().await;
        shutdown_state.lifecycle.begin_shutdown();
        println!(
            "\n{}",
            "Shutting down DB Modeling server gracefully...".yellow()
        );
    })
    .await?;

    // Espera sockets e watcher e as gravações pendentes antes de sair.
    state.shutdown(std::time::Duration::from_secs(5)).await;

    Ok(())
}

/// Imprime o cabeçalho do servidor: arquivo ativo, sidecar, URL e avisos de exposição.
async fn print_banner(state: &AppState, url: &str, local_addr: SocketAddr, public_demo: bool) {
    println!(
        "\n{}",
        "=========================================================="
            .blue()
            .bold()
    );
    println!(
        "{}",
        "         DB Modeling - Local Web Server & Canvas          "
            .blue()
            .bold()
    );
    println!(
        "{}\n",
        "=========================================================="
            .blue()
            .bold()
    );
    let (fp_display, lp_display) = {
        let doc = state.doc.read().await;
        (
            doc.file_path.display().to_string(),
            doc.layout_path.display().to_string(),
        )
    };
    println!("  {} {}", "File:    ".bold(), fp_display.cyan());
    println!("  {} {}", "Sidecar: ".bold(), lp_display.cyan());
    println!(
        "  {} {}",
        "Server:  ".bold(),
        url.green().bold().underline()
    );
    if let Some(warning) = server::non_loopback_warning(local_addr.ip()) {
        println!("\n  {} {}", "AVISO:".red().bold(), warning.red());
    }
    if public_demo {
        println!(
            "\n  {} {}",
            "PUBLIC DEMO:".red().bold(),
            server::PUBLIC_DEMO_WARNING.red()
        );
    }
    println!(
        "\n  {} Press {} to stop the server.\n",
        "Tip:".yellow(),
        "Ctrl+C".bold()
    );
}

/// Aguarda `Ctrl+C` (`SIGINT`) ou, em Unix, `SIGTERM` (usado por Docker/orchestrators).
async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                let _ = sig.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
}
