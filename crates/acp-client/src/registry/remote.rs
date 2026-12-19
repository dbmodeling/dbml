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
    /// Environment variables the agent needs to speak ACP.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

/// Native platform binary distribution specification.
#[derive(Debug, Clone, Deserialize)]
pub struct BinaryDistribution {
    /// Download URL: an archive (`.zip`, `.tar.gz`, `.tar.bz2`) or a bare executable. The
    /// format is detected from the downloaded content, not from the URL.
    #[serde(default)]
    pub archive: Option<String>,
    /// Executable command name or relative path inside the archive (may use `./` and `\`).
    pub cmd: String,
    /// Arguments passed to the executable.
    #[serde(default)]
    pub args: Vec<String>,
    /// Environment variables the agent needs to speak ACP.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// SHA-256 (hex) of the downloaded file, when the registry provides it.
    #[serde(default)]
    pub sha256: Option<String>,
}

/// Registry `cmd` as a relative path with `/` separators and no leading `./`
/// (the registry has entries such as `./bin\devin.exe`).
fn normalize_cmd(cmd: &str) -> String {
    cmd.replace('\\', "/").trim_start_matches("./").to_owned()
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
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    {
        "windows-aarch64"
    }
    #[cfg(not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "aarch64")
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
        self.to_discovered_agent_with(
            is_executable_available("npx"),
            is_executable_available("uvx"),
        )
    }

    /// [`Self::to_discovered_agent`] with the `npx`/`uvx` availability given (testable).
    fn to_discovered_agent_with(&self, has_npx: bool, has_uvx: bool) -> Option<DiscoveredAgent> {
        let binary = self.distribution.binary.get(current_platform_key());
        let adapter_installed = is_adapter_installed(
            &self.id,
            load_installed_agent_ids().contains(&self.id),
            is_executable_available,
        );
        let version = (!self.version.is_empty()).then(|| self.version.clone());

        // A package runner is preferred, but only when it exists; otherwise fall back to the binary.
        if let Some(npx) = &self.distribution.npx
            && (has_npx || binary.is_none())
        {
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
                sha256: None,
                env: npx.env.clone(),
            });
        }

        if let Some(uvx) = &self.distribution.uvx
            && (has_uvx || binary.is_none())
        {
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
                sha256: None,
                env: uvx.env.clone(),
            });
        }

        if let Some(bin) = binary {
            let rel_cmd = normalize_cmd(&bin.cmd);
            let rel_cmd = rel_cmd.as_str();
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
                    sha256: bin.sha256.clone(),
                    env: bin.env.clone(),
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
                sha256: bin.sha256.clone(),
                env: bin.env.clone(),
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
    use std::path::Path;

    use super::*;

    fn binary_agent(extra: &str) -> String {
        let key = current_platform_key();
        format!(
            r#"{{"agents":[{{"id":"a","name":"A","version":"1.0","distribution":{{{extra}"binary":{{"{key}":{{"archive":"https://x/y?f=1","cmd":".\\bin\\a.exe","args":["acp"],"env":{{"VT_ACP_ENABLED":"1"}},"sha256":"ab12"}}}}}}}}]}}"#
        )
    }

    #[test]
    fn binary_entry_keeps_env_sha256_and_normalizes_cmd() {
        if current_platform_key() == "unknown" {
            return;
        }
        let index: RegistryIndex = serde_json::from_str(&binary_agent("")).unwrap();
        let agent = index.agents[0]
            .to_discovered_agent_with(false, false)
            .unwrap();
        assert_eq!(agent.env["VT_ACP_ENABLED"], "1");
        assert_eq!(agent.sha256.as_deref(), Some("ab12"));
        assert_eq!(agent.download_url.as_deref(), Some("https://x/y?f=1"));
        assert_eq!(agent.command, "bin/a.exe");
    }

    #[test]
    fn binary_plus_npx_uses_binary_only_without_npx() {
        if current_platform_key() == "unknown" {
            return;
        }
        let both = binary_agent(r#""npx":{"package":"pkg"},"#);
        let index: RegistryIndex = serde_json::from_str(&both).unwrap();
        let entry = &index.agents[0];
        assert_eq!(
            entry.to_discovered_agent_with(true, false).unwrap().command,
            "npx"
        );
        let fallback = entry.to_discovered_agent_with(false, false).unwrap();
        assert_eq!(fallback.command, "bin/a.exe");
        assert!(fallback.download_url.is_some());
    }

    #[test]
    fn npx_agent_carries_env_from_registry() {
        let raw = r#"{"agents":[{"id":"a","name":"A","distribution":{"npx":{"package":"p","env":{"K":"V"}}}}]}"#;
        let parsed = parse_registry_json(raw).unwrap();
        assert_eq!(parsed[0].env["K"], "V");
    }

    /// Foto do registry real (19/12/2026): todo agente binário deve ser instalável pelo
    /// instalador, que detecta o formato pelo conteúdo (não pela URL).
    #[test]
    fn registry_snapshot_binary_entries_are_installable() {
        const SNAPSHOT: &str = include_str!("../../tests/fixtures/registry-2026-12-19.json");
        let index: RegistryIndex = serde_json::from_str(SNAPSHOT).unwrap();
        let mut binaries = 0;
        for agent in &index.agents {
            for (platform, bin) in &agent.distribution.binary {
                binaries += 1;
                let who = format!("{} / {platform}", agent.id);
                let url = bin.archive.as_deref().unwrap_or_default();
                assert!(url.starts_with("https://"), "{who}: archive {url:?}");
                assert!(!normalize_cmd(&bin.cmd).is_empty(), "{who}: cmd vazio");
                assert!(
                    !Path::new(&normalize_cmd(&bin.cmd)).is_absolute()
                        && !normalize_cmd(&bin.cmd).contains(".."),
                    "{who}: cmd fora do diretório de instalação"
                );
                if let Some(hash) = &bin.sha256 {
                    assert!(
                        hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
                        "{who}: sha256 {hash:?}"
                    );
                }
            }
        }
        assert!(binaries > 100, "snapshot sem entradas binárias: {binaries}");
        assert!(parse_registry_json(SNAPSHOT).unwrap().len() > 1);
    }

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
