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
#[cfg(test)]
mod tests_confirm;

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use tokio::sync::watch;
use updater::policy::{SystemEnv, disabled_reason};
use updater::state::{Trigger, UpdateState};
use updater::version::parse_version;
use updater_net::round::{CachedUpdate, RoundOutcome};

use crate::update_install::{Installer, platform_installer};
use crate::updater_ui::{DisabledText, UpdateNotice, UpdateView, view_of_install};

pub use logic::Availability;
#[cfg(any(windows, test))]
pub use logic::cache_dir_with;
use worker::{cache_dir_from_environment, net_runner, worker_main};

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
    /// O usuário pediu para instalar a versão pronta; o worker atende e zera.
    install_pending: bool,
    /// O usuário pediu para abrir o pacote no instalador do sistema; o worker atende e zera.
    open_installer_pending: bool,
    /// Artefato da versão pronta (`ReadyToInstall`), sem a trava: o clique pega a trava de novo e
    /// reconstrói o `VerifiedUpdate` a partir daqui.
    ready: Option<CachedUpdate>,
}

struct Shared {
    state: Mutex<UpdateState>,
    inner: Mutex<Inner>,
    wake: Condvar,
    changed: watch::Sender<u64>,
    availability: Availability,
    /// A instalação abre o diálogo de senha do sistema: `Installing` vira "Aguardando a senha…".
    password_install: bool,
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
                install_pending: false,
                open_installer_pending: false,
                ready: None,
            }),
            wake: Condvar::new(),
            changed: watch::channel(0).0,
            availability,
            password_install: false,
        }
    }

    fn with_password_install(mut self, password_install: bool) -> Self {
        self.password_install = password_install;
        self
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
        let (notice, stored) = {
            let inner = lock(&self.inner);
            let stored = inner.ready.as_ref().map(|cached| cached.version().clone());
            (inner.notice.clone(), stored)
        };
        let state = lock(&self.state);
        let status = state.status();
        // A rodada marca `ReadyToInstall` antes de o worker guardar o artefato: até lá o clique
        // em "instalar" seria ignorado por `request_install`, então a visão segue em "Baixando".
        if let updater::state::UpdateStatus::ReadyToInstall(version) = status
            && stored.as_ref() != Some(version)
        {
            return UpdateView::Downloading;
        }
        view_of_install(status, notice.as_ref(), self.password_install)
    }

    /// Pedido de instalar a versão pronta: só vale se há uma em `ReadyToInstall` e o artefato
    /// dela (sem a trava) está guardado. O diálogo de senha nunca abre sem passar por aqui.
    fn request_install(&self) {
        let ready = lock(&self.state).ready().cloned();
        {
            let mut inner = lock(&self.inner);
            let matches = ready.is_some_and(|version| {
                inner
                    .ready
                    .as_ref()
                    .is_some_and(|cached| *cached.version() == version)
            });
            if !matches || inner.install_pending {
                return;
            }
            inner.install_pending = true;
            inner.notice = None;
        }
        self.wake.notify_all();
        self.bump();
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
    /// Para encerrar o diálogo de senha ao fechar o app e abrir o pacote no instalador do sistema.
    installer: Arc<dyn Installer>,
}

impl Controller {
    /// Inicia o controlador de produção: política do sistema, instalador da plataforma e rede
    /// real. A thread nasce aqui, mas só toca na rede se a rodada for permitida.
    #[must_use]
    pub fn start(auto_update: bool) -> Self {
        let installer = platform_installer();
        let availability = Availability::decide(disabled_reason(&SystemEnv), installer.as_ref());
        let platform = installer.platform();
        let needs_confirmation = installer.requires_confirmation();
        Self::spawn(
            availability,
            auto_update,
            installer,
            cache_dir_from_environment(),
            move || net_runner(platform, needs_confirmation),
        )
    }

    /// `cache_dir`: pasta de cache a limpar na abertura se nenhuma rodada vai rodar (`None` nos
    /// testes, para nunca mexer no cache do usuário).
    fn spawn(
        availability: Availability,
        auto_update: bool,
        installer: Box<dyn Installer>,
        cache_dir: Option<std::path::PathBuf>,
        make_runner: impl FnOnce() -> Runner + Send + 'static,
    ) -> Self {
        let installer: Arc<dyn Installer> = Arc::from(installer);
        let shared = Arc::new(
            Shared::new(availability, auto_update)
                .with_password_install(installer.requires_confirmation()),
        );
        restore_pending_install(&shared, installer.as_ref());
        let (worker, worker_installer) = (Arc::clone(&shared), Arc::clone(&installer));
        let spawned = thread::Builder::new()
            .name(crate::constants::UPDATER_THREAD_NAME.to_owned())
            .spawn(move || {
                worker_main(
                    &worker,
                    &make_runner(),
                    worker_installer.as_ref(),
                    cache_dir.as_deref(),
                );
            });
        if let Err(error) = spawned {
            tracing::warn!("thread do updater não iniciou: {error}");
        }
        Self { shared, installer }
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

    /// Versão já instalada que aguarda reinício, se houver. Continua disponível enquanto uma
    /// versão mais nova espera o clique para instalar (`ReadyToInstall`): cancelar a senha da nova
    /// não tira o "Reiniciar" da antiga.
    #[must_use]
    pub fn restart_ready(&self) -> Option<String> {
        let state = lock(&self.shared.state);
        matches!(
            state.status(),
            updater::state::UpdateStatus::Updated(_)
                | updater::state::UpdateStatus::ReadyToInstall(_)
        )
        .then(|| state.pending().map(ToString::to_string))
        .flatten()
    }

    /// Versão baixada e verificada que espera o clique para instalar, se houver.
    #[must_use]
    pub fn install_ready_version(&self) -> Option<String> {
        lock(&self.shared.state).ready().map(ToString::to_string)
    }

    /// Instala a atualização pronta (`ReadyToInstall`): abre o diálogo de senha do sistema. É a
    /// **única** porta para o instalador elevado (a rodada automática nunca chega nele). Sem
    /// versão pronta, não faz nada.
    pub fn install_ready(&self) {
        self.shared.request_install();
    }

    /// Fallback depois de uma falha de elevação: abre o pacote já baixado no instalador do
    /// sistema. O trabalho (SHA-256 do pacote e o `open`) roda no worker, nunca na thread de UI;
    /// o aviso de falha é dispensado quando termina.
    pub fn open_package_in_installer(&self) {
        {
            let mut inner = lock(&self.shared.inner);
            if inner.ready.is_none() || inner.open_installer_pending {
                return;
            }
            inner.open_installer_pending = true;
        }
        self.shared.wake.notify_all();
        self.shared.bump();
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
            let another = matches!(
                inner.notice,
                Some(UpdateNotice::AnotherInstance | UpdateNotice::Cancelled(_))
            );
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
        // Diálogo de senha aberto: o filho `osascript` é encerrado e nada é instalado. Se a senha
        // já foi digitada, o `sh` do `root` segue até o fim (o app não o controla).
        self.installer.abort_install();
    }
}
