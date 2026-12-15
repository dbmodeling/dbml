//! Lógica pura do instalador macOS: linhas de comando de `hdiutil`/`codesign`/`rsync`, parsing do
//! plist de `hdiutil attach` e do Team ID. Não executa nada.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::constants::macos_update::{
    APPLESCRIPT_ELEVATED_INSTALL, ARG_FORCE, ARG_MOUNTROOT, ARG_NOBROWSE, ARG_PLIST, ARG_READONLY,
    CODESIGN_IDENTITY_ARGS, CODESIGN_VERIFY_ARGS, DIR_TRAILING_SLASH, ELEVATED_EXIT_CANCELLED,
    ELEVATED_EXIT_INSTALLER_FAILED, ELEVATED_EXIT_OK, ELEVATED_EXIT_SHA_MISMATCH,
    ELEVATED_EXIT_TEAM_MISMATCH, HDIUTIL_ATTACH, HDIUTIL_DETACH, MOUNT_ROOT_PREFIX, NO_TEAM_ID_ARG,
    OPEN_ARG_APP, OSASCRIPT_ARG_EXPRESSION, PKG_INFO_VERSION_PREFIX, PKGUTIL_PKG_INFO_ARG,
    PLIST_KEY_DEV_ENTRY, PLIST_KEY_MOUNT_POINT, PLIST_STRING_CLOSE, PLIST_STRING_OPEN,
    PLUTIL_EXTRACT_ARGS, RSYNC_ARGS, RSYNC_EXCLUDE_ICON, RSYNC_PERMISSION_PATTERNS,
    SHELL_ELEVATED_INSTALL, STDERR_MAX_CHARS, SYSTEM_INSTALLER_APP, TEAM_ID_NOT_SET,
    TEAM_ID_PREFIX,
};

pub(super) fn os(text: &str) -> OsString {
    OsString::from(text)
}

/// `hdiutil attach -nobrowse -readonly -plist -mountroot <mount_root> <dmg>`.
#[must_use]
pub fn attach_args(dmg: &Path, mount_root: &Path) -> Vec<OsString> {
    vec![
        os(HDIUTIL_ATTACH),
        os(ARG_NOBROWSE),
        os(ARG_READONLY),
        os(ARG_PLIST),
        os(ARG_MOUNTROOT),
        mount_root.as_os_str().to_owned(),
        dmg.as_os_str().to_owned(),
    ]
}

/// `hdiutil detach -force <alvo>` (ponto de montagem ou `/dev/diskN`).
#[must_use]
pub fn detach_args(target: &OsString) -> Vec<OsString> {
    vec![os(HDIUTIL_DETACH), os(ARG_FORCE), target.clone()]
}

/// `codesign --verify --deep --strict <app>`.
#[must_use]
pub fn verify_args(app: &Path) -> Vec<OsString> {
    CODESIGN_VERIFY_ARGS
        .iter()
        .map(|arg| os(arg))
        .chain([app.as_os_str().to_owned()])
        .collect()
}

/// `codesign -d --verbose=4 <app>` (a identidade sai em `stderr`).
#[must_use]
pub fn identity_args(app: &Path) -> Vec<OsString> {
    CODESIGN_IDENTITY_ARGS
        .iter()
        .map(|arg| os(arg))
        .chain([app.as_os_str().to_owned()])
        .collect()
}

/// `dir` com barra final (o `rsync` então copia o **conteúdo** do diretório).
pub(super) fn with_trailing_slash(dir: &Path) -> OsString {
    let mut text = dir.as_os_str().to_owned();
    if !text.to_string_lossy().ends_with(DIR_TRAILING_SLASH) {
        text.push(DIR_TRAILING_SLASH);
    }
    text
}

/// `rsync -av --delete --exclude "Icon?" <app montado>/ <bundle>/`. Cada caminho é um argumento:
/// o espaço de `DB Modeling.app` nunca passa por shell, então não precisa de aspas.
#[must_use]
pub fn rsync_args(mounted_app: &Path, bundle: &Path) -> Vec<OsString> {
    RSYNC_ARGS
        .iter()
        .map(|arg| os(arg))
        .chain([
            os(RSYNC_EXCLUDE_ICON),
            with_trailing_slash(mounted_app),
            with_trailing_slash(bundle),
        ])
        .collect()
}

/// Pasta privada de montagem: `<base>/db-modeling-update-<pid>`.
#[must_use]
pub fn mount_root_in(base: &Path, pid: u32) -> PathBuf {
    base.join(format!("{MOUNT_ROOT_PREFIX}{pid}"))
}

// ---------------------------------------------------------------------------------------------
// Interpretação de saídas (pura)
// ---------------------------------------------------------------------------------------------

/// Volume montado, segundo o plist de `hdiutil attach -plist`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Attached {
    /// Ponto de montagem (só a entidade com sistema de arquivos tem).
    pub mount_point: Option<PathBuf>,
    /// Dispositivos (`/dev/diskN`, `/dev/diskNsM`): alvo alternativo do `detach`.
    pub dev_entries: Vec<String>,
}

impl Attached {
    /// O que passar a `hdiutil detach`: o ponto de montagem, senão o primeiro dispositivo.
    #[must_use]
    pub fn detach_target(&self) -> Option<OsString> {
        self.mount_point
            .as_ref()
            .map(|path| path.as_os_str().to_owned())
            .or_else(|| self.dev_entries.first().map(|dev| os(dev)))
    }
}

pub(super) fn xml_unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// Todos os `<string>` que seguem `<key>chave</key>` no plist.
pub(super) fn plist_strings(xml: &str, key: &str) -> Vec<String> {
    let needle = format!("<key>{key}</key>");
    let mut found = Vec::new();
    let mut rest = xml;
    while let Some(position) = rest.find(&needle) {
        rest = &rest[position + needle.len()..];
        let Some(body) = rest.trim_start().strip_prefix(PLIST_STRING_OPEN) else {
            continue;
        };
        if let Some(end) = body.find(PLIST_STRING_CLOSE) {
            found.push(xml_unescape(&body[..end]));
        }
    }
    found
}

/// Lê o plist XML de `hdiutil attach -plist` (`system-entities` com `mount-point`/`dev-entry`).
#[must_use]
pub fn parse_attach_plist(xml: &str) -> Attached {
    Attached {
        mount_point: plist_strings(xml, PLIST_KEY_MOUNT_POINT)
            .into_iter()
            .find(|path| !path.is_empty())
            .map(PathBuf::from),
        dev_entries: plist_strings(xml, PLIST_KEY_DEV_ENTRY),
    }
}

/// Team ID em `codesign -d --verbose=4` (linha `TeamIdentifier=ABCDE12345`). `None` se a linha
/// não existe ou vale `not set` (build sem Team ID ou ad-hoc).
#[must_use]
pub fn parse_team_identifier(output: &str) -> Option<String> {
    output
        .lines()
        .find_map(|line| line.trim().strip_prefix(TEAM_ID_PREFIX))
        .map(str::trim)
        .filter(|id| !id.is_empty() && *id != TEAM_ID_NOT_SET)
        .map(str::to_owned)
}

/// Decisão sobre o Team ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TeamCheck {
    /// Manifesto sem `team_id` (build sem assinatura): não se verifica nada.
    Skip,
    /// Mesmo Team ID: pode copiar.
    Match,
    /// Divergente ou ausente no `.app`: recusar.
    Mismatch { found: Option<String> },
}

/// Compara o Team ID do manifesto com o do `.app` montado (exato, diferencia caixa).
#[must_use]
pub fn check_team(expected: Option<&str>, found: Option<&str>) -> TeamCheck {
    match (expected, found) {
        (None, _) => TeamCheck::Skip,
        (Some(want), Some(have)) if want == have => TeamCheck::Match,
        (Some(_), other) => TeamCheck::Mismatch {
            found: other.map(str::to_owned),
        },
    }
}

/// Trecho curto de `stderr` para mensagens de erro.
pub(super) fn short(text: &str) -> String {
    let trimmed = text.trim();
    let mut out: String = trimmed.chars().take(STDERR_MAX_CHARS).collect();
    if trimmed.chars().count() > STDERR_MAX_CHARS {
        out.push('…');
    }
    out
}

/// Detecta se a saída de erro do `rsync` indica recusa de permissão (dono `root` ou TCC
/// "App Management" no macOS 13+).
#[must_use]
pub fn is_permission_denied(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    RSYNC_PERMISSION_PATTERNS
        .iter()
        .any(|pattern| lower.contains(pattern))
}

// ---------------------------------------------------------------------------------------------
// Instalação elevada do `.pkg` (tipo `Package`)
// ---------------------------------------------------------------------------------------------

/// `osascript -e <fonte AppleScript> <script shell> <pkg> <sha256> <team_id ou vazio> <prompt>`.
///
/// Cada valor é **um** argumento de `Command`, sem shell do app; dentro do `AppleScript` ele só
/// passa por `quoted form of`. Os argumentos depois da fonte chegam em `argv` do `on run`.
#[must_use]
pub fn osascript_args(
    pkg: &Path,
    sha256: &str,
    team_id: Option<&str>,
    prompt: &str,
) -> Vec<OsString> {
    vec![
        os(OSASCRIPT_ARG_EXPRESSION),
        os(APPLESCRIPT_ELEVATED_INSTALL),
        os(SHELL_ELEVATED_INSTALL),
        pkg.as_os_str().to_owned(),
        os(sha256),
        os(team_id.unwrap_or(NO_TEAM_ID_ARG)),
        os(prompt),
    ]
}

/// `open -a Installer <pkg>` (fallback: o instalador do sistema pede a senha por conta própria).
#[must_use]
pub fn open_in_installer_args(pkg: &Path) -> Vec<OsString> {
    vec![
        os(OPEN_ARG_APP),
        os(SYSTEM_INSTALLER_APP),
        pkg.as_os_str().to_owned(),
    ]
}

/// `plutil -extract CFBundleShortVersionString raw -o - <Info.plist>`.
#[must_use]
pub fn bundle_version_args(info_plist: &Path) -> Vec<OsString> {
    PLUTIL_EXTRACT_ARGS
        .iter()
        .map(|arg| os(arg))
        .chain([info_plist.as_os_str().to_owned()])
        .collect()
}

/// `pkgutil --pkg-info <id do pacote>`.
#[must_use]
pub fn pkg_info_args(package_id: &str) -> Vec<OsString> {
    vec![os(PKGUTIL_PKG_INFO_ARG), os(package_id)]
}

/// Versão na saída de `pkgutil --pkg-info` (linha `version: 0.9.1`).
#[must_use]
pub fn parse_pkg_info_version(output: &str) -> Option<String> {
    output
        .lines()
        .find_map(|line| line.trim().strip_prefix(PKG_INFO_VERSION_PREFIX))
        .map(str::trim)
        .filter(|version| !version.is_empty())
        .map(str::to_owned)
}

/// Resultado do protocolo de saída do `osascript` (o que ele imprime em stdout).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ElevatedExit {
    /// `0`: o `installer` concluiu (a versão ainda precisa ser conferida).
    Installed,
    /// `-128`: o usuário cancelou o diálogo de senha.
    Cancelled,
    /// `10`: o SHA-256 da cópia privada diverge do manifesto; nada foi instalado.
    ChecksumMismatch,
    /// `11`: o Team ID da assinatura do pacote diverge do manifesto; nada foi instalado.
    TeamMismatch,
    /// `12`: o `installer` falhou depois da autorização.
    InstallerFailed,
    /// Qualquer outro valor (erro de autorização `-600xx`, MDM etc.) ou saída ilegível.
    Other(String),
}

/// Interpreta a stdout do `osascript` (o número que o `AppleScript` devolve).
#[must_use]
pub fn parse_elevated_exit(stdout: &str) -> ElevatedExit {
    match stdout.trim() {
        ELEVATED_EXIT_OK => ElevatedExit::Installed,
        ELEVATED_EXIT_CANCELLED => ElevatedExit::Cancelled,
        ELEVATED_EXIT_SHA_MISMATCH => ElevatedExit::ChecksumMismatch,
        ELEVATED_EXIT_TEAM_MISMATCH => ElevatedExit::TeamMismatch,
        ELEVATED_EXIT_INSTALLER_FAILED => ElevatedExit::InstallerFailed,
        other => ElevatedExit::Other(short(other)),
    }
}
