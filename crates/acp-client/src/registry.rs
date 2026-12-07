//! Discovery of external ACP-compatible agents from `PATH` and Zed's local config.

use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::constants::{
    ACP_CACHE_SUBDIR, ACP_INSTALL_MAX_BYTES, ACP_INSTALL_TIMEOUT, ACP_INSTALLED_MANIFEST,
    ACP_REGISTRY_FALLBACK_URL, ACP_REGISTRY_MAX_BYTES, ACP_REGISTRY_TIMEOUT, ACP_REGISTRY_URL,
};
use crate::error::AcpError;
use crate::protocol::{AgentProfile, InstallProgressDto};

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

struct BuiltinAgentSpec {
    id: &'static str,
    label: &'static str,
    command: &'static str,
    args: &'static [&'static str],
    npx_package: Option<&'static str>,
}

const BUILTIN_AGENTS: &[BuiltinAgentSpec] = &[
    BuiltinAgentSpec {
        id: "claude-agent",
        label: "Claude Agent",
        command: "claude-code-acp",
        args: &[],
        npx_package: Some("@zed-industries/claude-code-acp"),
    },
    BuiltinAgentSpec {
        id: "codex",
        label: "Codex",
        command: "codex-acp",
        args: &[],
        npx_package: Some("@zed-industries/codex-acp"),
    },
    BuiltinAgentSpec {
        id: "gemini",
        label: "Gemini CLI",
        command: "gemini",
        args: &["--experimental-acp"],
        npx_package: Some("@google/gemini-cli"),
    },
    BuiltinAgentSpec {
        id: "google-antigravity",
        label: "Google Antigravity",
        command: "agy",
        args: &["acp"],
        npx_package: None,
    },
    BuiltinAgentSpec {
        id: "amp",
        label: "Amp",
        command: "amp",
        args: &["--acp"],
        npx_package: None,
    },
    BuiltinAgentSpec {
        id: "cline",
        label: "Cline",
        command: "cline",
        args: &["--acp"],
        npx_package: None,
    },
    BuiltinAgentSpec {
        id: "opencode",
        label: "OpenCode",
        command: "opencode",
        args: &["acp"],
        npx_package: None,
    },
    BuiltinAgentSpec {
        id: "pi-acp",
        label: "pi ACP",
        command: "pi-acp",
        args: &[],
        npx_package: None,
    },
];

/// Discovers external ACP agents from Zed's `settings.json` (`agent_servers`) and `PATH`,
/// followed by uninstalled built-in catalog entries so the user sees installed agents first.
#[must_use]
pub fn discover_agents() -> Vec<DiscoveredAgent> {
    let mut results = Vec::new();
    let mut seen_commands = HashSet::new();

    for zed_agent in read_zed_agent_servers() {
        seen_commands.insert(zed_agent.command.to_ascii_lowercase());
        results.push(zed_agent);
    }

    let has_npx = is_executable_available("npx");
    let marked = load_installed_agent_ids();
    for spec in BUILTIN_AGENTS {
        if seen_commands.contains(&spec.command.to_ascii_lowercase()) {
            continue;
        }
        let installed = is_executable_available(spec.command);
        if installed {
            results.push(DiscoveredAgent {
                id: spec.id.to_owned(),
                label: spec.label.to_owned(),
                command: spec.command.to_owned(),
                args: spec.args.iter().map(|a| (*a).to_owned()).collect(),
                installed: true,
                source: "path".to_owned(),
                version: None,
                download_url: None,
            });
        } else if let Some(pkg) = spec.npx_package
            && has_npx
        {
            let mut args = vec!["-y".to_owned(), pkg.to_owned()];
            args.extend(spec.args.iter().map(|a| (*a).to_owned()));
            let already_downloaded = marked.contains(spec.id);
            results.push(DiscoveredAgent {
                id: spec.id.to_owned(),
                label: spec.label.to_owned(),
                command: "npx".to_owned(),
                args,
                installed: already_downloaded,
                source: "npx".to_owned(),
                version: None,
                download_url: None,
            });
        } else {
            results.push(DiscoveredAgent {
                id: spec.id.to_owned(),
                label: spec.label.to_owned(),
                command: spec.command.to_owned(),
                args: spec.args.iter().map(|a| (*a).to_owned()).collect(),
                installed: false,
                source: "catalog".to_owned(),
                version: None,
                download_url: None,
            });
        }
    }

    // Installed agents first, preserving order within each group.
    results.sort_by_key(|a| !a.installed);
    results
}

/// Checks whether `command` exists either as an explicit path or on `PATH`.
#[must_use]
pub fn is_executable_available(command: &str) -> bool {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return false;
    }
    let path = Path::new(trimmed);
    if path.components().count() > 1 {
        return path.is_file();
    }
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&path_var) {
        if dir.join(trimmed).is_file() {
            return true;
        }
        #[cfg(windows)]
        {
            for ext in ["exe", "cmd", "bat"] {
                if dir.join(format!("{trimmed}.{ext}")).is_file() {
                    return true;
                }
            }
        }
    }
    false
}

fn zed_settings_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("zed").join("settings.json"))
}

fn read_zed_agent_servers() -> Vec<DiscoveredAgent> {
    let Some(path) = zed_settings_path() else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    parse_zed_agent_servers(&raw)
}

/// Parses Zed's `agent_servers` object from a JSON/JSONC string.
#[must_use]
pub fn parse_zed_agent_servers(raw: &str) -> Vec<DiscoveredAgent> {
    let cleaned = strip_json_line_comments(raw);
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&cleaned) else {
        return Vec::new();
    };
    let Some(servers) = val.get("agent_servers").and_then(|v| v.as_object()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (name, cfg) in servers {
        let Some(command) = cfg.get("command").and_then(|v| v.as_str()) else {
            continue;
        };
        let args = cfg
            .get("args")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| item.as_str().map(ToOwned::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let installed = is_executable_available(command);
        out.push(DiscoveredAgent {
            id: format!("zed-{}", name.to_ascii_lowercase().replace(' ', "-")),
            label: name.clone(),
            command: command.to_owned(),
            args,
            installed,
            source: "zed".to_owned(),
            version: None,
            download_url: None,
        });
    }
    out
}

fn strip_json_line_comments(input: &str) -> String {
    input
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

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
        let marked = load_installed_agent_ids();
        let version = (!self.version.is_empty()).then(|| self.version.clone());

        if let Some(npx) = &self.distribution.npx {
            let mut args = vec!["-y".to_owned(), npx.package.clone()];
            args.extend(npx.args.iter().cloned());
            return Some(DiscoveredAgent {
                id: self.id.clone(),
                label: self.name.clone(),
                command: "npx".to_owned(),
                args,
                installed: has_npx && marked.contains(&self.id),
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
                installed: has_uvx && marked.contains(&self.id),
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

fn acp_cache_root() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .or_else(|| std::env::var_os("LOCALAPPDATA"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(base.join("db-modeling").join(ACP_CACHE_SUBDIR))
}

fn load_installed_agent_ids() -> HashSet<String> {
    let Some(path) = acp_cache_root().map(|r| r.join(ACP_INSTALLED_MANIFEST)) else {
        return HashSet::new();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return HashSet::new();
    };
    serde_json::from_str::<Vec<String>>(&raw)
        .map(|v| v.into_iter().collect())
        .unwrap_or_default()
}

/// Records `agent_id` in the local installed-agents manifest after a successful install/handshake.
pub fn mark_agent_installed(agent_id: &str) {
    let Some(root) = acp_cache_root() else {
        return;
    };
    let _ = std::fs::create_dir_all(&root);
    let mut ids = load_installed_agent_ids();
    ids.insert(agent_id.to_owned());
    let mut sorted: Vec<String> = ids.into_iter().collect();
    sorted.sort();
    let path = root.join(ACP_INSTALLED_MANIFEST);
    if let Ok(json) = serde_json::to_string_pretty(&sorted) {
        let _ = std::fs::write(path, json);
    }
}

/// Removes `agent_id` from the local installed-agents manifest (for example, if startup failed).
pub fn unmark_agent_installed(agent_id: &str) {
    let Some(root) = acp_cache_root() else {
        return;
    };
    let mut ids = load_installed_agent_ids();
    if ids.remove(agent_id) {
        let mut sorted: Vec<String> = ids.into_iter().collect();
        sorted.sort();
        let path = root.join(ACP_INSTALLED_MANIFEST);
        if let Ok(json) = serde_json::to_string_pretty(&sorted) {
            let _ = std::fs::write(path, json);
        }
    }
}

fn sanitize_segment(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "latest".to_owned()
    } else {
        cleaned
    }
}

fn cached_agent_binary(id: &str, version: &str, rel_cmd: &str) -> Option<PathBuf> {
    let dir = acp_cache_root()?
        .join(sanitize_segment(id))
        .join(sanitize_segment(version));
    let candidate = dir.join(rel_cmd);
    if candidate.is_file() {
        return Some(candidate);
    }
    None
}

/// Ensures `agent` is ready to run, downloading and extracting its archive from the
/// ACP Registry into the local cache directory when needed.
///
/// # Errors
///
/// Returns [`AcpError::Protocol`] if the agent is neither installed locally nor
/// downloadable from the registry, or if download/extraction fails.
pub fn ensure_agent_installed(agent: &DiscoveredAgent) -> Result<AgentProfile, AcpError> {
    ensure_agent_installed_with_progress(agent, |_| {})
}

/// Same as [`ensure_agent_installed`], reporting live download and extraction progress
/// via `on_progress`.
///
/// # Errors
///
/// Returns [`AcpError::Protocol`] if the agent cannot be installed or extracted.
pub fn ensure_agent_installed_with_progress<F>(
    agent: &DiscoveredAgent,
    mut on_progress: F,
) -> Result<AgentProfile, AcpError>
where
    F: FnMut(InstallProgressDto),
{
    let emit = |cb: &mut F, stage: &str, downloaded_bytes: u64, total_bytes: Option<u64>| {
        cb(InstallProgressDto {
            agent_id: agent.id.clone(),
            label: agent.label.clone(),
            stage: stage.to_owned(),
            downloaded_bytes,
            total_bytes,
        });
    };

    // npx / uvx agents are fetched on demand by the package runner; mark installed only after handshake succeeds.
    if matches!(agent.command.as_str(), "npx" | "uvx") && is_executable_available(&agent.command) {
        emit(
            &mut on_progress,
            &format!("Preparing via {}…", agent.command),
            0,
            None,
        );
        return Ok(agent.to_profile());
    }

    if is_executable_available(&agent.command) {
        emit(&mut on_progress, "Starting agent…", 1, Some(1));
        return Ok(agent.to_profile());
    }

    let version = agent.version.as_deref().unwrap_or("latest");
    if let Some(cached) = cached_agent_binary(&agent.id, version, &agent.command) {
        emit(&mut on_progress, "Starting cached agent…", 1, Some(1));
        return Ok(AgentProfile {
            label: agent.label.clone(),
            command: cached.display().to_string(),
            args: agent.args.clone(),
        });
    }

    let Some(url) = agent.download_url.as_deref() else {
        return Err(AcpError::Protocol(format!(
            "Executable `{}` was not found on PATH. Install it first or choose an agent with an npx/uvx/binary distribution.",
            agent.command
        )));
    };

    let cache_root = acp_cache_root()
        .ok_or_else(|| AcpError::Protocol("could not determine OS cache directory".to_owned()))?;
    let target_dir = cache_root
        .join(sanitize_segment(&agent.id))
        .join(sanitize_segment(version));
    std::fs::create_dir_all(&target_dir).map_err(|source| AcpError::Io {
        path: target_dir.clone(),
        source,
    })?;

    let is_zip = url.to_ascii_lowercase().ends_with(".zip");
    let archive_path = target_dir.join(if is_zip {
        "archive.zip"
    } else {
        "archive.tar.gz"
    });

    emit(&mut on_progress, "Connecting to registry…", 0, None);

    let http = ureq::Agent::config_builder()
        .timeout_global(Some(ACP_INSTALL_TIMEOUT))
        .build()
        .new_agent();
    let resp = http
        .get(url)
        .call()
        .map_err(|err| AcpError::Protocol(format!("failed to download `{url}`: {err}")))?;

    let total_bytes = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok());

    let mut reader = resp.into_body().into_reader();
    let mut file = std::fs::File::create(&archive_path).map_err(|source| AcpError::Io {
        path: archive_path.clone(),
        source,
    })?;

    let mut downloaded: u64 = 0;
    let mut buf = vec![0u8; 32 * 1024];
    emit(&mut on_progress, "Downloading…", 0, total_bytes);
    loop {
        let n = reader.read(&mut buf).map_err(|source| AcpError::Io {
            path: archive_path.clone(),
            source,
        })?;
        if n == 0 {
            break;
        }
        downloaded = downloaded.saturating_add(n as u64);
        if downloaded > ACP_INSTALL_MAX_BYTES {
            let _ = std::fs::remove_file(&archive_path);
            return Err(AcpError::Protocol(format!(
                "archive `{url}` exceeded maximum allowed size ({ACP_INSTALL_MAX_BYTES} bytes)"
            )));
        }
        file.write_all(&buf[..n]).map_err(|source| AcpError::Io {
            path: archive_path.clone(),
            source,
        })?;
        emit(&mut on_progress, "Downloading…", downloaded, total_bytes);
    }
    drop(file);

    emit(
        &mut on_progress,
        "Extracting archive…",
        downloaded,
        total_bytes.or(Some(downloaded)),
    );

    let status = if is_zip {
        #[cfg(windows)]
        {
            std::process::Command::new("tar")
                .args(["-xf"])
                .arg(&archive_path)
                .arg("-C")
                .arg(&target_dir)
                .status()
        }
        #[cfg(not(windows))]
        {
            std::process::Command::new("unzip")
                .args(["-qo"])
                .arg(&archive_path)
                .arg("-d")
                .arg(&target_dir)
                .status()
        }
    } else {
        std::process::Command::new("tar")
            .args(["-xzf"])
            .arg(&archive_path)
            .arg("-C")
            .arg(&target_dir)
            .status()
    }
    .map_err(|source| AcpError::Io {
        path: archive_path.clone(),
        source,
    })?;

    let _ = std::fs::remove_file(&archive_path);

    if !status.success() {
        return Err(AcpError::Protocol(format!(
            "failed to extract archive for `{}` (exit status {status})",
            agent.label
        )));
    }

    let binary_path = find_extracted_binary(&target_dir, &agent.command).ok_or_else(|| {
        AcpError::Protocol(format!(
            "extracted archive for `{}` did not contain `{}`",
            agent.label, agent.command
        ))
    })?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(&binary_path) {
            let mut perms = meta.permissions();
            perms.set_mode(perms.mode() | 0o111);
            let _ = std::fs::set_permissions(&binary_path, perms);
        }
    }

    emit(
        &mut on_progress,
        "Connecting…",
        downloaded,
        total_bytes.or(Some(downloaded)),
    );
    mark_agent_installed(&agent.id);

    Ok(AgentProfile {
        label: agent.label.clone(),
        command: binary_path.display().to_string(),
        args: agent.args.clone(),
    })
}

fn find_extracted_binary(root: &Path, rel_cmd: &str) -> Option<PathBuf> {
    let direct = root.join(rel_cmd);
    if direct.is_file() {
        return Some(direct);
    }
    let target_name = Path::new(rel_cmd).file_name()?;
    let entries = std::fs::read_dir(root).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() && p.file_name() == Some(target_name) {
            return Some(p);
        }
        if p.is_dir() {
            let nested = p.join(target_name);
            if nested.is_file() {
                return Some(nested);
            }
        }
    }
    None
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_zed_agent_servers_json() {
        let raw = r#"
        // Zed settings
        {
          "agent_servers": {
            "My Custom ACP": {
              "command": "my-agent",
              "args": ["--acp", "--fast"]
            }
          }
        }
        "#;
        let agents = parse_zed_agent_servers(raw);
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0].label, "My Custom ACP");
        assert_eq!(agents[0].command, "my-agent");
        assert_eq!(agents[0].args, vec!["--acp", "--fast"]);
        assert_eq!(agents[0].source, "zed");
    }

    #[test]
    fn discover_agents_returns_catalog_with_installed_first() {
        let agents = discover_agents();
        assert_ne!(agents.len(), 0);
        let mut seen_uninstalled = false;
        for agent in &agents {
            if agent.installed {
                assert!(
                    !seen_uninstalled,
                    "installed agents must sort before catalog"
                );
            } else {
                seen_uninstalled = true;
            }
        }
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
