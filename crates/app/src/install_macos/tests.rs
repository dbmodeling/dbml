use std::cell::RefCell;

use super::*;
use crate::constants::macos_update::STDERR_MAX_CHARS;

const MOUNT: &str = "/tmp/dbm/DB Modeling";
const APP: &str = "/tmp/dbm/DB Modeling/DB Modeling.app";
const BUNDLE: &str = "/Applications/DB Modeling.app";
const TEAM: &str = "ABCDE12345";

fn plist(mount: Option<&str>) -> String {
    let mount_entry = mount.map_or_else(String::new, |path| {
        format!("<key>mount-point</key>\n<string>{path}</string>")
    });
    format!(
        "<?xml version=\"1.0\"?>\n<plist version=\"1.0\"><dict><key>system-entities</key><array>\
         <dict><key>content-hint</key><string>GUID_partition_scheme</string>\
         <key>dev-entry</key><string>/dev/disk4</string></dict>\
         <dict><key>dev-entry</key><string>/dev/disk4s1</string>{mount_entry}</dict>\
         </array></dict></plist>"
    )
}

/// Host falso: grava as chamadas e responde por programa/argumento.
struct Fake {
    calls: RefCell<Vec<String>>,
    app_exists: bool,
    attach: CmdOutput,
    verify_ok: bool,
    verify_installed_ok: bool,
    identity: String,
    rsync_ok: bool,
    detach_ok: bool,
}

impl Fake {
    fn new() -> Self {
        Self {
            calls: RefCell::new(Vec::new()),
            app_exists: true,
            attach: CmdOutput {
                success: true,
                code: Some(0),
                stdout: plist(Some(MOUNT)),
                stderr: String::new(),
            },
            verify_ok: true,
            verify_installed_ok: true,
            identity: format!("Executable=x\nTeamIdentifier={TEAM}\n"),
            rsync_ok: true,
            detach_ok: true,
        }
    }

    fn log(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }

    fn count(&self, prefix: &str) -> usize {
        self.log().iter().filter(|c| c.starts_with(prefix)).count()
    }

    fn first(&self, prefix: &str) -> Option<usize> {
        self.log().iter().position(|c| c.starts_with(prefix))
    }
}

fn out(success: bool, stderr: &str) -> CmdOutput {
    CmdOutput {
        success,
        code: Some(i32::from(!success)),
        stdout: String::new(),
        stderr: stderr.to_owned(),
    }
}

impl Host for Fake {
    fn run(&self, program: &str, args: &[OsString]) -> io::Result<CmdOutput> {
        let text: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().replace('\\', "/"))
            .collect();
        self.calls
            .borrow_mut()
            .push(format!("{program} {}", text.join("|")));
        Ok(match (program, text.first().map(String::as_str)) {
            ("hdiutil", Some("attach")) => self.attach.clone(),
            ("hdiutil", Some("detach")) => out(self.detach_ok, "busy"),
            ("codesign", Some("--verify")) => {
                let installed = text.last().is_some_and(|p| p == BUNDLE);
                out(
                    if installed {
                        self.verify_installed_ok
                    } else {
                        self.verify_ok
                    },
                    "invalid signature",
                )
            }
            ("codesign", Some("-d")) => out(true, &self.identity),
            ("rsync", _) => out(self.rsync_ok, "rsync: write failed"),
            _ => out(false, "inesperado"),
        })
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.app_exists && path.to_string_lossy().replace('\\', "/") == APP
    }

    fn create_private_dir(&self, path: &Path) -> io::Result<()> {
        self.calls
            .borrow_mut()
            .push(format!("mkdir {}", path.display()));
        Ok(())
    }

    fn remove_dir(&self, path: &Path) {
        self.calls
            .borrow_mut()
            .push(format!("rmdir {}", path.display()));
    }
}

fn plan(team_id: Option<&str>) -> InstallPlan<'_> {
    InstallPlan {
        dmg: Path::new("/cache/db modeling.dmg"),
        bundle: Path::new(BUNDLE),
        team_id,
        mount_root: Path::new("/tmp/dbm"),
    }
}

// ---- linhas de comando ----

#[test]
fn attach_monta_em_pasta_privada_sem_navegar() {
    let args = attach_args(Path::new("/c/a b.dmg"), Path::new("/tmp/dbm"));
    let text: Vec<_> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        text,
        [
            "attach",
            "-nobrowse",
            "-readonly",
            "-plist",
            "-mountroot",
            "/tmp/dbm",
            "/c/a b.dmg"
        ]
    );
}

#[test]
fn detach_e_sempre_forcado() {
    let args = detach_args(&OsString::from("/dev/disk4"));
    assert_eq!(args, ["detach", "-force", "/dev/disk4"].map(OsString::from));
}

#[test]
fn rsync_leva_barras_finais_exclude_e_caminhos_com_espaco_intactos() {
    let args = rsync_args(Path::new(APP), Path::new(BUNDLE));
    let expected: Vec<OsString> = [
        "-av",
        "--delete",
        "--exclude",
        "Icon?",
        "/tmp/dbm/DB Modeling/DB Modeling.app/",
        "/Applications/DB Modeling.app/",
    ]
    .map(OsString::from)
    .to_vec();
    assert_eq!(args, expected);
    // barra já existente não duplica
    assert_eq!(with_trailing_slash(Path::new("/a/")), OsString::from("/a/"));
}

#[test]
fn codesign_verify_e_identity() {
    let verify = verify_args(Path::new(APP));
    assert_eq!(
        verify,
        ["--verify", "--deep", "--strict", APP].map(OsString::from)
    );
    let identity = identity_args(Path::new(APP));
    assert_eq!(identity, ["-d", "--verbose=4", APP].map(OsString::from));
}

#[test]
fn pasta_de_montagem_leva_o_pid() {
    assert_eq!(
        mount_root_in(Path::new("/var/T"), 42),
        PathBuf::from("/var/T/db-modeling-update-42")
    );
}

// ---- plist ----

#[test]
fn plist_traz_ponto_de_montagem_e_dispositivos() {
    let attached = parse_attach_plist(&plist(Some(MOUNT)));
    assert_eq!(attached.mount_point, Some(PathBuf::from(MOUNT)));
    assert_eq!(attached.dev_entries, ["/dev/disk4", "/dev/disk4s1"]);
    assert_eq!(attached.detach_target(), Some(OsString::from(MOUNT)));
}

#[test]
fn plist_sem_ponto_de_montagem_desmonta_pelo_dispositivo() {
    let attached = parse_attach_plist(&plist(None));
    assert_eq!(attached.mount_point, None);
    assert_eq!(attached.detach_target(), Some(OsString::from("/dev/disk4")));
}

#[test]
fn plist_desescapa_xml_e_ignora_lixo() {
    let xml = "<key>mount-point</key>\n\t<string>/t/A &amp; B &lt;1&gt;</string>";
    assert_eq!(
        parse_attach_plist(xml).mount_point,
        Some(PathBuf::from("/t/A & B <1>"))
    );
    let empty = parse_attach_plist("lixo <key>mount-point</key><string></string>");
    assert_eq!(empty, Attached::default());
    assert_eq!(empty.detach_target(), None);
}

// ---- Team ID ----

#[test]
fn team_id_sai_da_linha_do_codesign() {
    let text =
        "Executable=/x/db-modeling\nIdentifier=com.dbmodeling.app\nTeamIdentifier=ABCDE12345\n";
    assert_eq!(parse_team_identifier(text).as_deref(), Some("ABCDE12345"));
    assert_eq!(parse_team_identifier("TeamIdentifier=not set"), None);
    assert_eq!(parse_team_identifier("TeamIdentifier="), None);
    assert_eq!(parse_team_identifier("sem nada"), None);
}

#[test]
fn decisao_do_team_id() {
    assert_eq!(check_team(None, Some("X")), TeamCheck::Skip);
    assert_eq!(check_team(None, None), TeamCheck::Skip);
    assert_eq!(check_team(Some(TEAM), Some(TEAM)), TeamCheck::Match);
    assert_eq!(
        check_team(Some(TEAM), Some("ZZZZZ99999")),
        TeamCheck::Mismatch {
            found: Some("ZZZZZ99999".into())
        }
    );
    // caixa diferente e app sem Team ID também são recusados
    assert!(matches!(
        check_team(Some(TEAM), Some("abcde12345")),
        TeamCheck::Mismatch { .. }
    ));
    assert_eq!(
        check_team(Some(TEAM), None),
        TeamCheck::Mismatch { found: None }
    );
}

#[test]
fn razao_de_desativacao_impede_instalar() {
    assert!(ensure_updatable(None).is_ok());
    for reason in [
        DisabledReason::AppTranslocation,
        DisabledReason::SystemManaged,
        DisabledReason::NotWritable,
    ] {
        assert!(matches!(
            ensure_updatable(Some(reason)),
            Err(MacosInstallError::NotUpdatable(_))
        ));
    }
}

// ---- fluxo ----

#[test]
fn build_assinado_verifica_antes_de_copiar_e_desmonta() {
    let host = Fake::new();
    run_install(&host, &plan(Some(TEAM))).expect("instala");
    let verify =
        host.first("codesign --verify|--deep|--strict|/tmp/dbm/DB Modeling/DB Modeling.app");
    let rsync = host.first("rsync");
    assert!(
        verify.is_some() && rsync.is_some() && verify < rsync,
        "{:?}",
        host.log()
    );
    // depois da cópia, o bundle instalado é conferido de novo
    assert_eq!(
        host.count("codesign --verify|--deep|--strict|/Applications/DB Modeling.app"),
        1
    );
    assert_eq!(host.count("hdiutil detach|-force|/tmp/dbm/DB Modeling"), 1);
    assert_eq!(
        host.log().last().map(String::as_str),
        Some("rmdir /tmp/dbm")
    );
}

#[test]
fn build_sem_assinatura_pula_codesign() {
    let host = Fake::new();
    run_install(&host, &plan(None)).expect("instala");
    assert_eq!(host.count("codesign"), 0);
    assert_eq!(host.count("rsync"), 1);
    assert_eq!(host.count("hdiutil detach"), 1);
}

#[test]
fn team_id_divergente_recusa_sem_copiar_e_desmonta() {
    let mut host = Fake::new();
    host.identity = "TeamIdentifier=ZZZZZ99999".into();
    let error = run_install(&host, &plan(Some(TEAM))).expect_err("recusa");
    assert!(
        matches!(error, MacosInstallError::TeamMismatch { .. }),
        "{error}"
    );
    assert!(error.to_string().contains("nada foi copiado"));
    assert_eq!(host.count("rsync"), 0);
    assert_eq!(host.count("hdiutil detach"), 1);
}

#[test]
fn app_sem_team_id_em_build_assinado_e_recusado() {
    let mut host = Fake::new();
    host.identity = "TeamIdentifier=not set".into();
    assert!(run_install(&host, &plan(Some(TEAM))).is_err());
    assert_eq!(host.count("rsync"), 0);
    assert_eq!(host.count("hdiutil detach"), 1);
}

#[test]
fn assinatura_invalida_recusa_sem_copiar_e_desmonta() {
    let mut host = Fake::new();
    host.verify_ok = false;
    let error = run_install(&host, &plan(Some(TEAM))).expect_err("recusa");
    assert!(
        matches!(error, MacosInstallError::SignatureInvalid(_)),
        "{error}"
    );
    assert_eq!(host.count("rsync"), 0);
    assert_eq!(host.count("codesign -d"), 0);
    assert_eq!(host.count("hdiutil detach"), 1);
}

#[test]
fn rsync_com_erro_desmonta_e_avisa_do_bundle_inconsistente() {
    let mut host = Fake::new();
    host.rsync_ok = false;
    let error = run_install(&host, &plan(None)).expect_err("falha");
    assert!(matches!(error, MacosInstallError::Rsync(_)), "{error}");
    assert!(error.to_string().contains("inconsistente"));
    assert_eq!(host.count("hdiutil detach"), 1);
}

#[test]
fn assinatura_quebrada_depois_da_copia_e_erro() {
    let mut host = Fake::new();
    host.verify_installed_ok = false;
    let error = run_install(&host, &plan(Some(TEAM))).expect_err("falha");
    assert!(
        matches!(error, MacosInstallError::SignatureInvalid(_)),
        "{error}"
    );
    assert_eq!(host.count("hdiutil detach"), 1);
}

#[test]
fn dmg_sem_o_app_desmonta_e_nao_copia() {
    let mut host = Fake::new();
    host.app_exists = false;
    let error = run_install(&host, &plan(None)).expect_err("falha");
    assert!(matches!(error, MacosInstallError::MissingApp(_)), "{error}");
    assert_eq!(host.count("rsync"), 0);
    assert_eq!(host.count("hdiutil detach"), 1);
}

#[test]
fn fluxo_sem_ponto_de_montagem_desmonta_pelo_dispositivo() {
    let mut host = Fake::new();
    host.attach.stdout = plist(None);
    let error = run_install(&host, &plan(None)).expect_err("falha");
    assert!(matches!(error, MacosInstallError::NoMountPoint), "{error}");
    assert_eq!(host.count("hdiutil detach|-force|/dev/disk4"), 1);
    assert_eq!(host.count("rsync"), 0);
}

#[test]
fn ponto_de_montagem_fora_do_mount_root_e_recusado_e_desmonta() {
    let mut host = Fake::new();
    host.attach.stdout = plist(Some("/Volumes/OutroVolume"));
    let error = run_install(&host, &plan(None)).expect_err("fora do mount_root");
    assert!(matches!(error, MacosInstallError::NoMountPoint), "{error}");
    assert_eq!(host.count("hdiutil detach|-force|/Volumes/OutroVolume"), 1);
    assert_eq!(host.count("rsync"), 0);
}

#[test]
fn plist_ilegivel_tenta_desmontar_o_ponto_padrao_do_volume() {
    let mut host = Fake::new();
    host.attach.stdout = "lixo".into();
    assert!(run_install(&host, &plan(None)).is_err());
    assert_eq!(host.count("hdiutil detach|-force|/tmp/dbm/DB Modeling"), 1);
}

#[test]
fn attach_que_falha_ainda_tenta_desmontar() {
    let mut host = Fake::new();
    host.attach = out(false, "hdiutil: attach failed - corrupt");
    let error = run_install(&host, &plan(None)).expect_err("falha");
    assert!(matches!(error, MacosInstallError::Attach(_)), "{error}");
    assert_eq!(host.count("hdiutil detach"), 1);
    assert_eq!(host.count("rsync"), 0);
}

#[test]
fn falha_no_detach_nao_derruba_instalacao_concluida() {
    let mut host = Fake::new();
    host.detach_ok = false;
    assert!(run_install(&host, &plan(None)).is_ok());
    assert_eq!(host.count("hdiutil detach"), 1);
}

#[test]
fn guarda_desmonta_no_drop_uma_unica_vez() {
    let host = Fake::new();
    {
        let _guard = MountGuard::new(&host, OsString::from(MOUNT));
    }
    assert_eq!(host.count("hdiutil detach"), 1);
    let mut guard = MountGuard::new(&host, OsString::from(MOUNT));
    guard.detach();
    drop(guard);
    assert_eq!(host.count("hdiutil detach"), 2);
}

#[test]
fn guarda_desmonta_mesmo_com_panico() {
    let host = Fake::new();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = MountGuard::new(&host, OsString::from(MOUNT));
        panic!("falha no meio da cópia");
    }));
    assert!(result.is_err());
    assert_eq!(host.count("hdiutil detach"), 1);
}

#[test]
fn stderr_longo_e_truncado() {
    let long = "x".repeat(STDERR_MAX_CHARS + 50);
    let text = short(&long);
    assert_eq!(text.chars().count(), STDERR_MAX_CHARS + 1);
    assert!(text.ends_with('…'));
    assert_eq!(describe(&out(false, "")), "saiu com 1");
}
