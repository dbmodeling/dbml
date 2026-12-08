use std::cell::RefCell;
use std::collections::HashMap;

use super::*;

/// Ambiente falso: nada toca o sistema real.
struct FakeEnv {
    vars: HashMap<String, String>,
    canonical: HashMap<PathBuf, PathBuf>,
    os: Option<TargetOs>,
    app_dir: Option<PathBuf>,
    writable: bool,
    probed: RefCell<Vec<PathBuf>>,
}

impl FakeEnv {
    fn new(os: TargetOs) -> Self {
        Self {
            vars: HashMap::new(),
            canonical: HashMap::new(),
            os: Some(os),
            app_dir: None,
            writable: true,
            probed: RefCell::new(Vec::new()),
        }
    }

    fn var(mut self, k: &str, v: &str) -> Self {
        self.vars.insert(k.into(), v.into());
        self
    }

    fn app(mut self, dir: &str) -> Self {
        self.app_dir = Some(PathBuf::from(dir));
        self
    }

    fn canonical(mut self, from: &str, to: &str) -> Self {
        self.canonical.insert(from.into(), to.into());
        self
    }

    fn read_only(mut self) -> Self {
        self.writable = false;
        self
    }
}

impl PolicyEnv for FakeEnv {
    fn var(&self, name: &str) -> Option<String> {
        self.vars.get(name).cloned()
    }
    fn target_os(&self) -> Option<TargetOs> {
        self.os
    }
    fn app_dir(&self) -> Option<PathBuf> {
        self.app_dir.clone()
    }
    fn canonicalize(&self, path: &Path) -> Option<PathBuf> {
        self.canonical.get(path).cloned()
    }
    fn is_writable(&self, dir: &Path) -> bool {
        self.probed.borrow_mut().push(dir.to_path_buf());
        self.writable
    }
}

#[test]
fn linux_limpo_permite_atualizar() {
    assert_eq!(disabled_reason(&FakeEnv::new(TargetOs::Linux)), None);
}

#[test]
fn variavel_de_ambiente_desativa() {
    let env = FakeEnv::new(TargetOs::Linux).var("DBM_UPDATE_EXPLANATION", "  Use o gerenciador  ");
    assert_eq!(
        disabled_reason(&env),
        Some(DisabledReason::Env("Use o gerenciador".into()))
    );
}

#[test]
fn variavel_vazia_e_ignorada() {
    let env = FakeEnv::new(TargetOs::Linux).var("DBM_UPDATE_EXPLANATION", "   ");
    assert_eq!(disabled_reason(&env), None);
}

#[test]
fn windows_sob_program_files_desativa() {
    let env = FakeEnv::new(TargetOs::Windows)
        .var("ProgramFiles", r"C:\Program Files")
        .app(r"C:\Program Files\DB Modeling");
    assert_eq!(disabled_reason(&env), Some(DisabledReason::ProgramFiles));
}

#[test]
fn windows_program_files_ignora_caixa_e_x86() {
    let env = FakeEnv::new(TargetOs::Windows)
        .var("ProgramFiles(x86)", r"C:\Program Files (x86)")
        .app(r"c:\program files (x86)\db modeling");
    assert_eq!(disabled_reason(&env), Some(DisabledReason::ProgramFiles));
}

#[test]
fn windows_prefixo_verbatim_nao_escapa_da_checagem() {
    let env = FakeEnv::new(TargetOs::Windows)
        .var("ProgramFiles", r"C:\Program Files")
        .app(r"\\?\C:\Program Files\App");
    assert_eq!(disabled_reason(&env), Some(DisabledReason::ProgramFiles));
}

#[test]
fn windows_nome_8_3_e_expandido_pela_canonicalizacao_injetada() {
    let env = FakeEnv::new(TargetOs::Windows)
        .var("ProgramFiles", r"C:\Program Files")
        .app(r"C:\PROGRA~1\App")
        .canonical(r"C:\PROGRA~1\App", r"\\?\C:\Program Files\App");
    assert_eq!(disabled_reason(&env), Some(DisabledReason::ProgramFiles));
}

#[test]
fn windows_nome_8_3_sem_canonicalizacao_cai_no_texto_e_nao_casa() {
    // Sem ajuda do sistema só resta o texto: documenta o limite do fallback.
    let env = FakeEnv::new(TargetOs::Windows)
        .var("ProgramFiles", r"C:\Program Files")
        .app(r"C:\PROGRA~1\App");
    assert_eq!(disabled_reason(&env), None);
}

#[test]
fn windows_prefixo_parecido_nao_conta_como_program_files() {
    let env = FakeEnv::new(TargetOs::Windows)
        .var("ProgramFiles", r"C:\Program Files")
        .app(r"C:\Program Files Custom\DB Modeling");
    assert_eq!(disabled_reason(&env), None);
}

#[test]
fn windows_sem_escrita_desativa_e_sonda_a_pasta_do_app() {
    let env = FakeEnv::new(TargetOs::Windows)
        .app(r"D:\Apps\DB Modeling")
        .read_only();
    assert_eq!(disabled_reason(&env), Some(DisabledReason::NotWritable));
    assert_eq!(
        *env.probed.borrow(),
        vec![PathBuf::from(r"D:\Apps\DB Modeling")]
    );
}

#[test]
fn windows_por_usuario_com_escrita_permite() {
    let env = FakeEnv::new(TargetOs::Windows)
        .var("ProgramFiles", r"C:\Program Files")
        .app(r"C:\Users\ana\AppData\Local\Programs\DB Modeling");
    assert_eq!(disabled_reason(&env), None);
}

#[test]
fn windows_sem_diretorio_do_app_bloqueia() {
    let env = FakeEnv::new(TargetOs::Windows);
    assert_eq!(
        disabled_reason(&env),
        Some(DisabledReason::UnknownAppLocation)
    );
}

#[test]
fn macos_sem_bundle_bloqueia() {
    let env = FakeEnv::new(TargetOs::MacOs);
    assert_eq!(
        disabled_reason(&env),
        Some(DisabledReason::UnknownAppLocation)
    );
}

#[test]
fn so_desconhecido_bloqueia() {
    let mut env = FakeEnv::new(TargetOs::Linux);
    env.os = None;
    assert_eq!(
        disabled_reason(&env),
        Some(DisabledReason::UnsupportedPlatform)
    );
}

#[test]
fn macos_em_app_translocation_desativa() {
    let env = FakeEnv::new(TargetOs::MacOs)
        .app("/private/var/folders/ab/xyz/T/AppTranslocation/8A1B/d/DB Modeling.app");
    assert_eq!(
        disabled_reason(&env),
        Some(DisabledReason::AppTranslocation)
    );
}

#[test]
fn macos_sem_escrita_desativa_e_sonda_o_pai_do_bundle() {
    let env = FakeEnv::new(TargetOs::MacOs)
        .app("/Applications/DB Modeling.app")
        .read_only();
    assert_eq!(disabled_reason(&env), Some(DisabledReason::NotWritable));
    assert_eq!(
        *env.probed.borrow(),
        vec![PathBuf::from("/Applications")],
        "nunca sonda dentro do .app (selo do codesign)"
    );
}

#[test]
fn macos_em_applications_com_escrita_permite() {
    let env = FakeEnv::new(TargetOs::MacOs).app("/Applications/DB Modeling.app");
    assert_eq!(disabled_reason(&env), None);
}

#[test]
fn auto_update_desligado_recusa_checagem_automatica_mas_nao_a_manual() {
    assert!(!may_check_automatically(false, None));
    assert!(may_check_manually(None));
}

#[test]
fn razao_ativa_recusa_automatica_e_manual() {
    let reason = DisabledReason::ProgramFiles;
    assert!(!may_check_automatically(true, Some(&reason)));
    assert!(!may_check_manually(Some(&reason)));
}

#[test]
fn auto_update_ligado_sem_razao_permite_ambas() {
    assert!(may_check_automatically(true, None));
    assert!(may_check_manually(None));
}

#[test]
fn bundle_e_o_ancestral_app_na_profundidade_esperada() {
    let exe = Path::new("/Applications/DB Modeling.app/Contents/MacOS/db-modeling");
    assert_eq!(
        macos_bundle_from_exe(exe),
        Some(PathBuf::from("/Applications/DB Modeling.app"))
    );
    let upper = Path::new("/Applications/X.APP/Contents/MacOS/x");
    assert_eq!(
        macos_bundle_from_exe(upper),
        Some(PathBuf::from("/Applications/X.APP"))
    );
}

#[test]
fn binario_fora_de_bundle_nao_tem_bundle() {
    for exe in [
        "/usr/local/bin/db-modeling",
        "/Users/ana/dev/target/debug/app",
        "/Applications/Foo.app/Contents/db",
        "/Foo.app/db",
        "db-modeling",
    ] {
        assert_eq!(macos_bundle_from_exe(Path::new(exe)), None, "{exe}");
    }
}

#[test]
fn sonda_fica_no_pai_no_macos_e_na_pasta_do_app_no_windows() {
    let bundle = Path::new("/Applications/DB Modeling.app");
    assert_eq!(
        write_probe_dir(TargetOs::MacOs, bundle),
        Some(PathBuf::from("/Applications"))
    );
    let app = Path::new(r"C:\Users\ana\App");
    assert_eq!(
        write_probe_dir(TargetOs::Windows, app),
        Some(app.to_path_buf())
    );
    assert_eq!(write_probe_dir(TargetOs::Linux, app), None);
    assert_eq!(write_probe_dir(TargetOs::MacOs, Path::new("/")), None);
}

#[test]
fn sistema_le_variavel() {
    assert_eq!(SystemEnv.var("DBM_VARIAVEL_QUE_NAO_EXISTE_NUNCA"), None);
}

#[test]
fn sistema_diretorio_gravavel_e_sem_sobras() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert!(SystemEnv.is_writable(dir.path()));
    assert!(SystemEnv.is_writable(dir.path()), "nome único a cada sonda");
    assert_eq!(fs::read_dir(dir.path()).expect("ls").count(), 0);
}

#[test]
fn sistema_diretorio_inexistente_nao_e_gravavel() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert!(!SystemEnv.is_writable(&dir.path().join("nao-existe")));
}

#[cfg(unix)]
#[test]
fn sistema_diretorio_somente_leitura_nao_e_gravavel() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("tempdir");
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).expect("chmod");
    // Como root a escrita passa mesmo assim: não há o que afirmar.
    let root_bypasses = fs::File::create(dir.path().join("x")).is_ok();
    let writable = SystemEnv.is_writable(dir.path());
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).expect("chmod");
    if !root_bypasses {
        assert!(!writable);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn sistema_linux_nao_tem_diretorio_de_app_e_nao_e_bloqueado_por_ele() {
    assert_eq!(SystemEnv.app_dir(), None);
    assert_eq!(SystemEnv.target_os(), Some(TargetOs::Linux));
}
