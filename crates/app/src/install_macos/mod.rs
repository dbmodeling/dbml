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
//! # Instalação pelo `.pkg` (tipo `Package`)
//!
//! `updater::policy::install_kind` (**fonte única**, sem detectar de novo aqui) separa o bundle do
//! usuário (`Bundle`, fluxo acima) da instalação do `.pkg` em `/Applications` (`Package`, dono
//! `root`). No `Package` o app não toca no bundle: roda `/usr/bin/osascript` com uma fonte
//! `AppleScript` fixa que executa, com a senha do administrador, um script shell fixo (cópia privada
//! do `.pkg`, conferência do SHA-256 e do Team ID, `installer -pkg`). Nenhum dado do app é
//! executado como comando: caminho, SHA-256, Team ID e prompt chegam em `argv`. A saída é um
//! número (protocolo em [`parse_elevated_exit`]) e, com `0`, o app **confere** a versão instalada
//! (`Info.plist`, recibo do pacote e, em build assinado, `codesign`) antes de oferecer "Reiniciar".
//! Só roda por clique do usuário (ver `Installer::requires_confirmation`).
//!
//! A lógica (linhas de comando, plist, Team ID, fluxo, protocolo e desmontagem) é independente de
//! plataforma e testada com um [`Host`] falso; só a execução de processos ([`SystemHost`]) e a
//! detecção do bundle em execução existem sob `cfg(target_os = "macos")`.

mod abort;
mod parse;

use parse::*;

pub use abort::AbortHandle;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_pkg;

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(target_os = "macos")]
use updater::constants::MACOS_PKG_BUNDLE_PATH;
use updater::constants::{MACOS_PKG_ID, PKGUTIL_BIN};
use updater::platform::PlatformKey;
use updater::policy::{DisabledReason, MacosInstallKind};

use crate::constants::macos_update::{
    BUNDLE_NAME, CODESIGN_BIN, HDIUTIL_BIN, INFO_PLIST_RELATIVE, OPEN_BIN, OSASCRIPT_BIN,
    PLUTIL_BIN, RSYNC_BIN, TEAM_ID_NOT_SET, VOLUME_NAME,
};
use crate::update_install::InstallError;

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
    /// O usuário cancelou o diálogo de senha (ou o app está fechando): nada foi instalado.
    Cancelled,
    /// A instalação elevada falhou (ver [`ElevatedExit`]; nunca é `Installed` nem `Cancelled`).
    Elevated(ElevatedExit),
    /// O instalador terminou com sucesso, mas o app (ou o recibo) não está na versão do manifesto.
    VersionNotUpdated {
        /// O que foi conferido (`Info.plist` ou recibo do pacote).
        what: &'static str,
        expected: String,
        found: Option<String>,
    },
    /// O artefato verificado não é o do tipo de instalação em uso (`.dmg` x `.pkg`).
    WrongPlatform,
    /// `open -a Installer` saiu com erro (fallback do `.pkg`).
    OpenInstaller(String),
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
            Self::Cancelled => f.write_str("instalação cancelada (diálogo de senha)"),
            Self::Elevated(exit) => write!(f, "instalação elevada falhou: {}", describe_exit(exit)),
            Self::VersionNotUpdated {
                what,
                expected,
                found,
            } => write!(
                f,
                "o instalador terminou, mas a versão não mudou ({what}: esperado {expected}, achado {})",
                found.as_deref().unwrap_or(TEAM_ID_NOT_SET)
            ),
            Self::WrongPlatform => {
                f.write_str("o artefato verificado não é o do tipo de instalação em uso")
            }
            Self::OpenInstaller(detail) => write!(f, "abrir o pacote no Installer: {detail}"),
        }
    }
}

/// Converte [`MacosInstallError`] em [`InstallError`]: bloqueios de política ou de permissão viram
/// `Disabled` (aviso com link para baixar o instalador em vez de tentar de novo em loop);
/// cancelamento e falhas do `.pkg` têm variantes próprias, que a UI trata de forma diferente.
#[must_use]
pub fn map_install_error(error: MacosInstallError) -> InstallError {
    match error {
        MacosInstallError::NotUpdatable(reason) => InstallError::Disabled(reason),
        MacosInstallError::PermissionDenied(_) => {
            InstallError::Disabled(DisabledReason::NotWritable)
        }
        MacosInstallError::Cancelled => InstallError::Cancelled,
        // integridade (SHA-256 ou Team ID divergente): nada foi instalado, e abrir o pacote no
        // Installer seria contornar a conferência, então não há fallback
        MacosInstallError::Elevated(
            ElevatedExit::ChecksumMismatch | ElevatedExit::TeamMismatch,
        ) => InstallError::Refused(error.to_string()),
        // o `installer` rodou e falhou: pode ter tocado no disco (fallback, mas com `fail()`)
        MacosInstallError::Elevated(ElevatedExit::InstallerFailed) => {
            InstallError::InstallerFailed(error.to_string())
        }
        // autorização negada, MDM, `-600xx` ou script que nem chegou ao `installer`: nada tocado
        MacosInstallError::Elevated(_) => InstallError::ElevationFailed(error.to_string()),
        MacosInstallError::Spawn { program, .. } if program == OSASCRIPT_BIN => {
            InstallError::ElevationFailed(error.to_string())
        }
        MacosInstallError::VersionNotUpdated { .. } => {
            InstallError::VersionUnchanged(error.to_string())
        }
        other => InstallError::Failed(other.to_string()),
    }
}

fn describe_exit(exit: &ElevatedExit) -> String {
    match exit {
        ElevatedExit::Installed => "concluída".to_owned(),
        ElevatedExit::Cancelled => "cancelada".to_owned(),
        ElevatedExit::ChecksumMismatch => {
            "SHA-256 do pacote diverge do manifesto; nada foi instalado".to_owned()
        }
        ElevatedExit::TeamMismatch => {
            "Team ID do pacote diverge do manifesto; nada foi instalado".to_owned()
        }
        ElevatedExit::InstallerFailed => "o `installer` do sistema falhou".to_owned(),
        ElevatedExit::Other(detail) => format!("código/saída inesperada: {detail}"),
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
    /// Como [`Host::run`], mas o filho fica registrado em `abort` enquanto roda, para o app poder
    /// encerrá-lo se fechar (diálogo de senha aberto). `Err(Interrupted)` se foi encerrado. O
    /// padrão não registra nada (hosts falsos).
    fn run_abortable(
        &self,
        program: &str,
        args: &[OsString],
        abort: &AbortHandle,
    ) -> io::Result<CmdOutput> {
        let _ = abort;
        self.run(program, args)
    }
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
// Instalação elevada do `.pkg` (tipo `Package`)
// ---------------------------------------------------------------------------------------------

/// Chave do artefato no manifesto para cada tipo de instalação.
#[must_use]
pub fn platform_for(kind: MacosInstallKind) -> PlatformKey {
    match kind {
        MacosInstallKind::Bundle => PlatformKey::MacosAarch64,
        MacosInstallKind::Package => PlatformKey::MacosAarch64Pkg,
    }
}

/// Recusa aplicar o artefato de um tipo na instalação do outro (`.dmg` sobre o bundle do root, ou
/// `.pkg` sobre o bundle do usuário).
///
/// # Errors
/// [`MacosInstallError::WrongPlatform`].
pub fn check_platform(
    kind: MacosInstallKind,
    artifact: PlatformKey,
) -> Result<(), MacosInstallError> {
    if artifact == platform_for(kind) {
        Ok(())
    } else {
        Err(MacosInstallError::WrongPlatform)
    }
}

/// O que instalar pelo `installer` e como conferir depois.
#[derive(Debug, Clone, Copy)]
pub struct PackagePlan<'a> {
    /// `.pkg` baixado e já conferido (`recheck`), no cache do usuário.
    pub pkg: &'a Path,
    /// SHA-256 do manifesto assinado; o script elevado o confere na cópia privada.
    pub sha256: &'a str,
    /// `team_id` do manifesto; `None` = build sem assinatura (sem `pkgutil --check-signature`).
    pub team_id: Option<&'a str>,
    /// Versão do manifesto: a que o `Info.plist` e o recibo precisam mostrar depois.
    pub version: &'a str,
    /// Bundle instalado (`/Applications/DB Modeling.app`).
    pub bundle: &'a Path,
    /// Texto do diálogo de senha (já traduzido, com a versão).
    pub prompt: &'a str,
}

/// Roda a instalação elevada e confere o resultado. **Nunca repete o pedido de senha.**
///
/// # Errors
/// [`MacosInstallError::Cancelled`] se o usuário cancelou (ou o app está fechando);
/// [`MacosInstallError::Elevated`]/[`MacosInstallError::Spawn`] se a elevação falhou;
/// [`MacosInstallError::VersionNotUpdated`] (e as de assinatura) se o `installer` saiu com `0`, mas
/// o app instalado não está na versão esperada.
pub fn run_package_install(
    host: &dyn Host,
    plan: &PackagePlan<'_>,
    abort: &AbortHandle,
) -> Result<(), MacosInstallError> {
    if abort.is_aborted() {
        return Err(MacosInstallError::Cancelled);
    }
    let args = osascript_args(plan.pkg, plan.sha256, plan.team_id, plan.prompt);
    let output = host
        .run_abortable(OSASCRIPT_BIN, &args, abort)
        .map_err(|source| {
            if abort.is_aborted() {
                MacosInstallError::Cancelled
            } else {
                MacosInstallError::Spawn {
                    program: OSASCRIPT_BIN,
                    source,
                }
            }
        })?;
    match parse_elevated_exit(&output.stdout) {
        ElevatedExit::Installed => {}
        ElevatedExit::Cancelled => return Err(MacosInstallError::Cancelled),
        // sem número em stdout: o `osascript` nem chegou a rodar o AppleScript (stderr explica)
        ElevatedExit::Other(detail) if detail.is_empty() => {
            return Err(MacosInstallError::Elevated(ElevatedExit::Other(describe(
                &output,
            ))));
        }
        failure => return Err(MacosInstallError::Elevated(failure)),
    }
    verify_installed(host, plan)
}

/// Conferência pós-instalação (D4): o `installer` pode sair com `0` sem trocar o bundle (por
/// exemplo, `BundleIsVersionChecked`), então só a versão lida do disco vale.
fn verify_installed(host: &dyn Host, plan: &PackagePlan<'_>) -> Result<(), MacosInstallError> {
    let not_updated =
        |what: &'static str, found: Option<String>| MacosInstallError::VersionNotUpdated {
            what,
            expected: plan.version.to_owned(),
            found,
        };

    let info_plist = plan.bundle.join(INFO_PLIST_RELATIVE);
    let output = run_program(host, PLUTIL_BIN, &bundle_version_args(&info_plist))?;
    let found = output
        .success
        .then(|| output.stdout.trim().to_owned())
        .filter(|version| !version.is_empty());
    if found.as_deref() != Some(plan.version) {
        return Err(not_updated("Info.plist", found));
    }

    let output = run_program(host, PKGUTIL_BIN, &pkg_info_args(MACOS_PKG_ID))?;
    let found = output
        .success
        .then(|| parse_pkg_info_version(&output.stdout))
        .flatten();
    if found.as_deref() != Some(plan.version) {
        return Err(not_updated("recibo do pacote", found));
    }

    // build assinado: o mesmo `codesign` + Team ID do caminho do `.dmg`
    verify_mounted_app(host, plan.bundle, plan.team_id)
}

/// Fallback: abre o `.pkg` no Installer.app (o sistema pede a senha por conta própria).
///
/// # Errors
/// [`MacosInstallError::Spawn`] se o `open` não executa; [`MacosInstallError::OpenInstaller`] se
/// ele sai com erro.
pub fn open_in_system_installer(host: &dyn Host, pkg: &Path) -> Result<(), MacosInstallError> {
    let output = run_program(host, OPEN_BIN, &open_in_installer_args(pkg))?;
    if output.success {
        Ok(())
    } else {
        Err(MacosInstallError::OpenInstaller(describe(&output)))
    }
}

// ---------------------------------------------------------------------------------------------
// Instalador (`Installer`)
// ---------------------------------------------------------------------------------------------

/// Instalador do macOS Apple Silicon. Genérico no [`Host`] para ser testado sem o sistema; em
/// produção é [`MacosInstaller::system`].
#[cfg(target_os = "macos")]
#[derive(Debug)]
pub struct MacosInstaller<H> {
    /// Resposta de `updater::policy::install_kind` (fonte única; nada é detectado de novo aqui).
    kind: Result<Option<MacosInstallKind>, DisabledReason>,
    /// Bundle em execução (tipo `Bundle`).
    bundle: Option<PathBuf>,
    host: H,
    abort: AbortHandle,
}

#[cfg(target_os = "macos")]
impl<H> MacosInstaller<H> {
    /// Instalador para um `kind` já decidido pela política.
    #[must_use]
    pub fn new(
        kind: Result<Option<MacosInstallKind>, DisabledReason>,
        bundle: Option<PathBuf>,
        host: H,
    ) -> Self {
        Self {
            kind,
            bundle,
            host,
            abort: AbortHandle::default(),
        }
    }

    fn package(&self) -> bool {
        matches!(self.kind, Ok(Some(MacosInstallKind::Package)))
    }
}

#[cfg(target_os = "macos")]
impl MacosInstaller<SystemHost> {
    /// O instalador real: tipo vindo de `install_kind(&SystemEnv)` e bundle do executável atual.
    #[must_use]
    pub fn system() -> Self {
        let bundle = std::env::current_exe()
            .ok()
            .and_then(|exe| updater::policy::macos_bundle_from_exe(&exe));
        Self::new(
            updater::policy::install_kind(&updater::policy::SystemEnv),
            bundle,
            SystemHost,
        )
    }
}

#[cfg(target_os = "macos")]
impl<H: Host + Send + Sync> crate::update_install::Installer for MacosInstaller<H> {
    fn is_supported(&self) -> bool {
        // Intel segue com download manual (fora do escopo).
        cfg!(target_arch = "aarch64")
    }

    fn platform(&self) -> Option<PlatformKey> {
        match &self.kind {
            Ok(Some(kind)) => Some(platform_for(*kind)),
            _ => PlatformKey::current(),
        }
    }

    fn requires_confirmation(&self) -> bool {
        self.package()
    }

    fn install(&self, update: &updater_net::round::VerifiedUpdate) -> Result<(), InstallError> {
        let result = self.install_update(update);
        if let Err(error) = &result {
            tracing::warn!("instalação no macOS: {error}");
        }
        result.map_err(map_install_error)
    }

    fn abort_install(&self) {
        self.abort.abort();
    }

    fn open_in_system_installer(&self, pkg: &Path) -> Result<(), InstallError> {
        if !self.package() {
            return Err(InstallError::Unsupported);
        }
        open_in_system_installer(&self.host, pkg).map_err(|error| {
            tracing::warn!("abrir o pacote no Installer: {error}");
            InstallError::Failed(error.to_string())
        })
    }
}

#[cfg(target_os = "macos")]
impl<H: Host> MacosInstaller<H> {
    fn install_update(
        &self,
        update: &updater_net::round::VerifiedUpdate,
    ) -> Result<(), MacosInstallError> {
        ensure_updatable(self.kind.as_ref().err().cloned())?;
        let Ok(Some(kind)) = self.kind else {
            return Err(MacosInstallError::NotUpdatable(
                DisabledReason::UnsupportedPlatform,
            ));
        };
        check_platform(kind, update.platform())?;
        match kind {
            MacosInstallKind::Bundle => {
                let bundle = self
                    .bundle
                    .as_deref()
                    .ok_or(MacosInstallError::NotUpdatable(
                        DisabledReason::UnknownAppLocation,
                    ))?;
                let mount_root = mount_root_in(update.updates_dir(), std::process::id());
                run_install(
                    &self.host,
                    &InstallPlan {
                        dmg: update.path(),
                        bundle,
                        team_id: update.team_id(),
                        mount_root: &mount_root,
                    },
                )
            }
            MacosInstallKind::Package => {
                let version = update.version().to_string();
                let prompt =
                    crate::i18n::t(crate::updater_ui::KEY_INSTALL_PROMPT).replace("{}", &version);
                run_package_install(
                    &self.host,
                    &PackagePlan {
                        pkg: update.path(),
                        sha256: update.sha256(),
                        team_id: update.team_id(),
                        version: &version,
                        bundle: Path::new(MACOS_PKG_BUNDLE_PATH),
                        prompt: &prompt,
                    },
                    &self.abort,
                )
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Execução real (só no macOS)
// ---------------------------------------------------------------------------------------------

/// Processos e diretórios reais. **NÃO VERIFICADO no macOS** (o fluxo elevado só é exercitado à
/// mão; ver `docs/auto-update.md`).
#[cfg(target_os = "macos")]
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemHost;

#[cfg(target_os = "macos")]
fn read_limited(pipe: Option<impl io::Read>) -> String {
    use io::Read;

    let mut bytes = Vec::new();
    if let Some(pipe) = pipe {
        let _ = pipe
            .take(crate::constants::macos_update::ELEVATED_OUTPUT_MAX_BYTES)
            .read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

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

    fn run_abortable(
        &self,
        program: &str,
        args: &[OsString],
        abort: &AbortHandle,
    ) -> io::Result<CmdOutput> {
        use std::process::{Command, Stdio};

        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
        abort.adopt(child)?;
        // stderr em outra thread: um dos canos cheio não pode travar o outro
        let (out, err) = std::thread::scope(|scope| {
            let err = scope.spawn(move || read_limited(stderr));
            let out = read_limited(stdout);
            (out, err.join().unwrap_or_default())
        });
        let status = abort.finish()?;
        Ok(CmdOutput {
            success: status.success(),
            code: status.code(),
            stdout: out,
            stderr: err,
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
