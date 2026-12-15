//! Testes do tipo `Package` (instalação elevada do `.pkg`): linhas de comando, protocolo de
//! saída, conferência pós-instalação e o fallback. Host falso: nada é executado de verdade.

use std::cell::RefCell;
use std::ffi::OsString;
use std::io;
use std::path::Path;

use updater::platform::PlatformKey;
use updater::policy::MacosInstallKind;

use super::*;
use crate::constants::macos_update::{
    APPLESCRIPT_ELEVATED_INSTALL, SHELL_ELEVATED_INSTALL, TEAM_ID_NOT_SET,
};
use crate::update_install::InstallError;

const PKG: &str = "/Users/u/Library/Caches/db-modeling/updates/0.9.1/db-modeling-macos-arm64.pkg";
const SHA: &str = "26b96bd3149957d8d2c98fb87facc4c92344e4bf1528940644cac078fbb500bd";
const TEAM: &str = "ABCDE12345";
const VERSION: &str = "0.9.1";
const PROMPT: &str = "DB Modeling quer instalar a versão 0.9.1";
const BUNDLE: &str = "/Applications/DB Modeling.app";

/// Caminho com tudo que um shell interpretaria: espaço, `'`, `"`, `$` e crase.
const NASTY_PATH: &str = "/Users/o'brien/Caches dir/a\"b$HOME`id`$(touch x).pkg";

/// Host falso: grava as chamadas e responde por programa.
struct PkgHost {
    calls: RefCell<Vec<String>>,
    osascript: io::Result<CmdOutput>,
    plist_version: Option<String>,
    receipt_version: Option<String>,
    codesign_ok: bool,
    installed_team: String,
}

fn ok_out(stdout: &str) -> CmdOutput {
    CmdOutput {
        success: true,
        code: Some(0),
        stdout: stdout.to_owned(),
        stderr: String::new(),
    }
}

impl PkgHost {
    fn new() -> Self {
        Self {
            calls: RefCell::new(Vec::new()),
            osascript: Ok(ok_out("0\n")),
            plist_version: Some(VERSION.to_owned()),
            receipt_version: Some(VERSION.to_owned()),
            codesign_ok: true,
            installed_team: TEAM.to_owned(),
        }
    }

    fn with_exit(code: &str) -> Self {
        Self {
            osascript: Ok(ok_out(&format!("{code}\n"))),
            ..Self::new()
        }
    }

    fn count(&self, prefix: &str) -> usize {
        self.calls
            .borrow()
            .iter()
            .filter(|call| call.starts_with(prefix))
            .count()
    }

    fn first(&self, prefix: &str) -> Option<usize> {
        self.calls
            .borrow()
            .iter()
            .position(|call| call.starts_with(prefix))
    }
}

impl Host for PkgHost {
    fn run(&self, program: &str, args: &[OsString]) -> io::Result<CmdOutput> {
        let text: Vec<String> = args
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        self.calls
            .borrow_mut()
            .push(format!("{program} {}", text[..text.len().min(2)].join("|")));
        Ok(match program {
            "/usr/bin/osascript" => {
                return match &self.osascript {
                    Ok(output) => Ok(output.clone()),
                    Err(error) => Err(io::Error::new(error.kind(), error.to_string())),
                };
            }
            "/usr/bin/plutil" => match &self.plist_version {
                Some(version) => ok_out(&format!("{version}\n")),
                None => CmdOutput {
                    success: false,
                    code: Some(1),
                    ..CmdOutput::default()
                },
            },
            "/usr/sbin/pkgutil" => match &self.receipt_version {
                Some(version) => ok_out(&format!(
                    "package-id: com.dbmodeling.app\nversion: {version}\nvolume: /\n"
                )),
                None => CmdOutput {
                    success: false,
                    code: Some(1),
                    ..CmdOutput::default()
                },
            },
            "codesign" if text.first().map(String::as_str) == Some("--verify") => CmdOutput {
                success: self.codesign_ok,
                code: Some(i32::from(!self.codesign_ok)),
                stderr: "invalid".into(),
                ..CmdOutput::default()
            },
            "codesign" => CmdOutput {
                success: true,
                code: Some(0),
                stderr: format!("TeamIdentifier={}\n", self.installed_team),
                ..CmdOutput::default()
            },
            "/usr/bin/open" => ok_out(""),
            _ => CmdOutput::default(),
        })
    }

    fn is_dir(&self, _path: &Path) -> bool {
        true
    }

    fn create_private_dir(&self, _path: &Path) -> io::Result<()> {
        Ok(())
    }

    fn remove_dir(&self, _path: &Path) {}
}

fn plan<'a>(team_id: Option<&'a str>, prompt: &'a str) -> PackagePlan<'a> {
    PackagePlan {
        pkg: Path::new(PKG),
        sha256: SHA,
        team_id,
        version: VERSION,
        bundle: Path::new(BUNDLE),
        prompt,
    }
}

fn install(host: &PkgHost, team_id: Option<&str>) -> Result<(), MacosInstallError> {
    run_package_install(host, &plan(team_id, PROMPT), &AbortHandle::default())
}

// ---- linha de comando do osascript ----

#[test]
fn osascript_leva_fonte_script_e_dados_como_argumentos_separados() {
    let args = osascript_args(Path::new(PKG), SHA, Some(TEAM), PROMPT);
    let expected: Vec<OsString> = [
        "-e",
        APPLESCRIPT_ELEVATED_INSTALL,
        SHELL_ELEVATED_INSTALL,
        PKG,
        SHA,
        TEAM,
        PROMPT,
    ]
    .map(OsString::from)
    .to_vec();
    assert_eq!(args, expected);
}

#[test]
fn caminho_com_espaco_aspas_cifrao_e_crase_vai_intacto_num_unico_argumento() {
    let args = osascript_args(Path::new(NASTY_PATH), SHA, None, PROMPT);
    assert_eq!(args.len(), 7);
    assert_eq!(args[3], OsString::from(NASTY_PATH));
    // o caminho nunca entra na fonte AppleScript nem no script shell
    for fixed in [APPLESCRIPT_ELEVATED_INSTALL, SHELL_ELEVATED_INSTALL] {
        assert!(!fixed.contains("o'brien") && !fixed.contains("touch x"));
    }
}

#[test]
fn prompt_com_aspas_tambem_vai_intacto() {
    let prompt = "DB Modeling \"quer\" instalar `a` $versão 1.0";
    let args = osascript_args(Path::new(PKG), SHA, Some(TEAM), prompt);
    assert_eq!(args[6], OsString::from(prompt));
}

#[test]
fn sem_team_id_o_argumento_e_vazio_e_o_script_pula_o_pkgutil() {
    let args = osascript_args(Path::new(PKG), SHA, None, PROMPT);
    assert_eq!(args[5], OsString::new());
    assert!(SHELL_ELEVATED_INSTALL.contains(r#"if [ -n "$3" ]; then"#));
}

#[test]
fn fonte_applescript_so_usa_argv_e_quoted_form() {
    let source = APPLESCRIPT_ELEVATED_INSTALL;
    for index in 1..=4 {
        assert!(
            source.contains(&format!("quoted form of item {index} of argv")),
            "item {index} sem quoted form"
        );
    }
    assert!(source.contains("with prompt (item 5 of argv)"));
    assert!(source.contains("with administrator privileges"));
    assert!(source.contains("without altering line endings"));
    // ambiente limpo e PATH só do sistema
    assert!(source.contains("/usr/bin/env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin /bin/sh -c "));
    assert!(source.contains("on error m number n"));
    assert!(source.contains("return (n as text)"));
}

#[test]
fn script_shell_tem_o_contrato_do_design() {
    let script = SHELL_ELEVATED_INSTALL;
    assert!(script.starts_with("set -eu\n"));
    assert!(script.contains("/usr/bin/mktemp -d /private/var/tmp/dbm-update.XXXXXX"));
    assert!(script.contains("trap '/bin/rm -rf \"$d\"' EXIT"));
    assert!(script.contains(r#"/bin/cp "$1" "$d/u.pkg""#));
    for (needle, code) in [("exit 10", 10), ("exit 11", 11), ("exit 12", 12)] {
        assert!(script.contains(needle), "falta a saída {code}");
    }
    // o status do `pkgutil` não pode ser engolido por um pipe, e a cadeia precisa ser
    // "Developer ID Installer"
    assert!(!script.contains("pipefail"));
    assert!(!script.contains("| /usr/bin/grep"));
    assert!(script.contains(r#"out=$(/usr/sbin/pkgutil --check-signature "$d/u.pkg") || exit 11"#));
    assert!(script.contains(r#"*"Developer ID Installer: "*"($3)"*) ;;"#));
    // a cópia vem antes da conferência (TOCTOU) e a conferência antes do installer
    let (copy, check, install) = (
        script.find("/bin/cp").expect("cp"),
        script.find("shasum").expect("shasum"),
        script.find("/usr/sbin/installer").expect("installer"),
    );
    assert!(copy < check && check < install);
}

#[test]
fn script_shell_so_chama_programas_do_sistema_por_caminho_absoluto() {
    for program in [
        "mktemp",
        "rm",
        "cp",
        "shasum",
        "cut",
        "pkgutil",
        "grep",
        "installer",
    ] {
        for (index, _) in SHELL_ELEVATED_INSTALL.match_indices(program) {
            let before = &SHELL_ELEVATED_INSTALL[..index];
            assert!(
                before.ends_with("/usr/bin/")
                    || before.ends_with("/bin/")
                    || before.ends_with("/usr/sbin/"),
                "`{program}` sem caminho absoluto em: {before:?}"
            );
        }
    }
}

// ---- protocolo de saída ----

#[test]
fn protocolo_de_saida() {
    assert_eq!(parse_elevated_exit("0"), ElevatedExit::Installed);
    assert_eq!(parse_elevated_exit(" 0\n"), ElevatedExit::Installed);
    assert_eq!(parse_elevated_exit("-128\n"), ElevatedExit::Cancelled);
    assert_eq!(parse_elevated_exit("10"), ElevatedExit::ChecksumMismatch);
    assert_eq!(parse_elevated_exit("11"), ElevatedExit::TeamMismatch);
    assert_eq!(parse_elevated_exit("12"), ElevatedExit::InstallerFailed);
    assert_eq!(
        parse_elevated_exit("-60007"),
        ElevatedExit::Other("-60007".into())
    );
    assert_eq!(parse_elevated_exit(""), ElevatedExit::Other(String::new()));
    // "00" e "1" não são o protocolo
    assert_eq!(parse_elevated_exit("00"), ElevatedExit::Other("00".into()));
}

// ---- fluxo ----

#[test]
fn caminho_feliz_chama_osascript_uma_vez_e_confere_a_versao() {
    let host = PkgHost::new();
    install(&host, None).expect("instalado");
    assert_eq!(host.count("/usr/bin/osascript"), 1);
    assert_eq!(host.count("/usr/bin/plutil"), 1);
    assert_eq!(host.count("/usr/sbin/pkgutil"), 1);
    // build sem assinatura: sem codesign
    assert_eq!(host.count("codesign"), 0);
    assert!(host.first("/usr/bin/osascript") < host.first("/usr/bin/plutil"));
}

#[test]
fn build_assinado_confere_assinatura_e_team_id_do_bundle_instalado() {
    let host = PkgHost::new();
    install(&host, Some(TEAM)).expect("instalado");
    assert_eq!(host.count("codesign --verify"), 1);
    assert_eq!(host.count("codesign -d"), 1);
}

#[test]
fn team_id_do_bundle_instalado_diferente_e_falha() {
    let mut host = PkgHost::new();
    host.installed_team = "ZZZZZ99999".into();
    let error = install(&host, Some(TEAM)).expect_err("team diverge");
    assert!(
        matches!(error, MacosInstallError::TeamMismatch { .. }),
        "{error}"
    );
    host.installed_team = TEAM_ID_NOT_SET.into();
    assert!(install(&host, Some(TEAM)).is_err());
}

#[test]
fn assinatura_invalida_depois_da_instalacao_e_falha() {
    let mut host = PkgHost::new();
    host.codesign_ok = false;
    let error = install(&host, Some(TEAM)).expect_err("assinatura");
    assert!(
        matches!(error, MacosInstallError::SignatureInvalid(_)),
        "{error}"
    );
}

#[test]
fn installer_com_saida_zero_mas_versao_velha_no_info_plist_e_falha() {
    let mut host = PkgHost::new();
    host.plist_version = Some("0.9.0".into());
    let error = install(&host, None).expect_err("versão velha");
    assert!(
        matches!(error, MacosInstallError::VersionNotUpdated { .. }),
        "{error}"
    );
    // a mensagem do usuário
    assert!(matches!(
        map_install_error(error),
        InstallError::VersionUnchanged(_)
    ));
}

#[test]
fn recibo_do_pacote_na_versao_velha_tambem_e_falha() {
    let mut host = PkgHost::new();
    host.receipt_version = Some("0.9.0".into());
    let error = install(&host, None).expect_err("recibo velho");
    assert!(
        matches!(error, MacosInstallError::VersionNotUpdated { .. }),
        "{error}"
    );
}

#[test]
fn info_plist_ilegivel_ou_recibo_ausente_e_falha() {
    let mut host = PkgHost::new();
    host.plist_version = None;
    assert!(install(&host, None).is_err());
    let mut host = PkgHost::new();
    host.receipt_version = None;
    assert!(install(&host, None).is_err());
}

#[test]
fn cancelar_a_senha_devolve_cancelled_sem_conferir_nada() {
    let host = PkgHost::with_exit("-128");
    let error = install(&host, Some(TEAM)).expect_err("cancelado");
    assert!(matches!(error, MacosInstallError::Cancelled), "{error}");
    assert_eq!(host.count("/usr/bin/plutil"), 0);
    assert_eq!(host.count("/usr/sbin/pkgutil"), 0);
    assert!(matches!(map_install_error(error), InstallError::Cancelled));
}

#[test]
fn sha_ou_team_id_divergentes_no_script_sao_falha_sem_fallback() {
    for code in ["10", "11"] {
        let host = PkgHost::with_exit(code);
        let error = install(&host, Some(TEAM)).expect_err(code);
        assert!(matches!(error, MacosInstallError::Elevated(_)), "{error}");
        assert!(
            matches!(map_install_error(error), InstallError::Refused(_)),
            "código {code}: integridade não oferece abrir o pacote e nada foi tocado"
        );
        assert_eq!(host.count("/usr/bin/plutil"), 0);
    }
}

#[test]
fn installer_falho_oferece_o_fallback_mas_pode_ter_tocado_no_disco() {
    let host = PkgHost::with_exit("12");
    let error = install(&host, None).expect_err("12");
    assert!(matches!(
        map_install_error(error),
        InstallError::InstallerFailed(_)
    ));
    assert_eq!(host.count("/usr/bin/osascript"), 1, "sem repetir o pedido");
}

#[test]
fn outros_codigos_sao_falha_de_elevacao_antes_do_instalador() {
    for code in ["-60007", "1", "xyz"] {
        let host = PkgHost::with_exit(code);
        let error = install(&host, None).expect_err(code);
        assert!(
            matches!(map_install_error(error), InstallError::ElevationFailed(_)),
            "código {code}"
        );
        assert_eq!(host.count("/usr/bin/osascript"), 1, "sem repetir o pedido");
    }
}

#[test]
fn osascript_que_nao_executa_e_falha_de_elevacao() {
    let mut host = PkgHost::new();
    host.osascript = Err(io::Error::from(io::ErrorKind::NotFound));
    let error = install(&host, None).expect_err("spawn");
    assert!(matches!(error, MacosInstallError::Spawn { .. }), "{error}");
    assert!(matches!(
        map_install_error(error),
        InstallError::ElevationFailed(_)
    ));
}

#[test]
fn osascript_sem_saida_usa_o_stderr_na_mensagem() {
    let mut host = PkgHost::new();
    host.osascript = Ok(CmdOutput {
        success: false,
        code: Some(1),
        stdout: String::new(),
        stderr: "execution error: bloqueado pelo MDM".into(),
    });
    let error = install(&host, None).expect_err("sem saída");
    assert!(error.to_string().contains("bloqueado pelo MDM"), "{error}");
    assert!(matches!(
        map_install_error(error),
        InstallError::ElevationFailed(_)
    ));
}

#[test]
fn aborto_pedido_antes_nao_chama_o_osascript() {
    let host = PkgHost::new();
    let abort = AbortHandle::default();
    abort.abort();
    let error = run_package_install(&host, &plan(None, PROMPT), &abort).expect_err("abortado");
    assert!(matches!(error, MacosInstallError::Cancelled), "{error}");
    assert_eq!(host.count("/usr/bin/osascript"), 0);
}

// ---- fallback e plataforma ----

#[test]
fn fallback_abre_o_pacote_no_installer_do_sistema() {
    let args = open_in_installer_args(Path::new(NASTY_PATH));
    assert_eq!(args, ["-a", "Installer", NASTY_PATH].map(OsString::from));
    let host = PkgHost::new();
    open_in_system_installer(&host, Path::new(PKG)).expect("aberto");
    assert_eq!(host.count("/usr/bin/open -a|Installer"), 1);
}

#[test]
fn plataforma_do_artefato_segue_o_tipo_da_instalacao() {
    assert_eq!(
        platform_for(MacosInstallKind::Package),
        PlatformKey::MacosAarch64Pkg
    );
    assert_eq!(
        platform_for(MacosInstallKind::Bundle),
        PlatformKey::MacosAarch64
    );
    assert!(check_platform(MacosInstallKind::Package, PlatformKey::MacosAarch64Pkg).is_ok());
    assert!(check_platform(MacosInstallKind::Bundle, PlatformKey::MacosAarch64).is_ok());
    // nunca aplica o artefato de um tipo no outro
    for (kind, wrong) in [
        (MacosInstallKind::Package, PlatformKey::MacosAarch64),
        (MacosInstallKind::Bundle, PlatformKey::MacosAarch64Pkg),
        (MacosInstallKind::Package, PlatformKey::LinuxX86_64),
    ] {
        let error = check_platform(kind, wrong).expect_err("tipo errado");
        assert!(matches!(error, MacosInstallError::WrongPlatform), "{error}");
        assert!(matches!(map_install_error(error), InstallError::Failed(_)));
    }
}

#[test]
fn leitura_da_versao_e_do_recibo() {
    let args = bundle_version_args(Path::new(
        "/Applications/DB Modeling.app/Contents/Info.plist",
    ));
    assert_eq!(
        args,
        [
            "-extract",
            "CFBundleShortVersionString",
            "raw",
            "-o",
            "-",
            "/Applications/DB Modeling.app/Contents/Info.plist"
        ]
        .map(OsString::from)
    );
    assert_eq!(
        pkg_info_args("com.dbmodeling.app"),
        ["--pkg-info", "com.dbmodeling.app"].map(OsString::from)
    );
    assert_eq!(
        parse_pkg_info_version("package-id: x\nversion: 0.9.1\nvolume: /\n").as_deref(),
        Some("0.9.1")
    );
    assert_eq!(parse_pkg_info_version("package-id: x\n"), None);
    assert_eq!(parse_pkg_info_version("version:   \n"), None);
}

// ---- 6.3: stderr real do openrsync do macOS (A6) ----

#[test]
fn stderr_real_do_openrsync_com_permissao_negada_e_reconhecido() {
    // `/usr/bin/rsync` do macOS é o openrsync (protocolo 29); a mensagem veio de uma execução real
    // sobre o bundle do `root` (auditoria de 15/12/2026).
    let real =
        "rsync(3028): error: mkstempat: 'Contents/.Info.plist.IDTiLxEVTb': Permission denied";
    assert!(is_permission_denied(real));
}

// ---- script shell de ponta a ponta, só no macOS e sem privilégio ----

/// Executa o **script real** (`SHELL_ELEVATED_INSTALL`) como o usuário, trocando só os programas
/// que exigem root (`installer`, `pkgutil`) e a pasta temporária por falsos dentro de um
/// diretório de teste. Prova as saídas 10/11/12, a cópia antes da conferência e o `trap`.
#[cfg(target_os = "macos")]
mod shell_script {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    use super::*;

    struct Sandbox {
        dir: tempfile::TempDir,
    }

    impl Sandbox {
        fn new(installer_exit: i32, pkgutil_prints: &str) -> Self {
            Self::with_pkgutil_exit(installer_exit, pkgutil_prints, 0)
        }

        fn with_pkgutil_exit(installer_exit: i32, pkgutil_prints: &str, pkgutil_exit: i32) -> Self {
            let dir = tempfile::tempdir().expect("tempdir");
            let root = dir.path();
            fs::create_dir(root.join("tmp")).expect("tmp");
            let fake = |name: &str, body: &str| {
                let path = root.join(name);
                fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("script falso");
                fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
            };
            fake(
                "installer",
                &format!(
                    "echo \"$@\" > '{}'\nexit {installer_exit}",
                    root.join("installer.log").display()
                ),
            );
            fake(
                "pkgutil",
                &format!("echo '{pkgutil_prints}'\nexit {pkgutil_exit}"),
            );
            Self { dir }
        }

        fn run(&self, pkg: &Path, sha: &str, team: &str) -> i32 {
            let root = self.dir.path();
            let script = SHELL_ELEVATED_INSTALL
                .replace(
                    "/usr/sbin/installer",
                    &root.join("installer").display().to_string(),
                )
                .replace(
                    "/usr/sbin/pkgutil",
                    &root.join("pkgutil").display().to_string(),
                )
                .replace("/private/var/tmp", &root.join("tmp").display().to_string());
            Command::new("/usr/bin/env")
                .args(["-i", "PATH=/usr/bin:/bin", "/bin/sh", "-c", &script, "dbm"])
                .arg(pkg)
                .arg(sha)
                .arg(team)
                .status()
                .expect("sh")
                .code()
                .expect("código")
        }

        fn installer_ran(&self) -> bool {
            self.dir.path().join("installer.log").exists()
        }

        fn leftovers(&self) -> usize {
            fs::read_dir(self.dir.path().join("tmp"))
                .expect("ls")
                .count()
        }
    }

    fn sha_of(path: &Path) -> String {
        let out = Command::new("/usr/bin/shasum")
            .args(["-a", "256"])
            .arg(path)
            .output()
            .expect("shasum");
        String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .next()
            .expect("hash")
            .to_owned()
    }

    fn pkg_in(dir: &Path) -> std::path::PathBuf {
        let path = dir.join("pasta com espaço").join("a'b$c.pkg");
        fs::create_dir_all(path.parent().expect("pai")).expect("mkdir");
        fs::write(&path, b"conteudo do pacote").expect("pkg");
        path
    }

    #[test]
    fn sha_correto_sem_team_id_instala_e_limpa_a_pasta() {
        let sandbox = Sandbox::new(0, "");
        let pkg = pkg_in(sandbox.dir.path());
        assert_eq!(sandbox.run(&pkg, &sha_of(&pkg), ""), 0);
        assert!(sandbox.installer_ran());
        assert_eq!(sandbox.leftovers(), 0, "o trap apaga a cópia privada");
    }

    #[test]
    fn sha_divergente_sai_com_10_sem_instalar() {
        let sandbox = Sandbox::new(0, "");
        let pkg = pkg_in(sandbox.dir.path());
        assert_eq!(sandbox.run(&pkg, &"0".repeat(64), ""), 10);
        assert!(!sandbox.installer_ran());
        assert_eq!(sandbox.leftovers(), 0);
    }

    #[test]
    fn team_id_ausente_na_assinatura_sai_com_11_sem_instalar() {
        let sandbox = Sandbox::new(0, "Developer ID Installer: Outro (ZZZZZ99999)");
        let pkg = pkg_in(sandbox.dir.path());
        assert_eq!(sandbox.run(&pkg, &sha_of(&pkg), TEAM), 11);
        assert!(!sandbox.installer_ran());
    }

    #[test]
    fn pkgutil_que_falha_mesmo_citando_o_team_id_sai_com_11_sem_instalar() {
        // cadeia não confiável ou autoassinada: o `pkgutil` sai com erro, mas imprime o Team ID
        let sandbox = Sandbox::with_pkgutil_exit(
            0,
            &format!(
                "Status: signed by an untrusted certificate\n 1. Developer ID Installer: Eu ({TEAM})"
            ),
            1,
        );
        let pkg = pkg_in(sandbox.dir.path());
        assert_eq!(sandbox.run(&pkg, &sha_of(&pkg), TEAM), 11);
        assert!(!sandbox.installer_ran());
        assert_eq!(sandbox.leftovers(), 0);
    }

    #[test]
    fn certificado_que_nao_e_developer_id_installer_sai_com_11() {
        // o Team ID aparece, mas não é um certificado "Developer ID Installer" (por exemplo, um
        // certificado autoassinado com o Team ID no nome)
        let sandbox = Sandbox::new(0, &format!("1. Meu Certificado Qualquer ({TEAM})"));
        let pkg = pkg_in(sandbox.dir.path());
        assert_eq!(sandbox.run(&pkg, &sha_of(&pkg), TEAM), 11);
        assert!(!sandbox.installer_ran());
    }

    #[test]
    fn team_id_so_no_meio_de_outro_nome_nao_basta() {
        let sandbox = Sandbox::new(0, &format!("1. Developer ID Installer: Eu ({TEAM}X)"));
        let pkg = pkg_in(sandbox.dir.path());
        assert_eq!(sandbox.run(&pkg, &sha_of(&pkg), TEAM), 11);
    }

    #[test]
    fn team_id_presente_na_assinatura_instala() {
        let sandbox = Sandbox::new(0, &format!("Developer ID Installer: Eu ({TEAM})"));
        let pkg = pkg_in(sandbox.dir.path());
        assert_eq!(sandbox.run(&pkg, &sha_of(&pkg), TEAM), 0);
        assert!(sandbox.installer_ran());
    }

    #[test]
    fn installer_que_falha_sai_com_12() {
        let sandbox = Sandbox::new(1, "");
        let pkg = pkg_in(sandbox.dir.path());
        assert_eq!(sandbox.run(&pkg, &sha_of(&pkg), ""), 12);
        assert_eq!(sandbox.leftovers(), 0);
    }

    #[test]
    fn instala_a_copia_e_nao_o_arquivo_original() {
        let sandbox = Sandbox::new(0, "");
        let pkg = pkg_in(sandbox.dir.path());
        assert_eq!(sandbox.run(&pkg, &sha_of(&pkg), ""), 0);
        let log = fs::read_to_string(sandbox.dir.path().join("installer.log")).expect("log");
        assert!(log.contains("/tmp/dbm-update."), "{log}");
        assert!(log.contains("u.pkg") && !log.contains("a'b$c.pkg"), "{log}");
    }
}
