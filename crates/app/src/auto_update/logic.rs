//! Lógica pura do controlador (máquina de estados de decisão): sem threads nem rede.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use updater::lock::UpdateLock;
use updater::platform::TargetOs;
use updater::policy::DisabledReason;
use updater::schedule::sweep_orphans;
use updater::state::{Trigger, UpdateState};
use updater_net::round::SkipReason;

use super::lock;
use crate::constants::{
    ENV_HOME, ENV_LOCALAPPDATA, ENV_XDG_CACHE_HOME, LINUX_CACHE_SUBDIR, MACOS_CACHES_SUBDIR,
};
use crate::update_install::{InstallError, Installer};
use crate::updater_ui::{DisabledText, KEY_UNSUPPORTED_PLATFORM, UpdateNotice, disabled_text};

/// Se o app pode consultar/instalar atualizações neste ambiente.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Availability {
    /// Pode atualizar.
    Enabled,
    /// Desativada por uma razão do `updater::policy` (explicação do empacotador etc.).
    Disabled(DisabledReason),
    /// O instalador não atua aqui (plataforma sem instalador, Linux fora do layout do tarball):
    /// nenhuma rodada, nenhum download. Carrega a chave `i18n` do motivo.
    InstallerUnsupported(&'static str),
}

impl Availability {
    /// Decide a disponibilidade: a razão de desativação tem precedência (o texto do pacote é mais
    /// útil que "sem instalador").
    #[must_use]
    pub fn decide(reason: Option<DisabledReason>, installer: &dyn Installer) -> Self {
        match reason {
            Some(reason) => Self::Disabled(reason),
            None if installer.is_supported() => Self::Enabled,
            None => Self::InstallerUnsupported(installer.unsupported_note()),
        }
    }

    pub(super) fn note(&self) -> Option<DisabledText> {
        match self {
            Self::Enabled => None,
            Self::Disabled(reason) => Some(disabled_text(reason)),
            Self::InstallerUnsupported(key) => Some(DisabledText::Key(key)),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Lógica pura
// ---------------------------------------------------------------------------------------------

/// Entradas de [`next_step`].
#[derive(Debug, Clone, Copy)]
pub struct StepInput {
    /// O controlador está sendo encerrado.
    pub shutdown: bool,
    /// O usuário pediu para abrir o pacote baixado no instalador do sistema (fallback).
    pub open_installer_pending: bool,
    /// O usuário pediu para instalar a atualização pronta (clique ou command palette).
    pub install_pending: bool,
    /// Há um pedido de checagem manual.
    pub manual_pending: bool,
    /// Checagens automáticas permitidas (`auto_update` ligado **e** ambiente habilitado).
    pub auto_enabled: bool,
    /// Tempo até a próxima checagem automática (`Schedule::time_until_due`).
    pub until_due: Duration,
}

/// O que a thread do updater faz a seguir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Encerrar a thread.
    Stop,
    /// Conferir o SHA-256 do pacote baixado e abri-lo no instalador do sistema (fallback).
    OpenInstaller,
    /// Instalar a atualização que está em `ReadyToInstall` (abre o diálogo de senha do sistema).
    Install,
    /// Rodar uma rodada.
    Run(Trigger),
    /// Dormir até o evento (`None`: sem prazo, só um evento acorda; sem polling).
    Wait(Option<Duration>),
}

/// Decide o próximo passo. Instalar e abrir o pacote no instalador do sistema (pedidos explícitos
/// do usuário) vêm antes da checagem manual, que vem antes da automática, que só roda quando vence o intervalo.
#[must_use]
pub fn next_step(input: StepInput) -> Step {
    if input.shutdown {
        Step::Stop
    } else if input.install_pending {
        Step::Install
    } else if input.open_installer_pending {
        Step::OpenInstaller
    } else if input.manual_pending {
        Step::Run(Trigger::Manual)
    } else if !input.auto_enabled {
        Step::Wait(None)
    } else if input.until_due.is_zero() {
        Step::Run(Trigger::Automatic)
    } else {
        Step::Wait(Some(input.until_due))
    }
}

/// O sistema foi suspenso? O relógio de parede avançou muito mais que o monotônico (que no Linux
/// e no macOS não conta o tempo suspenso).
#[must_use]
pub fn detect_suspend(wall: Duration, monotonic: Duration, threshold: Duration) -> bool {
    wall.saturating_sub(monotonic) >= threshold
}

/// Fecha a instalação na máquina de estados: `Ok` → `installed()`; `Err(Cancelled)` →
/// `cancel_install()` (volta a `ReadyToInstall`, sem apagar a pendência de reinício); `Err` de
/// instalação recusada antes de tocar no disco ([`InstallError::left_disk_untouched`]) →
/// `abort_install()` (também preserva a pendência, sem restaurar a pronta); demais `Err` →
/// `fail()` (o instalador pode ter tocado no disco, então a pendência é invalidada). Devolve `true` se instalou.
pub fn settle_install(state: &Mutex<UpdateState>, outcome: &Result<(), InstallError>) -> bool {
    let mut state = lock(state);
    match outcome {
        Ok(()) => state.installed().is_ok(),
        Err(InstallError::Cancelled) => {
            let _ = state.cancel_install();
            false
        }
        // recusada antes de o instalador do sistema tocar no disco: a pendência de reinício segue
        // valendo (a UI mostra a falha por um aviso)
        Err(error) if error.left_disk_untouched() => {
            let _ = state.abort_install();
            false
        }
        Err(_) => {
            let _ = state.fail();
            false
        }
    }
}

/// Cache do updater **sem rodada prevista** (nenhuma checagem automática vai rodar): limpa as
/// versões antigas, mas só se esta instância pegar a trava de atualização sem esperar; se outra
/// instância a detém (baixando), não remove nada. Devolve quantos itens foram removidos.
pub fn sweep_idle_cache(cache_dir: &Path, now: SystemTime) -> Option<usize> {
    let lock = UpdateLock::try_acquire(cache_dir).ok().flatten()?;
    sweep_orphans(&lock, now).ok()
}

/// Nenhuma checagem automática vai rodar neste processo (razão de desativação, `auto_update`
/// desligado ou instalador não suportado)? Então a limpeza do cache acontece na abertura.
#[must_use]
pub fn no_round_planned(availability: &Availability, auto_update: bool) -> bool {
    !auto_update || *availability != Availability::Enabled
}

/// Cache do usuário (`<cache>/db-modeling/updates/` fica dentro dele): `%LOCALAPPDATA%` no
/// Windows, `~/Library/Caches` no macOS, `$XDG_CACHE_HOME` ou `~/.cache` no Linux.
#[must_use]
pub fn cache_dir_with(os: TargetOs, var: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let non_empty = |name: &str| {
        var(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    match os {
        TargetOs::Windows => non_empty(ENV_LOCALAPPDATA),
        TargetOs::MacOs => non_empty(ENV_HOME).map(|home| home.join(MACOS_CACHES_SUBDIR)),
        TargetOs::Linux => non_empty(ENV_XDG_CACHE_HOME)
            .or_else(|| non_empty(ENV_HOME).map(|home| home.join(LINUX_CACHE_SUBDIR))),
    }
}

pub(super) fn skip_notice(reason: &SkipReason) -> Option<UpdateNotice> {
    match reason {
        SkipReason::Disabled(reason) => Some(UpdateNotice::Disabled(disabled_text(reason))),
        SkipReason::UnsupportedPlatform => Some(UpdateNotice::Disabled(DisabledText::Key(
            KEY_UNSUPPORTED_PLATFORM,
        ))),
        SkipReason::LockBusy => Some(UpdateNotice::AnotherInstance),
        SkipReason::AutoUpdateOff | SkipReason::Busy => None,
    }
}
