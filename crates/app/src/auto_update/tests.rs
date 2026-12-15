use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use updater::platform::{PlatformKey, TargetOs};
use updater::policy::DisabledReason;
use updater::state::{Trigger, UpdateState};
use updater_net::etag::MemoryEtagStore;
use updater_net::keys::KeySet;
use updater_net::round::{RoundOutcome, RoundParams, Services, run_round};

use super::logic::*;
use super::worker::*;
use super::*;
use crate::update_install::{InstallError, UnsupportedInstaller};
use crate::updater_ui::{
    DisabledText, KEY_SYSTEM_MANAGED, KEY_UNSUPPORTED_PLATFORM, UpdateNotice, view_of,
};

const WAIT: Duration = Duration::from_secs(5);
const QUIET: Duration = Duration::from_millis(300);

fn input() -> StepInput {
    StepInput {
        shutdown: false,
        open_installer_pending: false,
        install_pending: false,
        manual_pending: false,
        auto_enabled: true,
        until_due: Duration::ZERO,
    }
}

#[test]
fn primeira_checagem_automatica_e_imediata() {
    assert_eq!(next_step(input()), Step::Run(Trigger::Automatic));
}

#[test]
fn automatica_espera_o_intervalo() {
    let hour = Duration::from_secs(3600);
    assert_eq!(
        next_step(StepInput {
            until_due: hour,
            ..input()
        }),
        Step::Wait(Some(hour))
    );
}

#[test]
fn desligada_dorme_sem_prazo_e_sem_polling() {
    assert_eq!(
        next_step(StepInput {
            auto_enabled: false,
            ..input()
        }),
        Step::Wait(None)
    );
}

#[test]
fn manual_tem_prioridade_mesmo_com_automatica_desligada() {
    assert_eq!(
        next_step(StepInput {
            manual_pending: true,
            auto_enabled: false,
            until_due: Duration::from_secs(10),
            ..input()
        }),
        Step::Run(Trigger::Manual)
    );
}

#[test]
fn encerrar_tem_prioridade_sobre_tudo() {
    assert_eq!(
        next_step(StepInput {
            shutdown: true,
            manual_pending: true,
            ..input()
        }),
        Step::Stop
    );
}

#[test]
fn suspensao_e_o_salto_do_relogio_de_parede() {
    let threshold = Duration::from_secs(30);
    assert!(detect_suspend(
        Duration::from_secs(3600),
        Duration::from_secs(10),
        threshold
    ));
    assert!(!detect_suspend(
        Duration::from_secs(12),
        Duration::from_secs(10),
        threshold
    ));
    // relógio de parede atrasado (ajuste manual) não é suspensão
    assert!(!detect_suspend(
        Duration::from_secs(1),
        Duration::from_secs(100),
        threshold
    ));
}

#[test]
fn disponibilidade_prioriza_a_razao_de_desativacao() {
    let supported = PendingInstaller {
        supported: true,
        pending: None,
    };
    assert_eq!(
        Availability::decide(None, &supported),
        Availability::Enabled
    );
    assert_eq!(
        Availability::decide(None, &UnsupportedInstaller),
        Availability::InstallerUnsupported(KEY_UNSUPPORTED_PLATFORM)
    );
    assert_eq!(
        Availability::decide(Some(DisabledReason::ProgramFiles), &UnsupportedInstaller),
        Availability::Disabled(DisabledReason::ProgramFiles)
    );
}

#[test]
fn motivo_do_instalador_aparece_no_lugar_da_acao() {
    struct Outside;
    impl Installer for Outside {
        fn is_supported(&self) -> bool {
            false
        }
        fn unsupported_note(&self) -> &'static str {
            crate::updater_ui::KEY_LINUX_NOT_TARBALL
        }
        fn install(
            &self,
            _update: &updater_net::round::VerifiedUpdate,
        ) -> Result<(), InstallError> {
            Err(InstallError::Unsupported)
        }
    }
    let availability = Availability::decide(None, &Outside);
    assert_eq!(
        availability.note(),
        Some(DisabledText::Key(crate::updater_ui::KEY_LINUX_NOT_TARBALL))
    );
}

#[test]
fn cache_por_sistema() {
    let vars = |pairs: &'static [(&'static str, &'static str)]| {
        move |name: &str| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| OsString::from(value))
        }
    };
    assert_eq!(
        cache_dir_with(TargetOs::Linux, &vars(&[("HOME", "/home/u")])),
        Some(PathBuf::from("/home/u/.cache"))
    );
    assert_eq!(
        cache_dir_with(
            TargetOs::Linux,
            &vars(&[("HOME", "/home/u"), ("XDG_CACHE_HOME", "/x")])
        ),
        Some(PathBuf::from("/x"))
    );
    assert_eq!(
        cache_dir_with(TargetOs::Linux, &vars(&[("XDG_CACHE_HOME", "")])),
        None
    );
    assert_eq!(
        cache_dir_with(TargetOs::MacOs, &vars(&[("HOME", "/Users/u")])),
        Some(PathBuf::from("/Users/u/Library/Caches"))
    );
    assert_eq!(
        cache_dir_with(TargetOs::Windows, &vars(&[("LOCALAPPDATA", "C:\\L")])),
        Some(PathBuf::from("C:\\L"))
    );
    assert_eq!(cache_dir_with(TargetOs::Windows, &vars(&[])), None);
}

/// Controlador sem thread, só para exercitar o estado compartilhado.
fn bare_controller(shared: Shared) -> Controller {
    Controller {
        shared: Arc::new(shared),
        installer: Arc::new(UnsupportedInstaller),
    }
}

fn installing_state(trigger: Trigger) -> Mutex<UpdateState> {
    let mut state = UpdateState::new();
    state.begin_check(trigger).expect("begin");
    state
        .found_update(parse_version("0.4.0").expect("versão"))
        .expect("found");
    state.download_verified().expect("download");
    Mutex::new(state)
}

#[test]
fn instalacao_ok_vira_reiniciar() {
    let state = installing_state(Trigger::Automatic);
    assert!(settle_install(&state, &Ok(())));
    assert_eq!(
        view_of(lock(&state).status(), None),
        UpdateView::Restart("0.4.0".to_owned())
    );
}

#[test]
fn falha_na_instalacao_e_silenciosa_se_automatica_e_visivel_se_manual() {
    let automatic = installing_state(Trigger::Automatic);
    assert!(!settle_install(&automatic, &Err(InstallError::Unsupported)));
    assert_eq!(view_of(lock(&automatic).status(), None), UpdateView::Hidden);

    let manual = installing_state(Trigger::Manual);
    assert!(!settle_install(&manual, &Err(InstallError::Unsupported)));
    assert_eq!(view_of(lock(&manual).status(), None), UpdateView::Failed);
}

#[test]
fn retomada_de_suspensao_refaz_a_rodada_manual_em_andamento() {
    let shared = Shared::new(Availability::Enabled, false);
    {
        let mut state = lock(&shared.state);
        state.begin_check(Trigger::Manual).expect("begin");
    }
    shared.on_resume();
    assert!(lock(&shared.inner).manual_pending);
    assert_eq!(shared.view(), UpdateView::Hidden);
}

#[test]
fn retomada_de_suspensao_antecipa_a_automatica_e_ignora_instalacao() {
    let shared = Shared::new(Availability::Enabled, true);
    lock(&shared.state)
        .begin_check(Trigger::Automatic)
        .expect("begin");
    shared.on_resume();
    assert!(lock(&shared.inner).force_due);

    // instalando: a fase de disco não reinicia
    let shared = Shared::new(Availability::Enabled, true);
    *lock(&shared.state) = installing_state(Trigger::Automatic)
        .into_inner()
        .expect("state");
    shared.on_resume();
    assert!(!lock(&shared.inner).force_due);
    assert_eq!(shared.view(), UpdateView::Installing);
}

#[test]
fn manual_durante_operacao_em_andamento_e_ignorado() {
    let shared = Shared::new(Availability::Enabled, true);
    lock(&shared.state)
        .begin_check(Trigger::Automatic)
        .expect("begin");
    shared.check_now();
    assert!(!lock(&shared.inner).manual_pending);
}

#[test]
fn manual_desativado_mostra_a_razao_sem_pedir_rodada() {
    let shared = Shared::new(
        Availability::Disabled(DisabledReason::Env("use o apt".to_owned())),
        true,
    );
    shared.check_now();
    assert!(!lock(&shared.inner).manual_pending);
    assert_eq!(
        shared.view(),
        UpdateView::Disabled(DisabledText::Verbatim("use o apt".to_owned()))
    );
}

#[test]
fn manual_em_instalacao_gerenciada_pelo_sistema_nao_pede_rodada_nem_acessa_a_rede() {
    // Bundle do `.pkg` (`root:wheel`): a política desativa antes de qualquer rede.
    let shared = Shared::new(Availability::Disabled(DisabledReason::SystemManaged), true);
    shared.check_now();
    assert!(
        !lock(&shared.inner).manual_pending,
        "sem pedido de rodada, o worker não chama o runner"
    );
    assert_eq!(
        shared.view(),
        UpdateView::Disabled(DisabledText::Key(KEY_SYSTEM_MANAGED))
    );
}

#[test]
fn aviso_passageiro_so_e_dispensado_enquanto_estiver_na_tela() {
    let controller = bare_controller(Shared::new(Availability::Enabled, true));
    {
        let mut state = lock(&controller.shared.state);
        state.begin_check(Trigger::Manual).expect("begin");
        state.no_update().expect("no update");
    }
    assert_eq!(controller.view(), UpdateView::UpToDate);
    controller.dismiss_transient();
    assert_eq!(controller.view(), UpdateView::Hidden);

    // checagem nova em andamento não é apagada pelo temporizador antigo
    lock(&controller.shared.state)
        .begin_check(Trigger::Manual)
        .expect("begin");
    controller.dismiss_transient();
    assert_eq!(controller.view(), UpdateView::Checking);
}

#[test]
fn aviso_de_outra_instancia_some_pelo_temporizador_e_falha_ao_reiniciar_nao() {
    let controller = bare_controller(Shared::new(Availability::Enabled, true));
    controller
        .shared
        .set_notice(Some(UpdateNotice::AnotherInstance));
    assert_eq!(controller.view(), UpdateView::AnotherInstance);
    controller.dismiss_transient();
    assert_eq!(controller.view(), UpdateView::Hidden);

    controller.report_restart_failed();
    controller.dismiss_transient();
    assert_eq!(controller.view(), UpdateView::RestartFailed);
}

#[test]
fn aviso_de_falha_ao_reiniciar_e_dispensavel() {
    let controller = bare_controller(Shared::new(Availability::Enabled, true));
    controller.report_restart_failed();
    assert_eq!(controller.view(), UpdateView::RestartFailed);
    controller.dismiss();
    assert_eq!(controller.view(), UpdateView::Hidden);
}

// ---- thread real com rodada falsa ----

fn fake_controller(
    availability: Availability,
    auto_update: bool,
) -> (Controller, Receiver<Trigger>) {
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let controller = Controller::spawn(
        availability,
        auto_update,
        Box::new(UnsupportedInstaller),
        None,
        move || {
            Box::new(move |_state, trigger, _auto| {
                let _ = lock(&tx).send(trigger);
                RoundOutcome::UpToDate
            })
        },
    );
    (controller, rx)
}

#[test]
fn thread_roda_a_primeira_checagem_na_hora() {
    let (_controller, rx) = fake_controller(Availability::Enabled, true);
    assert_eq!(rx.recv_timeout(WAIT), Ok(Trigger::Automatic));
    // e só de novo daqui a 1 h: nada mais chega
    assert!(rx.recv_timeout(QUIET).is_err());
}

#[test]
fn automatica_desligada_nao_toca_na_rede_mas_a_manual_roda() {
    let (controller, rx) = fake_controller(Availability::Enabled, false);
    assert!(rx.recv_timeout(QUIET).is_err());
    controller.check_now();
    assert_eq!(rx.recv_timeout(WAIT), Ok(Trigger::Manual));
}

#[test]
fn ligar_a_automatica_dispara_a_checagem() {
    let (controller, rx) = fake_controller(Availability::Enabled, false);
    assert!(rx.recv_timeout(QUIET).is_err());
    controller.set_auto_update(true);
    assert_eq!(rx.recv_timeout(WAIT), Ok(Trigger::Automatic));
}

#[test]
fn desativado_nunca_roda_nem_manual() {
    let (controller, rx) = fake_controller(
        Availability::InstallerUnsupported(KEY_UNSUPPORTED_PLATFORM),
        true,
    );
    controller.check_now();
    assert!(rx.recv_timeout(QUIET).is_err());
    assert!(matches!(controller.view(), UpdateView::Disabled(_)));
}

#[test]
fn ui_e_avisada_por_canal_sem_polling() {
    let (controller, rx) = fake_controller(Availability::Enabled, false);
    let mut changes = controller.subscribe();
    controller.check_now();
    assert_eq!(rx.recv_timeout(WAIT), Ok(Trigger::Manual));
    assert!(changes.has_changed().expect("canal aberto"));
    changes.mark_changed();
}

/// Instalador falso que anuncia uma instalação pendente na abertura.
struct PendingInstaller {
    supported: bool,
    pending: Option<&'static str>,
}

impl Installer for PendingInstaller {
    fn is_supported(&self) -> bool {
        self.supported
    }

    fn install(&self, _update: &updater_net::round::VerifiedUpdate) -> Result<(), InstallError> {
        Err(InstallError::Unsupported)
    }

    fn pending_version(&self) -> Option<String> {
        self.pending.map(str::to_owned)
    }
}

fn pending_controller(installer: PendingInstaller) -> Controller {
    Controller::spawn(
        Availability::Enabled,
        false,
        Box::new(installer),
        None,
        || Box::new(|_state, _trigger, _auto| RoundOutcome::UpToDate),
    )
}

#[test]
fn instalacao_pendente_na_abertura_vira_reiniciar_para_atualizar() {
    let controller = pending_controller(PendingInstaller {
        supported: true,
        pending: Some("0.9.0"),
    });
    assert_eq!(controller.restart_ready().as_deref(), Some("0.9.0"));
    assert!(matches!(controller.view(), UpdateView::Restart(_)));
}

#[test]
fn flag_sem_versao_legivel_usa_a_versao_em_execucao() {
    let controller = pending_controller(PendingInstaller {
        supported: true,
        pending: Some(""),
    });
    assert_eq!(
        controller.restart_ready().as_deref(),
        Some(env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn sem_pendencia_ou_sem_instalador_abre_em_repouso() {
    for installer in [
        PendingInstaller {
            supported: true,
            pending: None,
        },
        PendingInstaller {
            supported: false,
            pending: Some("0.9.0"),
        },
    ] {
        let controller = pending_controller(installer);
        assert_eq!(controller.restart_ready(), None);
        assert!(matches!(controller.view(), UpdateView::Hidden));
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end auto-update install verification test with fixture transport"
)]
fn install_recalcula_hash_antes_de_chamar_instalador_e_grava_aviso() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use updater::constants::{MANIFEST_SIGNATURE_URL, MANIFEST_URL};
    use updater::policy::PolicyEnv;
    use updater::transport::{Fetched, Transport, TransportError};

    struct FixtureEnv;
    impl PolicyEnv for FixtureEnv {
        fn var(&self, _name: &str) -> Option<String> {
            None
        }
        fn target_os(&self) -> Option<TargetOs> {
            Some(TargetOs::Linux)
        }
        fn app_dir(&self) -> Option<PathBuf> {
            Some(PathBuf::from("/home/u/.local/db-modeling.app"))
        }
        fn canonicalize(&self, path: &std::path::Path) -> Option<PathBuf> {
            Some(path.to_path_buf())
        }
        fn is_writable(&self, _dir: &std::path::Path) -> bool {
            true
        }
        fn tree_updatable(&self, _root: &std::path::Path) -> bool {
            true
        }
        fn owned_by_current_user(&self, _path: &std::path::Path) -> bool {
            true
        }
    }

    struct FixtureTransport;
    impl Transport for FixtureTransport {
        fn get(
            &self,
            url: &str,
            _etag: Option<&str>,
            _max: u64,
        ) -> Result<Fetched, TransportError> {
            let bytes = match url {
                MANIFEST_URL => include_str!("../../../updater/tests/fixtures/latest.json")
                    .replace("\r\n", "\n")
                    .into_bytes(),
                MANIFEST_SIGNATURE_URL => {
                    include_str!("../../../updater/tests/fixtures/latest.json.sig")
                        .replace("\r\n", "\n")
                        .into_bytes()
                }
                other => panic!("url inesperada: {other}"),
            };
            Ok(Fetched::Body { bytes, etag: None })
        }
        fn download(
            &self,
            _url: &str,
            dest: &std::path::Path,
            _max: u64,
        ) -> Result<(), TransportError> {
            // O SHA-256 de `"tarball fictício do linux\n"` é o da fixture `latest.json`.
            std::fs::write(dest, "tarball fictício do linux\n").unwrap();
            Ok(())
        }
    }

    struct UnlimitedSpace;
    impl updater_net::fetch::FreeSpace for UnlimitedSpace {
        fn available(&self, _dir: &std::path::Path) -> std::io::Result<u64> {
            Ok(u64::MAX)
        }
    }

    struct CountingInstaller(Arc<AtomicUsize>);
    impl Installer for CountingInstaller {
        fn is_supported(&self) -> bool {
            true
        }
        fn install(
            &self,
            _update: &updater_net::round::VerifiedUpdate,
        ) -> Result<(), InstallError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    let test_pub = include_str!("../../../updater/tests/fixtures/test-public-key.txt").trim();
    let keys = KeySet::Custom(vec![test_pub.to_owned()]);
    let dir = tempfile::tempdir().expect("tempdir");

    let make_ready = |cache_sub: &str| {
        let shared = Shared::new(Availability::Enabled, true);
        let cache = dir.path().join(cache_sub);
        let etags = MemoryEtagStore::new();
        let services = Services {
            transport: &FixtureTransport,
            env: &FixtureEnv,
            state: &shared.state,
            etags: &etags,
            free_space: &UnlimitedSpace,
            keys: &keys,
        };
        let current = parse_version("0.3.0").unwrap();
        let outcome = run_round(
            &services,
            &RoundParams {
                cache_dir: &cache,
                current_version: &current,
                platform: Some(PlatformKey::LinuxX86_64),
                auto_update: true,
                trigger: Trigger::Manual,
                needs_confirmation: false,
                now: SystemTime::now(),
            },
        );
        let RoundOutcome::Ready(update) = outcome else {
            panic!("esperava Ready, veio {outcome:?}");
        };
        (shared, update)
    };

    // (a) Caminho feliz: recheck passa, instalador é chamado e update-notice.txt é gravado.
    let (shared_ok, update_ok) = make_ready("cache-ok");
    let calls = Arc::new(AtomicUsize::new(0));
    let config_dir = dir.path().join("config");
    std::fs::create_dir_all(&config_dir).unwrap();
    install_in(
        &shared_ok,
        &CountingInstaller(Arc::clone(&calls)),
        update_ok,
        Some(&config_dir),
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        view_of(lock(&shared_ok.state).status(), None),
        UpdateView::Restart("0.4.0".to_owned())
    );
    let saved = crate::update_notice::take(&config_dir, "0.4.0").expect("aviso gravado");
    assert_eq!(saved.version, "0.4.0");

    // (b) Artefato adulterado entre o download e a instalação: recheck barra antes do instalador.
    let (shared_bad, update_bad) = make_ready("cache-bad");
    std::fs::write(update_bad.path(), b"adulterado-depois-do-download").unwrap();
    let calls_bad = Arc::new(AtomicUsize::new(0));
    install_in(
        &shared_bad,
        &CountingInstaller(Arc::clone(&calls_bad)),
        update_bad,
        Some(&config_dir),
    );
    assert_eq!(calls_bad.load(Ordering::SeqCst), 0);
    assert_eq!(
        view_of(lock(&shared_bad.state).status(), None),
        UpdateView::Failed
    );
    assert!(crate::update_notice::take(&config_dir, "0.4.0").is_none());
}
