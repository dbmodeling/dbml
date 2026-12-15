//! Pure view-model helpers for the Desktop Saved Connections panel and Connect dialog
//! (tickets 06, 07, 14).

use std::path::Path;
use std::time::Duration;

use db_introspect::saved::{
    ConnectionGroup, ConnectionId, GroupId, SavedConnection, SavedConnections, SecretStore,
    SecretStoreError, get_bound, search, sorted_view, target_bind_hash,
};
use db_introspect::{ConnectionParams, Dialect, Secret, mask_url};

use crate::constants as k;

/// Generates a random RFC 4122 UUID v4 string using OS entropy via `getrandom`.
#[must_use]
pub fn generate_uuid_v4() -> String {
    let mut bytes = [0u8; 16];
    let _ = getrandom::fill(&mut bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    )
}

/// Secondary monospace line for a connection row (`host:port/db` or SQLite file path).
#[must_use]
pub fn format_secondary_line(conn: &SavedConnection) -> String {
    if conn.dialect == Dialect::Sqlite {
        return conn.path.clone();
    }
    let host = if conn.host.is_empty() {
        "localhost"
    } else {
        conn.host.as_str()
    };
    let port_part = conn
        .port
        .map(|p| format!(":{p}"))
        .unwrap_or_default();
    if conn.database.is_empty() {
        format!("{host}{port_part}")
    } else {
        format!("{host}{port_part}/{}", conn.database)
    }
}

/// Returns a masked connection URL suitable for clipboard copy (never contains a password).
#[must_use]
pub fn masked_connection_url(conn: &SavedConnection) -> String {
    let params = conn.to_params(Secret::empty());
    params
        .to_url()
        .map_or_else(|_| format_secondary_line(conn), |u| mask_url(&u))
}

/// Decides whether `Ctrl+Z` / `Cmd+Z` should target the Saved Connections panel undo stack
/// instead of the active DBML document undo stack (D6).
#[must_use]
pub const fn should_route_undo_to_panel(panel_focused: bool, panel_can_undo: bool) -> bool {
    panel_focused && panel_can_undo
}

/// A rendered section of the Connections panel (either a named group or the ungrouped bucket).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleGroupSection {
    /// `None` represents the "Sem grupo" / "Ungrouped" section.
    pub group: Option<ConnectionGroup>,
    /// Connections visible in this section (already sorted or filtered).
    pub connections: Vec<SavedConnection>,
    /// Effective collapsed state (forced expanded when search is active).
    pub collapsed: bool,
}

/// View projection of [`SavedConnections`] for the sidebar tree/list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelListing {
    /// No groups exist at all (D9: flat list without an "Ungrouped" header).
    Flat(Vec<SavedConnection>),
    /// At least one group exists: named groups in natural alphabetical order, then ungrouped last.
    Grouped(Vec<VisibleGroupSection>),
}

/// Projects `state` into the Connections panel listing, applying `query` when non-empty.
#[must_use]
pub fn build_panel_listing(state: &SavedConnections, query: &str) -> PanelListing {
    let trimmed = query.trim();
    if !trimmed.is_empty() {
        let hits = search(state, trimmed);
        if state.groups.is_empty() {
            return PanelListing::Flat(hits.into_iter().cloned().collect());
        }
        let mut sections = Vec::new();
        let view = sorted_view(state);
        for entry in view.groups {
            let group_hits: Vec<SavedConnection> = hits
                .iter()
                .filter(|c| c.group.as_ref() == Some(&entry.group.id))
                .copied()
                .cloned()
                .collect();
            if !group_hits.is_empty() {
                sections.push(VisibleGroupSection {
                    group: Some(entry.group.clone()),
                    connections: group_hits,
                    collapsed: false, // search always expands matching groups (D9)
                });
            }
        }
        let ungrouped_hits: Vec<SavedConnection> = hits
            .iter()
            .filter(|c| c.group.is_none())
            .copied()
            .cloned()
            .collect();
        if !ungrouped_hits.is_empty() {
            sections.push(VisibleGroupSection {
                group: None,
                connections: ungrouped_hits,
                collapsed: false,
            });
        }
        return PanelListing::Grouped(sections);
    }

    let view = sorted_view(state);
    if view.groups.is_empty() {
        return PanelListing::Flat(view.ungrouped.into_iter().cloned().collect());
    }

    let mut sections: Vec<VisibleGroupSection> = view
        .groups
        .into_iter()
        .map(|entry| VisibleGroupSection {
            collapsed: entry.group.collapsed,
            group: Some(entry.group.clone()),
            connections: entry.connections.into_iter().cloned().collect(),
        })
        .collect();
    if !view.ungrouped.is_empty() {
        sections.push(VisibleGroupSection {
            group: None,
            connections: view.ungrouped.into_iter().cloned().collect(),
            collapsed: false,
        });
    }
    PanelListing::Grouped(sections)
}

/// Last unsaved connection used to introspect successfully (powers "Salvar conexão atual" and
/// the 10 s post-connect toast). Never stores the password.
#[derive(Debug, Clone)]
pub struct LastUnsavedConnection {
    /// Suggested display name (e.g. `user@host/db`).
    pub suggested_name: String,
    /// Password-free parameters to prefill the dialog.
    pub params: ConnectionParams,
    /// Comma-separated schemas filter string.
    pub schemas: Vec<String>,
}

/// Kind of toast shown by the Saved Connections feature.
#[derive(Debug, Clone)]
pub enum PanelToastKind {
    /// Undoable panel action (8 s timeout, D9).
    Undo,
    /// Post-connect offer to save an unsaved connection (10 s timeout, D9).
    PostConnect(LastUnsavedConnection),
}

/// Active toast with pause-on-hover/focus countdown.
#[derive(Debug, Clone)]
pub struct PanelToast {
    /// Monotonic id so each new toast replaces the previous one cleanly.
    pub id: u64,
    /// Primary message displayed to the user.
    pub message: String,
    /// Action button label (`Desfazer` / `Salvar`).
    pub action_label: String,
    /// Toast behavior kind.
    pub kind: PanelToastKind,
    /// Remaining duration before auto-dismiss.
    pub remaining: Duration,
    /// When `true`, countdown is paused (pointer hover or keyboard focus).
    pub paused: bool,
}

impl PanelToast {
    /// Creates an 8-second undo toast.
    #[must_use]
    pub fn undo(id: u64, message: impl Into<String>) -> Self {
        Self {
            id,
            message: message.into(),
            action_label: crate::i18n::t("Desfazer").to_owned(),
            kind: PanelToastKind::Undo,
            remaining: Duration::from_millis(k::SAVED_CONN_UNDO_TOAST_MS),
            paused: false,
        }
    }

    /// Creates a 10-second post-connect "Save connection?" toast.
    #[must_use]
    pub fn post_connect(id: u64, unsaved: LastUnsavedConnection) -> Self {
        let message = crate::i18n::t("Conectado a {}. Salvar conexão?")
            .replace("{}", &unsaved.suggested_name);
        Self {
            id,
            message,
            action_label: crate::i18n::t("Salvar").to_owned(),
            kind: PanelToastKind::PostConnect(unsaved),
            remaining: Duration::from_millis(k::SAVED_CONN_POST_TOAST_MS),
            paused: false,
        }
    }

    /// Advances the countdown by `dt` unless paused. Returns `true` when expired.
    pub fn tick(&mut self, dt: Duration) -> bool {
        if self.paused {
            return false;
        }
        self.remaining = self.remaining.saturating_sub(dt);
        self.remaining.is_zero()
    }
}

/// Result of resolving a saved connection's password from [`SecretStore`] before connecting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedSecret {
    /// Connection does not have a saved password (or is SQLite).
    NoneNeeded,
    /// Password retrieved and verified against the current target bind hash.
    Found(Secret),
    /// `password_saved == true`, but the secret was not found in the vault (D5).
    MissingInVault,
    /// Destination changed after the password was saved (ticket 12).
    TargetChanged,
    /// Vault backend error (never contains any password).
    VaultError(String),
}

/// Loads and verifies the saved password for `conn` from `store` (ticket 12 + D5).
#[must_use]
pub fn resolve_saved_password(
    conn: &SavedConnection,
    store: &dyn SecretStore,
) -> ResolvedSecret {
    if !conn.password_saved || conn.dialect == Dialect::Sqlite {
        return ResolvedSecret::NoneNeeded;
    }
    let bind = target_bind_hash(conn);
    match get_bound(store, conn.id.as_str(), &bind) {
        Ok(Some(pw)) => ResolvedSecret::Found(Secret::new(pw.as_str())),
        Ok(None) => ResolvedSecret::MissingInVault,
        Err(SecretStoreError::TargetChanged) => ResolvedSecret::TargetChanged,
        Err(err) => ResolvedSecret::VaultError(err.to_string()),
    }
}

/// Computes the OS-specific program and arguments to reveal `path` in the file manager (D11).
#[must_use]
pub fn reveal_file_command(path: &Path) -> (&'static str, Vec<String>) {
    #[cfg(target_os = "windows")]
    {
        ("explorer", vec![format!("/select,{}", path.display())])
    }
    #[cfg(target_os = "macos")]
    {
        ("open", vec!["-R".to_owned(), path.display().to_string()])
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let target = path.parent().unwrap_or(path);
        ("xdg-open", vec![target.display().to_string()])
    }
}

/// Spawns the OS file manager to reveal `path` (best-effort, non-blocking).
pub fn reveal_file_in_os(path: &Path) {
    let (program, args) = reveal_file_command(path);
    let _ = std::process::Command::new(program).args(args).spawn();
}

/// Builds a [`ConnectionGroup`] with a freshly generated UUID v4.
#[must_use]
pub fn new_group(name: impl Into<String>) -> ConnectionGroup {
    ConnectionGroup {
        id: GroupId::new(generate_uuid_v4()),
        name: name.into(),
        collapsed: false,
        rev: 0,
    }
}

/// Formats a connection's display summary for the "Conectar a…" command palette picker.
#[must_use]
pub fn connect_picker_detail(conn: &SavedConnection, state: &SavedConnections) -> String {
    let group_label = conn
        .group
        .as_ref()
        .and_then(|gid| state.groups.iter().find(|g| g.id == *gid))
        .map_or_else(
            || crate::i18n::t("Sem grupo").to_owned(),
            |g| g.name.clone(),
        );
    format!("{group_label} · {}", format_secondary_line(conn))
}

/// Returns `true` when `conn` matches a fuzzy/substring query across name, group name, host,
/// database, or SQLite path.
#[must_use]
pub fn matches_connect_picker(
    conn: &SavedConnection,
    state: &SavedConnections,
    query: &str,
) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    let group_name = conn
        .group
        .as_ref()
        .and_then(|gid| state.groups.iter().find(|g| g.id == *gid))
        .map_or("", |g| g.name.as_str());
    conn.name.to_ascii_lowercase().contains(&q)
        || conn.host.to_ascii_lowercase().contains(&q)
        || conn.database.to_ascii_lowercase().contains(&q)
        || conn.path.to_ascii_lowercase().contains(&q)
        || group_name.to_ascii_lowercase().contains(&q)
}

/// Helper to create a new [`ConnectionId`] backed by a random UUID v4.
#[must_use]
pub fn new_connection_id() -> ConnectionId {
    ConnectionId::new(generate_uuid_v4())
}
