//! ACP Registry (`registry.json`) DTOs, parsing and network fetch.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::DiscoveredAgent;
use super::install::{cached_agent_binary, load_installed_agent_ids};
use super::local::{is_adapter_installed, is_executable_available};
use crate::constants::{
    ACP_REGISTRY_FALLBACK_URL, ACP_REGISTRY_MAX_BYTES, ACP_REGISTRY_TIMEOUT, ACP_REGISTRY_URL,
};
use crate::error::AcpError;

/// Top-level JSON structure of `registry.json` from `agentclientprotocol/registry`.
#[derive(Debug, Clone, Deserialize)]
pub struct RegistryIndex {
    /// Curated ACP agents in the registry.
    #[serde(default)]
    pub agents: Vec<RegistryAgent>,
}

/// Single agent entry in `registry.json`.
#[derive(Debug, Clone, Deserialize)]
pub struct RegistryAgent {
    /// Unique agent identifier.
    pub id: String,
    /// Human-readable agent name.
    pub name: String,
    /// Version string from the registry manifest.
    #[serde(default)]
    pub version: String,
    /// Optional distribution channels (`npx`, `uvx`, `binary`).
    #[serde(default)]
    pub distribution: RegistryDistribution,
}

/// Supported distribution methods in the official ACP Registry.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RegistryDistribution {
    /// Node.js package runnable via `npx`.
    pub npx: Option<PackageDistribution>,
    /// Python package runnable via `uvx`.
    pub uvx: Option<PackageDistribution>,
    /// Platform-keyed native binaries (for example, `linux-x86_64`, `darwin-aarch64`).
    #[serde(default)]
    pub binary: BTreeMap<String, BinaryDistribution>,
}

/// `npx` or `uvx` package distribution specification.
#[derive(Debug, Clone, Deserialize)]
pub struct PackageDistribution {
    /// Package name or `@scope/pkg@version`.
    pub package: String,
    /// Additional arguments passed after the package name.
    #[serde(default)]
    pub args: Vec<String>,
}

/// Native platform binary distribution specification.
#[derive(Debug, Clone, Deserialize)]
pub struct BinaryDistribution {
    /// Archive download URL (`.tar.gz`, `.tgz`, or `.zip`).
    #[serde(default)]
    pub archive: Option<String>,
    /// Executable command name or relative path inside the archive.
    pub cmd: String,
    /// Arguments passed to the executable.
    #[serde(default)]
    pub args: Vec<String>,
}

/// Returns the ACP Registry platform key for the current OS and CPU architecture.
#[must_use]
pub const fn current_platform_key() -> &'static str {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        "linux-x86_64"
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        "linux-aarch64"
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "darwin-aarch64"
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        "darwin-x86_64"
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "windows-x86_64"
    }
    #[cfg(not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "x86_64")
    )))]
    {
        "unknown"
    }
}

impl RegistryAgent {
    /// Converts a registry entry into a [`DiscoveredAgent`] runnable via `npx`, `uvx`,
    /// or a platform binary (pre-cached or downloadable on demand).
    #[must_use]
    pub fn to_discovered_agent(&self) -> Option<DiscoveredAgent> {
        let has_npx = is_executable_available("npx");
        let has_uvx = is_executable_available("uvx");
        let adapter_installed = is_adapter_installed(
            &self.id,
            load_installed_agent_ids().contains(&self.id),
            is_executable_available,
        );
        let version = (!self.version.is_empty()).then(|| self.version.clone());

        if let Some(npx) = &self.distribution.npx {
            let mut args = vec!["-y".to_owned(), npx.package.clone()];
            args.extend(npx.args.iter().cloned());
            return Some(DiscoveredAgent {
                id: self.id.clone(),
                label: self.name.clone(),
                command: "npx".to_owned(),
                args,
                installed: has_npx && adapter_installed,
                source: "registry".to_owned(),
                version,
                download_url: None,
            });
        }

        if let Some(uvx) = &self.distribution.uvx {
            let mut args = vec![uvx.package.clone()];
            args.extend(uvx.args.iter().cloned());
            return Some(DiscoveredAgent {
                id: self.id.clone(),
                label: self.name.clone(),
                command: "uvx".to_owned(),
                args,
                installed: has_uvx && adapter_installed,
                source: "registry".to_owned(),
                version,
                download_url: None,
            });
        }

        if let Some(bin) = self.distribution.binary.get(current_platform_key()) {
            let rel_cmd = bin.cmd.trim_start_matches("./");
            let ver_dir = self.version.as_str();
            if let Some(cached) = cached_agent_binary(&self.id, ver_dir, rel_cmd) {
                return Some(DiscoveredAgent {
                    id: self.id.clone(),
                    label: self.name.clone(),
                    command: cached.display().to_string(),
                    args: bin.args.clone(),
                    installed: true,
                    source: "registry".to_owned(),
                    version,
                    download_url: bin.archive.clone(),
                });
            }
            let installed = is_executable_available(rel_cmd);
            return Some(DiscoveredAgent {
                id: self.id.clone(),
                label: self.name.clone(),
                command: rel_cmd.to_owned(),
                args: bin.args.clone(),
                installed,
                source: "registry".to_owned(),
                version,
                download_url: bin.archive.clone(),
            });
        }

        None
    }
}

/// Parses a `registry.json` payload from `agentclientprotocol/registry`.
///
/// # Errors
///
/// Returns [`AcpError::Protocol`] if the JSON is invalid.
pub fn parse_registry_json(raw: &str) -> Result<Vec<DiscoveredAgent>, AcpError> {
    let index: RegistryIndex =
        serde_json::from_str(raw).map_err(|err| AcpError::Protocol(err.to_string()))?;
    Ok(index
        .agents
        .iter()
        .filter_map(RegistryAgent::to_discovered_agent)
        .collect())
}

/// Fetches the official ACP Registry index from CDN with GitHub Releases fallback.
///
/// # Errors
///
/// Returns [`AcpError::Protocol`] if both endpoints fail or return invalid JSON.
pub fn fetch_registry_agents() -> Result<Vec<DiscoveredAgent>, AcpError> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(ACP_REGISTRY_TIMEOUT))
        .build()
        .new_agent();

    let mut last_err = String::new();
    for url in [ACP_REGISTRY_URL, ACP_REGISTRY_FALLBACK_URL] {
        match agent.get(url).call() {
            Ok(resp) => {
                match resp
                    .into_body()
                    .with_config()
                    .limit(ACP_REGISTRY_MAX_BYTES)
                    .read_to_string()
                {
                    Ok(body) => return parse_registry_json(&body),
                    Err(err) => last_err = err.to_string(),
                }
            }
            Err(err) => last_err = err.to_string(),
        }
    }
    Err(AcpError::Protocol(format!(
        "failed to fetch ACP registry: {last_err}"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_official_registry_json_npx_and_uvx_distributions() {
        let sample = r#"{
            "agents": [
                {
                    "id": "claude-acp",
                    "name": "Claude Code",
                    "distribution": {
                        "npx": {
                            "package": "@zed-industries/claude-code-acp",
                            "args": ["--stdio"]
                        }
                    }
                },
                {
                    "id": "py-agent",
                    "name": "Python ACP Agent",
                    "distribution": {
                        "uvx": {
                            "package": "py-acp-agent",
                            "args": ["serve"]
                        }
                    }
                }
            ]
        }"#;
        let parsed = parse_registry_json(sample).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].command, "npx");
        assert_eq!(
            parsed[0].args,
            vec!["-y", "@zed-industries/claude-code-acp", "--stdio"]
        );
        assert_eq!(parsed[1].command, "uvx");
        assert_eq!(parsed[1].args, vec!["py-acp-agent", "serve"]);
    }
}
