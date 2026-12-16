//! Política de atualização: `auto_update` e razões de desativação.
//!
//! O ambiente (variáveis, arquivos, permissões) entra por [`PolicyEnv`], de modo que os testes
//! não tocam no sistema. A política **falha fechada**: se não der para saber onde o app está
//! instalado, a atualização fica desativada com uma razão explícita.

use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::constants::{
    APP_TRANSLOCATION_MARKER, ENV_PROGRAM_FILES, ENV_UPDATE_EXPLANATION, MACOS_BUNDLE_EXE_DEPTH,
    MACOS_BUNDLE_EXTENSION, MACOS_PKG_BUNDLE_PATH, MACOS_PKG_ID, NORMALIZED_PATH_SEPARATOR,
    PKGUTIL_KEY_PKGID, PKGUTIL_KEY_VALUE_SEPARATOR, ROOT_UID, VERBATIM_PATH_PREFIX,
    WINDOWS_PATH_SEPARATOR, WRITE_PROBE_PREFIX,
};
#[cfg(target_os = "macos")]
use crate::constants::{PKGUTIL_BIN, PKGUTIL_FILE_INFO_ARG};
use crate::platform::TargetOs;

/// Por que o auto-update está desativado, na ordem de precedência de [`disabled_reason`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisabledReason {
    /// Texto vindo de `DBM_UPDATE_EXPLANATION` (override do usuário/empacotador).
    Env(String),
    /// SO ou arquitetura sem política de atualização conhecida.
    UnsupportedPlatform,
    /// Não foi possível determinar o executável/diretório do app (Windows) ou o bundle `.app`
    /// (macOS: binário avulso, de desenvolvimento, fora de um bundle).
    UnknownAppLocation,
    /// Windows: o processo roda de um pacote MSIX (Microsoft Store), que a própria Store atualiza.
    StorePackage,
    /// Windows: diretório do app sob `%ProgramFiles%` (instalação por máquina).
    ProgramFiles,
    /// macOS: bundle sob App Translocation.
    AppTranslocation,
    /// macOS: o bundle foi instalado por outro usuário ou pelo pacote `.pkg` e este usuário não
    /// consegue atualizá-lo (dono diferente, diretório sem escrita ou flags imutáveis).
    SystemManaged,
    /// Sem permissão de escrita onde o app seria atualizado (aproximação, ver [`PolicyEnv`]).
    NotWritable,
}

/// Ambiente consultado pela política; implementado por [`SystemEnv`] e por fakes de teste.
pub trait PolicyEnv {
    /// Valor de uma variável de ambiente.
    fn var(&self, name: &str) -> Option<String>;
    /// Sistema operacional em execução.
    fn target_os(&self) -> Option<TargetOs>;
    /// Diretório do app (Windows: pasta do executável) ou bundle `.app` (macOS). `None` quando
    /// não dá para determinar: a política então **bloqueia** a atualização.
    fn app_dir(&self) -> Option<PathBuf>;
    /// Forma canônica do caminho (expande nomes 8.3, links e prefixo `\\?\`), se possível.
    fn canonicalize(&self, path: &Path) -> Option<PathBuf>;
    /// Se o processo consegue criar arquivos em `dir`. É uma **aproximação** do direito de
    /// escrita (ACLs, volumes somente leitura e cotas podem divergir do resultado real).
    fn is_writable(&self, dir: &Path) -> bool;
    /// Se **toda a árvore** sob `root` (inclusive a raiz) pode ser atualizada por este processo
    /// (`rsync -a --delete`): cada diretório aceita escrita **e** é do usuário efetivo (ou o
    /// processo é `root`, pois `-a` aplica `utimes`/`chmod`, que exigem ser o dono), e nenhuma
    /// entrada tem flag imutável/só-anexar (macOS). Não segue links simbólicos e **não cria
    /// arquivos** (um arquivo dentro de um bundle `.app` quebraria o selo do codesign). Erro de
    /// leitura conta como `false`.
    fn tree_updatable(&self, root: &Path) -> bool;
    /// Se `path` pertence ao usuário efetivo do processo. Só classifica a mensagem quando
    /// [`PolicyEnv::tree_updatable`] falha; onde não há noção de dono, responde `true`.
    fn owned_by_current_user(&self, path: &Path) -> bool;
    /// macOS: `bundle` é a instalação do `.pkg` do app, isto é, o caminho canônico é exatamente
    /// `/Applications/DB Modeling.app`, o bundle **em disco** pertence ao `root` (`stat`) **e** o
    /// recibo `com.dbmodeling.app` existe para esse caminho (`pkgutil --file-info`). O `uid` que o
    /// `pkgutil` mostra vem do BOM do recibo, não do disco, então o dono real vem do `stat`.
    /// Recibo esquecido (`pkgutil --forget`), recibo órfão (o bundle virou do usuário, por
    /// `.dmg` arrastado por cima ou `chown -R`) e cópias fora de `/Applications` dão `false`.
    ///
    /// O padrão é `false` (falha fechada), para ambientes que não são o macOS e para
    /// implementações antigas da trait.
    fn macos_pkg_owns(&self, bundle: &Path) -> bool {
        let _ = bundle;
        false
    }
    /// Windows: o processo tem identidade de pacote MSIX, isto é, foi instalado pela Microsoft
    /// Store (`GetCurrentPackageFullName`). Quem atualiza é a Store; o app não troca o próprio
    /// binário (a pasta `WindowsApps` é somente leitura e a política da Store proíbe).
    ///
    /// O padrão é `false`, para ambientes que não são o Windows e para implementações antigas.
    fn windows_store_package(&self) -> bool {
        false
    }
}

/// Como o app em execução no macOS é atualizado, decidido uma única vez pela política
/// ([`install_kind`]); o instalador do app só consome a resposta, sem detectar de novo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacosInstallKind {
    /// Bundle do usuário, atualizado no lugar (`.dmg` + `rsync`).
    Bundle,
    /// Instalação do `.pkg` em `/Applications` (dono `root`): atualizada pelo `installer`, com
    /// elevação (senha de administrador).
    Package,
}

/// Ambiente real do sistema.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemEnv;

/// Bundle `.app` que contém o executável (`<bundle>/Contents/MacOS/<bin>`), ou `None` se o
/// executável estiver fora de um bundle (binário avulso ou de desenvolvimento).
#[must_use]
pub fn macos_bundle_from_exe(exe: &Path) -> Option<PathBuf> {
    let bundle = exe.ancestors().nth(MACOS_BUNDLE_EXE_DEPTH)?;
    bundle
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(MACOS_BUNDLE_EXTENSION))
        .then(|| bundle.to_path_buf())
}

/// Diretório sondado para estimar o direito de atualizar. No macOS é o **pai** do bundle: criar
/// um arquivo dentro do `.app` (raiz ou `Contents/`) quebraria o selo do codesign. No Windows é
/// a própria pasta do app, onde o instalador grava `install\` e `updates\`.
#[must_use]
pub fn write_probe_dir(os: TargetOs, app_dir: &Path) -> Option<PathBuf> {
    match os {
        TargetOs::Windows => Some(app_dir.to_path_buf()),
        TargetOs::MacOs => app_dir.parent().map(Path::to_path_buf),
        TargetOs::Linux => None,
    }
}

/// FFI mínima (`libc`) da sonda do bundle: `faccessat(2)` por diretório, dono por `geteuid(2)` e,
/// no macOS, flags de arquivo (`st_flags`).
#[cfg(unix)]
#[allow(unsafe_code)]
mod unix_fs {
    use std::ffi::CString;
    use std::fs::{self, Metadata};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;

    /// Flags que impedem o `rsync` de substituir ou apagar a entrada (imutável ou só-anexar).
    #[cfg(target_os = "macos")]
    const BLOCKING_FLAGS: u32 =
        libc::UF_IMMUTABLE | libc::SF_IMMUTABLE | libc::UF_APPEND | libc::SF_APPEND;
    /// Fora do macOS não há flags de arquivo a checar.
    #[cfg(not(target_os = "macos"))]
    const BLOCKING_FLAGS: u32 = 0;

    /// `faccessat(AT_FDCWD, path, W_OK, AT_EACCESS) == 0`: checa o uid **efetivo** (coerente com
    /// `geteuid`); caminho com NUL interno conta como não gravável.
    fn can_write(path: &Path) -> bool {
        let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
            return false;
        };
        // SAFETY: `c_path` é uma string C válida, terminada em NUL, que vive durante a chamada;
        // `AT_FDCWD` torna o caminho relativo ao diretório atual (aqui é sempre absoluto) e a
        // função não retém o ponteiro.
        unsafe {
            libc::faccessat(
                libc::AT_FDCWD,
                c_path.as_ptr(),
                libc::W_OK,
                libc::AT_EACCESS,
            ) == 0
        }
    }

    /// Flags de arquivo (`st_flags`) da entrada; sempre `0` fora do macOS.
    fn file_flags(meta: &Metadata) -> u32 {
        #[cfg(target_os = "macos")]
        {
            std::os::macos::fs::MetadataExt::st_flags(meta)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = meta;
            0
        }
    }

    /// Decide, para uma entrada da árvore, se ela impede o `rsync -a --delete` de atualizar o
    /// bundle. Pura (sem FFI), para ser testável sem ser `root`.
    ///
    /// - flag imutável/só-anexar em **qualquer** tipo de entrada bloqueia;
    /// - qualquer entrada (diretório, arquivo ou link) de outro dono bloqueia quando o processo
    ///   não é `root`, porque `rsync -a` aplica `utimes`/`chmod`/`lutimes` em entradas preservadas
    ///   e essas chamadas exigem ser o dono (`EPERM`);
    /// - diretório exige permissão de escrita; arquivo do próprio usuário pode ser somente leitura
    ///   porque o `rsync` troca arquivos criando temporário e renomeando no diretório pai.
    #[cfg_attr(
        not(target_os = "macos"),
        allow(
            clippy::bad_bit_mask,
            reason = "fora do macOS não há st_flags e BLOCKING_FLAGS é 0 de propósito"
        )
    )]
    pub(super) fn entry_blocks_update(
        uid: u32,
        euid: u32,
        is_dir: bool,
        writable: bool,
        flags: u32,
    ) -> bool {
        if flags & BLOCKING_FLAGS != 0 {
            return true;
        }
        if euid != 0 && uid != euid {
            return true;
        }
        is_dir && !writable
    }

    /// Aplica [`entry_blocks_update`] a uma entrada já lida (sem seguir link).
    fn blocks(path: &Path, meta: &Metadata, euid: u32) -> bool {
        let is_dir = meta.is_dir();
        let writable = !is_dir || can_write(path);
        entry_blocks_update(meta.uid(), euid, is_dir, writable, file_flags(meta))
    }

    /// Nenhuma entrada sob `root` (inclusive ele) impede a atualização; links não são seguidos.
    pub(super) fn tree_updatable(root: &Path) -> bool {
        let euid = effective_uid();
        let Ok(root_meta) = fs::symlink_metadata(root) else {
            return false;
        };
        if !root_meta.is_dir() || blocks(root, &root_meta, euid) {
            return false;
        }
        let mut pending = vec![root.to_path_buf()];
        while let Some(dir) = pending.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                return false;
            };
            for entry in entries {
                let Ok(entry) = entry else {
                    return false;
                };
                let path = entry.path();
                // `DirEntry::metadata` não segue links simbólicos.
                let Ok(meta) = entry.metadata() else {
                    return false;
                };
                if blocks(&path, &meta, euid) {
                    return false;
                }
                if meta.is_dir() {
                    pending.push(path);
                }
            }
        }
        true
    }

    /// UID efetivo do processo.
    pub(super) fn effective_uid() -> u32 {
        // SAFETY: `geteuid` não tem pré-condições nem efeitos colaterais.
        unsafe { libc::geteuid() }
    }

    /// O dono de `path` (sem seguir link) é o usuário efetivo; erro ao ler ⇒ `false`.
    pub(super) fn owned_by_current_user(path: &Path) -> bool {
        fs::symlink_metadata(path).is_ok_and(|meta| meta.uid() == effective_uid())
    }
}

/// Arquivo de sonda removido ao sair de escopo (RAII), mesmo em caso de pânico.
struct ProbeFile(PathBuf);

impl Drop for ProbeFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Contador que garante nome único por sonda dentro do processo.
static PROBE_COUNTER: AtomicU64 = AtomicU64::new(0);

impl PolicyEnv for SystemEnv {
    fn var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    fn target_os(&self) -> Option<TargetOs> {
        TargetOs::current()
    }

    fn app_dir(&self) -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        match self.target_os()? {
            TargetOs::Windows => exe.parent().map(Path::to_path_buf),
            TargetOs::MacOs => macos_bundle_from_exe(&exe),
            TargetOs::Linux => None,
        }
    }

    fn canonicalize(&self, path: &Path) -> Option<PathBuf> {
        fs::canonicalize(path).ok()
    }

    fn is_writable(&self, dir: &Path) -> bool {
        let name = format!(
            "{WRITE_PROBE_PREFIX}{}-{}",
            std::process::id(),
            PROBE_COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = dir.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => {
                let _guard = ProbeFile(path);
                drop(file);
                true
            }
            Err(_) => false,
        }
    }

    fn tree_updatable(&self, root: &Path) -> bool {
        #[cfg(unix)]
        {
            unix_fs::tree_updatable(root)
        }
        #[cfg(not(unix))]
        {
            // Só o macOS sonda a árvore do bundle.
            let _ = root;
            true
        }
    }

    fn owned_by_current_user(&self, path: &Path) -> bool {
        #[cfg(unix)]
        {
            unix_fs::owned_by_current_user(path)
        }
        #[cfg(not(unix))]
        {
            // Só o macOS classifica o dono do bundle.
            let _ = path;
            true
        }
    }

    fn macos_pkg_owns(&self, bundle: &Path) -> bool {
        #[cfg(target_os = "macos")]
        {
            use std::os::unix::fs::MetadataExt;

            fs::canonicalize(bundle).is_ok_and(|canonical| {
                bundle_owned_by_package(
                    &canonical,
                    || fs::metadata(&canonical).ok().map(|meta| meta.uid()),
                    pkgutil_file_info,
                )
            })
        }
        #[cfg(not(target_os = "macos"))]
        {
            // Só o macOS tem recibo de `.pkg`.
            let _ = bundle;
            false
        }
    }

    fn windows_store_package(&self) -> bool {
        #[cfg(windows)]
        {
            current_process_has_package()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }
}

/// Windows: o processo tem identidade de pacote (MSIX), por FFI com `windows-sys`.
#[cfg(windows)]
#[allow(unsafe_code)]
fn current_process_has_package() -> bool {
    use windows_sys::Win32::Foundation::APPMODEL_ERROR_NO_PACKAGE;
    use windows_sys::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;

    // Pergunta só o tamanho (buffer nulo): sem pacote a resposta é `APPMODEL_ERROR_NO_PACKAGE`;
    // com pacote, "buffer insuficiente".
    let mut len: u32 = 0;
    // SAFETY: `len` é um `u32` local válido e buffer nulo com tamanho 0 é o uso documentado para
    // consultar o tamanho; a função não escreve no buffer.
    let status = unsafe { GetCurrentPackageFullName(&raw mut len, std::ptr::null_mut()) };
    status != APPMODEL_ERROR_NO_PACKAGE
}

/// Saída de `pkgutil --file-info /Applications/DB Modeling.app`, lida **uma vez por processo** e
/// guardada: o caminho é sempre o mesmo (a consulta só acontece para ele, ver
/// [`bundle_owned_by_package`]) e a política é chamada em vários pontos (UI, worker, instalador).
/// `None` se o `pkgutil` não executou ou saiu com erro (caminho sem recibo).
#[cfg(target_os = "macos")]
fn pkgutil_file_info() -> Option<String> {
    use std::process::{Command, Stdio};
    use std::sync::OnceLock;

    static OUTPUT: OnceLock<Option<String>> = OnceLock::new();
    OUTPUT
        .get_or_init(|| {
            // Ambiente limpo: o `pkgutil` não depende de variáveis herdadas do app/Terminal.
            let output = Command::new(PKGUTIL_BIN)
                .arg(PKGUTIL_FILE_INFO_ARG)
                .arg(MACOS_PKG_BUNDLE_PATH)
                .env_clear()
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .ok()?;
            output
                .status
                .success()
                .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
        })
        .clone()
}

/// `canonical` é exatamente `/Applications/DB Modeling.app`, o dono **no disco** é o `root`
/// (`disk_owner_uid`, o `stat` do bundle) **e** a saída de `pkgutil --file-info` (`query`) mostra o
/// recibo do app. O `uid` do recibo é ignorado: vem do BOM e não acompanha o disco. Pura: `stat` e
/// `pkgutil` entram por parâmetro e só são chamados se as condições anteriores valem (o `pkgutil`
/// nunca roda para um bundle que não é do `root`).
#[cfg_attr(
    not(any(target_os = "macos", test)),
    allow(
        dead_code,
        reason = "só o macOS consulta o recibo; os testes cobrem a lógica"
    )
)]
pub(crate) fn bundle_owned_by_package(
    canonical: &Path,
    disk_owner_uid: impl FnOnce() -> Option<u32>,
    query: impl FnOnce() -> Option<String>,
) -> bool {
    canonical == Path::new(MACOS_PKG_BUNDLE_PATH)
        && disk_owner_uid() == Some(ROOT_UID)
        && query().is_some_and(|output| pkgutil_file_info_has_receipt(&output, MACOS_PKG_ID))
}

/// Interpreta a saída de `pkgutil --file-info <caminho>`: blocos `chave: valor` separados por
/// linha em branco (o primeiro traz `volume`/`path`; cada recibo traz `pkgid`, `uid`, ...).
/// Verdadeiro se **algum** bloco tem `pkgid` igual a `wanted_id`. O `uid`/`mode` do bloco **não**
/// é usado: vêm do BOM do recibo e não refletem o disco.
#[cfg_attr(
    not(any(target_os = "macos", test)),
    allow(
        dead_code,
        reason = "só o macOS consulta o recibo; os testes cobrem a lógica"
    )
)]
pub(crate) fn pkgutil_file_info_has_receipt(output: &str, wanted_id: &str) -> bool {
    output
        .lines()
        .filter_map(|line| line.split_once(PKGUTIL_KEY_VALUE_SEPARATOR))
        .any(|(key, value)| key.trim() == PKGUTIL_KEY_PKGID && value.trim() == wanted_id)
}

/// Texto não vazio (após `trim`), senão `None`.
fn non_blank(text: &str) -> Option<String> {
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Forma comparável de um caminho: sem `\\?\`, minúsculas, `/` como separador e sem `/` final.
fn normalize(path: &str) -> String {
    let bare = path.strip_prefix(VERBATIM_PATH_PREFIX).unwrap_or(path);
    bare.replace(
        WINDOWS_PATH_SEPARATOR,
        &NORMALIZED_PATH_SEPARATOR.to_string(),
    )
    .trim_end_matches(NORMALIZED_PATH_SEPARATOR)
    .to_lowercase()
}

/// Caminho canonicalizado pelo ambiente (se possível; senão o próprio texto), já normalizado.
fn comparable(env: &dyn PolicyEnv, path: &Path) -> String {
    let resolved = env.canonicalize(path).unwrap_or_else(|| path.to_path_buf());
    normalize(&resolved.to_string_lossy())
}

/// `dir` é `root` ou está dentro dele, por componentes e sem diferenciar caixa.
fn is_under(env: &dyn PolicyEnv, dir: &Path, root: &Path) -> bool {
    let root = comparable(env, root);
    if root.is_empty() {
        return false;
    }
    let dir = comparable(env, dir);
    dir == root || dir.starts_with(&format!("{root}{NORMALIZED_PATH_SEPARATOR}"))
}

fn under_program_files(env: &dyn PolicyEnv, dir: &Path) -> bool {
    ENV_PROGRAM_FILES
        .iter()
        .filter_map(|name| env.var(name))
        .any(|root| is_under(env, dir, Path::new(&root)))
}

/// Detecta App Translocation no macOS sem diferenciar caixa (APFS/HFS+ costuma ser case-insensitive)
/// e conferindo tanto o caminho bruto quanto o canonicalizado (caso passe por symlink).
fn is_app_translocated(env: &dyn PolicyEnv, app_dir: &Path) -> bool {
    let marker = APP_TRANSLOCATION_MARKER.to_lowercase();
    let raw_matches = normalize(&app_dir.to_string_lossy()).contains(&marker);
    raw_matches
        || env
            .canonicalize(app_dir)
            .is_some_and(|resolved| normalize(&resolved.to_string_lossy()).contains(&marker))
}

/// Classifica a instalação e decide se ela pode se atualizar. **Fonte única** da elegibilidade:
/// [`disabled_reason`] é só `install_kind(env).err()` e o instalador do macOS consome o tipo daqui.
///
/// Ordem de precedência:
/// 1. variável `DBM_UPDATE_EXPLANATION` (opt-out manual; os pacotes `.deb`/`.rpm` não instalam
///    mais arquivo de explicação, eles se atualizam como as demais instalações);
/// 2. SO desconhecido: falha fechada;
/// 3. Windows com identidade de pacote MSIX (instalação pela Microsoft Store, que atualiza o app)
///    — antes do local do app, porque o pacote fica em `%ProgramFiles%\WindowsApps`;
/// 4. local do app indeterminado (Windows/macOS): falha fechada; Windows com o app sob
///    `%ProgramFiles%` ou sem escrita;
/// 5. macOS com o bundle em App Translocation;
/// 6. macOS com o bundle da instalação do `.pkg` (`/Applications/DB Modeling.app`, recibo
///    `com.dbmodeling.app`, dono `root`): elegível como [`MacosInstallKind::Package`], **antes**
///    da sonda de escrita, porque um usuário padrão não escreve em `/Applications` e mesmo assim
///    pode atualizar pedindo a senha de um administrador;
/// 7. macOS sem escrita no diretório pai do bundle ou com algum item que o `rsync` não consegue
///    atualizar (diretório sem escrita ou de outro dono, flag imutável): `SystemManaged` se a
///    raiz do bundle é de outro dono (cópia do `root` sem recibo ou fora de `/Applications`);
///    `NotWritable` se é do usuário. Fora isso, [`MacosInstallKind::Bundle`].
///
/// `Ok(None)`: pode atualizar, e o tipo só existe no macOS (Windows e Linux seguem o próprio
/// instalador).
///
/// # Errors
/// A [`DisabledReason`] que desativa a atualização.
pub fn install_kind(env: &dyn PolicyEnv) -> Result<Option<MacosInstallKind>, DisabledReason> {
    if let Some(text) = env.var(ENV_UPDATE_EXPLANATION).and_then(|t| non_blank(&t)) {
        return Err(DisabledReason::Env(text));
    }
    let Some(os) = env.target_os() else {
        return Err(DisabledReason::UnsupportedPlatform);
    };
    if os == TargetOs::Linux {
        return Ok(None);
    }
    if os == TargetOs::Windows && env.windows_store_package() {
        return Err(DisabledReason::StorePackage);
    }
    let Some(app_dir) = env.app_dir() else {
        return Err(DisabledReason::UnknownAppLocation);
    };
    if os == TargetOs::Windows && under_program_files(env, &app_dir) {
        return Err(DisabledReason::ProgramFiles);
    }
    if os == TargetOs::MacOs && is_app_translocated(env, &app_dir) {
        return Err(DisabledReason::AppTranslocation);
    }
    if os == TargetOs::MacOs && env.macos_pkg_owns(&app_dir) {
        return Ok(Some(MacosInstallKind::Package));
    }
    let Some(probe) = write_probe_dir(os, &app_dir) else {
        return Err(DisabledReason::UnknownAppLocation);
    };
    if !env.is_writable(&probe) {
        return Err(DisabledReason::NotWritable);
    }
    // O `rsync` do instalador do macOS grava dentro do bundle: poder escrever na pasta pai não
    // basta quando o bundle é de outro dono (`.pkg` como `root:wheel` sem recibo).
    if os == TargetOs::MacOs {
        if !env.tree_updatable(&app_dir) {
            return Err(if env.owned_by_current_user(&app_dir) {
                DisabledReason::NotWritable
            } else {
                DisabledReason::SystemManaged
            });
        }
        return Ok(Some(MacosInstallKind::Bundle));
    }
    Ok(None)
}

/// Razão de desativação (ver [`install_kind`] para a ordem de precedência). `None` significa que
/// o ambiente permite atualizar, inclusive pelo pacote (`Package`).
#[must_use]
pub fn disabled_reason(env: &dyn PolicyEnv) -> Option<DisabledReason> {
    install_kind(env).err()
}

/// Pode haver checagem **automática** (polling)? Exige `auto_update` ligado e nenhuma razão.
#[must_use]
pub fn may_check_automatically(auto_update: bool, reason: Option<&DisabledReason>) -> bool {
    auto_update && reason.is_none()
}

/// Pode haver checagem **manual**? Só uma razão de desativação a impede (`auto_update = false`
/// não impede).
#[must_use]
pub fn may_check_manually(reason: Option<&DisabledReason>) -> bool {
    reason.is_none()
}

#[cfg(test)]
mod tests;
