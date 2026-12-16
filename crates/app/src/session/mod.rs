//! User session state (last opened folder, open tabs, active file, pane, editor, viewports),
//! persisted as JSON in the user's config directory (`session.json`).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod sidecar;

pub use sidecar::{
    atomic_write_bytes, atomic_write_sync, load_collapsed_groups, load_detail, load_edges,
    load_positions, load_show_lineage, load_style, save_collapsed_groups, save_detail, save_edges,
    save_positions, save_show_lineage, save_style,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewportState {
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
}

/// Arquivo `.dbml` aberto/salvo recentemente (tela inicial).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecentFile {
    pub path: PathBuf,
    pub tables: usize,
    /// instante em segundos desde a época Unix
    pub at: u64,
}

const MAX_RECENT: usize = 8;
const MONTHS: [&str; 12] = [
    "jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez",
];

/// Põe `entry` no topo, sem duplicatas, respeitando o limite.
pub fn push_recent(list: &mut Vec<RecentFile>, entry: RecentFile) {
    list.retain(|r| r.path != entry.path);
    list.insert(0, entry);
    list.truncate(MAX_RECENT);
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// "agora", "há 5 min", "há 3 h", "ontem" ou data curta ("mar 5", em UTC).
pub fn ago(at: u64, now: u64) -> String {
    let s = now.saturating_sub(at);
    match s {
        0..60 => crate::i18n::t("agora").into(),
        60..3600 => crate::i18n::t("há {} min").replace("{}", &(s / 60).to_string()),
        3600..86_400 => crate::i18n::t("há {} h").replace("{}", &(s / 3600).to_string()),
        86_400..172_800 => crate::i18n::t("ontem").into(),
        _ => {
            // dias desde a época -> data civil (algoritmo de Howard Hinnant)
            let z = (at / 86_400) as i64 + 719_468;
            let doe = z.rem_euclid(146_097);
            let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let day = doy - (153 * mp + 2) / 5 + 1;
            let month = if mp < 10 { mp + 3 } else { mp - 9 };
            format!("{} {day}", crate::i18n::t(MONTHS[(month - 1) as usize]))
        }
    }
}

/// Pasta para exibição, com `~` no lugar do home.
pub fn short_dir(dir: &Path, home: Option<&Path>) -> String {
    match home.and_then(|h| dir.strip_prefix(h).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => dir.display().to_string(),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionState {
    pub version: u32,
    pub project_dir: Option<PathBuf>,
    pub open_tabs: Vec<PathBuf>,
    pub active_file: Option<PathBuf>,
    pub pane: Option<String>,
    pub editor_open: Option<bool>,
    /// visão "Code" (só o editor); ausente em sessões antigas
    pub code_view: Option<bool>,
    pub recent: Vec<RecentFile>,
    pub viewports: BTreeMap<PathBuf, ViewportState>,
}

/// Pasta de configuração do app (`~/.config/db-modeling`, `%APPDATA%\db-modeling`..., ou
/// `$DBML_CONFIG_DIR` quando definido).
pub fn config_dir() -> Option<PathBuf> {
    if std::env::var_os(db_introspect::saved::store::CONFIG_DIR_ENV_VAR)
        .is_some_and(|v| !v.is_empty())
    {
        return db_introspect::saved::store::config_dir();
    }
    // os testes montam o shell inteiro: nunca leem nem gravam a configuração do usuário
    if cfg!(test) {
        let name = format!("db-modeling-test-{}", std::process::id());
        return Some(std::env::temp_dir().join(name));
    }
    db_introspect::saved::store::config_dir()
}

fn path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("session.json"))
}

pub use crate::constants::MAX_VIEWPORTS;

impl SessionState {
    /// Remove entradas de `viewports` cujos arquivos não existem mais no disco e aplica o teto
    /// [`MAX_VIEWPORTS`], preservando abas abertas e arquivo ativo.
    pub fn prune_missing(&mut self) {
        self.viewports.retain(|path, _| path.exists());
        if self.viewports.len() > MAX_VIEWPORTS {
            let keep: std::collections::HashSet<&PathBuf> = self
                .open_tabs
                .iter()
                .chain(self.active_file.iter())
                .chain(self.recent.iter().map(|r| &r.path))
                .collect();
            let to_drop = self.viewports.len() - MAX_VIEWPORTS;
            let removable: Vec<PathBuf> = self
                .viewports
                .keys()
                .filter(|k| !keep.contains(k))
                .take(to_drop)
                .cloned()
                .collect();
            for k in removable {
                self.viewports.remove(&k);
            }
        }
    }
}

pub fn load() -> SessionState {
    let mut state = path().map(|p| load_from(&p)).unwrap_or_default();
    state.prune_missing();
    state
}

/// Avisos de persistência (falha ao gravar, arquivo ilegível) para o shell mostrar na janela.
static NOTICES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
static LAST_NOTICE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Registra um aviso; repetir a mesma mensagem em seguida não empilha.
pub fn notice(message: String) {
    let (Ok(mut last), Ok(mut queue)) = (LAST_NOTICE.lock(), NOTICES.lock()) else {
        return;
    };
    if last.as_deref() != Some(message.as_str()) {
        *last = Some(message.clone());
        queue.push(message);
    }
}

/// Uma gravação deu certo: o próximo erro igual volta a ser avisado.
fn notice_recovered() {
    if let Ok(mut last) = LAST_NOTICE.lock() {
        *last = None;
    }
}

pub fn take_notices() -> Vec<String> {
    NOTICES
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default()
}

/// Copia o arquivo ilegível para `<nome>.bak` antes de ser substituído por padrões e avisa.
pub fn quarantine(p: &Path, reason: &str) {
    let mut bak = p.as_os_str().to_owned();
    bak.push(".bak");
    let bak = PathBuf::from(bak);
    eprintln!(
        "{}: {} ({reason})",
        crate::i18n::t("arquivo de estado ilegível"),
        p.display()
    );
    match std::fs::copy(p, &bak) {
        Ok(_) => notice(
            crate::i18n::t(
                "Não foi possível ler {}. Uma cópia ficou em {} e o app usa os padrões.",
            )
            .replacen("{}", &p.display().to_string(), 1)
            .replacen("{}", &bak.display().to_string(), 1),
        ),
        Err(e) => notice(
            crate::i18n::t("Não foi possível ler {} e a cópia de segurança falhou: {}")
                .replacen("{}", &p.display().to_string(), 1)
                .replacen("{}", &e.to_string(), 1),
        ),
    }
}

pub fn load_from(p: &Path) -> SessionState {
    let text = match std::fs::read_to_string(p) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return SessionState::default(),
        Err(e) => {
            quarantine(p, &e.to_string());
            return SessionState::default();
        }
    };
    serde_json::from_str(&text).unwrap_or_else(|e| {
        quarantine(p, &e.to_string());
        SessionState::default()
    })
}

pub fn save(state: &SessionState) {
    let Some(p) = path() else { return };
    let mut pruned = state.clone();
    pruned.prune_missing();
    save_to(&p, &pruned);
}

pub fn save_to(p: &Path, state: &SessionState) {
    let mut payload = state.clone();
    payload.version = 1;
    let Ok(json) = serde_json::to_string_pretty(&payload) else {
        return;
    };
    note_write_result(p, atomic_write_sync(p, &json));
}

/// Falha de gravação de estado (sessão/preferências) vira log + aviso na janela; sucesso rearma o aviso.
pub fn note_write_result(p: &Path, result: std::io::Result<()>) {
    match result {
        Ok(()) => notice_recovered(),
        Err(e) => {
            eprintln!("could not write {}: {e}", p.display());
            notice(
                crate::i18n::t("Não foi possível salvar {}: {}")
                    .replacen("{}", &p.display().to_string(), 1)
                    .replacen("{}", &e.to_string(), 1),
            );
        }
    }
}

#[cfg(test)]
mod tests;
