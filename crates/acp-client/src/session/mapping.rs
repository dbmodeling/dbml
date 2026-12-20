//! Pure mapping from ACP schema types to the crate's [`AgentEvent`] DTOs.

use agent_client_protocol::v1::schema::{
    ContentBlock, EmbeddedResourceResource, PermissionOptionKind, SessionConfigKind,
    SessionConfigOption, SessionConfigSelectOptions, SessionModeState, SessionUpdate, StopReason,
    ToolCallContent,
};
use serde::Serialize;

use crate::constants::{
    AUDIO_BLOCK_PLACEHOLDER, IMAGE_BLOCK_PLACEHOLDER, PERMISSION_KIND_ALLOW_ALWAYS,
    PERMISSION_KIND_ALLOW_ONCE, PERMISSION_KIND_OTHER, PERMISSION_KIND_REJECT_ALWAYS,
    PERMISSION_KIND_REJECT_ONCE,
};
use crate::protocol::{
    AgentEvent, CommandDto, ConfigChoiceDto, ConfigOptionDto, PlanEntryDto, SessionModeDto,
    ToolDiffDto,
};

/// Name of an ACP enum value as the protocol serializes it (`in_progress`, `end_turn`).
fn wire_name<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(name)) => name,
        _ => String::new(),
    }
}

pub(super) fn stop_reason_name(reason: StopReason) -> String {
    wire_name(&reason)
}

fn tool_diffs(content: &[ToolCallContent]) -> Vec<ToolDiffDto> {
    content
        .iter()
        .filter_map(|item| match item {
            ToolCallContent::Diff(diff) => Some(ToolDiffDto {
                path: diff.path.display().to_string(),
                old_text: diff.old_text.clone(),
                new_text: diff.new_text.clone(),
            }),
            _ => None,
        })
        .collect()
}

pub(super) fn map_session_update(update: &SessionUpdate) -> Option<AgentEvent> {
    match update {
        SessionUpdate::AgentMessageChunk(chunk) => {
            block_text(&chunk.content).map(|text| AgentEvent::TextDelta { text })
        }
        SessionUpdate::AgentThoughtChunk(chunk) => {
            block_text(&chunk.content).map(|text| AgentEvent::ThoughtDelta { text })
        }
        SessionUpdate::ToolCall(tc) => Some(AgentEvent::ToolCallUpdated {
            tool_call_id: tc.tool_call_id.0.to_string(),
            title: tc.title.clone(),
            status: wire_name(&tc.status),
            diffs: tool_diffs(&tc.content),
        }),
        SessionUpdate::ToolCallUpdate(tc) => Some(AgentEvent::ToolCallUpdated {
            tool_call_id: tc.tool_call_id.0.to_string(),
            title: tc.fields.title.clone().unwrap_or_default(),
            status: tc.fields.status.as_ref().map(wire_name).unwrap_or_default(),
            diffs: tc
                .fields
                .content
                .as_deref()
                .map(tool_diffs)
                .unwrap_or_default(),
        }),
        SessionUpdate::Plan(plan) => Some(AgentEvent::Plan {
            entries: plan
                .entries
                .iter()
                .map(|entry| PlanEntryDto {
                    content: entry.content.clone(),
                    status: wire_name(&entry.status),
                })
                .collect(),
        }),
        SessionUpdate::AvailableCommandsUpdate(upd) => Some(AgentEvent::Commands {
            list: upd
                .available_commands
                .iter()
                .map(|cmd| CommandDto {
                    name: cmd.name.clone(),
                    description: cmd.description.clone(),
                })
                .collect(),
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
                    category: opt.category.as_ref().map(wire_name),
                    current_value: sel.current_value.0.to_string(),
                    choices,
                })
            }
            _ => None,
        })
        .collect()
}

/// Text a content block adds to the transcript: the text itself, a markdown link for
/// `resource_link`, or a marker for image and audio.
fn block_text(block: &ContentBlock) -> Option<String> {
    match block {
        ContentBlock::Text(text) => Some(text.text.clone()),
        ContentBlock::Image(_) => Some(IMAGE_BLOCK_PLACEHOLDER.to_owned()),
        ContentBlock::Audio(_) => Some(AUDIO_BLOCK_PLACEHOLDER.to_owned()),
        ContentBlock::ResourceLink(link) => Some(format!("\n[{}]({})\n", link.name, link.uri)),
        ContentBlock::Resource(res) => {
            let uri = match &res.resource {
                EmbeddedResourceResource::TextResourceContents(text) => &text.uri,
                EmbeddedResourceResource::BlobResourceContents(blob) => &blob.uri,
                _ => return None,
            };
            Some(format!("\n[{uri}]({uri})\n"))
        }
        _ => None,
    }
}

pub(super) const fn permission_kind_label(kind: PermissionOptionKind) -> &'static str {
    match kind {
        PermissionOptionKind::AllowOnce => PERMISSION_KIND_ALLOW_ONCE,
        PermissionOptionKind::AllowAlways => PERMISSION_KIND_ALLOW_ALWAYS,
        PermissionOptionKind::RejectOnce => PERMISSION_KIND_REJECT_ONCE,
        PermissionOptionKind::RejectAlways => PERMISSION_KIND_REJECT_ALWAYS,
        _ => PERMISSION_KIND_OTHER,
    }
}

#[cfg(test)]
mod tests {
    use agent_client_protocol::v1::schema::{
        AvailableCommand, AvailableCommandsUpdate, ContentChunk, Diff, ImageContent, Plan,
        PlanEntry, PlanEntryPriority, PlanEntryStatus, ResourceLink, SessionConfigOptionCategory,
        TextContent, ToolCall, ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields,
    };

    use super::*;

    fn message(block: ContentBlock) -> SessionUpdate {
        SessionUpdate::AgentMessageChunk(ContentChunk::new(block))
    }

    #[test]
    fn status_and_stop_reason_use_the_acp_wire_names() {
        let started = SessionUpdate::ToolCall(
            ToolCall::new("t1", "Write").status(ToolCallStatus::InProgress),
        );
        let Some(AgentEvent::ToolCallUpdated { status, .. }) = map_session_update(&started) else {
            panic!("tool call must map");
        };
        assert_eq!(status, "in_progress");

        let update = SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
            "t1",
            ToolCallUpdateFields::new().status(ToolCallStatus::Failed),
        ));
        let Some(AgentEvent::ToolCallUpdated { status, .. }) = map_session_update(&update) else {
            panic!("tool call update must map");
        };
        assert_eq!(status, "failed");

        assert_eq!(stop_reason_name(StopReason::EndTurn), "end_turn");
        assert_eq!(stop_reason_name(StopReason::MaxTokens), "max_tokens");
        assert_eq!(
            wire_name(&SessionConfigOptionCategory::ThoughtLevel),
            "thought_level"
        );
    }

    #[test]
    fn plan_maps_entries_with_snake_case_status() {
        let plan = SessionUpdate::Plan(Plan::new(vec![
            PlanEntry::new("A", PlanEntryPriority::High, PlanEntryStatus::Completed),
            PlanEntry::new("B", PlanEntryPriority::Low, PlanEntryStatus::InProgress),
            PlanEntry::new("C", PlanEntryPriority::Low, PlanEntryStatus::Pending),
        ]));
        let Some(AgentEvent::Plan { entries }) = map_session_update(&plan) else {
            panic!("plan must map");
        };
        let got: Vec<_> = entries
            .iter()
            .map(|e| (e.content.as_str(), e.status.as_str()))
            .collect();
        assert_eq!(
            got,
            [("A", "completed"), ("B", "in_progress"), ("C", "pending")]
        );
    }

    #[test]
    fn available_commands_map_name_and_description() {
        let upd = SessionUpdate::AvailableCommandsUpdate(AvailableCommandsUpdate::new(vec![
            AvailableCommand::new("review", "Revisa o schema"),
        ]));
        assert_eq!(
            map_session_update(&upd),
            Some(AgentEvent::Commands {
                list: vec![CommandDto {
                    name: "review".to_owned(),
                    description: "Revisa o schema".to_owned(),
                }],
            })
        );
    }

    #[test]
    fn tool_call_forwards_diff_content_and_skips_other_content() {
        let diff = Diff::new("/w/a.dbml", "Table a {}").old_text(Some("Table b {}".to_owned()));
        let call = SessionUpdate::ToolCall(
            ToolCall::new("t1", "Edit").content(vec![diff.clone().into(), "texto".into()]),
        );
        let expected = vec![ToolDiffDto {
            path: "/w/a.dbml".to_owned(),
            old_text: Some("Table b {}".to_owned()),
            new_text: "Table a {}".to_owned(),
        }];
        let Some(AgentEvent::ToolCallUpdated { diffs, .. }) = map_session_update(&call) else {
            panic!("tool call must map");
        };
        assert_eq!(diffs, expected);

        let update = SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
            "t1",
            ToolCallUpdateFields::new().content(vec![diff.into()]),
        ));
        let Some(AgentEvent::ToolCallUpdated { diffs, .. }) = map_session_update(&update) else {
            panic!("tool call update must map");
        };
        assert_eq!(diffs, expected);
    }

    #[test]
    fn non_text_blocks_become_a_link_or_a_marker() {
        let link = message(ContentBlock::ResourceLink(ResourceLink::new(
            "schema",
            "file:///w/a.dbml",
        )));
        assert_eq!(
            map_session_update(&link),
            Some(AgentEvent::TextDelta {
                text: "\n[schema](file:///w/a.dbml)\n".to_owned()
            })
        );
        let image = message(ContentBlock::Image(ImageContent::new("AAAA", "image/png")));
        assert_eq!(
            map_session_update(&image),
            Some(AgentEvent::TextDelta {
                text: IMAGE_BLOCK_PLACEHOLDER.to_owned()
            })
        );
        let text = message(ContentBlock::Text(TextContent::new("oi")));
        assert_eq!(
            map_session_update(&text),
            Some(AgentEvent::TextDelta {
                text: "oi".to_owned()
            })
        );
    }
}
