//! Persistence for ACP Agent Panel sessions (separate from `.dbml` and `.layout.json`, ADR-0002).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::constants::{ACP_SESSIONS_FILE, MAX_SAVED_SESSIONS};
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
    let Some(path) = sessions_file_path() else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut sessions: Vec<SavedAcpSession> = serde_json::from_str(&raw).unwrap_or_default();
    sessions.sort_by_key(|a| std::cmp::Reverse(a.updated_at_secs));
    sessions
}

/// Persists the list of saved ACP sessions to the OS config directory.
pub fn persist_saved_sessions(sessions: &[SavedAcpSession]) {
    let Some(path) = sessions_file_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let truncated: Vec<&SavedAcpSession> = sessions.iter().take(MAX_SAVED_SESSIONS).collect();
    if let Ok(json) = serde_json::to_string_pretty(&truncated) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, &json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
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
    use super::*;

    #[test]
    fn saved_session_round_trips_json() {
        let session = SavedAcpSession {
            id: "thread-1".to_owned(),
            title: "Add orders table".to_owned(),
            profile: AgentProfile {
                label: "Google Antigravity".to_owned(),
                command: "agy".to_owned(),
                args: vec!["acp".to_owned()],
            },
            updated_at_secs: 1_700_000_000,
            messages: vec![SavedChatMessage {
                role: "user".to_owned(),
                text: "Add orders table".to_owned(),
                tool_status: None,
            }],
        };
        let json = serde_json::to_string(&session).unwrap();
        let decoded: SavedAcpSession = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, session);
    }
}
