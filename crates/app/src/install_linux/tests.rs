use std::fs;

use super::*;
use crate::constants::{
    LINUX_CLI_EXE_NAME, LINUX_RSYNC_BIN, LINUX_STDERR_MAX_CHARS, LINUX_TAR_BIN,
};

const HOME_EXE: &str = "/home/u/.local/db-modeling.app/bin/db-modeling";
const FORBIDDEN_PROGRAMS: [&str; 7] = ["sudo", "su", "pkexec", "apt", "apt-get", "dnf", "doas"];

fn tool_available(program: &str) -> bool {
    Command::new(program)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
}

fn tools_available() -> bool {
    tool_available(LINUX_TAR_BIN) && tool_available(LINUX_RSYNC_BIN)
}

/// Escreve `<root>/db-modeling.app/<rel>` com `content` (cria as pastas).
fn put(root: &Path, rel: &str, content: &str) {
    let path = root.join(LINUX_APP_DIR_NAME).join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

/// Cria um tarball `.tar.gz` com o conteúdo de `stage` (a pasta `db-modeling.app` fica na raiz).
fn make_tarball(stage: &Path, out: &Path) {
    let status = Command::new("tar")
        .arg("-czf")
        .arg(out)
        .arg("-C")
        .arg(stage)
        .arg(".")
        .status()
        .unwrap();
    assert!(status.success());
}

/// Prefixo com a versão antiga instalada + um arquivo de fora que não pode sumir.
fn old_install(prefix: &Path) {
    put(prefix, "bin/db-modeling", "velho");
    put(prefix, "share/velho-so-na-v1", "x");
    fs::create_dir_all(prefix.join("bin")).unwrap();
    fs::write(prefix.join("bin/atalho-do-usuario"), "meu").unwrap();
}

fn new_tarball(dir: &Path) -> PathBuf {
    let stage = dir.join("stage");
    put(&stage, "bin/db-modeling", "novo");
    put(&stage, "share/applications/db-modeling.desktop", "d");
    let out = dir.join("db-modeling-linux-x86_64.tar.gz");
    make_tarball(&stage, &out);
    out
}

#[test]
fn prefixo_do_layout_do_tarball() {
    assert_eq!(
        resolve_prefix(Path::new(HOME_EXE)).unwrap(),
        PathBuf::from("/home/u/.local")
    );
    // outro prefixo de usuário é preservado
    assert_eq!(
        resolve_prefix(Path::new("/home/u/apps/db-modeling.app/bin/db-modeling")).unwrap(),
        PathBuf::from("/home/u/apps")
    );
}

#[test]
fn prefixo_ignora_o_sufixo_deleted() {
    let deleted = format!("{HOME_EXE}{}", crate::constants::DELETED_EXE_SUFFIX);
    assert_eq!(
        resolve_prefix(Path::new(&deleted)).unwrap(),
        PathBuf::from("/home/u/.local")
    );
}

#[test]
fn fora_do_layout_nao_instala() {
    for exe in [
        "/usr/bin/db-modeling",
        "/home/u/proj/target/release/app",
        "/home/u/.local/outro.app/bin/db-modeling",
        "/home/u/.local/db-modeling.app/libexec/db-modeling",
        "/home/u/.local/db-modeling.app/bin/outro",
        "db-modeling.app/bin/db-modeling",
    ] {
        assert!(
            matches!(
                resolve_prefix(Path::new(exe)),
                Err(LinuxInstallError::NotTarballLayout(_))
            ),
            "{exe}"
        );
    }
}

#[test]
fn prefixo_de_sistema_e_recusado() {
    for exe in [
        "/usr/db-modeling.app/bin/db-modeling",
        "/usr/local/db-modeling.app/bin/db-modeling",
        "/var/lib/db-modeling.app/bin/db-modeling",
    ] {
        assert!(
            matches!(
                resolve_prefix(Path::new(exe)),
                Err(LinuxInstallError::SystemPrefix(_))
            ),
            "{exe}"
        );
    }
    // `/usrx` não é `/usr` (comparação por componente)
    assert!(resolve_prefix(Path::new("/usrx/db-modeling.app/bin/db-modeling")).is_ok());
}

#[test]
fn motivo_de_nao_atualizar_diz_layout_ou_sistema() {
    let note = |exe: &str| {
        unsupported_note_for(&resolve_prefix(Path::new(exe)).expect_err("fora do suportado"))
    };
    assert_eq!(
        note("/home/u/proj/target/release/app"),
        KEY_LINUX_NOT_TARBALL
    );
    assert_eq!(note("/usr/bin/db-modeling"), KEY_LINUX_NOT_TARBALL);
    assert_eq!(
        note("/usr/db-modeling.app/bin/db-modeling"),
        KEY_LINUX_SYSTEM_PREFIX
    );
    assert_eq!(
        unsupported_note_for(&LinuxInstallError::MissingTool(LINUX_RSYNC_BIN)),
        KEY_UNSUPPORTED_PLATFORM
    );
}

#[test]
fn comandos_sao_tar_e_rsync_sem_shell_nem_root() {
    let tar = tar_command(Path::new("/c/a b.tar.gz"), Path::new("/c/x"));
    assert_eq!(tar.program, "tar");
    assert_eq!(
        tar.args,
        ["-xzf", "/c/a b.tar.gz", "-C", "/c/x", "--no-same-owner"]
    );
    let rsync = rsync_command(
        Path::new("/c/x/db-modeling.app"),
        Path::new("/home/u/.local"),
    );
    assert_eq!(rsync.program, "rsync");
    assert_eq!(
        rsync.args,
        [
            "-av",
            "--no-links",
            "--delete",
            "/c/x/db-modeling.app",
            "/home/u/.local/"
        ]
    );
    for spec in [&tar, &rsync] {
        assert!(!FORBIDDEN_PROGRAMS.contains(&spec.program));
        assert!(spec.args.iter().all(|arg| {
            let arg = arg.to_string_lossy();
            !FORBIDDEN_PROGRAMS.iter().any(|bad| *bad == arg)
        }));
    }
}

/// Consulta falsa: devolve a saída de cada programa (ou `None` = falhou/ausente).
fn fake_query(dpkg: Option<&str>, rpm: Option<&str>) -> impl Fn(&CommandSpec) -> Option<String> {
    let dpkg = dpkg.map(str::to_owned);
    let rpm = rpm.map(str::to_owned);
    move |spec| match spec.program {
        "dpkg" => dpkg.clone(),
        "rpm" => rpm.clone(),
        other => panic!("consulta inesperada: {other}"),
    }
}

#[test]
fn dpkg_reconhece_o_pacote_dono_do_executavel() {
    for out in [
        "db-modeling: /usr/bin/db-modeling\n",
        "db-modeling:amd64: /usr/bin/db-modeling\n",
        "outro, db-modeling: /usr/bin/db-modeling\n",
    ] {
        assert!(dpkg_owner_is_app(out), "{out}");
    }
    for out in [
        "",
        "dpkg-query: no path found matching pattern /usr/bin/db-modeling\n",
        "db-modeling-extra: /usr/bin/db-modeling\n",
        "outro: /usr/bin/db-modeling\n",
        "outro: /usr/share/db-modeling: x\n",
    ] {
        assert!(!dpkg_owner_is_app(out), "{out}");
    }
}

#[test]
fn rpm_reconhece_o_pacote_dono_do_executavel() {
    assert!(rpm_owner_is_app("db-modeling"));
    assert!(rpm_owner_is_app("db-modeling\n"));
    assert!(!rpm_owner_is_app(""));
    assert!(!rpm_owner_is_app("db-modeling-extra"));
    assert!(!rpm_owner_is_app("file /x is not owned by any package"));
}

#[test]
fn deteccao_prefere_o_layout_do_tarball() {
    let query = fake_query(Some("db-modeling: x"), None);
    assert_eq!(
        detect_install_kind(Path::new(HOME_EXE), &query).unwrap(),
        InstallKind::Tarball(PathBuf::from("/home/u/.local"))
    );
}

#[test]
fn deteccao_acha_deb_e_rpm_pelo_dono_do_executavel() {
    let exe = Path::new("/usr/bin/db-modeling");
    assert_eq!(
        detect_install_kind(
            exe,
            &fake_query(Some("db-modeling: /usr/bin/db-modeling"), None)
        )
        .unwrap(),
        InstallKind::Package(PackageFormat::Deb)
    );
    assert_eq!(
        detect_install_kind(exe, &fake_query(None, Some("db-modeling"))).unwrap(),
        InstallKind::Package(PackageFormat::Rpm)
    );
    // `(deleted)` depois da troca do arquivo não atrapalha
    let deleted = format!(
        "/usr/bin/db-modeling{}",
        crate::constants::DELETED_EXE_SUFFIX
    );
    assert_eq!(
        detect_install_kind(Path::new(&deleted), &fake_query(None, Some("db-modeling"))).unwrap(),
        InstallKind::Package(PackageFormat::Rpm)
    );
}

#[test]
fn deteccao_consulta_o_caminho_limpo() {
    let seen = std::cell::RefCell::new(Vec::new());
    let query = |spec: &CommandSpec| {
        seen.borrow_mut().push(spec.args.clone());
        None
    };
    let deleted = format!(
        "/usr/bin/db-modeling{}",
        crate::constants::DELETED_EXE_SUFFIX
    );
    let _ = detect_install_kind(Path::new(&deleted), &query);
    let seen = seen.into_inner();
    assert_eq!(seen.len(), 2, "dpkg e rpm");
    assert!(
        seen.iter()
            .all(|args| args.last().unwrap() == "/usr/bin/db-modeling")
    );
}

#[test]
fn deteccao_sem_dono_nem_layout_e_indisponivel() {
    let query = fake_query(None, None);
    for exe in ["/usr/bin/db-modeling", "/home/u/proj/target/release/app"] {
        assert!(
            matches!(
                detect_install_kind(Path::new(exe), &query),
                Err(LinuxInstallError::NotTarballLayout(_))
            ),
            "{exe}"
        );
    }
    // saída que não é do app (outro pacote dono)
    assert!(
        detect_install_kind(
            Path::new("/usr/bin/db-modeling"),
            &fake_query(Some("outro: /usr/bin/db-modeling"), Some("outro"))
        )
        .is_err()
    );
}

#[test]
fn prefixo_de_sistema_nao_consulta_pacotes() {
    let query = |_: &CommandSpec| -> Option<String> { panic!("não deve consultar") };
    assert!(matches!(
        detect_install_kind(Path::new("/usr/db-modeling.app/bin/db-modeling"), &query),
        Err(LinuxInstallError::SystemPrefix(_))
    ));
}

#[test]
fn consultas_de_dono_sao_dpkg_s_e_rpm_qf_sem_shell() {
    let exe = Path::new("/usr/bin/db-modeling");
    let dpkg = dpkg_query_command(exe);
    assert_eq!(dpkg.program, "dpkg");
    assert_eq!(dpkg.args, ["-S", "/usr/bin/db-modeling"]);
    let rpm = rpm_query_command(exe);
    assert_eq!(rpm.program, "rpm");
    assert_eq!(
        rpm.args,
        ["-qf", "--queryformat", "%{NAME}", "/usr/bin/db-modeling"]
    );
}

#[test]
fn instalacao_de_pacote_usa_pkexec_com_argumentos_separados() {
    let deb = package_install_command(
        PackageFormat::Deb,
        Path::new("/home/u/.cache/db-modeling/updates/a b; rm -rf x.deb"),
    );
    assert_eq!(deb.program, "pkexec");
    assert_eq!(
        deb.args,
        [
            "dpkg",
            "-i",
            "/home/u/.cache/db-modeling/updates/a b; rm -rf x.deb"
        ]
    );
    let rpm = package_install_command(
        PackageFormat::Rpm,
        Path::new("/home/u/.cache/db-modeling/updates/db-modeling.rpm"),
    );
    assert_eq!(rpm.program, "pkexec");
    assert_eq!(
        rpm.args,
        [
            "dnf",
            "install",
            "-y",
            "/home/u/.cache/db-modeling/updates/db-modeling.rpm"
        ]
    );
}

#[test]
fn plataforma_do_manifesto_segue_a_forma_de_instalacao() {
    assert_eq!(
        InstallKind::Tarball(PathBuf::from("/x")).platform_key(),
        PlatformKey::LinuxX86_64
    );
    assert_eq!(
        InstallKind::Package(PackageFormat::Deb).platform_key(),
        PlatformKey::LinuxX86_64Deb
    );
    assert_eq!(
        InstallKind::Package(PackageFormat::Rpm).platform_key(),
        PlatformKey::LinuxX86_64Rpm
    );
}

#[test]
fn programa_no_path_exige_arquivo_executavel() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let tool = dir.path().join("pkexec");
    fs::write(&tool, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::join_paths([other.path(), dir.path()]).unwrap();
    assert!(program_in_path("pkexec", &path));
    assert!(!program_in_path("outro", &path));
    // sem bit de execução não conta
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(!program_in_path("pkexec", &path));
    // pasta com o nome do programa não conta
    fs::create_dir(other.path().join("dnf")).unwrap();
    assert!(!program_in_path("dnf", &path));
    assert!(!program_in_path("pkexec", OsStr::new("")));
}

#[test]
fn pacote_com_caminho_relativo_e_recusado() {
    let error = install_package(PackageFormat::Deb, Path::new("rel/a.deb")).unwrap_err();
    assert!(matches!(error, LinuxInstallError::RelativePackagePath(_)));
}

#[test]
fn mensagens_de_pacote_orientam_a_pagina_de_releases() {
    assert!(
        LinuxInstallError::PkexecMissing
            .to_string()
            .contains("Releases")
    );
    assert_eq!(
        unsupported_note_for(&LinuxInstallError::PkexecMissing),
        KEY_LINUX_NO_PKEXEC
    );
}

#[test]
fn stderr_e_aparado_no_fim() {
    let long = "x".repeat(LINUX_STDERR_MAX_CHARS * 3) + "FIM\n";
    let tail = tail_of(long.as_bytes());
    assert_eq!(tail.chars().count(), LINUX_STDERR_MAX_CHARS);
    assert!(tail.ends_with("FIM"));
}

#[test]
fn programa_ausente_vira_dica_de_instalacao() {
    let spec = CommandSpec {
        program: "dbm-programa-que-nao-existe",
        args: vec![],
    };
    let error = run(&spec).unwrap_err();
    assert_eq!(
        error,
        LinuxInstallError::MissingTool("dbm-programa-que-nao-existe")
    );
    assert!(error.to_string().contains(LINUX_MISSING_TOOL_HINT));
}

#[test]
fn atualiza_trocando_so_a_pasta_do_app() {
    if !tools_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("local");
    old_install(&prefix);
    let tarball = new_tarball(dir.path());
    let work = dir.path().join("updates");
    fs::create_dir(&work).unwrap();

    install_artifact(&tarball, &work, &prefix).unwrap();

    let app = prefix.join(LINUX_APP_DIR_NAME);
    assert_eq!(
        fs::read_to_string(app.join("bin/db-modeling")).unwrap(),
        "novo"
    );
    assert!(app.join("share/applications/db-modeling.desktop").exists());
    // `--delete` removeu o que a versão nova não tem...
    assert!(!app.join("share/velho-so-na-v1").exists());
    // ...mas não mexeu fora de db-modeling.app
    assert_eq!(
        fs::read_to_string(prefix.join("bin/atalho-do-usuario")).unwrap(),
        "meu"
    );
    // e a extração não sobra no diretório de updates
    assert!(!work.join(LINUX_EXTRACT_DIR_NAME).exists());
}

/// Atualiza `prefix` com um tarball que leva a CLI `dbml` ao lado do executável do app.
fn update_with_cli(dir: &Path, prefix: &Path) {
    let stage = dir.join("stage");
    put(&stage, "bin/db-modeling", "novo");
    put(&stage, "bin/dbml", "cli-nova");
    let tarball = dir.join("com-cli.tar.gz");
    make_tarball(&stage, &tarball);
    let work = dir.join("updates");
    fs::create_dir_all(&work).unwrap();
    install_artifact(&tarball, &work, prefix).unwrap();
}

#[test]
fn atualizacao_cria_o_link_da_cli_no_path_de_instalacao_antiga() {
    if !tools_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("local");
    // instalação antiga: sem `dbml` e sem `~/.local/bin/dbml`
    old_install(&prefix);
    let link = prefix.join(LINUX_BIN_DIR_NAME).join(LINUX_CLI_EXE_NAME);
    assert!(!link.exists());

    update_with_cli(dir.path(), &prefix);

    let app_cli = prefix
        .join(LINUX_APP_DIR_NAME)
        .join(LINUX_BIN_DIR_NAME)
        .join(LINUX_CLI_EXE_NAME);
    assert_eq!(fs::read_link(&link).unwrap(), app_cli);
    assert_eq!(fs::read_to_string(&link).unwrap(), "cli-nova");

    // idempotente: uma segunda rodada mantém o mesmo link
    update_with_cli(dir.path(), &prefix);
    assert_eq!(fs::read_link(&link).unwrap(), app_cli);
}

#[test]
fn atualizacao_nao_sobrescreve_dbml_do_usuario() {
    if !tools_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("local");
    old_install(&prefix);
    let mine = prefix.join(LINUX_BIN_DIR_NAME).join(LINUX_CLI_EXE_NAME);
    fs::write(&mine, "meu-dbml").unwrap();

    update_with_cli(dir.path(), &prefix);

    assert!(!fs::symlink_metadata(&mine).unwrap().is_symlink());
    assert_eq!(fs::read_to_string(&mine).unwrap(), "meu-dbml");
}

#[test]
fn tarball_sem_cli_nao_cria_link() {
    if !tools_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("local");
    old_install(&prefix);
    let tarball = new_tarball(dir.path());
    let work = dir.path().join("updates");
    fs::create_dir(&work).unwrap();

    install_artifact(&tarball, &work, &prefix).unwrap();

    let link = prefix.join(LINUX_BIN_DIR_NAME).join(LINUX_CLI_EXE_NAME);
    assert!(fs::symlink_metadata(link).is_err());
}

#[test]
fn tarball_corrompido_falha_no_tar_e_limpa_a_extracao() {
    if !tools_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("updates");
    fs::create_dir(&work).unwrap();
    // tarball inválido: a extração falha, mas só depois de criar a pasta privada
    let bad = dir.path().join("ruim.tar.gz");
    fs::write(&bad, "não é tar").unwrap();
    let extract = work.join(LINUX_EXTRACT_DIR_NAME);
    // pasta pré-existente (resto de execução anterior) é substituída por uma privada
    fs::create_dir(&extract).unwrap();
    fs::write(extract.join("resto"), "x").unwrap();
    let prefix = dir.path().join("local");
    fs::create_dir(&prefix).unwrap();

    let error = install_artifact(&bad, &work, &prefix).unwrap_err();

    assert!(matches!(
        error,
        LinuxInstallError::CommandFailed { program: "tar", .. }
    ));
    assert!(!extract.exists(), "limpa mesmo em falha");
    assert_eq!(fs::read_dir(&prefix).unwrap().count(), 0);
}

#[test]
fn tarball_sem_executavel_nao_toca_o_prefixo() {
    if !tools_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("local");
    old_install(&prefix);
    let stage = dir.path().join("stage");
    put(&stage, "share/so-isto", "x");
    let tarball = dir.path().join("t.tar.gz");
    make_tarball(&stage, &tarball);
    let work = dir.path().join("updates");
    fs::create_dir(&work).unwrap();

    let error = install_artifact(&tarball, &work, &prefix).unwrap_err();

    assert!(matches!(error, LinuxInstallError::InvalidArtifact(_)));
    assert_eq!(
        fs::read_to_string(prefix.join("db-modeling.app/bin/db-modeling")).unwrap(),
        "velho"
    );
}

#[test]
fn tarball_com_symlink_e_recusado_sem_tocar_o_prefixo() {
    if !tools_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("local");
    old_install(&prefix);
    let stage = dir.path().join("stage");
    put(&stage, "bin/db-modeling", "novo");
    std::os::unix::fs::symlink(
        "/etc/passwd",
        stage.join(LINUX_APP_DIR_NAME).join("bin/escape"),
    )
    .unwrap();
    let tarball = dir.path().join("t.tar.gz");
    make_tarball(&stage, &tarball);
    let work = dir.path().join("updates");
    fs::create_dir(&work).unwrap();

    let error = install_artifact(&tarball, &work, &prefix).unwrap_err();

    assert!(matches!(error, LinuxInstallError::InvalidArtifact(_)));
    assert_eq!(
        fs::read_to_string(prefix.join("db-modeling.app/bin/db-modeling")).unwrap(),
        "velho"
    );
}

#[test]
fn pasta_sem_escrita_falha_no_rsync() {
    if !tools_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // prefixo sem escrita e sem instalação anterior: o `rsync` não consegue criar o app.
    // (Com o app já existente e do próprio usuário o `rsync -a` corrige as permissões das
    // pastas e segue; o caso real de falha é prefixo de outro dono, ex. `/opt` do root.)
    let prefix = dir.path().join("local");
    fs::create_dir(&prefix).unwrap();
    let tarball = new_tarball(dir.path());
    let work = dir.path().join("updates");
    fs::create_dir(&work).unwrap();
    fs::set_permissions(&prefix, fs::Permissions::from_mode(0o555)).unwrap();
    let writable = fs::write(prefix.join("sonda"), "x").is_ok();

    let result = install_artifact(&tarball, &work, &prefix);

    // restaura para o tempdir poder ser apagado
    fs::set_permissions(&prefix, fs::Permissions::from_mode(0o755)).unwrap();
    if writable {
        return; // rodando como root: permissão não bloqueia
    }
    let error = result.unwrap_err();
    assert!(
        matches!(
            error,
            LinuxInstallError::CommandFailed {
                program: "rsync",
                ..
            }
        ),
        "{error}"
    );
    assert!(!prefix.join(LINUX_APP_DIR_NAME).exists());
}

#[test]
fn executavel_em_uso_continua_rodando_apos_a_troca() {
    if !tools_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("local");
    old_install(&prefix);
    let exe = prefix.join(LINUX_APP_DIR_NAME).join("bin/db-modeling");
    fs::write(&exe, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
    let held = fs::File::open(&exe).unwrap(); // simula o binário em uso
    let tarball = new_tarball(dir.path());
    let work = dir.path().join("updates");
    fs::create_dir(&work).unwrap();

    install_artifact(&tarball, &work, &prefix).unwrap();

    drop(held);
    assert_eq!(fs::read_to_string(&exe).unwrap(), "novo");
}
