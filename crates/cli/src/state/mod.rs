//! Estado compartilhado do servidor: documento ativo, versionamento, patches, gravação adiada e
//! troca de arquivo. Os utilitários de disco ficam em [`fs`] e são reexportados aqui.

mod doc;
mod fs;

pub use doc::{DocState, INITIAL_VERSION, StaleVersion};
pub(crate) use fs::is_atomic_write_leftover;
pub use fs::{
    STALE_TEMP_AGE, atomic_write, clean_stale_temp_files, compute_hash, generate_token,
    patch_in_place,
};
use fs::{is_file, layout_path_for, path_exists, scan_dbml_dir};

use crate::constants::{DEFAULT_WORKSPACE_FILE, GIT_BASE_ERR_OTHER, WS_MSG_GIT_BASE_RESULT};
use crate::git_base::read_head_blob;
use anyhow::Context;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::{OwnedRwLockWriteGuard, RwLock, broadcast};

/// Executa `work` em uma task própria e espera o resultado. Se quem chamou for cancelado (por
/// exemplo, o `abort` da task do socket ao fechar a conexão), a gravação em andamento termina
/// por inteiro em vez de parar no meio entre o arquivo temporário e o rename.
async fn detach<T, F>(work: F) -> anyhow::Result<T>
where
    T: Send + 'static,
    F: std::future::Future<Output = anyhow::Result<T>> + Send + 'static,
{
    tokio::spawn(work)
        .await
        .map_err(|e| anyhow::anyhow!("write task failed: {e}"))?
}

/// `path` (já resolvido pelo agente) é o arquivo ativo; tolera o ativo guardado sem canonicalizar.
fn is_active_file(active: &Path, path: &Path) -> bool {
    active == path || std::fs::canonicalize(active).is_ok_and(|c| c == path)
}

/// Capacidade do canal de difusão; ao estourar, o cliente atrasado recebe o estado atual.
pub const BROADCAST_CAPACITY: usize = 16;

/// Tempo que as edições (`apply_patch`) esperam antes de ir para o disco; rajadas de patches
/// viram uma única gravação atômica. Salvar, trocar de arquivo e encerrar gravam na hora.
pub const WRITE_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(150);

/// Mensagem `init`/`update` enviada aos clientes com o documento completo.
#[derive(Serialize)]
struct DocumentMessage<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    source: &'a str,
    layout: Option<serde_json::Value>,
    title: &'a str,
    #[serde(rename = "documentId")]
    document_id: std::borrow::Cow<'a, str>,
    saved: bool,
    files: Vec<serde_json::Value>,
    version: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'a str>,
    /// `true` quando a pasta aberta não tem nenhum `.dbml` ainda (documento vazio em memória).
    #[serde(rename = "emptyWorkspace", skip_serializing_if = "std::ops::Not::not")]
    empty_workspace: bool,
}

#[derive(Clone)]
pub struct AppState {
    /// Token de sessão exigido em `/ws` e `/api/*`.
    pub token: Arc<str>,
    /// Modo demo pública: `/ws` e `/api/*` dispensam o token (ver `--public-demo`).
    pub public_demo: bool,
    /// Máximo de conexões WebSocket simultâneas (`--max-connections`).
    pub max_ws_connections: usize,
    pub target_path: PathBuf,
    pub project_dir: Option<PathBuf>,
    /// Documento ativo (arquivo, sidecar, conteúdo, layout e hash) sob um único lock.
    pub doc: Arc<RwLock<DocState>>,
    /// Mensagens para todos os clientes. `Arc<str>` evita copiar o documento por receptor e a
    /// capacidade é pequena: quem atrasa recebe o estado atual em vez de um histórico.
    pub tx: broadcast::Sender<Arc<str>>,
    /// Tasks em segundo plano (sockets, watcher) e sinal de encerramento.
    pub lifecycle: Arc<crate::lifecycle::Lifecycle>,
    /// Registry of active Live Collaborative Rooms.
    pub rooms: crate::room::RoomHub,
    /// Saved connections runtime state (path override, secret store, RAM undo trash, rate limit).
    pub connections: crate::connections::ConnectionsRuntime,
}

impl AppState {
    /// Initializes [`AppState`] for a `.dbml` file or project directory.
    ///
    /// # Errors
    ///
    /// Returns an error if creating or reading the active `.dbml` file fails.
    pub async fn new(target: PathBuf) -> anyhow::Result<Self> {
        let target_abs = tokio::fs::canonicalize(&target).await.unwrap_or(target);
        let target_is_dir = tokio::fs::metadata(&target_abs)
            .await
            .is_ok_and(|m| m.is_dir());
        // Pasta sem nenhum `.dbml` (ex.: `dbml run` num diretório vazio ou só para entrar numa sala):
        // documento vazio em memória, sem escrever no disco nem lembrar a pasta na sessão.
        let mut empty_workspace = false;
        let (project_dir, file_path) = if target_is_dir {
            let files = scan_dbml_dir(&target_abs).await;
            empty_workspace = files.is_empty();
            let session = crate::session::load_async().await;
            let remembered = match session.active_file {
                Some(p) if p.starts_with(&target_abs) && is_file(&p).await => Some(p),
                _ => None,
            };
            let chosen = remembered
                .or_else(|| files.into_iter().next())
                .unwrap_or_else(|| target_abs.join(DEFAULT_WORKSPACE_FILE));
            (Some(target_abs.clone()), chosen)
        } else {
            let parent = target_abs.parent().map(Path::to_path_buf);
            (parent, target_abs.clone())
        };

        let layout_path = layout_path_for(&file_path);

        // Sobras de gravações atômicas interrompidas numa execução anterior.
        if let Some(dir) = file_path.parent() {
            clean_stale_temp_files(dir, STALE_TEMP_AGE).await;
        }

        // Cria arquivo com template inicial se não existir (pasta vazia fica só em memória)
        let in_memory = empty_workspace && !path_exists(&file_path).await;
        if !in_memory && !path_exists(&file_path).await {
            let initial_dbml = "// DBML Document\n\nTable users {\n  id int [pk]\n  name varchar\n  email varchar [unique]\n}\n\nTable posts {\n  id int [pk]\n  user_id int\n  title varchar\n}\n\nRef: posts.user_id > users.id\n";
            atomic_write(&file_path, initial_dbml).await?;
        }

        let content = if in_memory {
            String::new()
        } else {
            tokio::fs::read_to_string(&file_path)
                .await
                .with_context(|| format!("Could not read file '{}'", file_path.display()))?
        };

        let hash = compute_hash(&content);

        let layout = tokio::fs::read_to_string(&layout_path).await.ok();

        let (tx, _) = broadcast::channel(BROADCAST_CAPACITY);

        if !in_memory {
            crate::session::save_async(crate::session::CliSession {
                last_target: Some(target_abs.clone()),
                active_file: Some(file_path.clone()),
            })
            .await;
        }

        Ok(Self {
            token: generate_token().into(),
            public_demo: false,
            max_ws_connections: crate::server::MAX_WS_CONNECTIONS,
            target_path: target_abs,
            project_dir,
            doc: Arc::new(RwLock::new(DocState {
                file_path,
                layout_path,
                content,
                layout,
                last_saved_hash: hash,
                dirty: false,
                flush_scheduled: false,
                version: INITIAL_VERSION,
            })),
            tx,
            lifecycle: Arc::default(),
            rooms: crate::room::RoomHub::default(),
            connections: crate::connections::ConnectionsRuntime::new(),
        })
    }

    /// Encerra o servidor: sinaliza sockets e watcher, espera as tasks rastreadas (até `grace`),
    /// esvazia a lixeira de senhas em RAM e grava as edições ainda pendentes (o que também aguarda
    /// gravações em andamento, pois elas seguram o lock do documento).
    pub async fn shutdown(&self, grace: std::time::Duration) {
        self.connections.clear_trash();
        self.lifecycle.shutdown(grace).await;
        if let Err(err) = self.flush().await {
            tracing::error!("Failed to save pending changes on shutdown: {err:#}");
        }
    }

    /// Grava agora as edições pendentes do documento ativo (no-op se não há nenhuma).
    ///
    /// # Errors
    ///
    /// Retorna erro se a gravação atômica falha; as edições continuam pendentes em memória.
    pub async fn flush(&self) -> anyhow::Result<()> {
        let doc = self.write_doc().await;
        detach(async move {
            let mut doc = doc;
            Self::flush_locked(&mut doc).await
        })
        .await
    }

    async fn flush_locked(doc: &mut DocState) -> anyhow::Result<()> {
        if !doc.dirty {
            return Ok(());
        }
        atomic_write(&doc.file_path, &doc.content).await?;
        doc.last_saved_hash = compute_hash(&doc.content);
        doc.dirty = false;
        Ok(())
    }

    /// Agenda a gravação adiada: espera [`WRITE_DEBOUNCE`] (ou o início do encerramento) e grava.
    fn schedule_flush(&self) {
        let state = self.clone();
        let mut shutdown = self.lifecycle.subscribe();
        self.lifecycle.spawn(async move {
            tokio::select! {
                () = tokio::time::sleep(WRITE_DEBOUNCE) => {}
                _ = shutdown.changed() => {}
            }
            let doc = state.write_doc().await;
            let result = detach(async move {
                let mut doc = doc;
                doc.flush_scheduled = false;
                Self::flush_locked(&mut doc).await
            })
            .await;
            if let Err(err) = result {
                tracing::error!("Failed to save changes: {err:#}");
            }
        });
    }

    /// Troca o token aleatório por um fixo (`--token`/`DBML_TOKEN`).
    #[must_use]
    pub fn with_token(mut self, token: &str) -> Self {
        self.token = token.into();
        self
    }

    /// Troca o limite padrão de conexões WebSocket simultâneas.
    #[must_use]
    pub const fn with_max_ws_connections(mut self, max: usize) -> Self {
        self.max_ws_connections = max;
        self
    }

    /// Liga o modo demo pública: nenhuma rota exige token. O `Host`/`Origin` continua validado.
    /// Desativa também a API de conexões salvas.
    #[must_use]
    pub fn with_public_demo(mut self, public_demo: bool) -> Self {
        self.public_demo = public_demo;
        if public_demo {
            self.connections = self.connections.with_api_enabled(false);
        }
        self
    }

    /// Habilita ou desabilita a API de conexões salvas (`/api/connections*` e `connection_id`).
    #[must_use]
    pub fn with_connections_api_enabled(mut self, enabled: bool) -> Self {
        self.connections = self.connections.with_api_enabled(enabled);
        self
    }

    /// Substitui o caminho de `connections.json` (usado em testes isolados).
    #[must_use]
    pub fn with_connections_path(mut self, path: PathBuf) -> Self {
        self.connections = self.connections.with_path(path);
        self
    }

    /// Substitui o [`db_introspect::saved::SecretStore`] (ex.: `MemoryStore` em testes).
    #[must_use]
    pub fn with_secret_store(
        mut self,
        secrets: Arc<dyn db_introspect::saved::SecretStore>,
    ) -> Self {
        self.connections = self.connections.with_secret_store(secrets);
        self
    }

    /// Substitui o TTL da lixeira de desfazer conexões (usado em testes).
    #[must_use]
    pub fn with_connections_trash_ttl(mut self, ttl: std::time::Duration) -> Self {
        self.connections = self.connections.with_trash_ttl(ttl);
        self
    }

    /// Substitui a janela e o limite do rate limiter de introspecção por `connection_id` (testes).
    #[must_use]
    pub fn with_introspect_rate_limit(
        mut self,
        max_requests: usize,
        window: std::time::Duration,
    ) -> Self {
        self.connections = self.connections.with_rate_limit(max_requests, window);
        self
    }

    /// Token de sessão desta execução (exigido em `/ws` e `/api/*`).
    #[must_use]
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Lista os `.dbml` do workspace marcando `active`.
    pub async fn workspace_files(&self, active: &Path) -> Vec<serde_json::Value> {
        let Some(dir) = &self.project_dir else {
            return Vec::new();
        };
        scan_dbml_dir(dir)
            .await
            .into_iter()
            .map(|p| {
                let name = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("schema.dbml")
                    .to_string();
                let is_active = p == active;
                serde_json::json!({
                    "name": name,
                    "path": p.to_string_lossy(),
                    "active": is_active,
                })
            })
            .collect()
    }

    /// Monta a mensagem (`init` ou `update`) com o documento completo a partir de `doc`.
    ///
    /// # Panics
    ///
    /// Nunca: a serialização de valores JSON em memória não falha.
    pub async fn document_message(&self, kind: &str, doc: &DocState) -> String {
        self.document_message_with(kind, doc, None).await
    }

    /// Como [`Self::document_message`], com o motivo de uma recusa (`patch_rejected`).
    async fn document_message_with(
        &self,
        kind: &str,
        doc: &DocState,
        reason: Option<&str>,
    ) -> String {
        let files = self.workspace_files(&doc.file_path).await;
        let empty_workspace = files.is_empty() && doc.content.is_empty();
        let msg = DocumentMessage {
            kind,
            source: &doc.content,
            layout: doc
                .layout
                .as_deref()
                .and_then(|s| serde_json::from_str(s).ok()),
            title: doc.title(),
            document_id: doc.file_path.to_string_lossy(),
            saved: true,
            files,
            version: doc.version,
            reason,
            empty_workspace,
        };
        #[expect(
            clippy::expect_used,
            reason = "in-memory DocumentMessage serialization is infallible"
        )]
        serde_json::to_string(&msg).expect("serialização de DocumentMessage não falha")
    }

    /// Mensagem `init` do estado atual (para um cliente recém-conectado).
    pub async fn init_message(&self) -> String {
        let doc = self.doc.read().await;
        self.document_message("init", &doc).await
    }

    /// Switches the active document to `new_path` within the active workspace and broadcasts an
    /// `update` message describing the new document (sent while the document lock is held, so
    /// clients see switches in order).
    ///
    /// # Errors
    ///
    /// Returns an error if `new_path` is outside the workspace, is not a file, or cannot be read.
    pub async fn switch_file(&self, new_path: PathBuf) -> anyhow::Result<()> {
        let canonical = tokio::fs::canonicalize(&new_path).await.unwrap_or(new_path);
        // Only the target file or a `.dbml` file sitting directly in the workspace folder. A
        // symlink resolves outside the folder, so it fails the parent check.
        let allowed = canonical == self.target_path
            || self.project_dir.as_ref().is_some_and(|dir| {
                canonical.parent() == Some(dir.as_path())
                    && canonical.extension().and_then(|e| e.to_str()) == Some("dbml")
            });
        if !allowed {
            anyhow::bail!(
                "Access denied: '{}' is outside the active workspace",
                canonical.display()
            );
        }
        if !is_file(&canonical).await {
            anyhow::bail!("File not found: {}", canonical.display());
        }
        // A sala do Host é presa ao arquivo em que começou: trocar de arquivo a encerra, senão o
        // actor continuaria gravando no arquivo antigo enquanto o shell edita outro.
        if let Some(room) = self.rooms.active_host_handle()
            && !room.is_bound_to(&canonical).await
        {
            self.rooms.stop_room(
                &room.room_id,
                crate::constants::ROOM_CLOSED_FILE_SWITCH_REASON,
            );
        }
        let doc = self.write_doc().await;
        let this = self.clone();
        detach(async move {
            let mut doc = doc;
            // Edições pendentes do documento atual vão para o disco antes de trocá-lo.
            Self::flush_locked(&mut doc).await?;
            let new_layout_path = layout_path_for(&canonical);
            let new_content = tokio::fs::read_to_string(&canonical).await?;
            let new_layout = tokio::fs::read_to_string(&new_layout_path).await.ok();

            doc.last_saved_hash = compute_hash(&new_content);
            doc.content = new_content;
            doc.layout = new_layout;
            doc.layout_path = new_layout_path;
            doc.file_path.clone_from(&canonical);
            doc.version += 1;

            crate::session::save_async(crate::session::CliSession {
                last_target: Some(this.target_path.clone()),
                active_file: Some(canonical),
            })
            .await;

            let update = this.document_message("update", &doc).await;
            let _ = this.tx.send(update.into());
            Ok(())
        })
        .await
    }

    fn ensure_active(doc: &DocState, expected_file: &str) -> anyhow::Result<()> {
        if doc.file_path.to_string_lossy() == expected_file {
            Ok(())
        } else {
            anyhow::bail!("Active file changed; reload or reconcile changes")
        }
    }

    /// Resposta `git_base_result` ao pedido do modo Comparar: o conteúdo do arquivo ativo no `HEAD`
    /// do git (`source`) ou, em falha, `error` (texto) e `error_code` (ver `GIT_BASE_ERR_*`).
    /// Somente leitura: não toca o documento, a versão nem o disco. Só serve o arquivo ativo
    /// (`expected_file`), nunca um caminho arbitrário.
    ///
    /// # Panics
    ///
    /// Nunca: a serialização de valores JSON em memória não falha.
    pub async fn git_base_message(&self, id: &serde_json::Value, expected_file: &str) -> String {
        let active = {
            let doc = self.doc.read().await;
            Self::ensure_active(&doc, expected_file).map(|()| doc.file_path.clone())
        };
        let outcome: Result<String, (&'static str, String)> = match active {
            Err(err) => Err((GIT_BASE_ERR_OTHER, format!("{err:#}"))),
            Ok(path) => match tokio::task::spawn_blocking(move || read_head_blob(&path)).await {
                Ok(Ok(source)) => Ok(source),
                Ok(Err(err)) => Err((err.code(), err.to_string())),
                Err(err) => Err((GIT_BASE_ERR_OTHER, format!("git task failed: {err}"))),
            },
        };
        let (source, error, error_code) = match outcome {
            Ok(source) => (Some(source), None, None),
            Err((code, error)) => (None, Some(error), Some(code)),
        };
        serde_json::json!({
            "type": WS_MSG_GIT_BASE_RESULT,
            "id": id,
            "source": source,
            "error": error,
            "error_code": error_code,
        })
        .to_string()
    }

    /// Recusa quando `base_version` não é a versão atual do documento; o erro leva o estado atual.
    async fn ensure_version(&self, doc: &DocState, base_version: u64) -> anyhow::Result<()> {
        if doc.version == base_version {
            return Ok(());
        }
        Err(StaleVersion {
            base_version,
            current_version: doc.version,
            rejection: self
                .document_message_with("patch_rejected", doc, Some("stale base_version"))
                .await,
        }
        .into())
    }

    /// Lê o arquivo ativo, valida e aplica o patch e persiste o resultado tudo sob um único
    /// lock de escrita, de modo que dois clientes não percam a edição um do outro.
    ///
    /// # Errors
    ///
    /// Retorna [`StaleVersion`] se `base_version` não é a versão atual (nada é alterado); também
    /// retorna erro se o arquivo ativo mudou, se o documento diverge de `expected_source`, se o
    /// intervalo é inválido ou se a gravação falha. Em caso de sucesso devolve a nova versão.
    pub async fn apply_patch(
        &self,
        expected_file: &str,
        base_version: u64,
        expected_source: &str,
        start: usize,
        end: usize,
        new_text: &str,
    ) -> anyhow::Result<u64> {
        let doc = self.write_doc().await;
        let (expected_file, expected_source, new_text) = (
            expected_file.to_owned(),
            expected_source.to_owned(),
            new_text.to_owned(),
        );
        let this = self.clone();
        detach(async move {
            let mut doc = doc;
            Self::ensure_active(&doc, &expected_file)?;
            this.ensure_version(&doc, base_version).await?;
            // Com edições pendentes a memória é a fonte da verdade; sem elas, o disco (detecta
            // alterações externas mesmo com o watcher desligado).
            if doc.dirty {
                patch_in_place(&mut doc.content, &expected_source, start, end, &new_text)?;
            } else {
                let mut buffer = tokio::fs::read_to_string(&doc.file_path).await?;
                patch_in_place(&mut buffer, &expected_source, start, end, &new_text)?;
                doc.content = buffer;
            }
            doc.dirty = true;
            doc.version += 1;
            if !doc.flush_scheduled {
                doc.flush_scheduled = true;
                this.schedule_flush();
            }
            Ok(doc.version)
        })
        .await
    }

    /// Texto atual do documento ativo (inclusive edições ainda não gravadas) se `path` é o arquivo
    /// ativo; `None` para qualquer outro arquivo.
    pub async fn read_active(&self, path: &Path) -> Option<String> {
        let doc = self.doc.read().await;
        is_active_file(&doc.file_path, path).then(|| doc.content.clone())
    }

    /// Escrita do agente no arquivo ativo: troca o texto sob o lock do documento, agenda a gravação
    /// e difunde o texto novo como alteração externa (vale também com `--no-watch`). Devolve
    /// `false`, sem tocar em nada, se `path` não é o arquivo ativo.
    pub async fn write_active(&self, path: &Path, content: &str) -> bool {
        let mut doc = self.write_doc().await;
        if !is_active_file(&doc.file_path, path) {
            return false;
        }
        content.clone_into(&mut doc.content);
        doc.dirty = true;
        doc.version += 1;
        if !doc.flush_scheduled {
            doc.flush_scheduled = true;
            self.schedule_flush();
        }
        crate::watcher::broadcast_external_change(self, &doc, content);
        true
    }

    /// Grava as edições pendentes e confere que o arquivo em disco é `expected_source` (o botão
    /// "salvar" do front).
    ///
    /// # Errors
    ///
    /// Retorna [`StaleVersion`] se `base_version` não é a atual; erro se o arquivo ativo mudou ou o
    /// conteúdo em disco diverge. Em caso de sucesso devolve a versão do documento.
    pub async fn verify_document(
        &self,
        expected_file: &str,
        base_version: u64,
        expected_source: &str,
    ) -> anyhow::Result<u64> {
        let doc = self.write_doc().await;
        let (expected_file, expected_source) =
            (expected_file.to_owned(), expected_source.to_owned());
        let this = self.clone();
        detach(async move {
            let mut doc = doc;
            Self::ensure_active(&doc, &expected_file)?;
            this.ensure_version(&doc, base_version).await?;
            // Salvar = gravar as edições pendentes agora e conferir o que ficou no disco.
            Self::flush_locked(&mut doc).await?;
            if tokio::fs::read_to_string(&doc.file_path).await? != expected_source {
                anyhow::bail!("Document changed outside this editor; reload or reconcile changes");
            }
            Ok(doc.version)
        })
        .await
    }

    /// Atomically persists `new_content` to the active `.dbml` file and updates in-memory state.
    ///
    /// # Errors
    ///
    /// Returns an error if the atomic write fails.
    pub async fn save_content(&self, new_content: String) -> anyhow::Result<()> {
        let doc = self.write_doc().await;
        detach(async move {
            let mut doc = doc;
            Self::persist(&mut doc, new_content).await
        })
        .await
    }

    async fn write_doc(&self) -> OwnedRwLockWriteGuard<DocState> {
        Arc::clone(&self.doc).write_owned().await
    }

    async fn persist(doc: &mut DocState, new_content: String) -> anyhow::Result<()> {
        atomic_write(&doc.file_path, &new_content).await?;
        doc.last_saved_hash = compute_hash(&new_content);
        doc.content = new_content;
        doc.dirty = false;
        doc.version += 1;
        Ok(())
    }

    /// Atomically persists `layout_json` to the `.layout.json` sidecar file.
    ///
    /// # Errors
    ///
    /// Returns an error if the atomic write fails.
    pub async fn save_layout(&self, layout_json: String) -> anyhow::Result<()> {
        let doc = self.write_doc().await;
        detach(async move {
            let mut doc = doc;
            Self::persist_layout(&mut doc, layout_json).await
        })
        .await
    }

    async fn persist_layout(doc: &mut DocState, layout_json: String) -> anyhow::Result<()> {
        atomic_write(&doc.layout_path, &layout_json).await?;
        doc.layout = Some(layout_json);
        Ok(())
    }

    /// Como [`Self::save_layout`], mas só grava se `expected_file` ainda é o arquivo ativo.
    ///
    /// # Errors
    ///
    /// Retorna erro se o arquivo ativo mudou ou a gravação falha.
    pub async fn save_layout_for(
        &self,
        expected_file: &str,
        layout_json: String,
    ) -> anyhow::Result<()> {
        let doc = self.write_doc().await;
        let expected_file = expected_file.to_owned();
        detach(async move {
            let mut doc = doc;
            Self::ensure_active(&doc, &expected_file)?;
            Self::persist_layout(&mut doc, layout_json).await
        })
        .await
    }
}
