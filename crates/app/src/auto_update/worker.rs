//! Thread do updater: espera de trabalho, ticker de suspensão, instalação e runner de rede.

use std::path::{Path, PathBuf};
use std::sync::PoisonError;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use updater::platform::{PlatformKey, TargetOs};
use updater::policy::SystemEnv;
use updater::schedule::Schedule;
use updater::state::Trigger;
use updater::version::parse_version;
use updater_net::etag::MemoryEtagStore;
use updater_net::fetch::SystemFreeSpace;
use updater_net::keys::KeySet;
use updater_net::round::{RoundError, RoundOutcome, RoundParams, Services, SkipReason, run_round};
use updater_net::ureq_transport::{TransportConfig, UreqTransport};

use super::logic::{
    Availability, Step, StepInput, cache_dir_with, detect_suspend, next_step, no_round_planned,
    settle_install, skip_notice, sweep_idle_cache,
};
use super::{Runner, Shared, lock};
use crate::constants::{SUSPEND_GAP_SECS, UPDATE_TICK_MS};
use crate::update_install::{InstallError, Installer};
use crate::update_notice::UpdateNotice as PersistedNotice;
use crate::updater_ui::{InstallFailure, UpdateNotice, disabled_text};

pub(super) fn suspend_threshold() -> Duration {
    Duration::from_secs(SUSPEND_GAP_SECS)
}

/// O que a thread do updater faz em seguida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Work {
    /// Uma rodada de verificação (manual ou automática).
    Round(Trigger),
    /// Instalar a atualização pronta (pedido explícito do usuário).
    InstallReady,
    /// Abrir o pacote baixado no instalador do sistema (fallback de uma falha de elevação).
    OpenInstaller,
}

/// Espera trabalho: devolve o próximo [`Work`], ou `None` ao encerrar.
pub(super) fn wait_for_work(shared: &Shared, schedule: &mut Schedule) -> Option<Work> {
    let mut inner = lock(&shared.inner);
    loop {
        if std::mem::take(&mut inner.force_due) {
            *schedule = Schedule::default();
        }
        let now = SystemTime::now();
        let step = next_step(StepInput {
            shutdown: inner.shutdown,
            install_pending: inner.install_pending,
            open_installer_pending: inner.open_installer_pending,
            manual_pending: inner.manual_pending,
            auto_enabled: inner.auto_update && shared.availability == Availability::Enabled,
            until_due: schedule.time_until_due(now),
        });
        match step {
            Step::Stop => return None,
            Step::Install => {
                inner.install_pending = false;
                return Some(Work::InstallReady);
            }
            Step::OpenInstaller => {
                inner.open_installer_pending = false;
                return Some(Work::OpenInstaller);
            }
            Step::Run(trigger) => {
                if trigger == Trigger::Manual {
                    inner.manual_pending = false;
                }
                return Some(Work::Round(trigger));
            }
            Step::Wait(None) => {
                inner = shared
                    .wake
                    .wait(inner)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            Step::Wait(Some(timeout)) => {
                inner = shared
                    .wake
                    .wait_timeout(inner, timeout)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
        }
    }
}

/// Roda a rodada com um "ticker" que (1) avisa a UI quando o estado muda no meio dela
/// (`Checking → Downloading → Installing`; o `updater-net` muda o estado sem notificar) e (2)
/// percebe a suspensão do sistema pelo salto do relógio entre dois ticks: a rodada de rede em
/// andamento volta ao repouso (`resume_after_suspend`) e é refeita.
pub(super) fn run_with_ticker(
    shared: &Shared,
    runner: &Runner,
    trigger: Trigger,
    auto_update: bool,
) -> RoundOutcome {
    let (stop, stopped) = mpsc::channel::<()>();
    thread::scope(|scope| {
        scope.spawn(move || {
            let mut last = lock(&shared.state).status().clone();
            let (mut wall, mut mono) = (SystemTime::now(), Instant::now());
            while let Err(RecvTimeoutError::Timeout) =
                stopped.recv_timeout(Duration::from_millis(UPDATE_TICK_MS))
            {
                let (wall_now, mono_now) = (SystemTime::now(), Instant::now());
                let wall_gap = wall_now.duration_since(wall).unwrap_or_default();
                let mono_gap = mono_now.saturating_duration_since(mono);
                if detect_suspend(wall_gap, mono_gap, suspend_threshold()) {
                    shared.on_resume();
                }
                (wall, mono) = (wall_now, mono_now);
                if let Some(status) = shared.status_changed_since(&last) {
                    last = status;
                    shared.bump();
                }
            }
        });
        let outcome = runner(&shared.state, trigger, auto_update);
        drop(stop);
        outcome
    })
}

pub(super) fn worker_main(
    shared: &Shared,
    runner: &Runner,
    installer: &dyn Installer,
    cache_dir: Option<&Path>,
) {
    sweep_when_no_round(shared, cache_dir);
    let mut schedule = Schedule::default();
    while let Some(work) = wait_for_work(shared, &mut schedule) {
        match work {
            Work::Round(trigger) => {
                run_round_work(shared, runner, installer, &mut schedule, trigger);
            }
            Work::OpenInstaller => open_in_system_installer(shared, installer),
            Work::InstallReady => {
                install_ready(shared, installer, crate::session::config_dir().as_deref());
            }
        }
        shared.bump();
    }
}

/// Uma rodada de verificação e o que fazer com o resultado.
fn run_round_work(
    shared: &Shared,
    runner: &Runner,
    installer: &dyn Installer,
    schedule: &mut Schedule,
    trigger: Trigger,
) {
    let (auto_update, waiting) = {
        let inner = lock(&shared.inner);
        (inner.auto_update, inner.ready.clone())
    };
    // versão pronta esperando o clique: renova a idade da pasta antes de a rodada varrer órfãos
    // (> 24 h), para a limpeza não levar o arquivo que o usuário ainda vai instalar
    if let Some(waiting) = waiting {
        waiting.touch();
    }
    schedule.record_attempt(SystemTime::now());
    shared.bump();
    match run_with_ticker(shared, runner, trigger, auto_update) {
        RoundOutcome::Skipped(reason) => {
            if trigger == Trigger::Manual {
                shared.set_notice(skip_notice(&reason));
            }
        }
        RoundOutcome::UpToDate => {}
        // Rodada de um instalador que pede confirmação: só guarda o artefato (a trava já foi
        // solta) e espera o clique. Nunca instala.
        RoundOutcome::ReadyToConfirm(cached) => lock(&shared.inner).ready = Some(cached),
        RoundOutcome::Ready(update) if installer.requires_confirmation() => {
            // Não deveria acontecer (o runner de produção usa `needs_confirmation`); por
            // segurança o instalador elevado NUNCA é chamado fora de um clique.
            tracing::error!(
                "rodada entregou uma atualização para instalar sem confirmação; descartada"
            );
            let _ = lock(&shared.state).fail();
            drop(update);
        }
        RoundOutcome::Ready(update) => install(shared, installer, update),
        RoundOutcome::Failed(error) => {
            tracing::warn!("rodada de atualização falhou: {error}");
        }
    }
}

/// Na abertura, se nenhuma rodada vai rodar, limpa as versões antigas do cache (D6): só com a
/// trava obtida sem esperar, então nada que outra instância baixa é apagado.
pub(super) fn sweep_when_no_round(shared: &Shared, cache_dir: Option<&Path>) {
    let Some(cache_dir) = cache_dir else {
        return;
    };
    let auto_update = lock(&shared.inner).auto_update;
    if !no_round_planned(&shared.availability, auto_update) {
        return;
    }
    if let Some(removed) = sweep_idle_cache(cache_dir, SystemTime::now())
        && removed > 0
    {
        tracing::info!("cache de atualizações: {removed} item(ns) antigo(s) removido(s)");
    }
}

/// Fallback de uma falha de elevação: confere o SHA-256 do pacote baixado e o abre no instalador
/// do sistema, que pede a senha por conta própria. Roda no worker (ler o pacote para o hash não
/// pode travar a UI). O aviso de falha é dispensado ao terminar, com sucesso ou não (o motivo vai
/// para o log).
fn open_in_system_installer(shared: &Shared, installer: &dyn Installer) {
    let cached = lock(&shared.inner).ready.clone();
    if let Some(cached) = cached {
        let opened = updater_net::fetch::recheck(cached.path(), cached.sha256())
            .map_err(|error| error.to_string())
            .and_then(|()| {
                installer
                    .open_in_system_installer(cached.path())
                    .map_err(|error| error.to_string())
            });
        if let Err(error) = opened {
            tracing::warn!("abrir o pacote no instalador do sistema: {error}");
        }
    }
    let _ = lock(&shared.state).dismiss();
    shared.set_notice(None);
}

/// Clique em "instalar": volta a pegar a trava, reconstrói o `VerifiedUpdate` a partir do cache e
/// instala (o `install_in` refaz o `recheck` do SHA-256 antes de chamar o instalador).
pub(super) fn install_ready(shared: &Shared, installer: &dyn Installer, config_dir: Option<&Path>) {
    let cached = lock(&shared.inner).ready.clone();
    let Some(cached) = cached else {
        return;
    };
    {
        let mut state = lock(&shared.state);
        // só instala a versão que está pronta agora (não uma que já foi substituída)
        if state.ready() != Some(cached.version()) || state.confirm_install().is_err() {
            return;
        }
    }
    shared.bump();
    match cached.reacquire() {
        Ok(Some(update)) => install_in(shared, installer, update, config_dir),
        Ok(None) => {
            // outra instância detém a trava: nada foi tocado, a versão segue pronta
            let _ = lock(&shared.state).cancel_install();
            shared.set_notice(Some(UpdateNotice::AnotherInstance));
        }
        Err(error) => {
            tracing::warn!("trava de atualização para instalar: {error}");
            let _ = lock(&shared.state).fail();
            shared.set_notice(Some(UpdateNotice::InstallFailed(InstallFailure::Generic)));
        }
    }
}

/// Instala segurando o `VerifiedUpdate` (e, com ele, a trava) até o fim.
pub(super) fn install(
    shared: &Shared,
    installer: &dyn Installer,
    update: updater_net::round::VerifiedUpdate,
) {
    install_in(
        shared,
        installer,
        update,
        crate::session::config_dir().as_deref(),
    );
}

pub(super) fn install_in(
    shared: &Shared,
    installer: &dyn Installer,
    update: updater_net::round::VerifiedUpdate,
    config_dir: Option<&std::path::Path>,
) {
    let outcome = update
        .recheck()
        .map_err(InstallError::Recheck)
        .and_then(|()| installer.install(&update));
    if let Err(error) = &outcome {
        tracing::warn!("instalação da atualização falhou: {error}");
    }
    if settle_install(&shared.state, &outcome)
        && let Some(dir) = config_dir
    {
        remember_for_next_start(&update, dir);
    }
    if outcome.is_ok() {
        lock(&shared.inner).ready = None;
    }
    if let Some(notice) = notice_for(
        &outcome,
        &update.version().to_string(),
        installer.requires_confirmation(),
    ) {
        shared.set_notice(Some(notice));
    }
    drop(update);
}

/// Aviso da UI para o resultado de uma instalação. Falhas de instalador que pede confirmação são
/// **visíveis** (o usuário clicou; não pode ficar sem resposta), mesmo que o estado seja de uma
/// rodada automática.
pub(super) fn notice_for(
    outcome: &Result<(), InstallError>,
    version: &str,
    requires_confirmation: bool,
) -> Option<UpdateNotice> {
    match outcome {
        Err(InstallError::Disabled(reason)) => Some(UpdateNotice::Disabled(disabled_text(reason))),
        Err(InstallError::Cancelled) => Some(UpdateNotice::Cancelled(version.to_owned())),
        Err(InstallError::VersionUnchanged(_)) => Some(UpdateNotice::InstallFailed(
            InstallFailure::VersionUnchanged,
        )),
        Err(InstallError::ElevationFailed(_) | InstallError::InstallerFailed(_)) => Some(
            UpdateNotice::InstallFailed(InstallFailure::CanOpenInstaller),
        ),
        Err(_) if requires_confirmation => {
            Some(UpdateNotice::InstallFailed(InstallFailure::Generic))
        }
        Ok(()) | Err(_) => None,
    }
}

/// Grava o aviso "Atualizado para X" para o primeiro start depois do reinício.
fn remember_for_next_start(update: &updater_net::round::VerifiedUpdate, dir: &std::path::Path) {
    let notice = PersistedNotice {
        version: update.version().to_string(),
        notes_url: update.notes_url().to_owned(),
    };
    if let Err(error) = crate::update_notice::save(dir, &notice) {
        tracing::warn!("não foi possível gravar o aviso de atualização: {error}");
    }
}

/// Runner de produção: rede real (`ureq` + `rustls`), `ETag` em memória, chaves embutidas.
/// Construído na própria thread do updater (carregar as raízes do sistema não toca a UI).
/// Pasta de cache do usuário no ambiente real (`None` se o SO ou a variável não existem).
pub(super) fn cache_dir_from_environment() -> Option<PathBuf> {
    TargetOs::current().and_then(|os| cache_dir_with(os, &|name| std::env::var_os(name)))
}

/// `needs_confirmation`: o instalador só roda por clique (macOS `.pkg`); a rodada para em
/// `ReadyToInstall` e solta a trava.
pub(super) fn net_runner(platform: Option<PlatformKey>, needs_confirmation: bool) -> Runner {
    let transport = UreqTransport::new(&TransportConfig::from_environment());
    let etags = MemoryEtagStore::new();
    let keys = KeySet::from_environment();
    let cache_dir = cache_dir_from_environment();
    let current = parse_version(env!("CARGO_PKG_VERSION"));
    Box::new(move |state, trigger, auto_update| {
        let failure = |error: RoundError| {
            let mut state = lock(state);
            if state.begin_check(trigger).is_ok() {
                let _ = state.fail();
            }
            RoundOutcome::Failed(error)
        };
        let transport = match &transport {
            Ok(transport) => transport,
            Err(error) => return failure(RoundError::Transport(error.clone())),
        };
        let Some(cache_dir) = &cache_dir else {
            return failure(RoundError::Lock(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "pasta de cache do usuário indisponível",
            )));
        };
        let Ok(current) = &current else {
            return RoundOutcome::Skipped(SkipReason::UnsupportedPlatform);
        };
        let services = Services {
            transport,
            env: &SystemEnv,
            state,
            etags: &etags,
            free_space: &SystemFreeSpace,
            keys: &keys,
        };
        run_round(
            &services,
            &RoundParams {
                cache_dir,
                current_version: current,
                platform,
                auto_update,
                trigger,
                needs_confirmation,
                now: SystemTime::now(),
            },
        )
    })
}
