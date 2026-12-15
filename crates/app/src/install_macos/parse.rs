//! Lógica pura do instalador macOS: linhas de comando de `hdiutil`/`codesign`/`rsync`, parsing do
//! plist de `hdiutil attach` e do Team ID. Não executa nada.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::constants::macos_update::{
    ARG_FORCE, ARG_MOUNTROOT, ARG_NOBROWSE, ARG_PLIST, ARG_READONLY, CODESIGN_IDENTITY_ARGS,
    CODESIGN_VERIFY_ARGS, DIR_TRAILING_SLASH, HDIUTIL_ATTACH, HDIUTIL_DETACH, MOUNT_ROOT_PREFIX,
    PLIST_KEY_DEV_ENTRY, PLIST_KEY_MOUNT_POINT, PLIST_STRING_CLOSE, PLIST_STRING_OPEN, RSYNC_ARGS,
    RSYNC_EXCLUDE_ICON, RSYNC_PERMISSION_PATTERNS, STDERR_MAX_CHARS, TEAM_ID_NOT_SET,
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
