//! Política de atualização: `auto_update` e razões de desativação.
//!
//! O ambiente (variáveis, arquivos, permissões) entra por [`PolicyEnv`], de modo que os testes
//! não tocam no sistema. A política **falha fechada**: se não der para saber onde o app está
//! instalado, a atualização fica desativada com uma razão explícita.

use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::constants::{
    APP_TRANSLOCATION_MARKER, ENV_PROGRAM_FILES, ENV_UPDATE_EXPLANATION, MACOS_BUNDLE_EXE_DEPTH,
    MACOS_BUNDLE_EXTENSION, NORMALIZED_PATH_SEPARATOR, VERBATIM_PATH_PREFIX,
    WINDOWS_PATH_SEPARATOR, WRITE_PROBE_PREFIX,
};
use crate::platform::TargetOs;

/// Por que o auto-update está desativado, na ordem de precedência de [`disabled_reason`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisabledReason {
    /// Texto vindo de `DBM_UPDATE_EXPLANATION` (override do usuário/empacotador).
    Env(String),
    /// SO ou arquitetura sem política de atualização conhecida.
    UnsupportedPlatform,
    /// Não foi possível determinar o executável/diretório do app (Windows) ou o bundle `.app`
    /// (macOS: binário avulso, de desenvolvimento, fora de um bundle).
    UnknownAppLocation,
    /// Windows: diretório do app sob `%ProgramFiles%` (instalação por máquina).
    ProgramFiles,
    /// macOS: bundle sob App Translocation.
    AppTranslocation,
    /// Sem permissão de escrita onde o app seria atualizado (aproximação, ver [`PolicyEnv`]).
    NotWritable,
}

/// Ambiente consultado pela política; implementado por [`SystemEnv`] e por fakes de teste.
pub trait PolicyEnv {
    /// Valor de uma variável de ambiente.
    fn var(&self, name: &str) -> Option<String>;
    /// Sistema operacional em execução.
    fn target_os(&self) -> Option<TargetOs>;
    /// Diretório do app (Windows: pasta do executável) ou bundle `.app` (macOS). `None` quando
    /// não dá para determinar: a política então **bloqueia** a atualização.
    fn app_dir(&self) -> Option<PathBuf>;
    /// Forma canônica do caminho (expande nomes 8.3, links e prefixo `\\?\`), se possível.
    fn canonicalize(&self, path: &Path) -> Option<PathBuf>;
    /// Se o processo consegue criar arquivos em `dir`. É uma **aproximação** do direito de
    /// escrita (ACLs, volumes somente leitura e cotas podem divergir do resultado real).
    fn is_writable(&self, dir: &Path) -> bool;
}

/// Ambiente real do sistema.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemEnv;

/// Bundle `.app` que contém o executável (`<bundle>/Contents/MacOS/<bin>`), ou `None` se o
/// executável estiver fora de um bundle (binário avulso ou de desenvolvimento).
#[must_use]
pub fn macos_bundle_from_exe(exe: &Path) -> Option<PathBuf> {
    let bundle = exe.ancestors().nth(MACOS_BUNDLE_EXE_DEPTH)?;
    bundle
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(MACOS_BUNDLE_EXTENSION))
        .then(|| bundle.to_path_buf())
}

/// Diretório sondado para estimar o direito de atualizar. No macOS é o **pai** do bundle: criar
/// um arquivo dentro do `.app` (raiz ou `Contents/`) quebraria o selo do codesign. No Windows é
/// a própria pasta do app, onde o instalador grava `install\` e `updates\`.
#[must_use]
pub fn write_probe_dir(os: TargetOs, app_dir: &Path) -> Option<PathBuf> {
    match os {
        TargetOs::Windows => Some(app_dir.to_path_buf()),
        TargetOs::MacOs => app_dir.parent().map(Path::to_path_buf),
        TargetOs::Linux => None,
    }
}

/// Arquivo de sonda removido ao sair de escopo (RAII), mesmo em caso de pânico.
struct ProbeFile(PathBuf);

impl Drop for ProbeFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Contador que garante nome único por sonda dentro do processo.
static PROBE_COUNTER: AtomicU64 = AtomicU64::new(0);

impl PolicyEnv for SystemEnv {
    fn var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    fn target_os(&self) -> Option<TargetOs> {
        TargetOs::current()
    }

    fn app_dir(&self) -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        match self.target_os()? {
            TargetOs::Windows => exe.parent().map(Path::to_path_buf),
            TargetOs::MacOs => macos_bundle_from_exe(&exe),
            TargetOs::Linux => None,
        }
    }

    fn canonicalize(&self, path: &Path) -> Option<PathBuf> {
        fs::canonicalize(path).ok()
    }

    fn is_writable(&self, dir: &Path) -> bool {
        let name = format!(
            "{WRITE_PROBE_PREFIX}{}-{}",
            std::process::id(),
            PROBE_COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = dir.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => {
                let _guard = ProbeFile(path);
                drop(file);
                true
            }
            Err(_) => false,
        }
    }
}

/// Texto não vazio (após `trim`), senão `None`.
fn non_blank(text: &str) -> Option<String> {
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Forma comparável de um caminho: sem `\\?\`, minúsculas, `/` como separador e sem `/` final.
fn normalize(path: &str) -> String {
    let bare = path.strip_prefix(VERBATIM_PATH_PREFIX).unwrap_or(path);
    bare.replace(
        WINDOWS_PATH_SEPARATOR,
        &NORMALIZED_PATH_SEPARATOR.to_string(),
    )
    .trim_end_matches(NORMALIZED_PATH_SEPARATOR)
    .to_lowercase()
}

/// Caminho canonicalizado pelo ambiente (se possível; senão o próprio texto), já normalizado.
fn comparable(env: &dyn PolicyEnv, path: &Path) -> String {
    let resolved = env.canonicalize(path).unwrap_or_else(|| path.to_path_buf());
    normalize(&resolved.to_string_lossy())
}

/// `dir` é `root` ou está dentro dele, por componentes e sem diferenciar caixa.
fn is_under(env: &dyn PolicyEnv, dir: &Path, root: &Path) -> bool {
    let root = comparable(env, root);
    if root.is_empty() {
        return false;
    }
    let dir = comparable(env, dir);
    dir == root || dir.starts_with(&format!("{root}{NORMALIZED_PATH_SEPARATOR}"))
}

fn under_program_files(env: &dyn PolicyEnv, dir: &Path) -> bool {
    ENV_PROGRAM_FILES
        .iter()
        .filter_map(|name| env.var(name))
        .any(|root| is_under(env, dir, Path::new(&root)))
}

/// Razão de desativação, na ordem de precedência:
/// 1. variável `DBM_UPDATE_EXPLANATION` (opt-out manual; os pacotes `.deb`/`.rpm` não instalam
///    mais arquivo de explicação, eles se atualizam como as demais instalações);
/// 2. SO desconhecido, ou local do app indeterminado (Windows/macOS): falha fechada;
/// 3. Windows com o app sob `%ProgramFiles%` ou sem escrita;
/// 4. macOS com o bundle em App Translocation ou sem escrita no diretório pai do bundle.
///
/// `None` significa que o ambiente permite atualizar.
#[must_use]
pub fn disabled_reason(env: &dyn PolicyEnv) -> Option<DisabledReason> {
    if let Some(text) = env.var(ENV_UPDATE_EXPLANATION).and_then(|t| non_blank(&t)) {
        return Some(DisabledReason::Env(text));
    }
    let Some(os) = env.target_os() else {
        return Some(DisabledReason::UnsupportedPlatform);
    };
    if os == TargetOs::Linux {
        return None;
    }
    let Some(app_dir) = env.app_dir() else {
        return Some(DisabledReason::UnknownAppLocation);
    };
    if os == TargetOs::Windows && under_program_files(env, &app_dir) {
        return Some(DisabledReason::ProgramFiles);
    }
    if os == TargetOs::MacOs && app_dir.to_string_lossy().contains(APP_TRANSLOCATION_MARKER) {
        return Some(DisabledReason::AppTranslocation);
    }
    match write_probe_dir(os, &app_dir) {
        Some(probe) if env.is_writable(&probe) => None,
        Some(_) => Some(DisabledReason::NotWritable),
        None => Some(DisabledReason::UnknownAppLocation),
    }
}

/// Pode haver checagem **automática** (polling)? Exige `auto_update` ligado e nenhuma razão.
#[must_use]
pub fn may_check_automatically(auto_update: bool, reason: Option<&DisabledReason>) -> bool {
    auto_update && reason.is_none()
}

/// Pode haver checagem **manual**? Só uma razão de desativação a impede (`auto_update = false`
/// não impede).
#[must_use]
pub fn may_check_manually(reason: Option<&DisabledReason>) -> bool {
    reason.is_none()
}

#[cfg(test)]
mod tests;
