//! Discovery of external ACP-compatible agents from `PATH`, Zed's local config and the
//! official ACP Registry, plus on-demand installation into the local cache.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::protocol::AgentProfile;

mod install;
mod local;
mod remote;

pub(crate) use install::load_installed_agent_ids;
pub use install::{
    ensure_agent_installed, ensure_agent_installed_cancellable,
    ensure_agent_installed_with_progress, mark_agent_installed, unmark_agent_installed,
};
pub use local::{
    discover_agents, discover_agents_report, is_executable_available, parse_zed_agent_servers,
    resolve_executable,
};
pub use remote::{
    BinaryDistribution, PackageDistribution, RegistryAgent, RegistryDistribution, RegistryIndex,
    current_platform_key, fetch_registry_agents, parse_registry_json,
};

/// Result of looking for agents: the list and the warnings to show next to it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentDiscovery {
    /// Agents sorted with runnable ones first.
    pub agents: Vec<DiscoveredAgent>,
    /// Problems that hid some source of agents (for example, an unreadable Zed `settings.json`).
    pub warnings: Vec<String>,
}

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
    /// SHA-256 (hex) of the archive from the registry; checked after the download when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// Environment variables the agent needs to speak ACP, from the registry.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}

impl DiscoveredAgent {
    /// Converts this discovered agent into a launchable [`AgentProfile`].
    #[must_use]
    pub fn to_profile(&self) -> AgentProfile {
        AgentProfile {
            id: Some(self.id.clone()),
            label: self.label.clone(),
            command: self.command.clone(),
            args: self.args.clone(),
            env: self.env.clone(),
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

/// Agents to list in the picker. A query searches the whole catalog by name or id; without one,
/// only installed agents are returned unless `show_all` is set or none is installed.
#[must_use]
pub fn filter_agents(
    agents: &[DiscoveredAgent],
    query: &str,
    show_all: bool,
) -> Vec<DiscoveredAgent> {
    let query = query.trim().to_lowercase();
    let everything = show_all || !agents.iter().any(|a| a.installed);
    agents
        .iter()
        .filter(|a| {
            if query.is_empty() {
                everything || a.installed
            } else {
                a.label.to_lowercase().contains(&query) || a.id.to_lowercase().contains(&query)
            }
        })
        .cloned()
        .collect()
}

/// Discovers local agents and merges them with the official ACP Registry when reachable.
///
/// Re-reads the user's shell `PATH` first, so it blocks: call it from a background thread.
#[must_use]
pub fn discover_agents_with_registry() -> Vec<DiscoveredAgent> {
    discover_agents_with_registry_report().agents
}

/// Same as [`discover_agents_with_registry`], plus the warnings the list should show.
#[must_use]
pub fn discover_agents_with_registry_report() -> AgentDiscovery {
    crate::path_env::refresh_user_path();
    let local = discover_agents_report();
    match fetch_registry_agents() {
        Ok(registry) => AgentDiscovery {
            agents: merge_discovered_agents(local.agents, registry),
            warnings: local.warnings,
        },
        Err(err) => {
            tracing::debug!(error = %err, "ACP registry unavailable; using local discovery");
            local
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(id: &str, label: &str, installed: bool) -> DiscoveredAgent {
        DiscoveredAgent {
            id: id.to_owned(),
            label: label.to_owned(),
            command: "npx".to_owned(),
            args: Vec::new(),
            installed,
            source: "registry".to_owned(),
            version: None,
            download_url: None,
            sha256: None,
            env: BTreeMap::new(),
        }
    }

    fn ids(agents: &[DiscoveredAgent]) -> Vec<&str> {
        agents.iter().map(|a| a.id.as_str()).collect()
    }

    #[test]
    fn filter_lists_installed_until_asked_for_more() {
        let all = [agent("codex", "Codex", true), agent("amp", "Amp", false)];
        assert_eq!(ids(&filter_agents(&all, "", false)), ["codex"]);
        assert_eq!(ids(&filter_agents(&all, "", true)), ["codex", "amp"]);
        assert_eq!(ids(&filter_agents(&all, " AMP ", false)), ["amp"]);
        assert_eq!(ids(&filter_agents(&all, "zzz", true)), [""; 0]);
        assert_eq!(ids(&filter_agents(&all[1..], "", false)), ["amp"]);
    }
}
