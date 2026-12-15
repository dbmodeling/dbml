//! Instalador do macOS (ticket 06): `hdiutil` + `rsync` sobre o bundle em execução.
//!
//! Fluxo (copiado do Zed, com a verificação de assinatura que o Zed não tem):
//!
//! 1. `hdiutil attach -nobrowse -readonly -plist -mountroot <tmp privado> <dmg>`;
//! 2. se o manifesto traz `team_id` (build assinado): `codesign --verify --deep --strict` no `.app`
//!    montado e comparação do Team ID (`codesign -d --verbose=4`) **antes de qualquer cópia**. O
//!    download por `ureq` não recebe quarentena, então o Gatekeeper não confere nada: esta é a
//!    única checagem de assinatura. Sem `team_id` (build sem assinatura) a verificação é pulada;
//! 3. `rsync -av --delete --exclude "Icon?" <montado>/ <bundle>/`;
//! 4. `hdiutil detach -force` **sempre** (sucesso, erro ou pânico), por guarda RAII ([`MountGuard`]).
//!
//! Nenhum caminho passa por shell: cada caminho (inclusive com espaço, como `DB Modeling.app`) é
//! um único argumento de `Command`. Bundle em App Translocation ou sem escrita **não chega aqui**:
//! `updater::policy::disabled_reason` já desativa a atualização e a UI só mostra a explicação;
//! [`ensure_updatable`] repete essa decisão (a mesma função, sem duplicar a regra) por defesa.
//!
//! # Risco conhecido
//! O `rsync` roda **sobre o app em execução**. Se for interrompido (queda de energia, `kill`, disco
//! cheio), o bundle pode ficar inconsistente (binário novo com recursos antigos, ou arquivos
//! faltando) e o app pode não abrir; a assinatura do bundle também pode ficar inválida. Não há
//! rollback: a recuperação é reinstalar pelo `.dmg`/`.pkg`. Depois de copiar, em build assinado, o
//! bundle instalado é verificado de novo com `codesign --verify`.
//!
//! A lógica (linhas de comando, plist, Team ID, fluxo e desmontagem) é independente de plataforma e
//! testada no Linux com um [`Host`] falso; só a execução de processos ([`SystemHost`],
//! [`MacosInstaller`]) existe sob `cfg(target_os = "macos")`. **NÃO VERIFICADO no macOS.**

mod parse;

use parse::*;

#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use updater::policy::DisabledReason;

use crate::constants::macos_update::{
    BUNDLE_NAME, CODESIGN_BIN, HDIUTIL_BIN, RSYNC_BIN, TEAM_ID_NOT_SET, VOLUME_NAME,
};

/// Por que a instalação no macOS falhou (só para o log; a UI mostra "Falha ao atualizar").
#[derive(Debug)]
pub enum MacosInstallError {
    /// App Translocation, sem escrita ou fora de um bundle: só a explicação (nada é montado).
    NotUpdatable(DisabledReason),
    /// O bundle de destino não existe mais ou não é um diretório (nada é montado).
    MissingBundle(PathBuf),
    /// Não foi possível criar a pasta privada de montagem.
    MountRoot(io::Error),
    /// Não foi possível executar um programa (`hdiutil`, `codesign` ou `rsync`).
    Spawn {
        program: &'static str,
        source: io::Error,
    },
    /// `hdiutil attach` falhou.
    Attach(String),
    /// A saída de `hdiutil attach -plist` não trouxe o ponto de montagem (ou aponta para fora de `mount_root`).
    NoMountPoint,
    /// O `.dmg` não contém `DB Modeling.app`.
    MissingApp(PathBuf),
    /// `codesign --verify --deep --strict` reprovou o `.app` (montado ou, depois da cópia, instalado).
    SignatureInvalid(String),
    /// O Team ID do `.app` não é o do manifesto (inclui `.app` sem Team ID): nada foi copiado.
    TeamMismatch {
        expected: String,
        found: Option<String>,
    },
    /// `rsync` foi bloqueado por permissão (ex.: TCC "App Management" ou dono diferente).
    PermissionDenied(String),
    /// `rsync` saiu com erro: o bundle pode estar inconsistente (ver "Risco conhecido").
    Rsync(String),
}

impl std::fmt::Display for MacosInstallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotUpdatable(reason) => write!(f, "bundle não atualizável: {reason:?}"),
            Self::MissingBundle(path) => {
                write!(f, "bundle de destino não existe: {}", path.display())
            }
            Self::MountRoot(error) => write!(f, "pasta de montagem: {error}"),
            Self::Spawn { program, source } => write!(f, "executar {program}: {source}"),
            Self::Attach(detail) => write!(f, "hdiutil attach: {detail}"),
            Self::NoMountPoint => f.write_str("hdiutil attach não informou o ponto de montagem"),
            Self::MissingApp(path) => write!(f, "{} não existe no volume", path.display()),
            Self::SignatureInvalid(detail) => write!(f, "codesign --verify: {detail}"),
            Self::TeamMismatch { expected, found } => write!(
                f,
                "Team ID do app ({}) diverge do manifesto ({expected}); nada foi copiado",
                found.as_deref().unwrap_or(TEAM_ID_NOT_SET)
            ),
            Self::PermissionDenied(detail) => write!(
                f,
                "permissão negada ao atualizar o bundle (atualize baixando o instalador): {detail}"
            ),
            Self::Rsync(detail) => write!(
                f,
                "rsync falhou, o bundle pode estar inconsistente (reinstale pelo .dmg): {detail}"
            ),
        }
    }
}

/// Converte [`MacosInstallError`] em [`crate::update_install::InstallError`]: bloqueios de
/// política ou de permissão viram `InstallError::Disabled` (aviso com link para baixar o
/// instalador em vez de tentar novamente em loop).
#[must_use]
pub fn map_install_error(error: MacosInstallError) -> crate::update_install::InstallError {
    match error {
        MacosInstallError::NotUpdatable(reason) => {
            crate::update_install::InstallError::Disabled(reason)
        }
        MacosInstallError::PermissionDenied(_) => {
            crate::update_install::InstallError::Disabled(DisabledReason::NotWritable)
        }
        other => crate::update_install::InstallError::Failed(other.to_string()),
    }
}

/// Resultado de um processo (já decodificado).
#[derive(Debug, Clone, Default)]
pub struct CmdOutput {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Tudo que o fluxo pede ao sistema: processos e diretórios. Fake nos testes.
pub trait Host {
    /// Executa `program` com `args` (sem shell). `Err` só se o processo não pôde iniciar.
    fn run(&self, program: &str, args: &[OsString]) -> io::Result<CmdOutput>;
    /// `path` é um diretório existente?
    fn is_dir(&self, path: &Path) -> bool;
    /// Cria `path` (modo `0700`) se ainda não existir.
    fn create_private_dir(&self, path: &Path) -> io::Result<()>;
    /// Remove `path` se estiver vazio (best effort; um volume ainda montado não esvazia).
    fn remove_dir(&self, path: &Path);
}

/// A mesma decisão de `updater::policy::disabled_reason` (App Translocation, sem escrita, fora de
/// bundle, explicação do empacotador): qualquer razão impede a instalação.
///
/// # Errors
/// [`MacosInstallError::NotUpdatable`] com a razão.
pub fn ensure_updatable(reason: Option<DisabledReason>) -> Result<(), MacosInstallError> {
    reason.map_or(Ok(()), |reason| {
        Err(MacosInstallError::NotUpdatable(reason))
    })
}

fn describe(output: &CmdOutput) -> String {
    let detail = short(&output.stderr);
    match output.code {
        Some(code) if detail.is_empty() => format!("saiu com {code}"),
        Some(code) => format!("saiu com {code}: {detail}"),
        None => format!("encerrado por sinal: {detail}"),
    }
}

// ---------------------------------------------------------------------------------------------
// Montagem com desmontagem garantida
// ---------------------------------------------------------------------------------------------

/// Volume montado. O `detach -force` roda em [`MountGuard::detach`] ou, no mais tardar, no `Drop`
/// (erro, `?` ou pânico): o volume nunca fica montado de propósito.
struct MountGuard<'a> {
    host: &'a dyn Host,
    target: OsString,
    detached: bool,
}

impl<'a> MountGuard<'a> {
    fn new(host: &'a dyn Host, target: OsString) -> Self {
        Self {
            host,
            target,
            detached: false,
        }
    }

    /// Desmonta (uma vez só; chamadas seguintes e o `Drop` não repetem).
    fn detach(&mut self) {
        if std::mem::replace(&mut self.detached, true) {
            return;
        }
        match self.host.run(HDIUTIL_BIN, &detach_args(&self.target)) {
            Ok(output) if output.success => {}
            Ok(output) => tracing::warn!("hdiutil detach: {}", describe(&output)),
            Err(error) => tracing::warn!("hdiutil detach: {error}"),
        }
    }
}

impl Drop for MountGuard<'_> {
    fn drop(&mut self) {
        self.detach();
    }
}

/// O que instalar e onde.
#[derive(Debug, Clone, Copy)]
pub struct InstallPlan<'a> {
    /// `.dmg` baixado e já conferido.
    pub dmg: &'a Path,
    /// Bundle em execução (`/Applications/DB Modeling.app`).
    pub bundle: &'a Path,
    /// `team_id` do manifesto; `None` = build sem assinatura (sem verificação).
    pub team_id: Option<&'a str>,
    /// Pasta privada onde o `hdiutil` monta o volume.
    pub mount_root: &'a Path,
}

fn run_program(
    host: &dyn Host,
    program: &'static str,
    args: &[OsString],
) -> Result<CmdOutput, MacosInstallError> {
    host.run(program, args)
        .map_err(|source| MacosInstallError::Spawn { program, source })
}

/// `codesign --verify --deep --strict` em `app`.
fn verify_signature(host: &dyn Host, app: &Path) -> Result<(), MacosInstallError> {
    let output = run_program(host, CODESIGN_BIN, &verify_args(app))?;
    if output.success {
        Ok(())
    } else {
        Err(MacosInstallError::SignatureInvalid(describe(&output)))
    }
}

/// Verifica assinatura e Team ID do `.app` montado. Sem `team_id` no plano, não faz nada.
fn verify_mounted_app(
    host: &dyn Host,
    app: &Path,
    team_id: Option<&str>,
) -> Result<(), MacosInstallError> {
    let Some(expected) = team_id else {
        return Ok(());
    };
    verify_signature(host, app)?;
    let output = run_program(host, CODESIGN_BIN, &identity_args(app))?;
    if !output.success {
        return Err(MacosInstallError::SignatureInvalid(describe(&output)));
    }
    // `codesign -d` escreve a identidade em stderr; junta os dois para não depender disso
    let found = parse_team_identifier(&format!("{}\n{}", output.stderr, output.stdout));
    match check_team(Some(expected), found.as_deref()) {
        TeamCheck::Skip | TeamCheck::Match => Ok(()),
        TeamCheck::Mismatch { found } => Err(MacosInstallError::TeamMismatch {
            expected: expected.to_owned(),
            found,
        }),
    }
}

/// Com o volume montado: verifica, copia e confere o resultado.
fn install_from_volume(
    host: &dyn Host,
    plan: &InstallPlan<'_>,
    attached: &Attached,
) -> Result<(), MacosInstallError> {
    let mount_point = attached
        .mount_point
        .as_deref()
        .filter(|path| path.starts_with(plan.mount_root))
        .ok_or(MacosInstallError::NoMountPoint)?;
    let mounted_app = mount_point.join(BUNDLE_NAME);
    if !host.is_dir(&mounted_app) {
        return Err(MacosInstallError::MissingApp(mounted_app));
    }
    // antes de qualquer cópia: assinatura e Team ID do que está montado
    verify_mounted_app(host, &mounted_app, plan.team_id)?;

    let output = run_program(host, RSYNC_BIN, &rsync_args(&mounted_app, plan.bundle))?;
    if !output.success {
        if is_permission_denied(&output.stderr) {
            return Err(MacosInstallError::PermissionDenied(describe(&output)));
        }
        return Err(MacosInstallError::Rsync(describe(&output)));
    }
    if plan.team_id.is_some() {
        // a cópia não pode ter quebrado o selo do bundle instalado
        verify_signature(host, plan.bundle)?;
    }
    Ok(())
}

/// Instala `plan.dmg` sobre `plan.bundle`. O volume é desmontado em **todos** os caminhos.
///
/// # Errors
/// [`MacosInstallError`]; depois de [`MacosInstallError::Rsync`] o bundle pode estar inconsistente.
pub fn run_install(host: &dyn Host, plan: &InstallPlan<'_>) -> Result<(), MacosInstallError> {
    if !host.is_dir(plan.bundle) {
        return Err(MacosInstallError::MissingBundle(plan.bundle.to_path_buf()));
    }
    host.create_private_dir(plan.mount_root)
        .map_err(MacosInstallError::MountRoot)?;
    let result = attach_and_install(host, plan);
    host.remove_dir(plan.mount_root);
    result
}

fn attach_and_install(host: &dyn Host, plan: &InstallPlan<'_>) -> Result<(), MacosInstallError> {
    let output = run_program(host, HDIUTIL_BIN, &attach_args(plan.dmg, plan.mount_root))?;
    if !output.success {
        // pode ter montado algo antes de falhar: tenta desmontar o ponto padrão do volume
        let _guard = MountGuard::new(host, plan.mount_root.join(VOLUME_NAME).into_os_string());
        return Err(MacosInstallError::Attach(describe(&output)));
    }
    let attached = parse_attach_plist(&output.stdout);
    let target = attached
        .detach_target()
        .unwrap_or_else(|| plan.mount_root.join(VOLUME_NAME).into_os_string());
    let mut guard = MountGuard::new(host, target);
    let result = install_from_volume(host, plan, &attached);
    guard.detach();
    result
}

// ---------------------------------------------------------------------------------------------
// Execução real (só no macOS)
// ---------------------------------------------------------------------------------------------

/// Processos e diretórios reais. **NÃO VERIFICADO no macOS.**
#[cfg(target_os = "macos")]
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemHost;

#[cfg(target_os = "macos")]
impl Host for SystemHost {
    fn run(&self, program: &str, args: &[OsString]) -> io::Result<CmdOutput> {
        let output = std::process::Command::new(program).args(args).output()?;
        Ok(CmdOutput {
            success: output.status.success(),
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn create_private_dir(&self, path: &Path) -> io::Result<()> {
        updater_net::private_dir::ensure_private_dir(path)
    }

    fn remove_dir(&self, path: &Path) {
        let _ = std::fs::remove_dir(path);
    }
}

/// Instalador do macOS Apple Silicon (ticket 06). **NÃO VERIFICADO no macOS.**
#[cfg(target_os = "macos")]
#[derive(Debug, Default, Clone, Copy)]
pub struct MacosInstaller;

#[cfg(target_os = "macos")]
impl crate::update_install::Installer for MacosInstaller {
    fn is_supported(&self) -> bool {
        // Intel segue com download manual (fora do escopo).
        cfg!(target_arch = "aarch64")
    }

    fn install(
        &self,
        update: &updater_net::round::VerifiedUpdate,
    ) -> Result<(), crate::update_install::InstallError> {
        install_update(update).map_err(map_install_error)
    }
}

#[cfg(target_os = "macos")]
fn install_update(update: &updater_net::round::VerifiedUpdate) -> Result<(), MacosInstallError> {
    ensure_updatable(updater::policy::disabled_reason(
        &updater::policy::SystemEnv,
    ))?;
    let bundle = std::env::current_exe()
        .ok()
        .and_then(|exe| updater::policy::macos_bundle_from_exe(&exe))
        .ok_or(MacosInstallError::NotUpdatable(
            DisabledReason::UnknownAppLocation,
        ))?;
    let mount_root = mount_root_in(update.updates_dir(), std::process::id());
    run_install(
        &SystemHost,
        &InstallPlan {
            dmg: update.path(),
            bundle: &bundle,
            team_id: update.team_id(),
            mount_root: &mount_root,
        },
    )
}
