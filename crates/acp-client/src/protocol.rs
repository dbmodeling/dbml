//! Backend-agnostic command and event protocol shared between ACP hosts and UI panels.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Configuration for launching an external ACP-compatible agent binary.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentProfile {
    /// Human-readable label shown in the UI (for example, `"Claude Code"`).
    #[serde(default)]
    pub label: String,
    /// Executable name or path (for example, `"claude-code-acp"` or `"gemini"`).
    #[serde(default)]
    pub command: String,
    /// Command-line arguments passed to the executable.
    #[serde(default)]
    pub args: Vec<String>,
    /// Environment variables the agent needs to speak ACP (for example, `VT_ACP_ENABLED=1`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}

impl AgentProfile {
    /// Returns `true` when a non-empty command is configured.
    #[must_use]
    pub fn is_configured(&self) -> bool {
        !self.command.trim().is_empty()
    }
}

/// A single analyzer diagnostic attached to an outgoing prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaDiagnostic {
    /// Severity label (`"error"`, `"warning"`, or `"info"`).
    pub severity: String,
    /// Human-readable diagnostic message.
    pub message: String,
    /// Optional 1-based line number in the `.dbml` file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

/// Active DBML schema context optionally attached to a user prompt.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaContext {
    /// Path of the currently open `.dbml` file, if backed by disk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dbml_path: Option<String>,
    /// Currently selected table identifier on the canvas, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_table: Option<String>,
    /// Currently selected table group name on the canvas, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_group: Option<String>,
    /// Active diagnostics from `dbml-analysis`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<SchemaDiagnostic>,
}

impl SchemaContext {
    /// Formats the schema context as a concise preamble block prepended to a prompt.
    #[must_use]
    pub fn format_prompt_prefix(&self) -> Option<String> {
        let mut lines = Vec::new();
        if let Some(path) = &self.dbml_path
            && !path.is_empty()
        {
            lines.push(format!("Active DBML file: {path}"));
        }
        if let Some(table) = &self.selected_table
            && !table.is_empty()
        {
            lines.push(format!("Selected table: {table}"));
        }
        if let Some(group) = &self.selected_group
            && !group.is_empty()
        {
            lines.push(format!("Selected group: {group}"));
        }
        if !self.diagnostics.is_empty() {
            lines.push("Active diagnostics:".to_owned());
            for diag in &self.diagnostics {
                match diag.line {
                    Some(line) => {
                        lines.push(format!(
                            "- [{}] line {}: {}",
                            diag.severity, line, diag.message
                        ));
                    }
                    None => {
                        lines.push(format!("- [{}] {}", diag.severity, diag.message));
                    }
                }
            }
        }
        if lines.is_empty() {
            None
        } else {
            Some(format!("[DB Modeling Context]\n{}\n\n", lines.join("\n")))
        }
    }
}

/// High-level lifecycle state of the ACP connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConnectionState {
    /// No active agent subprocess.
    Disconnected,
    /// Spawning process and negotiating ACP v1 handshake.
    Connecting,
    /// Connected and idle, ready to accept a prompt.
    Ready,
    /// Actively streaming a prompt turn.
    Busy,
}

/// One option offered to the user by an ACP permission request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionOptionDto {
    /// ACP permission option identifier.
    pub option_id: String,
    /// Human-readable label shown on the button.
    pub name: String,
    /// Kind hint (`"allow_once"`, `"allow_always"`, `"reject_once"`, `"reject_always"`).
    pub kind: String,
}

/// User's decision resolving a pending permission request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "camelCase")]
pub enum PermissionDecision {
    /// User selected one of the offered ACP permission options.
    Selected {
        /// Identifier of the chosen option.
        #[serde(rename = "optionId")]
        option_id: String,
    },
    /// User denied or cancelled the permission request.
    Cancelled,
}

/// A selectable ACP session mode (for example, `"default"`, `"plan"`, `"code"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionModeDto {
    /// Mode identifier passed to `session/set_mode`.
    pub id: String,
    /// Human-readable mode label.
    pub name: String,
    /// Optional short description of the mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// One selectable value inside a session configuration option (model, reasoning effort, etc.).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigChoiceDto {
    /// Value identifier passed to `session/set_config_option`.
    pub value: String,
    /// Human-readable display label.
    pub name: String,
}

/// A session-level configuration selector reported by the ACP agent (model, thought level, etc.).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigOptionDto {
    /// Configuration option identifier.
    pub id: String,
    /// Human-readable option name.
    pub name: String,
    /// Optional semantic category (`"model"`, `"thought_level"`, `"mode"`, etc.).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// Currently selected value identifier.
    pub current_value: String,
    /// Available choices for this selector.
    pub choices: Vec<ConfigChoiceDto>,
}

/// Progress update emitted while downloading or preparing an ACP agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallProgressDto {
    /// Identifier of the agent being installed.
    pub agent_id: String,
    /// Human-readable agent name.
    pub label: String,
    /// Current stage description (for example, `"Downloading"`, `"Extracting"`, `"Connecting"`).
    pub stage: String,
    /// Bytes downloaded so far.
    pub downloaded_bytes: u64,
    /// Total bytes if `Content-Length` was provided by the server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
}

/// One authentication method an agent offers (`authMethods` of the ACP `initialize` response).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthMethodDto {
    /// Identifier passed to `authenticate`.
    pub id: String,
    /// Human-readable label shown on the button.
    pub name: String,
    /// Optional short description of the method.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Commands sent from a UI panel (Desktop, CLI Web, or VS Code) to the ACP session host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AgentCommand {
    /// Start an ACP session using the given profile.
    Connect {
        /// Agent executable profile.
        profile: AgentProfile,
    },
    /// Stop the active ACP session and terminate the agent subprocess.
    Disconnect,
    /// Submit a user prompt with optional schema context.
    SendPrompt {
        /// Prompt text written by the user.
        text: String,
        /// Optional active DBML context.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        context: Option<SchemaContext>,
    },
    /// Cancel the currently running prompt turn.
    CancelTurn,
    /// Switch the active ACP session mode (`session/set_mode`).
    SetMode {
        /// Target mode identifier.
        #[serde(rename = "modeId")]
        mode_id: String,
    },
    /// Update a session configuration option (`session/set_config_option`, e.g., model or effort).
    SetConfigOption {
        /// Configuration option identifier.
        #[serde(rename = "configId")]
        config_id: String,
        /// New value identifier.
        value: String,
    },
    /// Request the current list of locally discovered + ACP Registry external agents.
    ListAgents,
    /// Download/install an external ACP agent and connect to it.
    InstallAndConnect {
        /// Discovered agent metadata (including optional archive URL).
        agent: crate::registry::DiscoveredAgent,
    },
    /// Authenticate with one of the methods offered by `AgentEvent::AuthRequired`.
    Authenticate {
        /// Method identifier chosen by the user.
        #[serde(rename = "methodId")]
        method_id: String,
    },
    /// Resolve a pending ACP permission request.
    ResolvePermission {
        /// Request identifier emitted by `AgentEvent::PermissionRequested`.
        #[serde(rename = "requestId")]
        request_id: String,
        /// Selected option or cancellation.
        decision: PermissionDecision,
    },
}

/// Events streamed from the ACP session host to a UI panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AgentEvent {
    /// Connection lifecycle state transitioned.
    StateChanged {
        /// New connection state.
        state: ConnectionState,
        /// Optional ACP session identifier once initialized.
        #[serde(default, skip_serializing_if = "Option::is_none", rename = "sessionId")]
        session_id: Option<String>,
        /// Optional agent display name reported during `initialize`.
        #[serde(default, skip_serializing_if = "Option::is_none", rename = "agentName")]
        agent_name: Option<String>,
    },
    /// Incremental assistant text chunk.
    TextDelta {
        /// Streamed text fragment.
        text: String,
    },
    /// Incremental assistant reasoning/thought chunk.
    ThoughtDelta {
        /// Streamed reasoning fragment.
        text: String,
    },
    /// A tool call was created or updated.
    ToolCallUpdated {
        /// Tool call identifier.
        #[serde(rename = "toolCallId")]
        tool_call_id: String,
        /// Human-readable title describing the tool action.
        title: String,
        /// Status string (`"pending"`, `"in_progress"`, `"completed"`, `"failed"`).
        status: String,
    },
    /// The agent requested explicit user permission before proceeding.
    PermissionRequested {
        /// Local correlation ID to echo back in `AgentCommand::ResolvePermission`.
        #[serde(rename = "requestId")]
        request_id: String,
        /// Tool call title or summary requiring approval.
        title: String,
        /// Available options to display as buttons.
        options: Vec<PermissionOptionDto>,
    },
    /// The agent refused the session until the user authenticates (ACP `auth_required`).
    AuthRequired {
        /// Methods to offer as buttons.
        methods: Vec<AuthMethodDto>,
    },
    /// The active prompt turn finished.
    TurnCompleted {
        /// Stop reason string reported by the ACP agent.
        #[serde(rename = "stopReason")]
        stop_reason: String,
    },
    /// Available session modes or the active mode changed.
    ModesUpdated {
        /// Currently active mode identifier.
        #[serde(rename = "currentModeId")]
        current_mode_id: String,
        /// Full list of available modes (empty when only `currentModeId` changed).
        #[serde(default)]
        modes: Vec<SessionModeDto>,
    },
    /// Available session configuration options (model, reasoning effort, etc.) changed.
    ConfigOptionsUpdated {
        /// Current list of configuration selectors.
        options: Vec<ConfigOptionDto>,
    },
    /// Updated list of external agents from local discovery and the official ACP Registry.
    AgentsUpdated {
        /// Discovered and registry agents sorted with runnable agents first.
        agents: Vec<crate::registry::DiscoveredAgent>,
    },
    /// Download/extraction progress while installing an ACP agent.
    InstallProgress(InstallProgressDto),
    /// An operational or protocol error occurred.
    Error {
        /// Human-readable error message.
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_command_round_trips_json() {
        let cmd = AgentCommand::SendPrompt {
            text: "Add an orders table referencing users.id".to_owned(),
            context: Some(SchemaContext {
                dbml_path: Some("schema.dbml".to_owned()),
                selected_table: Some("users".to_owned()),
                selected_group: None,
                diagnostics: vec![SchemaDiagnostic {
                    severity: "warning".to_owned(),
                    message: "Missing index on foreign key".to_owned(),
                    line: Some(14),
                }],
            }),
        };

        let json = serde_json::to_string(&cmd).unwrap();
        let decoded: AgentCommand = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, cmd);
    }

    #[test]
    fn agent_event_round_trips_json() {
        let event = AgentEvent::PermissionRequested {
            request_id: "perm-1".to_owned(),
            title: "Write schema.dbml".to_owned(),
            options: vec![PermissionOptionDto {
                option_id: "allow-once".to_owned(),
                name: "Allow once".to_owned(),
                kind: "allow_once".to_owned(),
            }],
        };

        let json = serde_json::to_string(&event).unwrap();
        let decoded: AgentEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, event);
    }

    #[test]
    fn auth_messages_use_camel_case_on_the_wire() {
        let event = AgentEvent::AuthRequired {
            methods: vec![AuthMethodDto {
                id: "oauth".to_owned(),
                name: "Log in".to_owned(),
                description: None,
            }],
        };
        assert_eq!(
            serde_json::to_string(&event).unwrap(),
            r#"{"type":"authRequired","methods":[{"id":"oauth","name":"Log in"}]}"#
        );
        let cmd: AgentCommand =
            serde_json::from_str(r#"{"type":"authenticate","methodId":"oauth"}"#).unwrap();
        assert_eq!(
            cmd,
            AgentCommand::Authenticate {
                method_id: "oauth".to_owned()
            }
        );
    }

    #[test]
    fn schema_context_formats_prefix_when_non_empty() {
        let ctx = SchemaContext {
            dbml_path: Some("app.dbml".to_owned()),
            selected_table: Some("orders".to_owned()),
            selected_group: Some("billing".to_owned()),
            diagnostics: vec![SchemaDiagnostic {
                severity: "error".to_owned(),
                message: "Unknown type".to_owned(),
                line: Some(3),
            }],
        };

        let prefix = ctx.format_prompt_prefix().unwrap();
        assert!(prefix.contains("Active DBML file: app.dbml"));
        assert!(prefix.contains("Selected table: orders"));
        assert!(prefix.contains("Selected group: billing"));
        assert!(prefix.contains("[error] line 3: Unknown type"));
    }

    #[test]
    fn profile_without_env_still_loads_and_empty_env_is_not_written() {
        // Formato antigo de settings.txt / localStorage / histórico.
        let old = r#"{"label":"Gemini","command":"gemini","args":["--acp"]}"#;
        let profile: AgentProfile = serde_json::from_str(old).unwrap();
        assert!(profile.env.is_empty());
        assert!(!serde_json::to_string(&profile).unwrap().contains("env"));

        let with_env = r#"{"command":"vtcode","env":{"VT_ACP_ENABLED":"1"}}"#;
        let profile: AgentProfile = serde_json::from_str(with_env).unwrap();
        assert_eq!(profile.env["VT_ACP_ENABLED"], "1");
    }

    #[test]
    fn empty_schema_context_returns_none() {
        assert!(SchemaContext::default().format_prompt_prefix().is_none());
    }
}
