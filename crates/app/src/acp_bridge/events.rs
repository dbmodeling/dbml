//! Aplicação de eventos do agente ao transcript e helpers puros (erros, instalação, contexto).

use std::path::Path;

use acp_client::{AgentEvent, AgentProfile, ConnectionState, SchemaContext, SchemaDiagnostic};
use dbml_analysis::{Diagnostic, Severity};

use super::{AcpBridge, ChatEntry, ChatRole, PendingPermission};
use crate::constants::ACP_MAX_MESSAGES;

impl AcpBridge {
    /// Applies a single [`AgentEvent`] to the local transcript and connection state.
    pub fn apply_event(&mut self, event: AgentEvent) {
        match event {
            AgentEvent::StateChanged {
                state,
                session_id,
                agent_name,
            } => {
                self.state = state;
                self.session_id = session_id;
                self.agent_name = agent_name;
                if state == ConnectionState::Disconnected {
                    self.pending_permissions.clear();
                }
                if state == ConnectionState::Ready {
                    self.install_progress = None;
                    if let Some(id) = &self.active_agent_id {
                        acp_client::mark_agent_installed(id);
                    }
                } else if state == ConnectionState::Disconnected {
                    self.install_progress = None;
                }
            }
            AgentEvent::TextDelta { text } => {
                if let Some(last) = self.messages.last_mut()
                    && last.role == ChatRole::Assistant
                {
                    last.text.push_str(&text);
                } else {
                    self.push_entry(ChatEntry {
                        role: ChatRole::Assistant,
                        text,
                    });
                }
            }
            AgentEvent::ThoughtDelta { text } => {
                if let Some(last) = self.messages.last_mut()
                    && last.role == ChatRole::Thought
                {
                    last.text.push_str(&text);
                } else {
                    self.push_entry(ChatEntry {
                        role: ChatRole::Thought,
                        text,
                    });
                }
            }
            AgentEvent::ToolCallUpdated {
                tool_call_id,
                title,
                status,
            } => {
                if let Some(existing) = self.messages.iter_mut().rev().find(
                    |entry| matches!(&entry.role, ChatRole::Tool { id, .. } if id == &tool_call_id),
                ) {
                    if !title.is_empty() {
                        existing.text = title;
                    }
                    if !status.is_empty() {
                        existing.role = ChatRole::Tool {
                            id: tool_call_id,
                            status,
                        };
                    }
                } else {
                    self.push_entry(ChatEntry {
                        role: ChatRole::Tool {
                            id: tool_call_id,
                            status,
                        },
                        text: title,
                    });
                }
            }
            AgentEvent::PermissionRequested {
                request_id,
                title,
                options,
            } => {
                self.pending_permissions.push(PendingPermission {
                    request_id,
                    title,
                    options,
                    resolved: false,
                });
            }
            AgentEvent::TurnCompleted { .. } => {
                self.pending_permissions.retain(|p| !p.resolved);
                self.persist_active_session();
            }
            AgentEvent::ModesUpdated {
                current_mode_id,
                modes,
            } => {
                self.current_mode_id = Some(current_mode_id);
                if !modes.is_empty() {
                    self.modes = modes;
                }
            }
            AgentEvent::ConfigOptionsUpdated { options } => {
                self.config_options = options;
            }
            AgentEvent::AgentsUpdated { agents } => {
                self.discovered_agents = agents;
            }
            AgentEvent::InstallProgress(progress) => {
                self.install_progress = Some(progress);
            }
            AgentEvent::Error { message } => {
                if self.state == ConnectionState::Connecting
                    && let Some(id) = &self.active_agent_id
                {
                    acp_client::unmark_agent_installed(id);
                }
                self.install_progress = None;
                let clean = format_acp_error(&message);
                self.last_error = Some(clean.clone());
                self.push_entry(ChatEntry {
                    role: ChatRole::Error,
                    text: clean,
                });
            }
        }
    }

    pub(super) fn push_entry(&mut self, entry: ChatEntry) {
        if self.messages.len() >= ACP_MAX_MESSAGES {
            self.messages.remove(0);
        }
        self.messages.push(entry);
    }
}

/// Cleans raw JSON-RPC error wrappers (e.g. `Internal error: ...: { "code": "ENOENT" }`)
/// into readable product copy.
#[must_use]
pub fn format_acp_error(raw: &str) -> String {
    let trimmed = raw
        .trim()
        .strip_prefix("ACP protocol error: ")
        .unwrap_or(raw.trim());
    let trimmed = trimmed
        .strip_prefix("Internal error: ")
        .unwrap_or(trimmed)
        .trim_matches('"');
    // Strip trailing raw JSON object like `: {\n  "code": "ENOENT"\n}`.
    let without_json = if let Some(idx) = trimmed.rfind(": {")
        && trimmed.trim_end().ends_with('}')
    {
        &trimmed[..idx]
    } else {
        trimmed
    };
    without_json.trim().to_owned()
}

/// Extracts an install command (e.g. `npm install -g ...`) if mentioned in backticks in an error.
#[must_use]
pub fn extract_install_command(error_text: &str) -> Option<String> {
    let mut rest = error_text;
    while let Some(start) = rest.find('`') {
        rest = &rest[start + 1..];
        let Some(end) = rest.find('`') else {
            break;
        };
        let candidate = rest[..end].trim();
        if candidate.starts_with("npm install")
            || candidate.starts_with("brew install")
            || candidate.starts_with("cargo install")
            || candidate.starts_with("pip install")
            || candidate.starts_with("uv tool install")
        {
            return Some(candidate.to_owned());
        }
        rest = &rest[end + 1..];
    }
    None
}

/// Parses an [`AgentProfile`] from `Settings` fields.
#[must_use]
pub fn profile_from_settings(label: &str, command: &str, args: &str) -> AgentProfile {
    AgentProfile {
        label: label.trim().to_owned(),
        command: command.trim().to_owned(),
        args: args.split_whitespace().map(ToOwned::to_owned).collect(),
    }
}

/// Builds a [`SchemaContext`] from the active document's path, diagnostics, and selection.
#[must_use]
pub fn build_schema_context(
    dbml_path: Option<&Path>,
    selected_table: Option<String>,
    selected_group: Option<String>,
    diags: &[Diagnostic],
) -> SchemaContext {
    let diagnostics = diags
        .iter()
        .map(|d| SchemaDiagnostic {
            severity: match d.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
                Severity::Info => "info",
            }
            .to_owned(),
            message: d.message.clone(),
            line: None,
        })
        .collect();

    SchemaContext {
        dbml_path: dbml_path.map(|p| p.display().to_string()),
        selected_table,
        selected_group,
        diagnostics,
    }
}

#[cfg(test)]
mod tests {
    use super::super::HostBufferHooks;
    use super::*;
    use acp_client::WorkspaceFileHooks;
    use std::sync::Arc;
    use tempfile::tempdir;

    #[test]
    fn apply_event_merges_assistant_deltas_and_tracks_tools() {
        let mut bridge = AcpBridge::default();
        bridge.apply_event(AgentEvent::StateChanged {
            state: ConnectionState::Ready,
            session_id: Some("s1".to_owned()),
            agent_name: Some("Claude".to_owned()),
        });
        bridge.apply_event(AgentEvent::TextDelta {
            text: "Hello ".to_owned(),
        });
        bridge.apply_event(AgentEvent::TextDelta {
            text: "world".to_owned(),
        });
        bridge.apply_event(AgentEvent::ToolCallUpdated {
            tool_call_id: "t1".to_owned(),
            title: "Write schema.dbml".to_owned(),
            status: "in_progress".to_owned(),
        });
        bridge.apply_event(AgentEvent::ToolCallUpdated {
            tool_call_id: "t1".to_owned(),
            title: String::new(),
            status: "completed".to_owned(),
        });

        assert_eq!(bridge.state, ConnectionState::Ready);
        assert_eq!(bridge.messages.len(), 2);
        assert_eq!(bridge.messages[0].text, "Hello world");
        assert_eq!(bridge.messages[1].text, "Write schema.dbml");
        assert_eq!(
            bridge.messages[1].role,
            ChatRole::Tool {
                id: "t1".to_owned(),
                status: "completed".to_owned(),
            }
        );
    }

    #[test]
    fn host_buffer_hooks_intercept_active_doc_read_and_write() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("app.dbml");
        std::fs::write(&file, "Table a { id int }").unwrap();
        let canonical = std::fs::canonicalize(&file).unwrap();

        let bridge = AcpBridge::default();
        bridge.sync_active_doc(Some(&file), "Table live { id int }");

        let hooks = HostBufferHooks::new(Arc::clone(&bridge.shared_doc));
        let read = hooks.read_text_file(&canonical).unwrap();
        assert_eq!(read.as_deref(), Some("Table live { id int }"));

        let handled = hooks
            .write_text_file(&canonical, "Table updated { id int }")
            .unwrap();
        assert!(handled);

        let writes = bridge.take_pending_writes();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].1, "Table updated { id int }");
    }

    #[test]
    fn profile_from_settings_splits_args_cleanly() {
        let profile = profile_from_settings("Gemini", "gemini", "--experimental-acp --verbose");
        assert_eq!(profile.label, "Gemini");
        assert_eq!(profile.command, "gemini");
        assert_eq!(profile.args, vec!["--experimental-acp", "--verbose"]);
    }
}
