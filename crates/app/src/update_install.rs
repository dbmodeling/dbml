//! Ponto de plug dos instaladores por plataforma (Windows, macOS e Linux).
//!
//! A rodada do `updater-net` termina entregando um [`VerifiedUpdate`] (artefato baixado, SHA-256
//! conferido, trava de atualização retida) com a máquina de estados em `Installing(versão)`. Quem
//! instala implementa [`Installer`]; o controlador (`auto_update/`) faz o resto:
//!
//! 1. chama `update.recheck()` (recalcula o SHA-256 **antes** de montar/extrair/executar);
//! 2. chama [`Installer::install`] segurando o `VerifiedUpdate` (e, portanto, a trava);
//! 3. em `Ok` chama `state.installed()` (a UI passa a mostrar "Reiniciar para atualizar"); em `Err`
//!    chama `state.fail()` (silencioso se automática; "Falha ao atualizar" se manual).
//!
//! Instaladores que **pedem confirmação** ([`Installer::requires_confirmation`], o `.pkg` do macOS,
//! que abre o diálogo de senha do sistema) mudam o passo 2: a rodada automática só baixa e
//! verifica, solta o `VerifiedUpdate` (e a trava) e o estado fica em `ReadyToInstall`; o
//! [`Installer::install`] só roda por clique do usuário. `Err(Cancelled)` volta a `ReadyToInstall`.

use std::path::Path;

use updater::platform::PlatformKey;
use updater::policy::DisabledReason;
use updater_net::fetch::FetchError;
use updater_net::round::VerifiedUpdate;

/// Falha ao instalar (o motivo é só para o log: a UI mostra "Falha ao atualizar", exceto
/// `Disabled`, que mostra o aviso de desativação com link para as Releases).
#[derive(Debug)]
pub enum InstallError {
    /// Esta plataforma não tem instalador ("não suportado nesta plataforma").
    #[cfg_attr(
        all(any(target_os = "linux", target_os = "macos", windows), not(test)),
        allow(
            dead_code,
            reason = "as 3 plataformas suportadas têm instalador real; só o provisório devolve isto"
        )
    )]
    Unsupported,
    /// O ambiente impediu a instalação no momento da escrita (bundle sem escrita, dono `root`,
    /// TCC "App Management" ou App Translocation): a UI mostra o aviso com link para baixar.
    #[cfg_attr(
        not(any(test, target_os = "macos")),
        allow(
            dead_code,
            reason = "emitido pelo instalador do macOS (e testes) quando a escrita no bundle é recusada"
        )
    )]
    Disabled(DisabledReason),
    /// O SHA-256 recalculado antes de instalar divergiu do manifesto, ou o arquivo sumiu.
    Recheck(FetchError),
    /// O instalador da plataforma falhou (mensagem para o log).
    #[cfg_attr(
        not(any(test, target_os = "linux", target_os = "macos", windows)),
        expect(
            dead_code,
            reason = "construído pelos instaladores reais de Linux, macOS e Windows"
        )
    )]
    Failed(String),
    /// O usuário cancelou o pedido de senha: não é falha, nada foi instalado.
    #[cfg_attr(
        not(any(test, target_os = "macos")),
        allow(
            dead_code,
            reason = "emitido só pelo instalador do `.pkg` no macOS (e testes)"
        )
    )]
    Cancelled,
    /// A elevação (pedido de senha) falhou sem o usuário cancelar (bloqueio por MDM, erro de
    /// autorização, `osascript` indisponível), **antes** de o `installer` do sistema rodar: a UI
    /// oferece abrir o pacote no instalador do sistema.
    #[cfg_attr(
        not(any(test, target_os = "macos")),
        allow(
            dead_code,
            reason = "emitido só pelo instalador do `.pkg` no macOS (e testes)"
        )
    )]
    ElevationFailed(String),
    /// A instalação foi recusada **antes** de o `installer` do sistema tocar no disco, por
    /// integridade (SHA-256 ou Team ID divergentes na cópia privilegiada). Sem fallback: abrir o
    /// pacote no Installer contornaria a conferência.
    #[cfg_attr(
        not(any(test, target_os = "macos")),
        allow(
            dead_code,
            reason = "emitido só pelo instalador do `.pkg` no macOS (e testes)"
        )
    )]
    Refused(String),
    /// O `installer` do sistema rodou e falhou (saída `12`): pode ter tocado no disco. A UI
    /// oferece abrir o pacote no instalador do sistema.
    #[cfg_attr(
        not(any(test, target_os = "macos")),
        allow(
            dead_code,
            reason = "emitido só pelo instalador do `.pkg` no macOS (e testes)"
        )
    )]
    InstallerFailed(String),
    /// O instalador terminou com sucesso, mas a versão no disco não mudou: sem "Reiniciar".
    #[cfg_attr(
        not(any(test, target_os = "macos")),
        allow(
            dead_code,
            reason = "emitido só pelo instalador do `.pkg` no macOS (e testes)"
        )
    )]
    VersionUnchanged(String),
}

impl InstallError {
    /// A instalação foi recusada **antes** de o `installer` do sistema tocar no disco (elevação
    /// negada ou indisponível, SHA-256/Team ID divergentes)? Então o estado preserva a pendência
    /// de reinício (`abort_install`), em vez de invalidá-la como `fail()` faz.
    #[must_use]
    pub fn left_disk_untouched(&self) -> bool {
        matches!(self, Self::ElevationFailed(_) | Self::Refused(_))
    }
}

impl std::fmt::Display for InstallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => f.write_str("instalação não suportada nesta plataforma"),
            Self::Disabled(reason) => write!(f, "instalação desativada: {reason:?}"),
            Self::Recheck(error) => write!(f, "verificação final do artefato: {error}"),
            Self::Failed(message) => write!(f, "instalação: {message}"),
            Self::Cancelled => f.write_str("instalação cancelada pelo usuário"),
            Self::Refused(message) => write!(f, "recusada antes de instalar: {message}"),
            Self::InstallerFailed(message) => write!(f, "installer do sistema: {message}"),
            Self::ElevationFailed(message) => write!(f, "elevação: {message}"),
            Self::VersionUnchanged(message) => write!(f, "versão inalterada: {message}"),
        }
    }
}

/// Instalador de uma plataforma.
pub trait Installer: Send + Sync {
    /// Esta plataforma sabe instalar? Se `false`, o controlador **não faz rodada nenhuma** (nem
    /// baixa o artefato à toa) e a UI mostra "indisponível nesta plataforma".
    fn is_supported(&self) -> bool;

    /// Chave de `i18n::t` com o motivo de `is_supported() == false`, mostrada no lugar da ação.
    /// Padrão: "indisponível nesta plataforma"; o Linux diz se é layout ou prefixo de sistema.
    fn unsupported_note(&self) -> &'static str {
        crate::updater_ui::KEY_UNSUPPORTED_PLATFORM
    }

    /// Chave do artefato no manifesto para esta instalação. Padrão: a da plataforma em execução;
    /// o Linux refina por tarball/`.deb`/`.rpm`.
    fn platform(&self) -> Option<PlatformKey> {
        PlatformKey::current()
    }

    /// Instala `update` (já verificado; `recheck` já foi chamado pelo controlador). Bloqueante:
    /// roda na thread do updater, nunca na de UI.
    ///
    /// # Errors
    /// [`InstallError`]; o controlador transforma em `state.fail()`.
    fn install(&self, update: &VerifiedUpdate) -> Result<(), InstallError>;

    /// O `install` só pode rodar depois de um clique do usuário (abre o diálogo de senha do
    /// sistema)? Se `true`, a rodada automática para em `ReadyToInstall` e **nunca** chama
    /// [`Installer::install`]. Padrão: `false` (Windows, Linux e `.dmg` do macOS não mudam).
    fn requires_confirmation(&self) -> bool {
        false
    }

    /// O app está fechando: encerra o que o `install` em andamento tiver aberto (o `osascript` do
    /// diálogo de senha). Só impede a instalação se o diálogo ainda estiver aberto; depois da
    /// senha, o `sh` do `root` continua sem o app. Padrão: nada a encerrar.
    fn abort_install(&self) {}

    /// Fallback depois de [`InstallError::ElevationFailed`]: abre `pkg` no instalador do sistema.
    ///
    /// # Errors
    /// [`InstallError`]; padrão: [`InstallError::Unsupported`].
    fn open_in_system_installer(&self, pkg: &Path) -> Result<(), InstallError> {
        let _ = pkg;
        Err(InstallError::Unsupported)
    }

    /// Instalação já feita e aguardando reinício, achada **na abertura** (Windows: `updates\versions.txt`
    /// e `install\` existem; também reconcilia restos de falhas). Devolve o texto da versão (pode
    /// vir vazio). Padrão: nenhuma; o app abre em repouso.
    fn pending_version(&self) -> Option<String> {
        None
    }
}

/// Último passo do encerramento do app (depois de `Application::run` voltar). Windows: se há
/// instalação pendente, roda `auto_update_helper.exe --launch false` e espera; nas demais
/// plataformas não faz nada (os arquivos já foram trocados na instalação).
pub fn finalize_on_exit() {
    #[cfg(windows)]
    crate::install_windows::finalize_on_exit();
}

/// Instalador provisório: "não suportado nesta plataforma".
#[derive(Debug, Default, Clone, Copy)]
#[cfg_attr(
    all(any(target_os = "linux", target_os = "macos", windows), not(test)),
    allow(
        dead_code,
        reason = "as 3 plataformas suportadas têm instalador real; sobra só para outros alvos e testes"
    )
)]
pub struct UnsupportedInstaller;

impl Installer for UnsupportedInstaller {
    fn is_supported(&self) -> bool {
        false
    }

    fn install(&self, _update: &VerifiedUpdate) -> Result<(), InstallError> {
        Err(InstallError::Unsupported)
    }
}

/// Instalador da plataforma em execução. **Ponto de plug**: ver a documentação do módulo.
#[must_use]
pub fn platform_installer() -> Box<dyn Installer> {
    #[cfg(windows)]
    {
        windows_installer()
    }
    #[cfg(target_os = "macos")]
    {
        macos_installer()
    }
    #[cfg(target_os = "linux")]
    {
        linux_installer()
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        Box::new(UnsupportedInstaller)
    }
}

/// Windows (ticket 05): Inno com `/verysilent /update=true ...` em `{app}\install`; o
/// `auto_update_helper` aplica ao sair. **Não verificado no Windows.**
#[cfg(windows)]
fn windows_installer() -> Box<dyn Installer> {
    Box::new(crate::install_windows::WindowsInstaller)
}

/// macOS: `codesign --verify`, `hdiutil attach` e `rsync` sobre o bundle do usuário (tipo
/// `Bundle`), ou `osascript` + `installer` com senha para a instalação do `.pkg` (tipo `Package`).
/// **Não verificado ponta a ponta no macOS** (ver `docs/auto-update.md`).
#[cfg(target_os = "macos")]
fn macos_installer() -> Box<dyn Installer> {
    Box::new(crate::install_macos::MacosInstaller::system())
}

/// Linux: `tar` + `rsync --delete` para `~/.local` (tarball) ou `pkexec dpkg -i`/`dnf install -y`
/// (`.deb`/`.rpm`).
#[cfg(target_os = "linux")]
fn linux_installer() -> Box<dyn Installer> {
    Box::new(crate::install_linux::LinuxInstaller::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instalador_provisorio_nao_e_suportado() {
        assert!(!UnsupportedInstaller.is_supported());
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        assert!(!platform_installer().is_supported());
    }

    #[cfg(windows)]
    #[test]
    fn windows_tem_instalador_real() {
        assert!(platform_installer().is_supported());
    }

    #[test]
    fn mensagens_de_erro_sao_legiveis() {
        assert!(
            InstallError::Unsupported
                .to_string()
                .contains("não suportada")
        );
        assert!(
            InstallError::Failed("rsync saiu com 23".into())
                .to_string()
                .contains("rsync saiu com 23")
        );
    }
}
