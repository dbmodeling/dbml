//! Instalador Linux, no modelo do Zed, para as três formas de instalação do app:
//!
//! - **Tarball / `install.sh`** (ticket 07): `tar` do tarball verificado em um diretório privado e
//!   `rsync -av --delete db-modeling.app` para o prefixo do usuário (`~/.local`). Sem root: pasta
//!   sem permissão de escrita faz o `rsync` falhar e a falha vira "Falha ao atualizar" (via
//!   [`InstallError::Failed`]).
//! - **`.deb` e `.rpm`**: o pacote verificado (SHA-256 + minisign, pelo `updater-net`) é instalado
//!   por cima com `pkexec dpkg -i <arquivo>` / `pkexec dnf install -y <arquivo>`. **O `pkexec` é o
//!   único caminho privilegiado**: o polkit abre o diálogo de senha do próprio sistema e o app
//!   nunca vê a senha. Sem `pkexec` no `PATH` o instalador fica "indisponível" e a UI orienta
//!   baixar o pacote na página de Releases. Nada passa por shell: cada argumento é um item do
//!   [`Command`].
//!
//! - **Como detecta:** [`detect_install_kind`] olha o executável em uso. Se está em
//!   `<prefixo>/db-modeling.app/bin/db-modeling` (layout do tarball; `current_exe()` pode terminar
//!   em ` (deleted)` depois de uma atualização, tratado por [`clean_exe_path`]) é tarball. Senão,
//!   `dpkg -S <exe>` (pacote `db-modeling`) indica `.deb` e `rpm -qf <exe>` indica `.rpm`. Qualquer
//!   outro caminho (build de desenvolvimento) é "indisponível": não baixa nem copia nada, porque a
//!   atualização iria para um lugar que o processo em execução não usa.
//! - `.desktop`, ícones e o symlink `~/.local/bin/db-modeling` são do `install.sh`; o updater só
//!   troca a pasta `db-modeling.app` inteira (o `--delete` só age dentro dela). A CLI `dbml` vem
//!   no tarball (`db-modeling.app/bin/dbml`) e é atualizada junto; o updater também cria, se
//!   faltar, o symlink `<prefixo>/bin/dbml` ([`ensure_cli_link`]) para instalações antigas.
//!
//! A lógica pura (detecção, comandos) é testada sem tocar o disco; a execução real do tarball é
//! testada em diretório temporário com `tar` e `rsync` reais (os testes pulam se faltarem).

mod commands;

use commands::*;

#[cfg(test)]
mod tests;

use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use updater::platform::{PackageFormat, PlatformKey};
use updater_net::private_dir::ensure_private_dir;
use updater_net::round::VerifiedUpdate;

use crate::constants::{
    ENV_PATH, LINUX_APP_DIR_NAME, LINUX_BIN_DIR_NAME, LINUX_CLI_EXE_NAME, LINUX_EXE_NAME,
    LINUX_EXTRACT_DIR_NAME, LINUX_MISSING_TOOL_HINT, LINUX_PKEXEC_BIN, UNIX_EXEC_BITS,
};
use crate::update_install::{InstallError, Installer};
use crate::updater_ui::{
    KEY_LINUX_NO_PKEXEC, KEY_LINUX_NOT_TARBALL, KEY_LINUX_SYSTEM_PREFIX, KEY_UNSUPPORTED_PLATFORM,
};

/// Por que a instalação no prefixo do usuário não aconteceu.
#[derive(Debug, PartialEq, Eq)]
pub enum LinuxInstallError {
    /// O executável em uso não está em `<prefixo>/db-modeling.app/bin/db-modeling`.
    NotTarballLayout(PathBuf),
    /// O prefixo derivado é de sistema (`/usr`, ...): só o gerenciador de pacotes mexe ali.
    SystemPrefix(PathBuf),
    /// `tar` ou `rsync` não foi encontrado no `PATH`.
    MissingTool(&'static str),
    /// O programa não pôde ser iniciado.
    Spawn(String),
    /// O programa terminou com erro (`stderr` aparado).
    CommandFailed {
        /// Programa que falhou.
        program: &'static str,
        /// Código de saída (`None` se foi morto por sinal).
        code: Option<i32>,
        /// Fim do `stderr`.
        stderr: String,
    },
    /// O tarball não tem `db-modeling.app/bin/db-modeling` (ou não é pasta/arquivo comum).
    InvalidArtifact(String),
    /// Erro de E/S ao preparar o diretório de extração.
    Io(String),
    /// O artefato verificado não é o da forma de instalação em uso (tarball, `.deb` ou `.rpm`).
    WrongPlatform,
    /// Instalação por pacote sem `pkexec` no `PATH`: só dá para baixar e instalar à mão.
    PkexecMissing,
    /// O caminho do pacote baixado não é absoluto (o `dnf` o trataria como nome de pacote).
    RelativePackagePath(PathBuf),
}

impl std::fmt::Display for LinuxInstallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotTarballLayout(path) => write!(
                f,
                "executável fora do layout do tarball ({LINUX_APP_DIR_NAME}/{LINUX_BIN_DIR_NAME}/{LINUX_EXE_NAME}): {}",
                path.display()
            ),
            Self::SystemPrefix(path) => write!(
                f,
                "instalação de sistema ({}): atualize pelo gerenciador de pacotes",
                path.display()
            ),
            Self::MissingTool(program) => {
                write!(f, "`{program}` não encontrado: {LINUX_MISSING_TOOL_HINT}")
            }
            Self::Spawn(error) => write!(f, "não foi possível iniciar o programa: {error}"),
            Self::CommandFailed {
                program,
                code,
                stderr,
            } => match code {
                Some(code) => write!(f, "`{program}` saiu com {code}: {stderr}"),
                None => write!(f, "`{program}` foi interrompido: {stderr}"),
            },
            Self::InvalidArtifact(reason) => write!(f, "tarball inválido: {reason}"),
            Self::Io(error) => write!(f, "diretório de extração: {error}"),
            Self::WrongPlatform => {
                f.write_str("o artefato verificado não é o da forma de instalação em uso")
            }
            Self::PkexecMissing => f.write_str(
                "`pkexec` não encontrado: baixe o pacote na página de Releases e instale manualmente",
            ),
            Self::RelativePackagePath(path) => {
                write!(f, "caminho do pacote não é absoluto: {}", path.display())
            }
        }
    }
}

/// Executa `spec` sem shell e devolve o `stdout` se saiu com sucesso (programa ausente, falha ou
/// saída que não é UTF-8 viram `None`).
fn query_stdout(spec: &CommandSpec) -> Option<String> {
    let output = Command::new(spec.program)
        .args(&spec.args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// `program` é um arquivo executável em algum diretório de `path` (formato do `PATH`)?
fn program_in_path(program: &str, path: &OsStr) -> bool {
    std::env::split_paths(path).any(|dir| {
        std::fs::metadata(dir.join(program))
            .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & UNIX_EXEC_BITS != 0)
    })
}

/// O `pkexec` está disponível neste ambiente?
fn pkexec_available() -> bool {
    std::env::var_os(ENV_PATH).is_some_and(|path| program_in_path(LINUX_PKEXEC_BIN, &path))
}

/// Confere que o tarball extraído trouxe `db-modeling.app/bin/db-modeling` (pasta e arquivo
/// comuns, sem nenhum symlink na árvore extraída) e devolve a pasta do app.
fn validate_extracted(extract: &Path) -> Result<PathBuf, LinuxInstallError> {
    reject_symlinks(extract)?;
    let app_dir = extract.join(LINUX_APP_DIR_NAME);
    let is_real = |path: &Path, want_dir: bool| {
        std::fs::symlink_metadata(path).is_ok_and(|meta| {
            !meta.file_type().is_symlink()
                && if want_dir {
                    meta.is_dir()
                } else {
                    meta.is_file()
                }
        })
    };
    if !is_real(&app_dir, true) {
        return Err(LinuxInstallError::InvalidArtifact(format!(
            "falta a pasta {LINUX_APP_DIR_NAME}"
        )));
    }
    let bin_dir = app_dir.join(LINUX_BIN_DIR_NAME);
    if !is_real(&bin_dir, true) {
        return Err(LinuxInstallError::InvalidArtifact(format!(
            "falta a pasta {LINUX_APP_DIR_NAME}/{LINUX_BIN_DIR_NAME}"
        )));
    }
    let exe = bin_dir.join(LINUX_EXE_NAME);
    if !is_real(&exe, false) {
        return Err(LinuxInstallError::InvalidArtifact(format!(
            "falta {LINUX_APP_DIR_NAME}/{LINUX_BIN_DIR_NAME}/{LINUX_EXE_NAME}"
        )));
    }
    Ok(app_dir)
}

/// Recusa qualquer symlink dentro da árvore extraída (o layout do tarball `db-modeling.app` só
/// contém diretórios e arquivos regulares).
fn reject_symlinks(dir: &Path) -> Result<(), LinuxInstallError> {
    let entries =
        std::fs::read_dir(dir).map_err(|error| LinuxInstallError::Io(error.to_string()))?;
    for entry in entries {
        let entry = entry.map_err(|error| LinuxInstallError::Io(error.to_string()))?;
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|error| LinuxInstallError::Io(error.to_string()))?;
        if meta.file_type().is_symlink() {
            return Err(LinuxInstallError::InvalidArtifact(format!(
                "link simbólico proibido no tarball: {}",
                path.display()
            )));
        }
        if meta.is_dir() {
            reject_symlinks(&path)?;
        }
    }
    Ok(())
}

/// Executa `spec` sem shell, sem stdin; falha se o programa faltar ou sair com erro.
fn run(spec: &CommandSpec) -> Result<(), LinuxInstallError> {
    let output = Command::new(spec.program)
        .args(&spec.args)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => LinuxInstallError::MissingTool(spec.program),
            _ => LinuxInstallError::Spawn(error.to_string()),
        })?;
    if output.status.success() {
        return Ok(());
    }
    Err(LinuxInstallError::CommandFailed {
        program: spec.program,
        code: output.status.code(),
        stderr: tail_of(&output.stderr),
    })
}

/// Apaga o diretório de extração ao sair (inclusive em falha).
struct ExtractGuard(PathBuf);

impl Drop for ExtractGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Extrai `tarball` em `<work_root>/linux-extract` (privado ao usuário), valida e sincroniza para
/// `prefix`. Não verifica o SHA-256 (o controlador já chamou `recheck`).
///
/// # Errors
/// [`LinuxInstallError`] em qualquer etapa; o prefixo só é tocado depois de o tarball validar.
pub fn install_artifact(
    tarball: &Path,
    work_root: &Path,
    prefix: &Path,
) -> Result<(), LinuxInstallError> {
    let extract = work_root.join(LINUX_EXTRACT_DIR_NAME);
    match std::fs::remove_dir_all(&extract) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(LinuxInstallError::Io(error.to_string())),
    }
    ensure_private_dir(&extract).map_err(|error| LinuxInstallError::Io(error.to_string()))?;
    let _cleanup = ExtractGuard(extract.clone());

    run(&tar_command(tarball, &extract))?;
    let app_dir = validate_extracted(&extract)?;
    run(&rsync_command(&app_dir, prefix))?;
    ensure_cli_link(prefix);
    Ok(())
}

/// Garante `<prefixo>/bin/dbml -> <prefixo>/db-modeling.app/bin/dbml` depois da troca do app, para
/// a CLI entrar no `PATH` também em instalações antigas (que não tinham o link). Idempotente e de
/// melhor esforço: só cria se o `dbml` veio no tarball e se o destino está livre (um arquivo ou
/// link do usuário nunca é sobrescrito); uma falha aqui não desfaz a atualização do app.
fn ensure_cli_link(prefix: &Path) {
    let target = prefix
        .join(LINUX_APP_DIR_NAME)
        .join(LINUX_BIN_DIR_NAME)
        .join(LINUX_CLI_EXE_NAME);
    if !target.is_file() {
        return;
    }
    let bin_dir = prefix.join(LINUX_BIN_DIR_NAME);
    let link = bin_dir.join(LINUX_CLI_EXE_NAME);
    match std::fs::symlink_metadata(&link) {
        Ok(_) => return, // já existe (nosso ou do usuário): não mexe
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            tracing::warn!(%error, "não foi possível inspecionar o link da CLI dbml");
            return;
        }
    }
    let created =
        std::fs::create_dir_all(&bin_dir).and_then(|()| std::os::unix::fs::symlink(&target, &link));
    if let Err(error) = created {
        tracing::warn!(%error, link = %link.display(), "não foi possível criar o link da CLI dbml");
    }
}

/// Instala o pacote verificado por cima do instalado, com `pkexec` (o polkit pede a senha).
/// Não verifica o SHA-256 (o controlador já chamou `recheck`).
///
/// # Errors
/// [`LinuxInstallError::RelativePackagePath`] se o caminho não é absoluto;
/// [`LinuxInstallError::PkexecMissing`] sem `pkexec` no `PATH`; falhas de [`run`].
pub fn install_package(format: PackageFormat, package: &Path) -> Result<(), LinuxInstallError> {
    if !package.is_absolute() {
        return Err(LinuxInstallError::RelativePackagePath(
            package.to_path_buf(),
        ));
    }
    run(&package_install_command(format, package)).map_err(|error| match error {
        LinuxInstallError::MissingTool(LINUX_PKEXEC_BIN) => LinuxInstallError::PkexecMissing,
        other => other,
    })
}

/// Instalador Linux: tarball (`tar` + `rsync`) ou pacote (`pkexec`), conforme a instalação em uso.
/// A detecção roda uma vez (consulta `dpkg`/`rpm`) e fica guardada.
#[derive(Debug, Default)]
pub struct LinuxInstaller {
    kind: OnceLock<Result<InstallKind, LinuxInstallError>>,
}

impl LinuxInstaller {
    fn kind(&self) -> &Result<InstallKind, LinuxInstallError> {
        self.kind.get_or_init(|| {
            let exe = std::env::current_exe()
                .map_err(|error| LinuxInstallError::Io(error.to_string()))?;
            detect_install_kind(&exe, &query_stdout)
        })
    }
}

/// Chave `i18n` do motivo de não atualizar, para o erro de [`detect_install_kind`]: diz se é o
/// layout (build de desenvolvimento), um prefixo de sistema ou a falta do `pkexec`.
#[must_use]
pub fn unsupported_note_for(error: &LinuxInstallError) -> &'static str {
    match error {
        LinuxInstallError::NotTarballLayout(_) => KEY_LINUX_NOT_TARBALL,
        LinuxInstallError::SystemPrefix(_) => KEY_LINUX_SYSTEM_PREFIX,
        LinuxInstallError::PkexecMissing => KEY_LINUX_NO_PKEXEC,
        _ => KEY_UNSUPPORTED_PLATFORM,
    }
}

impl Installer for LinuxInstaller {
    fn is_supported(&self) -> bool {
        match self.kind() {
            Ok(InstallKind::Tarball(_)) => true,
            Ok(InstallKind::Package(_)) => pkexec_available(),
            Err(_) => false,
        }
    }

    fn unsupported_note(&self) -> &'static str {
        match self.kind() {
            Err(error) => unsupported_note_for(error),
            Ok(InstallKind::Package(_)) if !pkexec_available() => KEY_LINUX_NO_PKEXEC,
            Ok(_) => KEY_UNSUPPORTED_PLATFORM,
        }
    }

    fn platform(&self) -> Option<PlatformKey> {
        match self.kind() {
            Ok(kind) => Some(kind.platform_key()),
            Err(_) => PlatformKey::current(),
        }
    }

    fn install(&self, update: &VerifiedUpdate) -> Result<(), InstallError> {
        let failed = |error: LinuxInstallError| InstallError::Failed(error.to_string());
        let kind = self
            .kind()
            .as_ref()
            .map_err(|error| InstallError::Failed(error.to_string()))?;
        if update.platform() != kind.platform_key() {
            return Err(failed(LinuxInstallError::WrongPlatform));
        }
        match kind {
            InstallKind::Tarball(prefix) => {
                install_artifact(update.path(), update.updates_dir(), prefix)
            }
            InstallKind::Package(format) => install_package(*format, update.path()),
        }
        .map_err(failed)
    }
}
