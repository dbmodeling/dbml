//! Lógica pura do instalador Linux: montagem de comandos sem shell, parsing da saída de
//! `dpkg`/`rpm` e detecção de como o app foi instalado. Não executa nada.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use updater::platform::{PackageFormat, PlatformKey};

use super::LinuxInstallError;
use crate::constants::{
    LINUX_APP_DIR_NAME, LINUX_BIN_DIR_NAME, LINUX_DNF_ASSUME_YES_FLAG, LINUX_DNF_BIN,
    LINUX_DNF_INSTALL_ARG, LINUX_DPKG_ARCH_SEPARATOR, LINUX_DPKG_BIN, LINUX_DPKG_INSTALL_FLAG,
    LINUX_DPKG_OWNER_FLAG, LINUX_DPKG_OWNER_SEPARATOR, LINUX_DPKG_OWNERS_SEPARATOR, LINUX_EXE_NAME,
    LINUX_PACKAGE_NAME, LINUX_PKEXEC_BIN, LINUX_RPM_BIN, LINUX_RPM_NAME_FORMAT,
    LINUX_RPM_OWNER_FLAG, LINUX_RPM_QUERYFORMAT_FLAG, LINUX_RSYNC_ARCHIVE_FLAGS, LINUX_RSYNC_BIN,
    LINUX_RSYNC_DELETE_FLAG, LINUX_RSYNC_NO_LINKS_FLAG, LINUX_STDERR_MAX_CHARS,
    LINUX_SYSTEM_PREFIXES, LINUX_TAR_BIN, LINUX_TAR_DEST_FLAG, LINUX_TAR_EXTRACT_FLAGS,
    LINUX_TAR_NO_SAME_OWNER_FLAG,
};
use crate::relaunch::clean_exe_path;

/// Comando externo montado sem shell (argumentos nunca passam por interpretação).
#[derive(Debug, PartialEq, Eq)]
pub struct CommandSpec {
    /// Programa (resolvido pelo `PATH`).
    pub program: &'static str,
    /// Argumentos, um por item.
    pub args: Vec<OsString>,
}

/// `tar -xzf <tarball> -C <destino> --no-same-owner`.
#[must_use]
pub fn tar_command(tarball: &Path, dest: &Path) -> CommandSpec {
    CommandSpec {
        program: LINUX_TAR_BIN,
        args: vec![
            LINUX_TAR_EXTRACT_FLAGS.into(),
            tarball.into(),
            LINUX_TAR_DEST_FLAG.into(),
            dest.into(),
            LINUX_TAR_NO_SAME_OWNER_FLAG.into(),
        ],
    }
}

/// `rsync -av --no-links --delete <pasta-do-app> <prefixo>/` (sem barra final na origem: copia a
/// pasta `db-modeling.app` inteira para dentro do prefixo; a barra final no destino evita que um
/// prefixo inexistente seja criado com o nome errado).
#[must_use]
pub fn rsync_command(app_dir: &Path, prefix: &Path) -> CommandSpec {
    let mut dest = prefix.as_os_str().to_owned();
    dest.push("/");
    CommandSpec {
        program: LINUX_RSYNC_BIN,
        args: vec![
            LINUX_RSYNC_ARCHIVE_FLAGS.into(),
            LINUX_RSYNC_NO_LINKS_FLAG.into(),
            LINUX_RSYNC_DELETE_FLAG.into(),
            app_dir.into(),
            dest,
        ],
    }
}

/// Consulta de dono do executável no `.deb`: `dpkg -S <exe>`.
#[must_use]
pub fn dpkg_query_command(exe: &Path) -> CommandSpec {
    CommandSpec {
        program: LINUX_DPKG_BIN,
        args: vec![LINUX_DPKG_OWNER_FLAG.into(), exe.into()],
    }
}

/// Consulta de dono do executável no `.rpm`: `rpm -qf --queryformat %{NAME} <exe>`.
#[must_use]
pub fn rpm_query_command(exe: &Path) -> CommandSpec {
    CommandSpec {
        program: LINUX_RPM_BIN,
        args: vec![
            LINUX_RPM_OWNER_FLAG.into(),
            LINUX_RPM_QUERYFORMAT_FLAG.into(),
            LINUX_RPM_NAME_FORMAT.into(),
            exe.into(),
        ],
    }
}

/// Instalação do pacote baixado com privilégio: `pkexec dpkg -i <deb>` ou
/// `pkexec dnf install -y <rpm>`. O arquivo vai como um único argumento (sem shell).
#[must_use]
pub fn package_install_command(format: PackageFormat, package: &Path) -> CommandSpec {
    let args = match format {
        PackageFormat::Deb => vec![
            LINUX_DPKG_BIN.into(),
            LINUX_DPKG_INSTALL_FLAG.into(),
            package.into(),
        ],
        PackageFormat::Rpm => vec![
            LINUX_DNF_BIN.into(),
            LINUX_DNF_INSTALL_ARG.into(),
            LINUX_DNF_ASSUME_YES_FLAG.into(),
            package.into(),
        ],
    };
    CommandSpec {
        program: LINUX_PKEXEC_BIN,
        args,
    }
}

/// A saída do `dpkg -S` (`pacote[:arq][, outro]: caminho`) lista o pacote do app como dono?
#[must_use]
pub fn dpkg_owner_is_app(stdout: &str) -> bool {
    stdout
        .lines()
        .filter_map(|line| line.split_once(LINUX_DPKG_OWNER_SEPARATOR))
        .flat_map(|(owners, _path)| owners.split(LINUX_DPKG_OWNERS_SEPARATOR))
        .filter_map(|owner| owner.split(LINUX_DPKG_ARCH_SEPARATOR).next())
        .any(|name| name == LINUX_PACKAGE_NAME)
}

/// A saída do `rpm -qf --queryformat %{NAME}` é o nome do pacote do app?
#[must_use]
pub fn rpm_owner_is_app(stdout: &str) -> bool {
    stdout.lines().any(|name| name.trim() == LINUX_PACKAGE_NAME)
}

/// Como o app em execução foi instalado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallKind {
    /// Layout do tarball / `install.sh`, com o prefixo do usuário.
    Tarball(PathBuf),
    /// Pacote do sistema (`.deb` ou `.rpm`).
    Package(PackageFormat),
}

impl InstallKind {
    /// Chave do artefato correspondente no manifesto.
    #[must_use]
    pub fn platform_key(&self) -> PlatformKey {
        match self {
            Self::Tarball(_) => PlatformKey::LinuxX86_64,
            Self::Package(format) => PlatformKey::LinuxX86_64.for_package(*format),
        }
    }
}

/// Descobre como o executável `exe` foi instalado. `query` roda um comando de consulta e devolve
/// o `stdout` se ele terminou com sucesso (injetável: os testes não executam nada).
///
/// # Errors
/// [`LinuxInstallError::SystemPrefix`] para o layout do tarball em prefixo de sistema;
/// [`LinuxInstallError::NotTarballLayout`] se não é tarball nem pertence a um pacote do app.
pub fn detect_install_kind(
    exe: &Path,
    query: &dyn Fn(&CommandSpec) -> Option<String>,
) -> Result<InstallKind, LinuxInstallError> {
    let clean = match resolve_prefix(exe) {
        Ok(prefix) => return Ok(InstallKind::Tarball(prefix)),
        Err(LinuxInstallError::NotTarballLayout(clean)) => clean,
        Err(other) => return Err(other),
    };
    if query(&dpkg_query_command(&clean)).is_some_and(|out| dpkg_owner_is_app(&out)) {
        return Ok(InstallKind::Package(PackageFormat::Deb));
    }
    if query(&rpm_query_command(&clean)).is_some_and(|out| rpm_owner_is_app(&out)) {
        return Ok(InstallKind::Package(PackageFormat::Rpm));
    }
    Err(LinuxInstallError::NotTarballLayout(clean))
}

/// Prefixo de instalação (a pasta que contém `db-modeling.app`) a partir do executável em uso.
///
/// # Errors
/// [`LinuxInstallError::NotTarballLayout`] se o executável não está no layout do tarball;
/// [`LinuxInstallError::SystemPrefix`] se o prefixo é de sistema.
pub fn resolve_prefix(exe: &Path) -> Result<PathBuf, LinuxInstallError> {
    let exe = clean_exe_path(exe);
    let bin_dir = exe.parent();
    let app_dir = bin_dir.and_then(Path::parent);
    let matches_layout = exe.is_absolute()
        && exe.file_name().is_some_and(|name| name == LINUX_EXE_NAME)
        && bin_dir
            .and_then(Path::file_name)
            .is_some_and(|name| name == LINUX_BIN_DIR_NAME)
        && app_dir
            .and_then(Path::file_name)
            .is_some_and(|name| name == LINUX_APP_DIR_NAME);
    let Some(prefix) = app_dir.and_then(Path::parent).filter(|_| matches_layout) else {
        return Err(LinuxInstallError::NotTarballLayout(exe));
    };
    if LINUX_SYSTEM_PREFIXES
        .iter()
        .any(|system| prefix.starts_with(system))
    {
        return Err(LinuxInstallError::SystemPrefix(prefix.to_path_buf()));
    }
    Ok(prefix.to_path_buf())
}

/// Fim do `stderr`, limitado, sem quebras de linha extras.
pub(super) fn tail_of(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let text = text.trim();
    let count = text.chars().count();
    let skip = count.saturating_sub(LINUX_STDERR_MAX_CHARS);
    text.chars().skip(skip).collect()
}
