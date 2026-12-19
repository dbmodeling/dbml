use crate::constants::{
    CONNECTIONS_WATCHER_DEBOUNCE_MS, WATCHER_DEBOUNCE_MS, WATCHER_ROOM_RETRY_DELAY_MS,
    WATCHER_ROOM_SEND_TIMEOUT_MS, WS_MSG_CONNECTIONS_CHANGED, WS_MSG_EXTERNAL_CHANGE,
};
use crate::room::same_file;
use crate::state::{AppState, DocState, compute_hash, is_atomic_write_leftover};
use db_introspect::saved::store::CONNECTIONS_FILE_NAME;
use notify::{Config, RecommendedWatcher, RecursiveMode, Watcher};
use std::time::Duration;

/// Se o evento pode ter alterado o arquivo ativo: algum caminho é o próprio arquivo (temporários
/// de gravação atômica e outros arquivos da pasta não contam). Evento sem caminhos (reescaneamento)
/// não pode ser descartado.
pub(crate) fn is_relevant(event: &notify::Event, active: &std::path::Path) -> bool {
    if event.paths.is_empty() {
        return true;
    }
    let active_canon = canonical_target(active);
    event.paths.iter().any(|p| {
        (p == active || canonical_target(p) == active_canon)
            && !p
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(is_atomic_write_leftover)
    })
}

/// Caminho comparável entre o que o app guardou e o que o SO reporta: pasta-mãe canonicalizada +
/// nome do arquivo. O `FSEvents` (macOS) reporta o caminho real (`/private/var/...`) mesmo quando a
/// pasta foi aberta por symlink (`/var/...`). Só a pasta é canonicalizada porque o arquivo pode não
/// existir no instante do evento (rename da gravação atômica); sem pasta canônica, fica o original.
fn canonical_target(path: &std::path::Path) -> std::path::PathBuf {
    path.parent()
        .zip(path.file_name())
        .and_then(|(dir, name)| std::fs::canonicalize(dir).ok().map(|d| d.join(name)))
        .unwrap_or_else(|| path.to_path_buf())
}

/// O que acordou o laço do watcher.
enum Wake {
    /// Evento do FS (`None` = canal fechado).
    Event(Option<notify::Result<notify::Event>>),
    /// Hora de reentregar à sala uma edição externa que não coube no mailbox.
    Retry,
}

/// Arquivo da sala quando ele NÃO é o ativo (o Host navegou em outro arquivo); comparação canônica.
async fn room_only_path(state: &AppState, active: &std::path::Path) -> Option<std::path::PathBuf> {
    let path = state.rooms.active_host_handle()?.dbml_path?;
    (!same_file(&path, active).await).then_some(path)
}

/// Reconcilia o documento ativo e o arquivo da sala com o disco; `true` se alguma entrega à sala
/// deve ser tentada de novo.
async fn reconcile(state: &AppState) -> bool {
    let active = state.doc.read().await.file_path.clone();
    let room_path = room_only_path(state, &active).await;
    let mut retry = sync_active_document(state).await;
    if let Some(path) = room_path {
        retry |= sync_room_file(state, &path).await;
    }
    retry
}

/// Starts a background filesystem watcher for external edits to the active `.dbml` file.
///
/// # Errors
///
/// Returns an error if initializing the OS file watcher or watching the directory fails.
pub fn start_file_watcher(state: AppState) -> anyhow::Result<()> {
    let watch_dir = state
        .project_dir
        .clone()
        .unwrap_or_else(|| std::path::PathBuf::from("."));

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut watcher = RecommendedWatcher::new(
        move |event| {
            let _ = tx.send(event);
        },
        Config::default(),
    )?;
    watcher.watch(&watch_dir, RecursiveMode::NonRecursive)?;

    let lifecycle = std::sync::Arc::clone(&state.lifecycle);
    let mut shutdown = lifecycle.subscribe();
    lifecycle.spawn(async move {
        let _watcher = watcher;
        // Instante da próxima reentrega à sala (mailbox cheio por tempo demais): sem isso a edição
        // externa ficaria pendente até algum outro evento de FS acontecer.
        let mut retry_at: Option<tokio::time::Instant> = None;
        loop {
            let wake = tokio::select! {
                event = rx.recv() => Wake::Event(event),
                () = tokio::time::sleep_until(retry_at.unwrap_or_else(tokio::time::Instant::now)),
                    if retry_at.is_some() => Wake::Retry,
                _ = shutdown.changed() => break,
            };
            match wake {
                Wake::Event(None) => break,
                Wake::Event(Some(Err(error))) => {
                    eprintln!("Watcher error: {error}");
                    continue;
                }
                Wake::Event(Some(Ok(event))) => {
                    let active = state.doc.read().await.file_path.clone();
                    let room_path = room_only_path(&state, &active).await;
                    let room_relevant = room_path
                        .as_deref()
                        .is_some_and(|path| is_relevant(&event, path));
                    if !is_relevant(&event, &active) && !room_relevant {
                        continue;
                    }
                    tokio::time::sleep(Duration::from_millis(WATCHER_DEBOUNCE_MS)).await;
                    while rx.try_recv().is_ok() {}
                }
                Wake::Retry => {}
            }
            retry_at = reconcile(&state).await.then(|| {
                tokio::time::Instant::now() + Duration::from_millis(WATCHER_ROOM_RETRY_DELAY_MS)
            });
        }
    });

    Ok(())
}

/// Returns `true` when `event` may have modified `connections.json` inside the config directory.
pub(crate) fn is_connections_event_relevant(event: &notify::Event) -> bool {
    if event.paths.is_empty() {
        return true;
    }
    event.paths.iter().any(|p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|name| name == CONNECTIONS_FILE_NAME && !is_atomic_write_leftover(name))
    })
}

/// Starts a non-recursive filesystem watcher on the configuration directory containing
/// `connections.json`. External changes (after debounce and hash-based echo suppression) emit a
/// `connections_changed` WebSocket event to authenticated `/ws` clients.
///
/// # Errors
///
/// Returns an error if the config directory cannot be resolved/created or the OS watcher fails.
pub fn start_connections_watcher(state: AppState) -> anyhow::Result<()> {
    let Some(connections_path) = state.connections.resolve_path() else {
        return Ok(());
    };
    let Some(config_dir) = connections_path.parent().map(std::path::Path::to_path_buf) else {
        return Ok(());
    };
    std::fs::create_dir_all(&config_dir)?;

    // Seed the last observed hash with whatever is currently on disk so we only notify on changes.
    if let Ok(initial) = std::fs::read_to_string(&connections_path) {
        state
            .connections
            .set_last_observed_hash(compute_hash(&initial));
    }

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut watcher = RecommendedWatcher::new(
        move |event| {
            let _ = tx.send(event);
        },
        Config::default(),
    )?;
    watcher.watch(&config_dir, RecursiveMode::NonRecursive)?;

    let lifecycle = std::sync::Arc::clone(&state.lifecycle);
    let mut shutdown = lifecycle.subscribe();
    lifecycle.spawn(async move {
        let _watcher = watcher;
        loop {
            let event = tokio::select! {
                ev = rx.recv() => ev,
                _ = shutdown.changed() => break,
            };
            match event {
                None => break,
                Some(Err(error)) => {
                    eprintln!("Connections watcher error: {error}");
                }
                Some(Ok(event)) => {
                    if !is_connections_event_relevant(&event) {
                        continue;
                    }
                    tokio::time::sleep(Duration::from_millis(CONNECTIONS_WATCHER_DEBOUNCE_MS))
                        .await;
                    while rx.try_recv().is_ok() {}

                    let content = match tokio::fs::read_to_string(&connections_path).await {
                        Ok(text) => text,
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
                        Err(_) => continue,
                    };
                    let hash = compute_hash(&content);
                    if hash == state.connections.last_written_hash() {
                        continue;
                    }
                    state.connections.set_last_observed_hash(hash);
                    let msg = serde_json::json!({
                        "type": WS_MSG_CONNECTIONS_CHANGED,
                    });
                    let _ = state.tx.send(msg.to_string().into());
                }
            }
        }
    });

    Ok(())
}

/// Resultado de entregar uma edição externa ao actor da sala.
enum RoomDelivery {
    /// Entregue (ou sem sala viva para recebê-la): o estado do watcher pode avançar.
    Done,
    /// Mailbox cheio por tempo demais: não avançar o hash para a próxima notificação tentar de novo.
    Retry,
}

/// Envia a edição externa ao actor da sala, esperando vaga no mailbox (nunca descarta em silêncio).
async fn deliver_to_room(room: &crate::room::RoomHandle, source: &str, hash: u64) -> RoomDelivery {
    let command = crate::room::RoomCommand::ExternalSourceUpdate {
        source: source.to_string(),
    };
    match room
        .tx
        .send_timeout(command, Duration::from_millis(WATCHER_ROOM_SEND_TIMEOUT_MS))
        .await
    {
        Err(tokio::sync::mpsc::error::SendTimeoutError::Timeout(_)) => RoomDelivery::Retry,
        Ok(()) | Err(tokio::sync::mpsc::error::SendTimeoutError::Closed(_)) => {
            if let Some(ring) = &room.recent_hashes {
                ring.mark_synced(hash);
            }
            RoomDelivery::Done
        }
    }
}

/// Entrega à sala a gravação do dono (texto que o documento ativo já tem), se ela ainda não o
/// tem. Devolve `true` se a entrega precisa ser reagendada.
async fn deliver_owner_write(room: &crate::room::RoomHandle, source: &str, hash: u64) -> bool {
    if room
        .recent_hashes
        .as_ref()
        .is_some_and(|ring| ring.is_synced(hash))
    {
        return false;
    }
    matches!(
        deliver_to_room(room, source, hash).await,
        RoomDelivery::Retry
    )
}

/// Avisa os clientes do `/ws` clássico de que o documento ativo mudou no disco.
pub(crate) fn broadcast_external_change(state: &AppState, doc: &DocState, source: &str) {
    let message = serde_json::json!({
        "type": WS_MSG_EXTERNAL_CHANGE,
        "source": source,
        "documentId": doc.file_path.to_string_lossy(),
        "version": doc.version,
    });
    let _ = state.tx.send(message.to_string().into());
}

/// Reconcilia o documento ativo com o disco (edição externa ou gravação do Host da sala).
/// Devolve `true` se a entrega à sala estourou o prazo e precisa ser reagendada.
async fn sync_active_document(state: &AppState) -> bool {
    let mut doc = state.doc.write().await;
    let path = doc.file_path.clone();
    let Ok(source) = tokio::fs::read_to_string(&path).await else {
        return false;
    };
    let hash = compute_hash(&source);
    // Só a sala cujo arquivo é o ativo recebe a edição: o actor grava sempre no arquivo fixado.
    let mut room = state.rooms.active_host_handle();
    if let Some(candidate) = &room
        && !candidate.is_bound_to(&path).await
    {
        room = None;
    }
    // Gravação do dono (aba, `/ws` clássico): o documento ativo já tem esse texto, mas a sala
    // ainda não. Entra no CRDT sem tocar na versão nem avisar o `/ws` (sem eco).
    if hash == doc.last_saved_hash {
        let Some(room) = room else { return false };
        return deliver_owner_write(&room, &source, hash).await;
    }
    if let Some(room) = room {
        if room
            .recent_hashes
            .as_ref()
            .is_some_and(|ring| ring.contains(hash))
        {
            // Gravação da própria sala: não volta ao CRDT, mas o `/ws` clássico precisa do texto
            // novo e de `version` nova, senão os patches do shell partem de uma base velha.
            doc.last_saved_hash = hash;
            if doc.content != source {
                doc.content.clone_from(&source);
                doc.version += 1;
                broadcast_external_change(state, &doc, &source);
            }
            return false;
        }
        if matches!(
            deliver_to_room(&room, &source, hash).await,
            RoomDelivery::Retry
        ) {
            return true;
        }
    }
    // Alteração externa: vence sobre edições ainda não gravadas (o cliente reconcilia).
    doc.dirty = false;
    doc.last_saved_hash = hash;
    doc.content.clone_from(&source);
    doc.version += 1;
    broadcast_external_change(state, &doc, &source);
    false
}

/// Edição externa no arquivo da sala quando ele NÃO é o ativo (o Host navegou em outro arquivo):
/// só o CRDT da sala é atualizado; o documento ativo e o `/ws` clássico não são tocados.
/// Devolve `true` se a entrega precisa ser reagendada.
async fn sync_room_file(state: &AppState, path: &std::path::Path) -> bool {
    let Some(room) = state.rooms.active_host_handle() else {
        return false;
    };
    if !room.is_bound_to(path).await {
        return false;
    }
    let Ok(source) = tokio::fs::read_to_string(path).await else {
        return false;
    };
    let hash = compute_hash(&source);
    if room
        .recent_hashes
        .as_ref()
        .is_some_and(|ring| ring.contains(hash))
    {
        return false;
    }
    matches!(
        deliver_to_room(&room, &source, hash).await,
        RoomDelivery::Retry
    )
}

#[cfg(test)]
mod tests {
    use super::start_file_watcher;
    use crate::state::{AppState, DocState};
    use std::sync::{Arc, mpsc};
    use std::time::Duration;
    use tokio::sync::{RwLock, broadcast};

    #[test]
    fn only_events_for_the_active_file_are_relevant() {
        use super::is_relevant;
        use std::path::{Path, PathBuf};
        let active = Path::new("/w/schema.dbml");
        let ev = |paths: &[&str]| notify::Event {
            kind: notify::EventKind::Any,
            paths: paths.iter().map(PathBuf::from).collect(),
            attrs: notify::event::EventAttributes::new(),
        };
        assert!(is_relevant(&ev(&["/w/schema.dbml"]), active));
        // rename do temporário sobre o arquivo ativo (a própria gravação atômica) também passa;
        // o hash descarta depois, mas o temporário sozinho não.
        assert!(is_relevant(
            &ev(&["/w/.schema.dbml.tmp-1-2", "/w/schema.dbml"]),
            active
        ));
        assert!(!is_relevant(&ev(&["/w/.schema.dbml.tmp-1-2"]), active));
        assert!(!is_relevant(&ev(&["/w/other.dbml"]), active));
        assert!(!is_relevant(&ev(&["/w/schema.dbml.layout.json"]), active));
        // Sem caminhos (ex.: reescaneamento) não dá para descartar.
        assert!(is_relevant(&ev(&[]), active));
    }

    /// Regressão do macOS: o `FSEvents` reporta o caminho real da pasta (`/private/var/...`) mesmo
    /// quando o arquivo ativo foi aberto por um symlink (`/var/...`).
    #[cfg(unix)]
    #[test]
    fn event_with_canonical_path_matches_active_file_opened_through_symlink() {
        use super::is_relevant;
        let tmp = tempfile::tempdir().expect("tempdir");
        let real = tmp.path().join("real");
        std::fs::create_dir(&real).expect("real dir");
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&real, &link).expect("symlink");
        let active = link.join("schema.dbml");
        let reported = std::fs::canonicalize(&real)
            .expect("canon")
            .join("schema.dbml");
        let ev = |path: std::path::PathBuf| notify::Event {
            kind: notify::EventKind::Any,
            paths: vec![path],
            attrs: notify::event::EventAttributes::new(),
        };
        // O arquivo ainda nem existe (rename da gravação atômica em curso): vale mesmo assim.
        assert!(is_relevant(&ev(reported.clone()), &active));
        assert!(!is_relevant(
            &ev(reported.with_file_name("other.dbml")),
            &active
        ));
        assert!(!is_relevant(
            &ev(reported.with_file_name(".schema.dbml.tmp-1-2")),
            &active
        ));
    }

    #[test]
    fn watcher_does_not_block_runtime_shutdown() {
        let (done, result) = mpsc::channel();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let dir = std::env::temp_dir();
            let (tx, _) = broadcast::channel(1);
            let state = AppState {
                token: "t".into(),
                public_demo: false,
                max_ws_connections: 1,
                target_path: dir.clone(),
                project_dir: Some(dir.clone()),
                doc: Arc::new(RwLock::new(DocState {
                    file_path: dir.clone(),
                    layout_path: dir,
                    content: String::new(),
                    layout: None,
                    last_saved_hash: 0,
                    dirty: false,
                    flush_scheduled: false,
                    version: crate::state::INITIAL_VERSION,
                })),
                tx,
                lifecycle: Arc::default(),
                rooms: crate::room::RoomHub::default(),
                connections: crate::connections::ConnectionsRuntime::new(),
            };
            runtime.block_on(async { start_file_watcher(state).unwrap() });
            drop(runtime);
            done.send(()).unwrap();
        });
        result
            .recv_timeout(Duration::from_secs(3))
            .expect("watcher blocked runtime shutdown");
    }
}
