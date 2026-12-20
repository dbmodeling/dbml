//! Aplicação de eventos do agente ao transcript e helpers puros (erros, instalação, contexto).

use std::collections::BTreeMap;
use std::path::Path;

use acp_client::{AgentEvent, AgentProfile, ConnectionState, SchemaContext, SchemaDiagnostic};
use dbml_analysis::{Diagnostic, Severity};

use super::{AcpBridge, ChatEntry, ChatRole, PendingPermission};
use crate::constants::{ACP_MAX_MESSAGES, ACP_TEXT_CONTEXT_NOT_RESTORED};

impl AcpBridge {
    /// Applies a single [`AgentEvent`] to the local transcript and connection state.
    pub fn apply_event(&mut self, event: AgentEvent) {
        match event {
            AgentEvent::StateChanged {
                state,
                session_id,
                agent_name,
            } => self.apply_state_changed(state, session_id, agent_name),
            AgentEvent::TextDelta { text } => self.append_delta(ChatRole::Assistant, text),
            AgentEvent::ThoughtDelta { text } => self.append_delta(ChatRole::Thought, text),
            AgentEvent::ToolCallUpdated {
                tool_call_id,
                title,
                status,
                diffs,
            } => {
                if !diffs.is_empty() {
                    self.tool_diffs.insert(tool_call_id.clone(), diffs);
                }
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
            AgentEvent::Plan { entries } => self.plan = entries,
            AgentEvent::Commands { list } => self.commands = list,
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
            AgentEvent::AuthRequired { methods } => self.pending_auth = methods,
            AgentEvent::ContextNotRestored => self.push_entry(ChatEntry {
                role: ChatRole::Notice(ACP_TEXT_CONTEXT_NOT_RESTORED),
                text: String::new(),
            }),
            AgentEvent::TurnCompleted { .. } => {
                // O turno acabou: nenhuma permissão dele ainda espera resposta.
                self.pending_permissions.clear();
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
            AgentEvent::AgentsUpdated { agents, warnings } => {
                self.discovered_agents = agents;
                self.agent_warnings = warnings;
            }
            AgentEvent::InstallProgress(progress) => {
                self.install_progress = Some(progress);
            }
            AgentEvent::Error { message } => self.apply_error(&message),
        }
    }

    fn apply_state_changed(
        &mut self,
        state: ConnectionState,
        session_id: Option<String>,
        agent_name: Option<String>,
    ) {
        self.state = state;
        self.session_id.clone_from(&session_id);
        self.agent_name = agent_name;
        if state == ConnectionState::Disconnected {
            self.clear_live_content();
            self.pending_permissions.clear();
            self.pending_auth.clear();
            self.install_progress = None;
        } else if state == ConnectionState::Ready {
            self.pending_auth.clear();
            self.install_progress = None;
            if let Some(id) = &self.active_agent_id {
                acp_client::mark_agent_installed(id);
            }
            // A sessão pode ser outra que a salva (o agente não carregou): o histórico guarda o id vivo.
            if session_id.is_some() && session_id != self.agent_session_id {
                self.agent_session_id = session_id;
                self.persist_active_session();
            }
        }
    }

    fn append_delta(&mut self, role: ChatRole, text: String) {
        if let Some(last) = self.messages.last_mut()
            && last.role == role
        {
            last.text.push_str(&text);
        } else {
            self.push_entry(ChatEntry { role, text });
        }
    }

    fn apply_error(&mut self, message: &str) {
        if self.state == ConnectionState::Connecting
            && let Some(id) = &self.active_agent_id
        {
            acp_client::unmark_agent_installed(id);
        }
        self.install_progress = None;
        let clean = format_acp_error(message);
        self.last_error = Some(clean.clone());
        self.push_entry(ChatEntry {
            role: ChatRole::Error,
            text: clean,
        });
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
        id: None,
        label: label.trim().to_owned(),
        command: command.trim().to_owned(),
        args: args.split_whitespace().map(ToOwned::to_owned).collect(),
        env: BTreeMap::new(),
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
    use super::super::{HostBufferHooks, OpenDoc};
    use super::*;
    use acp_client::WorkspaceFileHooks;
    use std::sync::Arc;
    use tempfile::tempdir;

    #[test]
    fn disconnect_cancels_the_install_and_outdates_its_generation() {
        use std::sync::atomic::Ordering;
        let mut bridge = AcpBridge::default();
        let (generation, cancel) = bridge.begin_install();
        assert!(bridge.is_installing());
        assert!(bridge.is_current_install(generation));

        bridge.disconnect();

        assert!(cancel.load(Ordering::Relaxed));
        assert!(!bridge.is_installing());
        assert!(!bridge.is_current_install(generation));
        assert!(bridge.install_progress.is_none());
    }

    #[test]
    fn a_newer_install_cancels_and_outdates_the_older_one() {
        use std::sync::atomic::Ordering;
        let mut bridge = AcpBridge::default();
        let (old_gen, old_cancel) = bridge.begin_install();
        let (new_gen, new_cancel) = bridge.begin_install();

        assert!(old_cancel.load(Ordering::Relaxed));
        assert!(!new_cancel.load(Ordering::Relaxed));
        assert!(!bridge.is_current_install(old_gen));
        assert!(bridge.is_current_install(new_gen));
    }

    #[test]
    fn finishing_the_install_keeps_it_current_but_not_cancellable() {
        let mut bridge = AcpBridge::default();
        let (generation, _) = bridge.begin_install();
        bridge.finish_install();
        assert!(!bridge.is_installing());
        assert!(bridge.is_current_install(generation));
    }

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
            diffs: Vec::new(),
        });
        bridge.apply_event(AgentEvent::ToolCallUpdated {
            tool_call_id: "t1".to_owned(),
            title: String::new(),
            status: "completed".to_owned(),
            diffs: Vec::new(),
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
    fn plan_commands_and_tool_diffs_follow_the_live_session() {
        let mut bridge = AcpBridge::default();
        let entry = |content: &str, status: &str| acp_client::PlanEntryDto {
            content: content.to_owned(),
            status: status.to_owned(),
        };
        bridge.apply_event(AgentEvent::Plan {
            entries: vec![entry("A", "pending"), entry("B", "pending")],
        });
        // cada plano substitui o anterior
        bridge.apply_event(AgentEvent::Plan {
            entries: vec![entry("A", "completed"), entry("B", "in_progress")],
        });
        assert_eq!(bridge.plan.len(), 2);
        assert_eq!(bridge.plan[1].status, "in_progress");

        bridge.apply_event(AgentEvent::Commands {
            list: vec![acp_client::CommandDto {
                name: "review".to_owned(),
                description: String::new(),
            }],
        });
        assert_eq!(bridge.commands[0].name, "review");

        let diff = acp_client::ToolDiffDto {
            path: "a.dbml".to_owned(),
            old_text: None,
            new_text: "x".to_owned(),
        };
        bridge.apply_event(AgentEvent::ToolCallUpdated {
            tool_call_id: "t1".to_owned(),
            title: "Edit".to_owned(),
            status: "in_progress".to_owned(),
            diffs: vec![diff.clone()],
        });
        // update sem conteúdo não apaga o diff
        bridge.apply_event(AgentEvent::ToolCallUpdated {
            tool_call_id: "t1".to_owned(),
            title: String::new(),
            status: "completed".to_owned(),
            diffs: Vec::new(),
        });
        assert_eq!(bridge.tool_diffs["t1"], vec![diff]);

        bridge.disconnect();
        assert!(
            bridge.plan.is_empty() && bridge.commands.is_empty() && bridge.tool_diffs.is_empty()
        );
    }

    #[test]
    fn context_not_restored_adds_a_notice_that_is_never_saved() {
        let mut bridge = AcpBridge::default();
        bridge.apply_event(AgentEvent::TextDelta {
            text: "antes".to_owned(),
        });
        bridge.apply_event(AgentEvent::ContextNotRestored);

        assert_eq!(
            bridge.messages.last().map(|m| m.role.clone()),
            Some(ChatRole::Notice(ACP_TEXT_CONTEXT_NOT_RESTORED))
        );
        let saved = super::super::saved_messages(&bridge.messages);
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].text, "antes");
    }

    #[test]
    fn the_live_session_id_replaces_the_saved_one_when_the_agent_opened_a_new_session() {
        let mut bridge = AcpBridge {
            agent_session_id: Some("saved".to_owned()),
            ..AcpBridge::default()
        };
        let ready = |id: &str| AgentEvent::StateChanged {
            state: ConnectionState::Ready,
            session_id: Some(id.to_owned()),
            agent_name: None,
        };
        bridge.apply_event(ready("saved"));
        assert_eq!(bridge.agent_session_id.as_deref(), Some("saved"));
        bridge.apply_event(ready("fresh"));
        assert_eq!(bridge.agent_session_id.as_deref(), Some("fresh"));
        // Desconectar não apaga: é o que "tentar de novo" ainda precisa para retomar.
        bridge.disconnect();
        assert_eq!(bridge.agent_session_id.as_deref(), Some("fresh"));
    }

    #[test]
    fn auth_card_lives_until_login_is_chosen_or_the_session_ends() {
        let method = |id: &str| acp_client::AuthMethodDto {
            id: id.to_owned(),
            name: id.to_owned(),
            description: None,
        };
        let mut bridge = AcpBridge::default();
        bridge.apply_event(AgentEvent::AuthRequired {
            methods: vec![method("oauth"), method("key")],
        });
        assert_eq!(bridge.pending_auth.len(), 2);

        // Escolher um método esconde o card; a falha o traz de volta.
        bridge.authenticate("oauth".to_owned());
        assert_eq!(bridge.pending_auth, Vec::new());
        bridge.apply_event(AgentEvent::AuthRequired {
            methods: vec![method("oauth")],
        });
        bridge.apply_event(AgentEvent::StateChanged {
            state: ConnectionState::Ready,
            session_id: Some("s1".to_owned()),
            agent_name: None,
        });
        assert_eq!(bridge.pending_auth, Vec::new());

        bridge.apply_event(AgentEvent::AuthRequired {
            methods: vec![method("oauth")],
        });
        bridge.disconnect();
        assert_eq!(bridge.pending_auth, Vec::new());
    }

    #[test]
    fn host_buffer_hooks_intercept_active_doc_read_and_write() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("app.dbml");
        std::fs::write(&file, "Table a { id int }").unwrap();
        let canonical = std::fs::canonicalize(&file).unwrap();

        let bridge = AcpBridge::default();
        bridge.sync_open_docs(vec![OpenDoc {
            path: file.clone(),
            text: Arc::from("Table live { id int }"),
            read_only: false,
        }]);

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
    fn host_buffer_hooks_route_to_any_open_tab_and_refuse_read_only() {
        let dir = tempdir().unwrap();
        let (a, b, ro) = (
            dir.path().join("a.dbml"),
            dir.path().join("b.dbml"),
            dir.path().join("ro.dbml"),
        );
        for f in [&a, &b, &ro] {
            std::fs::write(f, "disk").unwrap();
        }
        let bridge = AcpBridge::default();
        let doc = |path: &Path, text: &str, read_only| OpenDoc {
            path: path.to_path_buf(),
            text: Arc::from(text),
            read_only,
        };
        bridge.sync_open_docs(vec![
            doc(&a, "Table a {}", false),
            doc(&b, "Table b {}", false),
            doc(&ro, "Table ro {}", true),
        ]);
        let hooks = HostBufferHooks::new(Arc::clone(&bridge.shared_doc));
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap();

        // aba que não é a primeira: lê o buffer e a escrita vai para ela, não para o disco
        let read = hooks.read_text_file(&canon(&b)).unwrap();
        assert_eq!(read.as_deref(), Some("Table b {}"));
        assert!(hooks.write_text_file(&canon(&b), "Table b2 {}").unwrap());
        let read = hooks.read_text_file(&canon(&b)).unwrap();
        assert_eq!(read.as_deref(), Some("Table b2 {}"));
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "disk");

        // só leitura: erro ao agente e nada muda
        assert!(hooks.write_text_file(&canon(&ro), "x").is_err());
        let writes = bridge.take_pending_writes();
        assert_eq!(writes, vec![(canon(&b), "Table b2 {}".to_owned())]);
        assert_eq!(std::fs::read_to_string(&ro).unwrap(), "disk");
    }

    #[test]
    fn host_buffer_hooks_write_closed_file_to_disk() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("closed.dbml");
        std::fs::write(&file, "old").unwrap();
        let bridge = AcpBridge::default();
        let hooks = HostBufferHooks::new(Arc::clone(&bridge.shared_doc));
        let canonical = std::fs::canonicalize(&file).unwrap();
        assert!(hooks.write_text_file(&canonical, "new").unwrap());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
        assert_eq!(bridge.take_pending_writes(), Vec::new());
    }

    #[test]
    fn profile_from_settings_splits_args_cleanly() {
        let profile = profile_from_settings("Gemini", "gemini", "--experimental-acp --verbose");
        assert_eq!(profile.label, "Gemini");
        assert_eq!(profile.command, "gemini");
        assert_eq!(profile.args, vec!["--experimental-acp", "--verbose"]);
    }
}
