//! Persistence for ACP Agent Panel sessions (separate from `.dbml` and `.layout.json`, ADR-0002).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::constants::{ACP_SESSIONS_CORRUPT_INFIX, ACP_SESSIONS_FILE, MAX_SAVED_SESSIONS};
use crate::protocol::AgentProfile;

/// Persisted message inside a saved ACP session transcript.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedChatMessage {
    /// Role (`"user"`, `"assistant"`, `"thought"`, `"tool"`, or `"error"`).
    pub role: String,
    /// Message text content.
    pub text: String,
    /// Optional tool status when `role == "tool"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_status: Option<String>,
}

/// Persisted ACP conversation thread that can be resumed or deleted by the user.
///
/// New fields MUST carry `#[serde(default)]`: an older file that lacks them must still load.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedAcpSession {
    /// Stable local session identifier.
    pub id: String,
    /// Display title (derived from the first user prompt or agent label).
    pub title: String,
    /// Agent executable profile used for this session.
    pub profile: AgentProfile,
    /// Unix timestamp in seconds when the session was last updated.
    pub updated_at_secs: u64,
    /// Conversation transcript messages.
    #[serde(default)]
    pub messages: Vec<SavedChatMessage>,
    /// Session id the agent gave this conversation (`session/new`), used by `session/load` on resume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_session_id: Option<String>,
    /// Catalog id of the agent (`AgentProfile::id`), kept next to the session id because an id only
    /// means something to the agent that issued it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
}

fn sessions_file_path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("db-modeling").join(ACP_SESSIONS_FILE))
}

/// Loads all saved ACP sessions ordered most-recently-updated first.
#[must_use]
pub fn load_saved_sessions() -> Vec<SavedAcpSession> {
    sessions_file_path().map_or_else(Vec::new, |path| load_sessions_from(&path))
}

/// An unreadable file is renamed aside before returning an empty list: the next save would
/// otherwise overwrite the user's whole history.
fn load_sessions_from(path: &Path) -> Vec<SavedAcpSession> {
    let Ok(raw) = std::fs::read(path) else {
        return Vec::new();
    };
    let mut sessions: Vec<SavedAcpSession> = match serde_json::from_slice(&raw) {
        Ok(sessions) => sessions,
        Err(err) => {
            let mut name = path.as_os_str().to_owned();
            name.push(format!("{ACP_SESSIONS_CORRUPT_INFIX}{}", now_unix_secs()));
            let kept = PathBuf::from(name);
            tracing::warn!(
                "ACP history unreadable ({err}); keeping it as {}",
                kept.display()
            );
            let _ = std::fs::rename(path, kept);
            Vec::new()
        }
    };
    sessions.sort_by_key(|a| std::cmp::Reverse(a.updated_at_secs));
    sessions
}

/// Persists the list of saved ACP sessions to the OS config directory.
pub fn persist_saved_sessions(sessions: &[SavedAcpSession]) {
    if let Some(path) = sessions_file_path() {
        persist_sessions_to(&path, sessions);
    }
}

fn persist_sessions_to(path: &Path, sessions: &[SavedAcpSession]) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let truncated: Vec<&SavedAcpSession> = sessions.iter().take(MAX_SAVED_SESSIONS).collect();
    if let Ok(json) = serde_json::to_string_pretty(&truncated) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, &json).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

/// Inserts or updates `session` in `sessions`, keeping the most recent first.
pub fn upsert_saved_session(sessions: &mut Vec<SavedAcpSession>, session: SavedAcpSession) {
    sessions.retain(|s| s.id != session.id);
    sessions.insert(0, session);
    if sessions.len() > MAX_SAVED_SESSIONS {
        sessions.truncate(MAX_SAVED_SESSIONS);
    }
    persist_saved_sessions(sessions);
}

/// Removes the session matching `session_id` and persists the updated list.
pub fn delete_saved_session(sessions: &mut Vec<SavedAcpSession>, session_id: &str) {
    sessions.retain(|s| s.id != session_id);
    persist_saved_sessions(sessions);
}

/// Returns current Unix timestamp in seconds.
#[must_use]
pub fn now_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn session(id: &str) -> SavedAcpSession {
        SavedAcpSession {
            id: id.to_owned(),
            title: id.to_owned(),
            profile: AgentProfile {
                id: None,
                label: "Agent".to_owned(),
                command: "agent".to_owned(),
                args: Vec::new(),
                env: BTreeMap::new(),
            },
            updated_at_secs: 1,
            messages: Vec::new(),
            agent_session_id: None,
            agent_id: None,
        }
    }

    #[test]
    fn history_saved_before_session_ids_still_loads_and_ids_round_trip() {
        let old = r#"[{"id":"t1","title":"T","profile":{"command":"agent"},"updatedAtSecs":5}]"#;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(ACP_SESSIONS_FILE);
        std::fs::write(&path, old).unwrap();
        let loaded = load_sessions_from(&path);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].agent_session_id, None);
        assert_eq!(loaded[0].agent_id, None);
        // Nada foi movido para `.corrupt-`: o arquivo antigo é lido como está.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

        let with_ids = SavedAcpSession {
            agent_session_id: Some("sess-7".to_owned()),
            agent_id: Some("claude-agent".to_owned()),
            ..session("t2")
        };
        let json = serde_json::to_string(&with_ids).unwrap();
        assert!(json.contains(r#""agentSessionId":"sess-7""#), "{json}");
        assert!(json.contains(r#""agentId":"claude-agent""#), "{json}");
        assert_eq!(
            serde_json::from_str::<SavedAcpSession>(&json).unwrap(),
            with_ids
        );
        // Sem ids, os campos nem são escritos.
        let bare = serde_json::to_string(&session("t3")).unwrap();
        assert!(
            !bare.contains("agentSessionId") && !bare.contains("agentId"),
            "{bare}"
        );
    }

    #[test]
    fn unreadable_history_is_kept_and_next_save_does_not_erase_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(ACP_SESSIONS_FILE);
        // Truncated mid-character: not even valid UTF-8.
        let damaged = b"[{\"id\":\"a\",\"title\":\"\xE2\x82".to_vec();
        std::fs::write(&path, &damaged).unwrap();

        assert_eq!(load_sessions_from(&path).len(), 0);
        persist_sessions_to(&path, &[session("new")]);

        let kept: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_string_lossy().contains(ACP_SESSIONS_CORRUPT_INFIX))
            .collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(std::fs::read(&kept[0]).unwrap(), damaged);
        assert_eq!(load_sessions_from(&path), [session("new")]);
    }

    #[test]
    fn missing_history_is_empty_and_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            load_sessions_from(&dir.path().join(ACP_SESSIONS_FILE)).len(),
            0
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn saved_session_round_trips_json() {
        let session = SavedAcpSession {
            id: "thread-1".to_owned(),
            title: "Add orders table".to_owned(),
            profile: AgentProfile {
                id: None,
                label: "Google Antigravity".to_owned(),
                command: "agy".to_owned(),
                args: vec!["acp".to_owned()],
                env: BTreeMap::new(),
            },
            updated_at_secs: 1_700_000_000,
            messages: vec![SavedChatMessage {
                role: "user".to_owned(),
                text: "Add orders table".to_owned(),
                tool_status: None,
            }],
            agent_session_id: Some("sess-1".to_owned()),
            agent_id: None,
        };
        let json = serde_json::to_string(&session).unwrap();
        let decoded: SavedAcpSession = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, session);
    }
}
