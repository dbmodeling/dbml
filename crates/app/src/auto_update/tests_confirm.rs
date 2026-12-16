//! Fluxo do instalador que pede confirmação (macOS `.pkg`): a rodada automática para em
//! `ReadyToInstall`, só o clique instala, cancelar preserva a pendência, o `Drop` aborta o filho
//! e a limpeza do cache na abertura respeita a trava. Rede falsa e instalador falso.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use updater::constants::{MANIFEST_SIGNATURE_URL, MANIFEST_URL};
use updater::lock::UpdateLock;
use updater::platform::{PlatformKey, TargetOs};
use updater::policy::PolicyEnv;
use updater::state::Trigger;
use updater::transport::{Fetched, Transport, TransportError};
use updater_net::etag::MemoryEtagStore;
use updater_net::keys::KeySet;
use updater_net::round::{RoundOutcome, RoundParams, Services, run_round};

use super::logic::*;
use super::*;
use crate::update_install::{InstallError, Installer};
use crate::updater_ui::{InstallFailure, UpdateNotice, UpdateView};

/// Data de modificação de uma **pasta**. No Windows, `File::open` numa pasta dá
/// `Access is denied`: é preciso `FILE_FLAG_BACKUP_SEMANTICS` e o direito de gravar atributos.
fn set_dir_mtime(dir: &Path, when: SystemTime) {
    #[cfg(windows)]
    let handle = {
        use std::os::windows::fs::OpenOptionsExt;
        /// `FILE_WRITE_ATTRIBUTES` (Win32): basta para trocar a data, sem abrir para escrita.
        const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
        /// `FILE_FLAG_BACKUP_SEMANTICS` (Win32): obrigatório para abrir um handle de pasta.
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        std::fs::OpenOptions::new()
            .access_mode(FILE_WRITE_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(dir)
    };
    #[cfg(not(windows))]
    let handle = std::fs::File::open(dir);
    handle.expect("abrir").set_modified(when).expect("mtime");
}

const WAIT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(10);
const PKG_BODY: &str = "pacote pkg fictício do macos\n";

struct Env;
impl PolicyEnv for Env {
    fn var(&self, _name: &str) -> Option<String> {
        None
    }
    fn target_os(&self) -> Option<TargetOs> {
        Some(TargetOs::Linux)
    }
    fn app_dir(&self) -> Option<PathBuf> {
        None
    }
    fn canonicalize(&self, path: &Path) -> Option<PathBuf> {
        Some(path.to_path_buf())
    }
    fn is_writable(&self, _dir: &Path) -> bool {
        true
    }
    fn tree_updatable(&self, _root: &Path) -> bool {
        true
    }
    fn owned_by_current_user(&self, _path: &Path) -> bool {
        true
    }
}

struct Net;
impl Transport for Net {
    fn get(&self, url: &str, _etag: Option<&str>, _max: u64) -> Result<Fetched, TransportError> {
        let text = match url {
            MANIFEST_URL => include_str!("../../../updater/tests/fixtures/latest.json"),
            MANIFEST_SIGNATURE_URL => {
                include_str!("../../../updater/tests/fixtures/latest.json.sig")
            }
            other => panic!("url inesperada: {other}"),
        };
        Ok(Fetched::Body {
            bytes: text.replace("\r\n", "\n").into_bytes(),
            etag: None,
        })
    }
    fn download(&self, _url: &str, dest: &Path, _max: u64) -> Result<(), TransportError> {
        std::fs::write(dest, PKG_BODY).expect("escrever");
        Ok(())
    }
}

struct Space;
impl updater_net::fetch::FreeSpace for Space {
    fn available(&self, _dir: &Path) -> std::io::Result<u64> {
        Ok(u64::MAX)
    }
}

/// Instalador que pede confirmação e responde com os resultados programados.
struct Confirming {
    installs: Arc<AtomicUsize>,
    aborts: Arc<AtomicUsize>,
    opened: Arc<Mutex<Vec<PathBuf>>>,
    /// Nome da thread que abriu o pacote (o SHA-256 e o `open` não podem rodar na thread de UI).
    opened_on: Arc<Mutex<Vec<Option<String>>>>,
    results: Mutex<Vec<Result<(), InstallError>>>,
}

impl Confirming {
    fn new(results: Vec<Result<(), InstallError>>) -> Self {
        Self {
            installs: Arc::default(),
            aborts: Arc::default(),
            opened: Arc::default(),
            opened_on: Arc::default(),
            results: Mutex::new(results),
        }
    }
}

impl Installer for Confirming {
    fn is_supported(&self) -> bool {
        true
    }
    fn platform(&self) -> Option<PlatformKey> {
        Some(PlatformKey::MacosAarch64Pkg)
    }
    fn requires_confirmation(&self) -> bool {
        true
    }
    fn install(&self, update: &updater_net::round::VerifiedUpdate) -> Result<(), InstallError> {
        self.installs.fetch_add(1, Ordering::SeqCst);
        assert_eq!(update.platform(), PlatformKey::MacosAarch64Pkg);
        let mut results = lock(&self.results);
        if results.is_empty() {
            Ok(())
        } else {
            results.remove(0)
        }
    }
    fn abort_install(&self) {
        self.aborts.fetch_add(1, Ordering::SeqCst);
    }
    fn open_in_system_installer(&self, pkg: &Path) -> Result<(), InstallError> {
        lock(&self.opened).push(pkg.to_path_buf());
        lock(&self.opened_on).push(std::thread::current().name().map(str::to_owned));
        Ok(())
    }
}

/// Runner de produção trocado por `run_round` real com rede falsa (`needs_confirmation` ligado).
fn runner(cache: PathBuf) -> impl FnOnce() -> Runner + Send + 'static {
    move || {
        let keys = KeySet::Custom(vec![
            include_str!("../../../updater/tests/fixtures/test-public-key.txt")
                .trim()
                .to_owned(),
        ]);
        let etags = MemoryEtagStore::new();
        Box::new(move |state, trigger, auto_update| {
            let current = parse_version("0.3.0").expect("versão");
            run_round(
                &Services {
                    transport: &Net,
                    env: &Env,
                    state,
                    etags: &etags,
                    free_space: &Space,
                    keys: &keys,
                },
                &RoundParams {
                    cache_dir: &cache,
                    current_version: &current,
                    platform: Some(PlatformKey::MacosAarch64Pkg),
                    auto_update,
                    trigger,
                    needs_confirmation: true,
                    now: SystemTime::now(),
                },
            )
        })
    }
}

fn wait_for(controller: &Controller, what: &str, done: impl Fn(&UpdateView) -> bool) {
    let started = Instant::now();
    while started.elapsed() < WAIT {
        if done(&controller.view()) {
            return;
        }
        std::thread::sleep(POLL);
    }
    panic!(
        "tempo esgotado esperando {what}; visão: {:?}",
        controller.view()
    );
}

fn spawn(installer: Confirming, cache: &Path) -> Controller {
    Controller::spawn(
        Availability::Enabled,
        true,
        Box::new(installer),
        None,
        runner(cache.to_path_buf()),
    )
}

fn ready_view() -> impl Fn(&UpdateView) -> bool {
    |view| matches!(view, UpdateView::ReadyToInstall(v) if v == "0.4.0")
}

#[test]
fn rodada_automatica_baixa_e_para_em_pronta_sem_chamar_o_instalador_elevado() {
    let cache = tempfile::tempdir().expect("cache");
    let installer = Confirming::new(vec![]);
    let installs = Arc::clone(&installer.installs);
    let controller = spawn(installer, cache.path());
    wait_for(&controller, "ReadyToInstall", ready_view());
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(installs.load(Ordering::SeqCst), 0, "senha só por clique");
    assert_eq!(controller.install_ready_version().as_deref(), Some("0.4.0"));
    assert!(
        UpdateLock::try_acquire(cache.path()).expect("io").is_some(),
        "esperando o clique, nenhuma trava fica presa"
    );
}

#[test]
fn clique_pega_a_trava_de_novo_instala_e_oferece_reiniciar() {
    let cache = tempfile::tempdir().expect("cache");
    let installer = Confirming::new(vec![Ok(())]);
    let installs = Arc::clone(&installer.installs);
    let controller = spawn(installer, cache.path());
    wait_for(&controller, "ReadyToInstall", ready_view());

    controller.install_ready();

    wait_for(
        &controller,
        "Restart",
        |v| matches!(v, UpdateView::Restart(version) if version == "0.4.0"),
    );
    assert_eq!(installs.load(Ordering::SeqCst), 1);
    assert_eq!(controller.install_ready_version(), None);
}

#[test]
fn senha_cancelada_volta_a_pronta_e_nao_reaparece_sozinha() {
    let cache = tempfile::tempdir().expect("cache");
    let installer = Confirming::new(vec![Err(InstallError::Cancelled)]);
    let installs = Arc::clone(&installer.installs);
    let controller = spawn(installer, cache.path());
    wait_for(&controller, "ReadyToInstall", ready_view());

    controller.install_ready();
    wait_for(&controller, "Cancelled", |v| {
        matches!(v, UpdateView::Cancelled(_))
    });
    assert_eq!(installs.load(Ordering::SeqCst), 1);

    // o aviso é passageiro: some e a versão segue pronta, sem novo diálogo
    controller.dismiss_transient();
    wait_for(&controller, "pronta de novo", ready_view());
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(installs.load(Ordering::SeqCst), 1, "nenhum diálogo sozinho");

    // e um novo clique instala
    controller.install_ready();
    wait_for(&controller, "Restart", |v| {
        matches!(v, UpdateView::Restart(_))
    });
    assert_eq!(installs.load(Ordering::SeqCst), 2);
}

#[test]
fn cancelar_preserva_a_pendencia_de_reinicio_e_o_reiniciar_segue_disponivel() {
    let cache = tempfile::tempdir().expect("cache");
    let installer = Confirming::new(vec![Err(InstallError::Cancelled)]);
    let controller = spawn(installer, cache.path());
    wait_for(&controller, "ReadyToInstall", ready_view());
    lock(&controller.shared.state)
        .restore_pending(parse_version("0.3.5").expect("versão"))
        .expect("pendente");
    assert_eq!(controller.restart_ready().as_deref(), Some("0.3.5"));

    controller.install_ready();
    wait_for(&controller, "Cancelled", |v| {
        matches!(v, UpdateView::Cancelled(_))
    });

    assert_eq!(controller.restart_ready().as_deref(), Some("0.3.5"));
}

#[test]
fn falha_de_elevacao_oferece_abrir_o_pacote_no_instalador_do_sistema() {
    let cache = tempfile::tempdir().expect("cache");
    let installer = Confirming::new(vec![Err(InstallError::ElevationFailed("mdm".into()))]);
    let opened = Arc::clone(&installer.opened);
    let opened_on = Arc::clone(&installer.opened_on);
    let controller = spawn(installer, cache.path());
    wait_for(&controller, "ReadyToInstall", ready_view());

    controller.install_ready();
    wait_for(&controller, "falha com fallback", |v| {
        *v == UpdateView::InstallFailed(InstallFailure::CanOpenInstaller)
    });
    controller.open_package_in_installer();

    // assíncrono: o trabalho (SHA-256 do pacote + `open`) é do worker, nunca da thread de UI
    wait_for(&controller, "aviso dispensado", |v| {
        !matches!(v, UpdateView::InstallFailed(_))
    });
    let opened = lock(&opened).clone();
    assert_eq!(opened.len(), 1);
    assert!(opened[0].ends_with("0.4.0/db-modeling-macos-arm64.pkg"));
    assert_eq!(
        lock(&opened_on).clone(),
        vec![Some(crate::constants::UPDATER_THREAD_NAME.to_owned())]
    );
}

#[test]
fn instalador_que_sai_com_zero_mas_versao_velha_e_falha_sem_reiniciar() {
    let cache = tempfile::tempdir().expect("cache");
    let installer = Confirming::new(vec![Err(InstallError::VersionUnchanged("0.9.0".into()))]);
    let controller = spawn(installer, cache.path());
    wait_for(&controller, "ReadyToInstall", ready_view());

    controller.install_ready();

    wait_for(&controller, "versão inalterada", |v| {
        *v == UpdateView::InstallFailed(InstallFailure::VersionUnchanged)
    });
    assert_eq!(controller.restart_ready(), None, "sem Reiniciar");
}

#[test]
fn versao_pronta_esperando_o_clique_por_dias_sobrevive_a_limpeza_das_rodadas() {
    let cache = tempfile::tempdir().expect("cache");
    let controller = spawn(Confirming::new(vec![]), cache.path());
    wait_for(&controller, "ReadyToInstall", ready_view());
    let cached = lock(&controller.shared.inner)
        .ready
        .clone()
        .expect("pronta");
    let dir = cached.path().parent().expect("pasta").to_path_buf();
    let file_time = std::fs::metadata(cached.path())
        .expect("stat")
        .modified()
        .expect("mtime");
    // dois dias esperando: a pasta passa do limite de 24 h da limpeza de órfãos
    set_dir_mtime(&dir, SystemTime::now() - Duration::from_hours(48));

    controller.check_now(); // a rodada manual varre órfãos logo no início

    let started = Instant::now();
    loop {
        let age = SystemTime::now()
            .duration_since(
                std::fs::metadata(&dir)
                    .expect("a pasta continua lá")
                    .modified()
                    .expect("mtime"),
            )
            .unwrap_or_default();
        if age < Duration::from_secs(60) {
            break;
        }
        assert!(started.elapsed() < WAIT, "pasta não foi renovada");
        std::thread::sleep(POLL);
    }
    wait_for(&controller, "pronta de novo", ready_view());
    let after = std::fs::metadata(cached.path())
        .expect("stat")
        .modified()
        .expect("mtime");
    assert_eq!(
        after, file_time,
        "o arquivo do cache foi reaproveitado, não baixado de novo"
    );
}

#[test]
fn instalar_sem_versao_pronta_nao_faz_nada() {
    let controller = bare_controller_for_confirm();
    controller.install_ready();
    assert!(!lock(&controller.shared.inner).install_pending);
}

fn bare_controller_for_confirm() -> Controller {
    Controller {
        shared: Arc::new(Shared::new(Availability::Enabled, false)),
        installer: Arc::new(Confirming::new(vec![])),
    }
}

#[test]
fn rodada_que_entrega_instalacao_direta_com_instalador_de_confirmacao_nunca_instala() {
    // defesa em profundidade: mesmo um runner que devolva `Ready`, o elevado não é chamado
    let cache = tempfile::tempdir().expect("cache");
    let installer = Confirming::new(vec![]);
    let installs = Arc::clone(&installer.installs);
    let cache_path = cache.path().to_path_buf();
    let controller = Controller::spawn(
        Availability::Enabled,
        true,
        Box::new(installer),
        None,
        move || {
            let keys = KeySet::Custom(vec![
                include_str!("../../../updater/tests/fixtures/test-public-key.txt")
                    .trim()
                    .to_owned(),
            ]);
            let etags = MemoryEtagStore::new();
            Box::new(move |state, trigger, auto_update| {
                let current = parse_version("0.3.0").expect("versão");
                run_round(
                    &Services {
                        transport: &Net,
                        env: &Env,
                        state,
                        etags: &etags,
                        free_space: &Space,
                        keys: &keys,
                    },
                    &RoundParams {
                        cache_dir: &cache_path,
                        current_version: &current,
                        platform: Some(PlatformKey::MacosAarch64Pkg),
                        auto_update,
                        trigger,
                        needs_confirmation: false, // runner "errado"
                        now: SystemTime::now(),
                    },
                )
            })
        },
    );
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(installs.load(Ordering::SeqCst), 0);
    drop(controller);
}

#[test]
fn drop_do_controlador_encerra_o_filho_do_instalador() {
    let cache = tempfile::tempdir().expect("cache");
    let installer = Confirming::new(vec![]);
    let aborts = Arc::clone(&installer.aborts);
    let controller = spawn(installer, cache.path());
    assert_eq!(aborts.load(Ordering::SeqCst), 0);
    drop(controller);
    assert_eq!(aborts.load(Ordering::SeqCst), 1);
}

#[test]
fn instalando_com_senha_mostra_aguardando_a_senha() {
    let shared = Shared::new(Availability::Enabled, false).with_password_install(true);
    {
        let mut state = lock(&shared.state);
        state.begin_check(Trigger::Automatic).expect("begin");
        state
            .found_update(parse_version("0.4.0").expect("v"))
            .expect("found");
        state.download_verified_needs_confirmation().expect("ready");
        state.confirm_install().expect("confirm");
    }
    assert_eq!(shared.view(), UpdateView::AwaitingPassword);
}

// ---- passos puros ----

#[test]
fn instalar_pedido_pelo_usuario_vem_antes_da_checagem_manual_mas_depois_de_encerrar() {
    let base = StepInput {
        shutdown: false,
        open_installer_pending: true,
        install_pending: true,
        manual_pending: true,
        auto_enabled: true,
        until_due: Duration::ZERO,
    };
    assert_eq!(next_step(base), Step::Install);
    assert_eq!(
        next_step(StepInput {
            shutdown: true,
            ..base
        }),
        Step::Stop
    );
    // abrir o pacote no Installer (fallback) só depois de uma instalação pedida, antes de checar
    assert_eq!(
        next_step(StepInput {
            install_pending: false,
            ..base
        }),
        Step::OpenInstaller
    );
}

#[test]
fn cancelar_preserva_pendencia_no_settle_e_volta_a_ready() {
    let mut state = updater::state::UpdateState::new();
    state.begin_check(Trigger::Automatic).expect("b");
    state
        .found_update(parse_version("0.4.0").expect("v"))
        .expect("f");
    state.download_verified().expect("d");
    state.installed().expect("i");
    state.begin_check(Trigger::Automatic).expect("b");
    state
        .found_update(parse_version("0.5.0").expect("v"))
        .expect("f");
    state.download_verified_needs_confirmation().expect("ready");
    state.confirm_install().expect("confirm");
    let state = Mutex::new(state);

    assert!(!settle_install(&state, &Err(InstallError::Cancelled)));

    let state = lock(&state);
    assert!(matches!(
        state.status(),
        updater::state::UpdateStatus::ReadyToInstall(_)
    ));
    assert_eq!(
        state.pending().map(ToString::to_string).as_deref(),
        Some("0.4.0")
    );
}

/// Estado com `0.4.0` instalada (aguardando reinício) e `0.5.0` confirmada, instalando.
fn installing_with_pending() -> Mutex<updater::state::UpdateState> {
    let mut state = updater::state::UpdateState::new();
    state.begin_check(Trigger::Automatic).expect("b");
    state
        .found_update(parse_version("0.4.0").expect("v"))
        .expect("f");
    state.download_verified().expect("d");
    state.installed().expect("i");
    state.begin_check(Trigger::Automatic).expect("b");
    state
        .found_update(parse_version("0.5.0").expect("v"))
        .expect("f");
    state.download_verified_needs_confirmation().expect("ready");
    state.confirm_install().expect("confirm");
    Mutex::new(state)
}

#[test]
fn falha_antes_do_installer_tocar_no_disco_preserva_a_pendencia() {
    for error in [
        InstallError::ElevationFailed("mdm".into()),
        InstallError::Refused("sha".into()),
    ] {
        let state = installing_with_pending();
        assert!(!settle_install(&state, &Err(error)));
        let state = lock(&state);
        assert_eq!(
            state.pending().map(ToString::to_string).as_deref(),
            Some("0.4.0"),
            "o disco não foi tocado"
        );
        assert_eq!(state.ready(), None, "sem restaurar a pronta");
        assert!(!state.is_busy());
    }
}

#[test]
fn falha_depois_do_installer_rodar_invalida_a_pendencia() {
    for error in [
        InstallError::InstallerFailed("12".into()),
        InstallError::VersionUnchanged("0.9.0".into()),
        InstallError::Failed("x".into()),
    ] {
        let state = installing_with_pending();
        assert!(!settle_install(&state, &Err(error)));
        assert_eq!(lock(&state).pending(), None);
    }
}

#[test]
fn senha_negada_pelo_sistema_nao_tira_o_reiniciar_da_versao_ja_instalada() {
    let cache = tempfile::tempdir().expect("cache");
    let installer = Confirming::new(vec![Err(InstallError::ElevationFailed("mdm".into()))]);
    let controller = spawn(installer, cache.path());
    wait_for(&controller, "ReadyToInstall", ready_view());
    lock(&controller.shared.state)
        .restore_pending(parse_version("0.3.5").expect("versão"))
        .expect("pendente");

    controller.install_ready();
    wait_for(&controller, "falha com fallback", |v| {
        *v == UpdateView::InstallFailed(InstallFailure::CanOpenInstaller)
    });

    assert_eq!(controller.restart_ready().as_deref(), Some("0.3.5"));
}

#[test]
fn avisos_da_instalacao() {
    let notice = |outcome: Result<(), InstallError>, confirming: bool| {
        worker::notice_for(&outcome, "0.4.0", confirming)
    };
    assert_eq!(notice(Ok(()), true), None);
    assert_eq!(
        notice(Err(InstallError::Cancelled), true),
        Some(UpdateNotice::Cancelled("0.4.0".into()))
    );
    assert_eq!(
        notice(Err(InstallError::ElevationFailed("x".into())), true),
        Some(UpdateNotice::InstallFailed(
            InstallFailure::CanOpenInstaller
        ))
    );
    assert_eq!(
        notice(Err(InstallError::VersionUnchanged("x".into())), true),
        Some(UpdateNotice::InstallFailed(
            InstallFailure::VersionUnchanged
        ))
    );
    // falha comum: visível só se foi o usuário que clicou (instalador com confirmação)
    assert_eq!(
        notice(Err(InstallError::Failed("x".into())), true),
        Some(UpdateNotice::InstallFailed(InstallFailure::Generic))
    );
    assert_eq!(notice(Err(InstallError::Failed("x".into())), false), None);
    assert_eq!(
        notice(Err(InstallError::InstallerFailed("12".into())), true),
        Some(UpdateNotice::InstallFailed(
            InstallFailure::CanOpenInstaller
        ))
    );
    // integridade: falha visível, mas sem oferecer abrir o pacote
    assert_eq!(
        notice(Err(InstallError::Refused("sha".into())), true),
        Some(UpdateNotice::InstallFailed(InstallFailure::Generic))
    );
}

// ---- D6: limpeza do cache sem rodada ----

fn old_entry(cache: &Path) -> PathBuf {
    let updates = updater::lock::updates_dir(cache);
    std::fs::create_dir_all(&updates).expect("updates");
    let old = updates.join("0.5.0");
    std::fs::create_dir_all(&old).expect("dir");
    std::fs::write(old.join("x.dmg"), b"x").expect("arquivo");
    let when = SystemTime::now() - Duration::from_hours(48);
    set_dir_mtime(&old, when);
    old
}

#[test]
fn sem_rodada_prevista_versoes_antigas_sao_removidas() {
    let cache = tempfile::tempdir().expect("cache");
    let old = old_entry(cache.path());
    assert!(sweep_idle_cache(cache.path(), SystemTime::now()).is_some_and(|n| n >= 1));
    assert!(!old.exists());
}

#[test]
fn com_a_trava_ocupada_nada_e_removido() {
    let cache = tempfile::tempdir().expect("cache");
    let old = old_entry(cache.path());
    let held = UpdateLock::try_acquire(cache.path())
        .expect("io")
        .expect("trava");
    assert_eq!(sweep_idle_cache(cache.path(), SystemTime::now()), None);
    assert!(old.exists(), "outra instância baixando: nada é apagado");
    drop(held);
}

#[test]
fn quando_a_limpeza_na_abertura_vale() {
    assert!(no_round_planned(
        &Availability::Disabled(updater::policy::DisabledReason::SystemManaged),
        true
    ));
    assert!(no_round_planned(
        &Availability::InstallerUnsupported("x"),
        true
    ));
    assert!(no_round_planned(&Availability::Enabled, false));
    assert!(!no_round_planned(&Availability::Enabled, true));
}

#[test]
fn worker_limpa_o_cache_na_abertura_so_sem_rodada() {
    let cache = tempfile::tempdir().expect("cache");
    let old = old_entry(cache.path());
    // rodada prevista (ativo + automática ligada): não mexe
    let shared = Shared::new(Availability::Enabled, true);
    worker::sweep_when_no_round(&shared, Some(cache.path()));
    assert!(old.exists());
    // instalador não suportado: limpa
    let shared = Shared::new(Availability::InstallerUnsupported("x"), true);
    worker::sweep_when_no_round(&shared, Some(cache.path()));
    assert!(!old.exists());
}

#[test]
fn rodada_falsa_nao_e_chamada_quando_a_instalacao_e_so_clique() {
    // o `Runner` que só conta rodadas: o clique não dispara rodada nova
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let controller = Controller::spawn(
        Availability::Enabled,
        false,
        Box::new(Confirming::new(vec![])),
        None,
        move || {
            Box::new(move |_s, _t, _a| {
                counter.fetch_add(1, Ordering::SeqCst);
                RoundOutcome::UpToDate
            })
        },
    );
    controller.install_ready();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}
