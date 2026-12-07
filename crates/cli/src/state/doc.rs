//! Tipos do documento ativo: [`DocState`], versão inicial e o erro [`StaleVersion`].

use std::path::PathBuf;

/// Estado do documento ativo. Todos os campos mudam juntos sob um único lock
/// ([`AppState::doc`]), então arquivo, sidecar, conteúdo e hash nunca ficam dessincronizados.
#[derive(Debug, Clone)]
pub struct DocState {
    pub file_path: PathBuf,
    pub layout_path: PathBuf,
    pub content: String,
    pub layout: Option<String>,
    /// Hash do que está gravado em disco (usado pelo watcher para ignorar as próprias gravações).
    pub last_saved_hash: u64,
    /// `content` tem edições ainda não gravadas (gravação adiada, ver [`WRITE_DEBOUNCE`]).
    pub dirty: bool,
    /// Já existe uma gravação adiada agendada.
    pub flush_scheduled: bool,
    /// Versão do texto do documento: começa em [`INITIAL_VERSION`] e cresce de 1 em 1 a cada
    /// mudança de texto (patch, alteração externa vista pelo watcher, troca de arquivo,
    /// [`AppState::save_content`]). Patches e salvamentos citam a versão em que foram calculados.
    pub version: u64,
}

/// Versão do documento logo depois de aberto.
pub const INITIAL_VERSION: u64 = 1;

/// Patch ou salvamento calculado sobre uma versão que não é mais a atual. Carrega o estado atual
/// (mensagem `patch_rejected` já serializada) para o servidor devolver ao cliente que errou.
#[derive(Debug)]
pub struct StaleVersion {
    pub base_version: u64,
    pub current_version: u64,
    /// Mensagem `patch_rejected` com o documento atual (montada sob o lock do documento).
    pub rejection: String,
}

impl std::fmt::Display for StaleVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Document version changed (client has {}, current is {}); state resynced, reapply your change",
            self.base_version, self.current_version
        )
    }
}

impl std::error::Error for StaleVersion {}

impl DocState {
    /// Nome do arquivo ativo para exibição.
    #[must_use]
    pub fn title(&self) -> &str {
        self.file_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("schema.dbml")
    }
}
