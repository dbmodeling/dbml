//! Pure mapping from ACP schema types to the crate's [`AgentEvent`] DTOs.

use agent_client_protocol::v1::schema::{
    ContentBlock, PermissionOptionKind, SessionConfigKind, SessionConfigOption,
    SessionConfigSelectOptions, SessionModeState, SessionUpdate,
};

use crate::protocol::{AgentEvent, ConfigChoiceDto, ConfigOptionDto, SessionModeDto};

pub(super) fn map_session_update(update: &SessionUpdate) -> Option<AgentEvent> {
    match update {
        SessionUpdate::AgentMessageChunk(chunk) => {
            extract_text(&chunk.content).map(|text| AgentEvent::TextDelta {
                text: text.to_owned(),
            })
        }
        SessionUpdate::AgentThoughtChunk(chunk) => {
            extract_text(&chunk.content).map(|text| AgentEvent::ThoughtDelta {
                text: text.to_owned(),
            })
        }
        SessionUpdate::ToolCall(tc) => Some(AgentEvent::ToolCallUpdated {
            tool_call_id: tc.tool_call_id.0.to_string(),
            title: tc.title.clone(),
            status: format!("{:?}", tc.status).to_ascii_lowercase(),
        }),
        SessionUpdate::ToolCallUpdate(tc) => Some(AgentEvent::ToolCallUpdated {
            tool_call_id: tc.tool_call_id.0.to_string(),
            title: tc.fields.title.clone().unwrap_or_default(),
            status: tc
                .fields
                .status
                .map_or_else(String::new, |s| format!("{s:?}").to_ascii_lowercase()),
        }),
        SessionUpdate::CurrentModeUpdate(upd) => Some(AgentEvent::ModesUpdated {
            current_mode_id: upd.current_mode_id.0.to_string(),
            modes: Vec::new(),
        }),
        SessionUpdate::ConfigOptionUpdate(upd) => Some(AgentEvent::ConfigOptionsUpdated {
            options: map_config_options(&upd.config_options),
        }),
        _ => None,
    }
}

pub(super) fn map_mode_state(state: &SessionModeState) -> AgentEvent {
    AgentEvent::ModesUpdated {
        current_mode_id: state.current_mode_id.0.to_string(),
        modes: state
            .available_modes
            .iter()
            .map(|m| SessionModeDto {
                id: m.id.0.to_string(),
                name: m.name.clone(),
                description: m.description.clone(),
            })
            .collect(),
    }
}

pub(super) fn map_config_options(options: &[SessionConfigOption]) -> Vec<ConfigOptionDto> {
    options
        .iter()
        .filter_map(|opt| match &opt.kind {
            SessionConfigKind::Select(sel) => {
                let choices = match &sel.options {
                    SessionConfigSelectOptions::Ungrouped(items) => items
                        .iter()
                        .map(|i| ConfigChoiceDto {
                            value: i.value.0.to_string(),
                            name: i.name.clone(),
                        })
                        .collect(),
                    SessionConfigSelectOptions::Grouped(groups) => groups
                        .iter()
                        .flat_map(|g| {
                            g.options.iter().map(|i| ConfigChoiceDto {
                                value: i.value.0.to_string(),
                                name: i.name.clone(),
                            })
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                Some(ConfigOptionDto {
                    id: opt.id.0.to_string(),
                    name: opt.name.clone(),
                    category: opt
                        .category
                        .as_ref()
                        .map(|c| format!("{c:?}").to_ascii_lowercase()),
                    current_value: sel.current_value.0.to_string(),
                    choices,
                })
            }
            _ => None,
        })
        .collect()
}

fn extract_text(block: &ContentBlock) -> Option<&str> {
    match block {
        ContentBlock::Text(text) => Some(text.text.as_str()),
        _ => None,
    }
}

pub(super) const fn permission_kind_label(kind: PermissionOptionKind) -> &'static str {
    match kind {
        PermissionOptionKind::AllowOnce => "allow_once",
        PermissionOptionKind::AllowAlways => "allow_always",
        PermissionOptionKind::RejectOnce => "reject_once",
        PermissionOptionKind::RejectAlways => "reject_always",
        _ => "other",
    }
}
