//! Thread do updater: espera de trabalho, ticker de suspensão, instalação e runner de rede.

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
    Availability, Step, StepInput, cache_dir_with, detect_suspend, next_step, settle_install,
    skip_notice,
};
use super::{Runner, Shared, lock};
use crate::constants::{SUSPEND_GAP_SECS, UPDATE_TICK_MS};
use crate::update_install::{InstallError, Installer};
use crate::update_notice::UpdateNotice as PersistedNotice;
use crate::updater_ui::{UpdateNotice, disabled_text};

pub(super) fn suspend_threshold() -> Duration {
    Duration::from_secs(SUSPEND_GAP_SECS)
}

/// Espera trabalho: devolve o gatilho da próxima rodada, ou `None` ao encerrar.
pub(super) fn wait_for_work(shared: &Shared, schedule: &mut Schedule) -> Option<Trigger> {
    let mut inner = lock(&shared.inner);
    loop {
        if std::mem::take(&mut inner.force_due) {
            *schedule = Schedule::default();
        }
        let now = SystemTime::now();
        let step = next_step(StepInput {
            shutdown: inner.shutdown,
            manual_pending: inner.manual_pending,
            auto_enabled: inner.auto_update && shared.availability == Availability::Enabled,
            until_due: schedule.time_until_due(now),
        });
        match step {
            Step::Stop => return None,
            Step::Run(trigger) => {
                if trigger == Trigger::Manual {
                    inner.manual_pending = false;
                }
                return Some(trigger);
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

pub(super) fn worker_main(shared: &Shared, runner: &Runner, installer: &dyn Installer) {
    let mut schedule = Schedule::default();
    while let Some(trigger) = wait_for_work(shared, &mut schedule) {
        let auto_update = lock(&shared.inner).auto_update;
        schedule.record_attempt(SystemTime::now());
        shared.bump();
        match run_with_ticker(shared, runner, trigger, auto_update) {
            RoundOutcome::Skipped(reason) => {
                if trigger == Trigger::Manual {
                    shared.set_notice(skip_notice(&reason));
                }
            }
            RoundOutcome::UpToDate => {}
            RoundOutcome::Ready(update) => install(shared, installer, update),
            RoundOutcome::Failed(error) => {
                tracing::warn!("rodada de atualização falhou: {error}");
            }
        }
        shared.bump();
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
    if let Err(InstallError::Disabled(reason)) = &outcome {
        shared.set_notice(Some(UpdateNotice::Disabled(disabled_text(reason))));
    }
    drop(update);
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
pub(super) fn net_runner(platform: Option<PlatformKey>) -> Runner {
    let transport = UreqTransport::new(&TransportConfig::from_environment());
    let etags = MemoryEtagStore::new();
    let keys = KeySet::from_environment();
    let cache_dir =
        TargetOs::current().and_then(|os| cache_dir_with(os, &|name| std::env::var_os(name)));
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
                now: SystemTime::now(),
            },
        )
    })
}
