//! Discovery of external ACP-compatible agents from `PATH`, Zed's local config and the
//! official ACP Registry, plus on-demand installation into the local cache.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::protocol::AgentProfile;

mod install;
mod local;
mod remote;

pub use install::{
    ensure_agent_installed, ensure_agent_installed_with_progress, mark_agent_installed,
    unmark_agent_installed,
};
pub use local::{discover_agents, is_executable_available, parse_zed_agent_servers};
pub use remote::{
    BinaryDistribution, PackageDistribution, RegistryAgent, RegistryDistribution, RegistryIndex,
    current_platform_key, fetch_registry_agents, parse_registry_json,
};

/// An external ACP agent discovered locally or listed in the built-in catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredAgent {
    /// Stable identifier (for example, `"claude-agent"`, `"codex"`, `"gemini"`).
    pub id: String,
    /// Display name shown in the `+` External Agents dropdown.
    pub label: String,
    /// Executable command or full path.
    pub command: String,
    /// Default command-line arguments to speak ACP over stdio.
    pub args: Vec<String>,
    /// Whether the executable was found on `PATH` or in the local ACP cache.
    pub installed: bool,
    /// Origin of the entry (`"zed"`, `"path"`, `"registry"`, or `"catalog"`).
    pub source: String,
    /// Optional registry version used to cache downloaded binaries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Optional archive URL (`.tar.gz` / `.zip`) from the ACP Registry for 1-click install.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download_url: Option<String>,
}

impl DiscoveredAgent {
    /// Converts this discovered agent into a launchable [`AgentProfile`].
    #[must_use]
    pub fn to_profile(&self) -> AgentProfile {
        AgentProfile {
            label: self.label.clone(),
            command: self.command.clone(),
            args: self.args.clone(),
        }
    }
}

/// Merges local (`zed` / `path` / `catalog`) agents with remote ACP Registry entries,
/// preferring local installed entries and avoiding duplicate IDs or labels.
#[must_use]
pub fn merge_discovered_agents(
    local: Vec<DiscoveredAgent>,
    registry: Vec<DiscoveredAgent>,
) -> Vec<DiscoveredAgent> {
    let mut out = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut seen_labels = HashSet::new();

    // Keep locally installed and Zed-configured agents first.
    for item in &local {
        if item.installed || item.source == "zed" {
            seen_ids.insert(item.id.to_ascii_lowercase());
            seen_labels.insert(item.label.to_ascii_lowercase());
            out.push(item.clone());
        }
    }

    // Add registry entries (runnable via npx/uvx or local binary).
    for item in registry {
        let id_key = item.id.to_ascii_lowercase();
        let label_key = item.label.to_ascii_lowercase();
        if seen_ids.contains(&id_key) || seen_labels.contains(&label_key) {
            continue;
        }
        seen_ids.insert(id_key);
        seen_labels.insert(label_key);
        out.push(item);
    }

    // Append any remaining offline built-in catalog items not covered by registry.
    for item in local {
        let id_key = item.id.to_ascii_lowercase();
        let label_key = item.label.to_ascii_lowercase();
        if seen_ids.contains(&id_key) || seen_labels.contains(&label_key) {
            continue;
        }
        seen_ids.insert(id_key);
        seen_labels.insert(label_key);
        out.push(item);
    }

    out.sort_by_key(|a| !a.installed);
    out
}

/// Discovers local agents and merges them with the official ACP Registry when reachable.
#[must_use]
pub fn discover_agents_with_registry() -> Vec<DiscoveredAgent> {
    let local = discover_agents();
    match fetch_registry_agents() {
        Ok(registry) => merge_discovered_agents(local, registry),
        Err(err) => {
            tracing::debug!(error = %err, "ACP registry unavailable; using local discovery");
            local
        }
    }
}
