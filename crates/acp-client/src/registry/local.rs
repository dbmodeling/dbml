//! Local discovery: built-in catalog, `PATH` lookup and Zed's `agent_servers` settings.

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use super::DiscoveredAgent;
use super::install::load_installed_agent_ids;
#[cfg(windows)]
use crate::constants::WINDOWS_EXECUTABLE_EXTENSIONS;
use crate::path_env::effective_path;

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

/// CLI that shows an `npx`/`uvx` adapter from the registry is already usable on this machine.
struct CompanionCli {
    agent_id: &'static str,
    command: &'static str,
    /// The adapter cannot start without this CLI.
    required: bool,
}

const COMPANION_CLIS: &[CompanionCli] = &[
    CompanionCli {
        agent_id: "claude-acp",
        command: "claude",
        required: false,
    },
    CompanionCli {
        agent_id: "codex-acp",
        command: "codex",
        required: false,
    },
    CompanionCli {
        agent_id: "gemini",
        command: "gemini",
        required: false,
    },
    CompanionCli {
        agent_id: "pi-acp",
        command: "pi",
        required: true,
    },
];

/// Whether a package-runner agent counts as installed: it already connected once (`marked`)
/// or its companion CLI is present. A required CLI must be present either way.
pub(super) fn is_adapter_installed(
    agent_id: &str,
    marked: bool,
    has_command: impl Fn(&str) -> bool,
) -> bool {
    COMPANION_CLIS
        .iter()
        .find(|c| c.agent_id == agent_id)
        .map_or(marked, |c| {
            has_command(c.command) || (marked && !c.required)
        })
}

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
                sha256: None,
                env: BTreeMap::new(),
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
                sha256: None,
                env: BTreeMap::new(),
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
                sha256: None,
                env: BTreeMap::new(),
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
    resolve_executable(command).is_some()
}

/// Finds the file that `command` would start: an explicit path or the first match on `PATH`.
/// On Windows `npx` resolves to `npx.cmd`, because `Command::new("npx")` only completes `.exe`.
#[must_use]
pub fn resolve_executable(command: &str) -> Option<PathBuf> {
    resolve_in(command, effective_path().as_deref())
}

fn resolve_in(command: &str, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = Path::new(trimmed);
    if path.components().count() > 1 {
        return path.is_file().then(|| path.to_path_buf());
    }
    std::env::split_paths(path_var?).find_map(|dir| {
        // Extensions first: npm leaves an extensionless `npx` shell script beside `npx.cmd`.
        #[cfg(windows)]
        for ext in WINDOWS_EXECUTABLE_EXTENSIONS {
            let candidate = dir.join(format!("{trimmed}.{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        let candidate = dir.join(trimmed);
        candidate.is_file().then_some(candidate)
    })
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
            sha256: None,
            env: BTreeMap::new(),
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
    fn adapter_installed_follows_companion_cli() {
        let only_pi = |cmd: &str| cmd == "pi";
        let none = |_: &str| false;
        assert!(is_adapter_installed("pi-acp", false, only_pi));
        assert!(!is_adapter_installed("pi-acp", true, none));
        assert!(is_adapter_installed("codex-acp", true, none));
        assert!(!is_adapter_installed("codex-acp", false, none));
        assert!(is_adapter_installed("other", true, none));
    }

    #[test]
    fn resolves_command_from_path_dir() {
        let dir = tempfile::tempdir().unwrap();
        let name = if cfg!(windows) { "foo.cmd" } else { "foo" };
        let file = dir.path().join(name);
        std::fs::write(&file, "").unwrap();
        let path_var = std::env::join_paths([dir.path()]).unwrap();

        assert_eq!(resolve_in("foo", Some(&path_var)), Some(file));
        assert_eq!(resolve_in("missing", Some(&path_var)), None);
        assert_eq!(resolve_in("foo", None), None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_prefers_cmd_over_extensionless_shim() {
        // npm installs `npx` (sh script, not runnable by CreateProcess) next to `npx.cmd`.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("npx"), "").unwrap();
        let cmd = dir.path().join("npx.cmd");
        std::fs::write(&cmd, "").unwrap();
        let path_var = std::env::join_paths([dir.path()]).unwrap();

        assert_eq!(resolve_in("npx", Some(&path_var)), Some(cmd));
    }

    #[cfg(windows)]
    #[test]
    fn windows_runs_resolved_cmd_with_literal_args() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("echoargs.cmd"),
            "@echo off\r\necho %1\r\necho %2\r\n",
        )
        .unwrap();
        let path_var = std::env::join_paths([dir.path()]).unwrap();
        let resolved = resolve_in("echoargs", Some(&path_var)).unwrap();

        let out = std::process::Command::new(resolved)
            .args(["a b", "x&y"])
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert_eq!(stdout.lines().collect::<Vec<_>>(), ["\"a b\"", "\"x&y\""]);
    }

    #[cfg(windows)]
    #[test]
    fn windows_resolves_and_starts_real_npx() {
        // Needs Node installed (npm ships `npx.cmd`); skipped otherwise.
        let Some(npx) = resolve_executable("npx") else {
            return;
        };
        assert_eq!(npx.extension().and_then(|e| e.to_str()), Some("cmd"));
        let out = std::process::Command::new(&npx)
            .arg("--version")
            .output()
            .unwrap();
        assert!(out.status.success(), "{npx:?}: {out:?}");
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
}
