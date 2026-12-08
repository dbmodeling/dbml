//! Controlador do auto-update do App Desktop.
//!
//! Dirige o `updater-net` numa **thread dedicada** (nunca na de UI nem no frame loop): primeira
//! checagem imediata e depois a cada 1 h (`updater::schedule`), checagem manual por comando,
//! instalação pela trait [`Installer`] e estado compartilhado que a UI só **lê** (e observa por
//! um canal `watch`, sem polling no lado da UI).
//!
//! A lógica de decisão ([`next_step`], [`detect_suspend`], [`settle_install`], [`cache_dir_with`])
//! é pura e testada; a thread e a rede são finas.
//!
//! Ponto de plug da instalação: [`crate::update_install`]. Interface com a UI: `Shell` guarda um
//! `Arc<Controller>` e chama [`Controller::view`], [`Controller::check_now`],
//! [`Controller::restart_ready`] e [`Controller::subscribe`].
mod logic;
mod worker;

#[cfg(test)]
mod tests;

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use tokio::sync::watch;
use updater::policy::{SystemEnv, disabled_reason};
use updater::state::{Trigger, UpdateState};
use updater::version::parse_version;
use updater_net::round::RoundOutcome;

use crate::update_install::{Installer, platform_installer};
use crate::updater_ui::{DisabledText, UpdateNotice, UpdateView, view_of};

pub use logic::Availability;
#[cfg(any(windows, test))]
pub use logic::cache_dir_with;
use worker::{net_runner, worker_main};

/// Instalação pendente achada na abertura (Windows: `updates\versions.txt` e `install\`; o app foi
/// encerrado sem passar pelo helper): já abre em "Reiniciar para atualizar". Versão ilegível na
/// flag cai na versão em execução (só a existência da flag importa).
fn restore_pending_install(shared: &Shared, installer: &dyn Installer) {
    if !installer.is_supported() {
        return;
    }
    let Some(text) = installer.pending_version() else {
        return;
    };
    let version = parse_version(&text).or_else(|_| parse_version(env!("CARGO_PKG_VERSION")));
    if let Ok(version) = version {
        let _ = lock(&shared.state).restore_pending(version);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---------------------------------------------------------------------------------------------
// Estado compartilhado
// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
struct Inner {
    auto_update: bool,
    manual_pending: bool,
    /// A próxima checagem automática deve rodar já (retomada de suspensão).
    force_due: bool,
    shutdown: bool,
    notice: Option<UpdateNotice>,
}

struct Shared {
    state: Mutex<UpdateState>,
    inner: Mutex<Inner>,
    wake: Condvar,
    changed: watch::Sender<u64>,
    availability: Availability,
}

impl Shared {
    fn new(availability: Availability, auto_update: bool) -> Self {
        Self {
            state: Mutex::new(UpdateState::new()),
            inner: Mutex::new(Inner {
                auto_update,
                manual_pending: false,
                force_due: false,
                shutdown: false,
                notice: None,
            }),
            wake: Condvar::new(),
            changed: watch::channel(0).0,
            availability,
        }
    }

    fn bump(&self) {
        self.changed.send_modify(|generation| {
            *generation = generation.wrapping_add(1);
        });
    }

    fn set_notice(&self, notice: Option<UpdateNotice>) {
        lock(&self.inner).notice = notice;
        self.bump();
    }

    fn view(&self) -> UpdateView {
        let notice = lock(&self.inner).notice.clone();
        view_of(lock(&self.state).status(), notice.as_ref())
    }

    fn check_now(&self) {
        if let Some(text) = self.availability.note() {
            self.set_notice(Some(UpdateNotice::Disabled(text)));
            return;
        }
        if lock(&self.state).is_busy() {
            return;
        }
        {
            let mut inner = lock(&self.inner);
            inner.manual_pending = true;
            inner.notice = None;
        }
        self.wake.notify_all();
        self.bump();
    }

    /// Retomada de suspensão: só as fases de rede reiniciam (`resume_after_suspend`). Manual em
    /// andamento refaz a checagem manual; automática antecipa a próxima.
    fn on_resume(&self) {
        let (restart, trigger) = {
            let mut state = lock(&self.state);
            (state.resume_after_suspend(), state.trigger())
        };
        if restart {
            self.request_retry(trigger);
        }
        self.bump();
    }

    fn request_retry(&self, trigger: Trigger) {
        {
            let mut inner = lock(&self.inner);
            match trigger {
                Trigger::Manual => inner.manual_pending = true,
                Trigger::Automatic => inner.force_due = true,
            }
        }
        self.wake.notify_all();
    }

    fn status_changed_since(
        &self,
        last: &updater::state::UpdateStatus,
    ) -> Option<updater::state::UpdateStatus> {
        let status = lock(&self.state).status().clone();
        (&status != last).then_some(status)
    }
}

/// Ponto de entrada de uma rodada (a rede real em produção, falsa nos testes).
pub type Runner = Box<dyn Fn(&Mutex<UpdateState>, Trigger, bool) -> RoundOutcome + Send + Sync>;

/// Controlador observado pela UI.
pub struct Controller {
    shared: Arc<Shared>,
}

impl Controller {
    /// Inicia o controlador de produção: política do sistema, instalador da plataforma e rede
    /// real. A thread nasce aqui, mas só toca na rede se a rodada for permitida.
    #[must_use]
    pub fn start(auto_update: bool) -> Self {
        let installer = platform_installer();
        let availability = Availability::decide(disabled_reason(&SystemEnv), installer.as_ref());
        let platform = installer.platform();
        Self::spawn(availability, auto_update, installer, move || {
            net_runner(platform)
        })
    }

    fn spawn(
        availability: Availability,
        auto_update: bool,
        installer: Box<dyn Installer>,
        make_runner: impl FnOnce() -> Runner + Send + 'static,
    ) -> Self {
        let shared = Arc::new(Shared::new(availability, auto_update));
        restore_pending_install(&shared, installer.as_ref());
        let worker = Arc::clone(&shared);
        let spawned = thread::Builder::new()
            .name(crate::constants::UPDATER_THREAD_NAME.to_owned())
            .spawn(move || worker_main(&worker, &make_runner(), installer.as_ref()));
        if let Err(error) = spawned {
            tracing::warn!("thread do updater não iniciou: {error}");
        }
        Self { shared }
    }

    /// O que o controle da title bar mostra agora.
    #[must_use]
    pub fn view(&self) -> UpdateView {
        self.shared.view()
    }

    /// Texto de desativação (ou "sem instalador") para a tela de configurações; `None` = ativo.
    #[must_use]
    pub fn disabled_note(&self) -> Option<DisabledText> {
        self.shared.availability.note()
    }

    /// Versão já instalada que aguarda reinício, se houver.
    #[must_use]
    pub fn restart_ready(&self) -> Option<String> {
        let state = lock(&self.shared.state);
        matches!(state.status(), updater::state::UpdateStatus::Updated(_))
            .then(|| state.pending().map(ToString::to_string))
            .flatten()
    }

    /// Checagem manual ("Verificar atualizações"). Desativado: mostra a razão no lugar da ação.
    pub fn check_now(&self) {
        self.shared.check_now();
    }

    /// Liga/desliga a checagem automática (o chamador persiste em `settings.txt`).
    pub fn set_auto_update(&self, on: bool) {
        lock(&self.shared.inner).auto_update = on;
        self.shared.wake.notify_all();
        self.shared.bump();
    }

    /// Dispensa "Falha ao atualizar", "Atualizado" e os avisos.
    pub fn dismiss(&self) {
        let _ = lock(&self.shared.state).dismiss();
        self.shared.set_notice(None);
    }

    /// Fim dos 4 s de um aviso passageiro ("Atualizado" ou "outra janela já verifica"): dispensa
    /// só se ele ainda estiver na tela (uma checagem nova que já começou não pode ser apagada
    /// pelo temporizador antigo).
    pub fn dismiss_transient(&self) {
        let dismissed = {
            let mut state = lock(&self.shared.state);
            let mut inner = lock(&self.shared.inner);
            let up_to_date = matches!(state.status(), updater::state::UpdateStatus::UpToDate)
                && state.dismiss().is_ok();
            let another = inner.notice == Some(UpdateNotice::AnotherInstance);
            if another {
                inner.notice = None;
            }
            up_to_date || another
        };
        if dismissed {
            self.shared.bump();
        }
    }

    /// O relançamento não abriu; o app segue aberto e a versão nova continua instalada.
    pub fn report_restart_failed(&self) {
        self.shared.set_notice(Some(UpdateNotice::RestartFailed));
    }

    /// Canal que muda a cada alteração de estado: a UI espera em `changed()` (sem polling).
    #[must_use]
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.shared.changed.subscribe()
    }
}

impl Drop for Controller {
    fn drop(&mut self) {
        // Não faz `join`: a thread pode estar numa rodada de rede, e o app já está saindo.
        lock(&self.shared.inner).shutdown = true;
        self.shared.wake.notify_all();
    }
}
