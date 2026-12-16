use std::cell::RefCell;
use std::collections::HashMap;

use super::*;

/// `uid` de um usuário comum nos testes.
const USER_UID: u32 = 501;

/// Ambiente falso: nada toca o sistema real.
struct FakeEnv {
    vars: HashMap<String, String>,
    canonical: HashMap<PathBuf, PathBuf>,
    os: Option<TargetOs>,
    app_dir: Option<PathBuf>,
    writable: bool,
    /// Resposta de `tree_updatable` (todos os diretórios do bundle graváveis).
    tree_updatable: bool,
    /// Resposta de `owned_by_current_user` (bundle do usuário atual).
    owned: bool,
    /// O recibo `com.dbmodeling.app` existe (`pkgutil --file-info` mostra o `pkgid`).
    receipt: bool,
    /// Dono do bundle **no disco** (`stat`), que é o que vale; o `uid` do recibo vem do BOM.
    disk_uid: u32,
    /// O processo roda de um pacote MSIX (Microsoft Store).
    store_package: bool,
    /// Bundles para os quais `macos_pkg_owns` foi perguntado.
    pkg_probed: RefCell<Vec<PathBuf>>,
    probed: RefCell<Vec<PathBuf>>,
    /// Raízes cuja árvore foi sondada por `tree_updatable`.
    tree_probed: RefCell<Vec<PathBuf>>,
}

impl FakeEnv {
    fn new(os: TargetOs) -> Self {
        Self {
            vars: HashMap::new(),
            canonical: HashMap::new(),
            os: Some(os),
            app_dir: None,
            writable: true,
            tree_updatable: true,
            owned: true,
            receipt: false,
            disk_uid: USER_UID,
            store_package: false,
            pkg_probed: RefCell::new(Vec::new()),
            probed: RefCell::new(Vec::new()),
            tree_probed: RefCell::new(Vec::new()),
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

    /// Processo com identidade de pacote MSIX (instalado pela Microsoft Store).
    fn store_package(mut self) -> Self {
        self.store_package = true;
        self
    }

    fn read_only(mut self) -> Self {
        self.writable = false;
        self
    }

    /// Algum diretório dentro do bundle não é gravável.
    fn tree_read_only(mut self) -> Self {
        self.tree_updatable = false;
        self
    }

    /// O recibo do `.pkg` do app existe e o bundle em disco é do `root`.
    fn pkg_owned(mut self) -> Self {
        self.receipt = true;
        self.disk_uid = ROOT_UID;
        self
    }

    /// Recibo órfão: o recibo existe, mas o bundle em disco é do usuário (`.dmg` arrastado por
    /// cima ou `chown -R`).
    fn orphan_receipt(mut self) -> Self {
        self.receipt = true;
        self.disk_uid = USER_UID;
        self
    }

    /// O bundle pertence a outro usuário (ex.: `root`, instalação pelo `.pkg`).
    fn owned_by_other(mut self) -> Self {
        self.owned = false;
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
    fn tree_updatable(&self, root: &Path) -> bool {
        self.tree_probed.borrow_mut().push(root.to_path_buf());
        self.tree_updatable
    }
    fn owned_by_current_user(&self, _path: &Path) -> bool {
        self.owned
    }
    fn windows_store_package(&self) -> bool {
        self.store_package
    }
    fn macos_pkg_owns(&self, bundle: &Path) -> bool {
        self.pkg_probed.borrow_mut().push(bundle.to_path_buf());
        bundle_owned_by_package(
            bundle,
            || Some(self.disk_uid),
            || self.receipt.then(|| PKGUTIL_OUTPUT_OWNED.to_owned()),
        )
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
fn windows_pacote_da_store_desativa_antes_de_program_files() {
    // O MSIX instala em `%ProgramFiles%\WindowsApps`: a Store é quem atualiza, e a razão
    // específica vence a genérica de instalação por máquina.
    let env = FakeEnv::new(TargetOs::Windows)
        .store_package()
        .var("ProgramFiles", r"C:\Program Files")
        .app(r"C:\Program Files\WindowsApps\dbmodeling.Dbmodeling_0.9.1.0_x64__abc");
    assert_eq!(disabled_reason(&env), Some(DisabledReason::StorePackage));
}

#[test]
fn windows_pacote_da_store_desativa_mesmo_sem_local_conhecido() {
    let env = FakeEnv::new(TargetOs::Windows).store_package();
    assert_eq!(disabled_reason(&env), Some(DisabledReason::StorePackage));
}

#[test]
fn identidade_de_pacote_so_conta_no_windows() {
    let env = FakeEnv::new(TargetOs::Linux).store_package();
    assert_eq!(disabled_reason(&env), None);
}

#[test]
fn variavel_de_explicacao_vence_o_pacote_da_store() {
    let env = FakeEnv::new(TargetOs::Windows)
        .store_package()
        .var("DBM_UPDATE_EXPLANATION", "Gerenciado pela TI");
    assert_eq!(
        disabled_reason(&env),
        Some(DisabledReason::Env("Gerenciado pela TI".into()))
    );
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
fn macos_app_translocation_ignora_caixa() {
    let env = FakeEnv::new(TargetOs::MacOs)
        .app("/private/var/folders/ab/xyz/T/apptranslocation/8A1B/d/DB Modeling.app");
    assert_eq!(
        disabled_reason(&env),
        Some(DisabledReason::AppTranslocation)
    );
}

#[test]
fn macos_app_translocation_via_canonicalize_desativa() {
    let env = FakeEnv::new(TargetOs::MacOs)
        .app("/Users/ana/Downloads/DB Modeling.app")
        .canonical(
            "/Users/ana/Downloads/DB Modeling.app",
            "/private/var/folders/ab/xyz/T/AppTranslocation/8A1B/d/DB Modeling.app",
        );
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
    // Pasta pai gravável, árvore do bundle gravável e dono = usuário atual (instalação pelo `.dmg`).
    let env = FakeEnv::new(TargetOs::MacOs).app("/Applications/DB Modeling.app");
    assert_eq!(disabled_reason(&env), None);
    assert_eq!(
        *env.tree_probed.borrow(),
        vec![PathBuf::from("/Applications/DB Modeling.app")],
        "a árvore sondada é a do próprio bundle"
    );
}

#[test]
fn macos_bundle_do_root_com_applications_gravavel_e_gerenciado_pelo_sistema() {
    // Caso do `.pkg`: `/Applications` é `root:admin 775` (admin escreve), mas o bundle é `root:wheel 755`.
    let env = FakeEnv::new(TargetOs::MacOs)
        .app("/Applications/DB Modeling.app")
        .tree_read_only()
        .owned_by_other();
    assert_eq!(disabled_reason(&env), Some(DisabledReason::SystemManaged));
}

#[test]
fn macos_bundle_do_usuario_com_subdiretorio_sem_escrita_nao_e_gravavel() {
    let env = FakeEnv::new(TargetOs::MacOs)
        .app("/Applications/DB Modeling.app")
        .tree_read_only();
    assert_eq!(disabled_reason(&env), Some(DisabledReason::NotWritable));
}

#[test]
fn macos_pai_sem_escrita_vence_a_sonda_da_arvore() {
    let env = FakeEnv::new(TargetOs::MacOs)
        .app("/Applications/DB Modeling.app")
        .read_only()
        .tree_read_only()
        .owned_by_other();
    assert_eq!(disabled_reason(&env), Some(DisabledReason::NotWritable));
    assert_eq!(*env.tree_probed.borrow(), Vec::<PathBuf>::new());
}

#[test]
fn windows_nao_sonda_a_arvore_nem_o_dono() {
    let env = FakeEnv::new(TargetOs::Windows)
        .app(r"D:\Apps\DB Modeling")
        .tree_read_only()
        .owned_by_other();
    assert_eq!(disabled_reason(&env), None);
    assert_eq!(*env.tree_probed.borrow(), Vec::<PathBuf>::new());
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

/// Cria um diretório imitando um bundle (`X.app/Contents/MacOS`) e devolve (raiz, `MacOS`).
#[cfg(unix)]
fn fake_bundle() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let bundle = tmp.path().join("X.app");
    let macos = bundle.join("Contents").join("MacOS");
    fs::create_dir_all(&macos).expect("mkdir");
    fs::write(macos.join("bin"), b"x").expect("bin");
    (tmp, bundle, macos)
}

/// Lista (ordenada) todos os caminhos sob `root`, sem seguir links.
#[cfg(unix)]
fn list_tree(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).expect("ls").flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                stack.push(path.clone());
            }
            out.push(path);
        }
    }
    out.sort();
    out
}

/// Restaura o modo `0o755` ao sair de escopo, mesmo se o teste entrar em pânico.
#[cfg(unix)]
struct RestoreMode(PathBuf);

#[cfg(unix)]
impl RestoreMode {
    /// Aplica `mode` em `path` e devolve a guarda que restaura o modo de diretório comum.
    fn apply(path: &Path, mode: u32) -> Self {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("chmod");
        Self(path.to_path_buf())
    }
}

#[cfg(unix)]
impl Drop for RestoreMode {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(RESTORED_DIR_MODE));
    }
}

/// Modo de diretório restaurado pela guarda.
#[cfg(unix)]
const RESTORED_DIR_MODE: u32 = 0o755;
/// Modo somente leitura/execução usado para simular diretório sem escrita.
#[cfg(unix)]
const READ_ONLY_DIR_MODE: u32 = 0o555;

#[cfg(unix)]
#[test]
fn sistema_arvore_gravavel_nao_cria_arquivos_no_bundle() {
    let (_tmp, bundle, _macos) = fake_bundle();
    let before = list_tree(&bundle);
    assert!(SystemEnv.tree_updatable(&bundle));
    assert_eq!(list_tree(&bundle), before, "a sonda não pode tocar no selo");
}

#[cfg(unix)]
#[test]
fn sistema_arvore_com_subdiretorio_sem_escrita_nao_e_gravavel() {
    let (_tmp, bundle, macos) = fake_bundle();
    let before = list_tree(&bundle);
    let _restore = RestoreMode::apply(&macos, READ_ONLY_DIR_MODE);
    let writable = SystemEnv.tree_updatable(&bundle);
    let after = list_tree(&bundle);
    // Como root o `access(2)` passa mesmo assim: não há o que afirmar.
    if unix_fs::effective_uid() != 0 {
        assert!(!writable);
    }
    assert_eq!(after, before, "nenhum arquivo criado no bundle");
}

#[cfg(unix)]
#[test]
fn sistema_arvore_inexistente_nao_e_gravavel() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert!(!SystemEnv.tree_updatable(&dir.path().join("nao-existe.app")));
}

#[cfg(unix)]
#[test]
fn sistema_arvore_nao_segue_symlink_para_diretorio_sem_escrita() {
    use std::os::unix::fs::symlink;
    let (tmp, bundle, _macos) = fake_bundle();
    let outside = tmp.path().join("fora");
    fs::create_dir(&outside).expect("mkdir");
    symlink(&outside, bundle.join("Contents").join("link")).expect("symlink");
    let _restore = RestoreMode::apply(&outside, READ_ONLY_DIR_MODE);
    let writable = SystemEnv.tree_updatable(&bundle);
    assert!(writable, "o alvo do symlink fica fora do bundle");
}

#[cfg(unix)]
#[test]
fn sistema_dono_do_bundle_criado_pelo_usuario_e_o_usuario_atual() {
    let (_tmp, bundle, _macos) = fake_bundle();
    assert!(SystemEnv.owned_by_current_user(&bundle));
}

#[cfg(unix)]
#[test]
fn sistema_dono_de_caminho_inexistente_nao_e_o_usuario() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert!(!SystemEnv.owned_by_current_user(&dir.path().join("nao-existe")));
}

// --- Decisão por entrada (pura, sem FFI) ---------------------------------------------------------

/// UID de um usuário comum nos testes da decisão.
#[cfg(unix)]
const TEST_UID: u32 = 501;
/// UID de outro usuário (ex.: `root`) nos testes da decisão.
#[cfg(unix)]
const OTHER_UID: u32 = 0;
/// UID efetivo de um usuário comum diferente do dono, para o caso "grupo grava mas é de outro".
#[cfg(unix)]
const OTHER_USER_UID: u32 = 502;

#[cfg(unix)]
#[test]
fn entrada_diretorio_do_usuario_gravavel_nao_bloqueia() {
    assert!(!unix_fs::entry_blocks_update(
        TEST_UID, TEST_UID, true, true, 0
    ));
}

#[cfg(unix)]
#[test]
fn entrada_diretorio_gravavel_pelo_grupo_mas_de_outro_dono_bloqueia() {
    // `root:admin 775`: `access(2)` passa pelo grupo, mas `utimes`/`chmod` exigem ser o dono.
    assert!(unix_fs::entry_blocks_update(
        OTHER_USER_UID,
        TEST_UID,
        true,
        true,
        0
    ));
}

#[cfg(unix)]
#[test]
fn entrada_diretorio_de_outro_dono_nao_bloqueia_para_root() {
    assert!(!unix_fs::entry_blocks_update(
        TEST_UID, OTHER_UID, true, true, 0
    ));
}

#[cfg(unix)]
#[test]
fn entrada_diretorio_sem_escrita_bloqueia_mesmo_sendo_do_usuario() {
    assert!(unix_fs::entry_blocks_update(
        TEST_UID, TEST_UID, true, false, 0
    ));
}

#[cfg(unix)]
#[test]
fn entrada_arquivo_do_usuario_somente_leitura_nao_bloqueia() {
    // O `rsync` troca arquivos do próprio usuário criando temporário e renomeando no diretório pai.
    assert!(!unix_fs::entry_blocks_update(
        TEST_UID, TEST_UID, false, false, 0
    ));
}

#[cfg(unix)]
#[test]
fn entrada_arquivo_de_outro_dono_bloqueia() {
    // `rsync -a` aplica `utimes`/`chmod` em arquivos preservados, falhando com EPERM se forem de root.
    assert!(unix_fs::entry_blocks_update(
        OTHER_UID, TEST_UID, false, true, 0
    ));
}

#[cfg(unix)]
#[test]
fn entrada_arquivo_de_outro_dono_nao_bloqueia_para_root() {
    assert!(!unix_fs::entry_blocks_update(
        TEST_UID, OTHER_UID, false, true, 0
    ));
}

#[cfg(target_os = "macos")]
#[test]
fn entrada_com_flag_imutavel_ou_append_bloqueia_em_qualquer_tipo() {
    for flag in [
        libc::UF_IMMUTABLE,
        libc::SF_IMMUTABLE,
        libc::UF_APPEND,
        libc::SF_APPEND,
    ] {
        for is_dir in [false, true] {
            assert!(
                unix_fs::entry_blocks_update(TEST_UID, TEST_UID, is_dir, true, flag),
                "flag {flag:#x}, dir={is_dir}"
            );
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn entrada_com_flag_irrelevante_nao_bloqueia() {
    // `UF_NODUMP` não impede escrita nem troca de arquivo.
    assert!(!unix_fs::entry_blocks_update(
        TEST_UID,
        TEST_UID,
        false,
        true,
        libc::UF_NODUMP
    ));
}

// --- `chflags uchg` num arquivo do bundle (macOS) ------------------------------------------------

/// Binário do macOS que altera flags de arquivo (só nos testes).
#[cfg(target_os = "macos")]
const CHFLAGS_BIN: &str = "chflags";
/// Liga a flag imutável do usuário.
#[cfg(target_os = "macos")]
const CHFLAGS_SET_IMMUTABLE: &str = "uchg";
/// Desliga a flag imutável do usuário.
#[cfg(target_os = "macos")]
const CHFLAGS_CLEAR_IMMUTABLE: &str = "nouchg";

/// Remove `uchg` ao sair de escopo (o `tempdir` não consegue apagar arquivo imutável).
#[cfg(target_os = "macos")]
struct ClearImmutable(PathBuf);

#[cfg(target_os = "macos")]
impl ClearImmutable {
    /// Liga `uchg` em `path`; `None` se o `chflags` não estiver disponível ou falhar.
    fn set(path: &Path) -> Option<Self> {
        let ok = std::process::Command::new(CHFLAGS_BIN)
            .arg(CHFLAGS_SET_IMMUTABLE)
            .arg(path)
            .status()
            .is_ok_and(|status| status.success());
        ok.then(|| Self(path.to_path_buf()))
    }
}

#[cfg(target_os = "macos")]
impl Drop for ClearImmutable {
    fn drop(&mut self) {
        let _ = std::process::Command::new(CHFLAGS_BIN)
            .arg(CHFLAGS_CLEAR_IMMUTABLE)
            .arg(&self.0)
            .status();
    }
}

#[cfg(target_os = "macos")]
#[test]
fn sistema_arvore_com_arquivo_imutavel_nao_e_atualizavel() {
    let (_tmp, bundle, macos) = fake_bundle();
    let binary = macos.join("bin");
    assert!(SystemEnv.tree_updatable(&bundle), "antes da flag");
    let Some(_clear) = ClearImmutable::set(&binary) else {
        return; // sem `chflags` utilizável neste ambiente
    };
    assert!(!SystemEnv.tree_updatable(&bundle), "arquivo com uchg");
}

// --- Tipo de instalação no macOS (`install_kind`, D1) ------------------------------------------

/// Saída real de `pkgutil --file-info "/Applications/DB Modeling.app"` (macOS 27, instalação pelo
/// `.pkg`).
const PKGUTIL_OUTPUT_OWNED: &str = "volume: /\npath: /Applications/DB Modeling.app\n\npkgid: com.dbmodeling.app\npkg-version: 0.9.0\ninstall-time: 1797357579\nuid: 0\ngid: 0\nmode: 40755\n";

const BUNDLE_PKG: &str = "/Applications/DB Modeling.app";

fn mac_pkg_env() -> FakeEnv {
    FakeEnv::new(TargetOs::MacOs).app(BUNDLE_PKG)
}

#[test]
fn macos_pkg_do_root_em_applications_e_elegivel_como_package() {
    let env = mac_pkg_env().pkg_owned().tree_read_only().owned_by_other();
    assert_eq!(install_kind(&env), Ok(Some(MacosInstallKind::Package)));
    assert_eq!(*env.pkg_probed.borrow(), vec![PathBuf::from(BUNDLE_PKG)]);
    assert_eq!(disabled_reason(&env), None);
}

#[test]
fn macos_pkg_com_applications_sem_escrita_continua_package() {
    // Usuário padrão: `/Applications` é `root:admin 775`; a senha de admin vem no instalador.
    let env = mac_pkg_env()
        .pkg_owned()
        .read_only()
        .tree_read_only()
        .owned_by_other();
    assert_eq!(install_kind(&env), Ok(Some(MacosInstallKind::Package)));
    assert_eq!(disabled_reason(&env), None);
    assert_eq!(
        *env.probed.borrow(),
        Vec::<PathBuf>::new(),
        "o teste de Package vem antes da sonda de escrita"
    );
    assert_eq!(*env.tree_probed.borrow(), Vec::<PathBuf>::new());
}

#[test]
fn macos_root_fora_de_applications_e_gerenciado_pelo_sistema() {
    // `macos_pkg_owns` já responde `false` para um caminho que não é o de `/Applications`.
    let env = FakeEnv::new(TargetOs::MacOs)
        .app("/opt/DB Modeling.app")
        .tree_read_only()
        .owned_by_other();
    assert_eq!(install_kind(&env), Err(DisabledReason::SystemManaged));
    assert_eq!(disabled_reason(&env), Some(DisabledReason::SystemManaged));
}

#[test]
fn macos_recibo_esquecido_com_bundle_do_root_e_gerenciado_pelo_sistema() {
    let env = mac_pkg_env().tree_read_only().owned_by_other();
    assert_eq!(install_kind(&env), Err(DisabledReason::SystemManaged));
}

#[test]
fn macos_recibo_orfao_com_bundle_do_usuario_e_bundle() {
    // O recibo continua existindo (o `uid` dele vem do BOM e ainda diz `0`), mas o bundle em disco
    // é do usuário (cópia do `.dmg` por cima ou `chown -R`): quem decide é o dono no disco.
    let env = mac_pkg_env().orphan_receipt();
    assert_eq!(install_kind(&env), Ok(Some(MacosInstallKind::Bundle)));
    assert_eq!(disabled_reason(&env), None);
    assert!(
        env.pkg_probed
            .borrow()
            .iter()
            .all(|path| path == Path::new(BUNDLE_PKG))
    );
}

#[test]
fn macos_recibo_orfao_sem_escrita_e_not_writable_e_nao_package() {
    let env = mac_pkg_env().orphan_receipt().read_only();
    assert_eq!(install_kind(&env), Err(DisabledReason::NotWritable));
}

#[test]
fn macos_bundle_do_usuario_sem_escrita_continua_not_writable() {
    let env = mac_pkg_env().read_only();
    assert_eq!(install_kind(&env), Err(DisabledReason::NotWritable));
}

#[test]
fn macos_translocation_vence_o_teste_de_package() {
    let env = FakeEnv::new(TargetOs::MacOs)
        .app("/private/var/folders/ab/xyz/T/AppTranslocation/8A1B/d/DB Modeling.app")
        .pkg_owned();
    assert_eq!(install_kind(&env), Err(DisabledReason::AppTranslocation));
    assert_eq!(*env.pkg_probed.borrow(), Vec::<PathBuf>::new());
}

#[test]
fn explicacao_por_variavel_vence_o_teste_de_package() {
    let env = mac_pkg_env()
        .pkg_owned()
        .var("DBM_UPDATE_EXPLANATION", "Use o gerenciador");
    assert_eq!(
        install_kind(&env),
        Err(DisabledReason::Env("Use o gerenciador".into()))
    );
}

#[test]
fn fora_do_macos_nao_ha_tipo_de_instalacao_nem_consulta_ao_recibo() {
    let linux = FakeEnv::new(TargetOs::Linux).pkg_owned();
    assert_eq!(install_kind(&linux), Ok(None));
    let windows = FakeEnv::new(TargetOs::Windows)
        .app(r"D:\Apps\DB Modeling")
        .pkg_owned();
    assert_eq!(install_kind(&windows), Ok(None));
    assert_eq!(*linux.pkg_probed.borrow(), Vec::<PathBuf>::new());
    assert_eq!(*windows.pkg_probed.borrow(), Vec::<PathBuf>::new());
}

#[test]
fn macos_sem_bundle_continua_bloqueado_sem_consultar_o_recibo() {
    let env = FakeEnv::new(TargetOs::MacOs).pkg_owned();
    assert_eq!(install_kind(&env), Err(DisabledReason::UnknownAppLocation));
}

// --- `pkgutil --file-info`: parse puro e decisão por caminho canônico --------------------------

#[test]
fn pkgutil_saida_real_do_pkg_do_app_e_reconhecida() {
    assert!(pkgutil_file_info_has_receipt(
        PKGUTIL_OUTPUT_OWNED,
        MACOS_PKG_ID
    ));
}

#[test]
fn pkgutil_outro_pacote_nao_e_reconhecido() {
    let out = PKGUTIL_OUTPUT_OWNED.replace("com.dbmodeling.app", "com.outro.app");
    assert!(!pkgutil_file_info_has_receipt(&out, MACOS_PKG_ID));
}

#[test]
fn pkgutil_id_parecido_nao_e_reconhecido() {
    let out = PKGUTIL_OUTPUT_OWNED.replace("com.dbmodeling.app", "com.dbmodeling.app.helper");
    assert!(!pkgutil_file_info_has_receipt(&out, MACOS_PKG_ID));
}

#[test]
fn pkgutil_uid_do_recibo_nao_decide_o_dono() {
    // O `uid` do `pkgutil --file-info` vem do BOM do recibo, não do disco (a prova: o recibo de
    // `/Library/Application Support` mostra modo 40775 enquanto o disco tem 40755). O recibo só
    // prova que o `pkgid` existe; o dono vem do `stat` (ver `bundle_owned_by_package`).
    for uid in ["uid: 0", "uid: 501"] {
        let out = PKGUTIL_OUTPUT_OWNED.replace("uid: 0", uid);
        assert!(pkgutil_file_info_has_receipt(&out, MACOS_PKG_ID), "{uid}");
    }
}

#[test]
fn pkgutil_sem_recibo_ou_saida_vazia_ou_lixo_nao_e_reconhecido() {
    // Caminho sem recibo: só o cabeçalho `volume`/`path`.
    let sem_recibo = "volume: /\npath: /Applications/DB Modeling.app\n";
    assert!(!pkgutil_file_info_has_receipt(sem_recibo, MACOS_PKG_ID));
    assert!(!pkgutil_file_info_has_receipt("", MACOS_PKG_ID));
    assert!(!pkgutil_file_info_has_receipt("uid: 0", MACOS_PKG_ID));
    assert!(!pkgutil_file_info_has_receipt(
        "pkgid: com.outro.app\nuid: 0",
        MACOS_PKG_ID
    ));
}

#[test]
fn pkgutil_varios_recibos_basta_um_bloco_com_o_id() {
    let out = format!(
        "volume: /\npath: x\n\npkgid: com.outro.app\nuid: 0\n\n{}",
        PKGUTIL_OUTPUT_OWNED.split_once("\n\n").unwrap().1
    );
    assert!(pkgutil_file_info_has_receipt(&out, MACOS_PKG_ID));
    // outro recibo sozinho não vale para o id do app
    let outro = "pkgid: com.outro.app\nuid: 0\n\npkgid: com.terceiro.app\nuid: 0\n";
    assert!(!pkgutil_file_info_has_receipt(outro, MACOS_PKG_ID));
}

#[test]
fn pkgutil_aceita_fim_de_linha_crlf_e_espacos() {
    let out = "pkgid:  com.dbmodeling.app \r\nuid: 0 \r\n";
    assert!(pkgutil_file_info_has_receipt(out, MACOS_PKG_ID));
}

#[test]
fn recibo_so_vale_para_o_caminho_canonico_de_applications() {
    use std::cell::Cell;
    let consultas = Cell::new(0_u32);
    let consulta = || {
        consultas.set(consultas.get() + 1);
        Some(PKGUTIL_OUTPUT_OWNED.to_owned())
    };
    assert!(bundle_owned_by_package(
        Path::new(BUNDLE_PKG),
        || Some(ROOT_UID),
        consulta
    ));
    assert_eq!(consultas.get(), 1);

    for fora in [
        "/opt/DB Modeling.app",
        "/Users/ana/Applications/DB Modeling.app",
        "/Applications/DB Modeling.app/Contents",
        "/Applications/Outro.app",
        "DB Modeling.app",
    ] {
        assert!(
            !bundle_owned_by_package(Path::new(fora), || Some(ROOT_UID), consulta),
            "{fora}"
        );
    }
    assert_eq!(
        consultas.get(),
        1,
        "pkgutil nunca é consultado fora de /Applications"
    );
}

#[test]
fn recibo_sem_resposta_do_pkgutil_nao_vale() {
    assert!(!bundle_owned_by_package(
        Path::new(BUNDLE_PKG),
        || Some(ROOT_UID),
        || None
    ));
}

#[test]
fn recibo_com_bundle_do_usuario_no_disco_nao_e_package() {
    use std::cell::Cell;
    let consultas = Cell::new(0_u32);
    let consulta = || {
        consultas.set(consultas.get() + 1);
        Some(PKGUTIL_OUTPUT_OWNED.to_owned())
    };
    // `uid: 0` no recibo (BOM), mas o `stat` do bundle diz usuário comum
    assert!(!bundle_owned_by_package(
        Path::new(BUNDLE_PKG),
        || Some(USER_UID),
        consulta
    ));
    // `stat` ilegível: falha fechada
    assert!(!bundle_owned_by_package(
        Path::new(BUNDLE_PKG),
        || None,
        consulta
    ));
    assert_eq!(
        consultas.get(),
        0,
        "sem dono root no disco, nem consulta o recibo"
    );
}

#[test]
fn bundle_do_root_sem_recibo_no_disco_nao_e_package() {
    assert!(!bundle_owned_by_package(
        Path::new(BUNDLE_PKG),
        || Some(ROOT_UID),
        || Some("volume: /\npath: /Applications/DB Modeling.app\n".to_owned())
    ));
}

#[cfg(unix)]
#[test]
fn sistema_fora_de_applications_nunca_tem_recibo() {
    // O caminho canônico de um bundle temporário não é `/Applications/DB Modeling.app`.
    let (_dir, bundle, _) = fake_bundle();
    assert!(!SystemEnv.macos_pkg_owns(&bundle));
    assert!(!SystemEnv.macos_pkg_owns(Path::new("/nao/existe/DB Modeling.app")));
}

/// Manual (`cargo test -p updater -- --ignored`): exige o app instalado pelo `.pkg` na máquina.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "depende de /Applications/DB Modeling.app instalado pelo .pkg"]
fn sistema_reconhece_o_app_instalado_pelo_pkg() {
    assert!(SystemEnv.macos_pkg_owns(Path::new(BUNDLE_PKG)));
    // segunda leitura vem do cache do processo
    assert!(SystemEnv.macos_pkg_owns(Path::new(BUNDLE_PKG)));
}
