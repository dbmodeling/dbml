//! Local discovery: built-in catalog, `PATH` lookup and Zed's `agent_servers` settings.

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use super::install::load_installed_agent_ids;
use super::{AgentDiscovery, DiscoveredAgent};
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
    discover_agents_report().agents
}

/// Same as [`discover_agents`], plus the warnings the list should show (an unreadable Zed config).
#[must_use]
pub fn discover_agents_report() -> AgentDiscovery {
    let mut results = Vec::new();
    let mut seen_commands = HashSet::new();

    let (zed_agents, zed_warning) = read_zed_agent_servers();
    for zed_agent in zed_agents {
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
    AgentDiscovery {
        agents: results,
        warnings: zed_warning.into_iter().collect(),
    }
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

/// Agentes do `settings.json` do Zed e, se o arquivo existe mas não pôde ser lido, o aviso para a
/// lista. Arquivo ausente não é problema: quem não usa o Zed não tem o que avisar.
fn read_zed_agent_servers() -> (Vec<DiscoveredAgent>, Option<String>) {
    let Some(path) = zed_settings_path() else {
        return (Vec::new(), None);
    };
    let raw = match std::fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return (Vec::new(), None),
        Err(err) => return (Vec::new(), Some(zed_warning(&path, &err.to_string()))),
    };
    match parse_zed_agent_servers_checked(&raw) {
        Ok(agents) => (agents, None),
        Err(err) => (Vec::new(), Some(zed_warning(&path, &err))),
    }
}

/// Aviso mostrado na lista de agentes quando o arquivo de configuração do Zed não pode ser lido.
fn zed_warning(path: &Path, detail: &str) -> String {
    format!(
        "Não foi possível ler a configuração do Zed ({}): {detail}",
        path.display()
    )
}

/// Parses Zed's `agent_servers` object from a JSON/JSONC string; unreadable text yields no agents.
#[must_use]
pub fn parse_zed_agent_servers(raw: &str) -> Vec<DiscoveredAgent> {
    parse_zed_agent_servers_checked(raw).unwrap_or_default()
}

/// Like [`parse_zed_agent_servers`], but reports why the text could not be parsed.
fn parse_zed_agent_servers_checked(raw: &str) -> Result<Vec<DiscoveredAgent>, String> {
    let cleaned = strip_jsonc(raw);
    let val = serde_json::from_str::<serde_json::Value>(&cleaned).map_err(|err| err.to_string())?;
    let Some(servers) = val.get("agent_servers").and_then(|v| v.as_object()) else {
        return Ok(Vec::new());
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
        let env = cfg
            .get("env")
            .and_then(|v| v.as_object())
            .map(|vars| {
                vars.iter()
                    .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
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
            env,
        });
    }
    Ok(out)
}

/// Converte JSONC em JSON: tira `//…` e `/*…*/` e as vírgulas antes de `}`/`]`, sem mexer no que
/// está dentro de strings (`"https://…"`, `"/* x */"`, `",}"`).
fn strip_jsonc(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                out.push(ch);
                while let Some(inner) = chars.next() {
                    out.push(inner);
                    match inner {
                        '\\' => out.extend(chars.next()),
                        '"' => break,
                        _ => {}
                    }
                }
            }
            '/' if chars.peek() == Some(&'/') => {
                // Mantém a quebra de linha, que separa os tokens.
                while chars.next_if(|next| *next != '\n').is_some() {}
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut previous = ' ';
                for inner in chars.by_ref() {
                    if previous == '*' && inner == '/' {
                        break;
                    }
                    previous = inner;
                }
                out.push(' ');
            }
            '}' | ']' => {
                let kept = out.trim_end().len();
                if out[..kept].ends_with(',') {
                    out.truncate(kept - 1);
                }
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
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

    fn zed_agents(raw: &str) -> Vec<DiscoveredAgent> {
        parse_zed_agent_servers_checked(raw).unwrap()
    }

    #[test]
    fn zed_settings_accept_comment_after_a_value() {
        let raw = r#"{
          "agent_servers": {
            "Gemini": { "command": "gemini", // CLI do Google
              "args": ["--acp"] }
          }
        }"#;
        let agents = zed_agents(raw);
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0].command, "gemini");
        assert_eq!(agents[0].args, vec!["--acp"]);
    }

    #[test]
    fn zed_settings_accept_block_comments() {
        let raw = r#"{ /* topo */
          "agent_servers": {
            /* um
               agente */
            "A": { "command": /* inline */ "a" }
          }
        }"#;
        assert_eq!(zed_agents(raw)[0].command, "a");
    }

    #[test]
    fn zed_settings_keep_comment_markers_inside_strings() {
        let raw = r#"{
          "agent_servers": {
            "A": { "command": "a", "args": ["https://exemplo", "/* nao e comentario */", "q\"//x"] }
          }
        }"#;
        assert_eq!(
            zed_agents(raw)[0].args,
            vec!["https://exemplo", "/* nao e comentario */", "q\"//x"]
        );
    }

    #[test]
    fn zed_settings_accept_trailing_commas() {
        let raw = r#"{
          "agent_servers": {
            "A": { "command": "a", "args": ["x", "y",], },
          },
        }"#;
        let agents = zed_agents(raw);
        assert_eq!(agents[0].args, vec!["x", "y"]);
        // Vírgula dentro de string, antes de `}`/`]`, fica.
        let raw = r#"{ "agent_servers": { "A": { "command": "a", "args": [",}", ",]"] } } }"#;
        assert_eq!(zed_agents(raw)[0].args, vec![",}", ",]"]);
    }

    #[test]
    fn zed_agent_env_reaches_the_profile() {
        let raw = r#"{ "agent_servers": { "A": {
            "command": "a", "env": { "API_KEY": "x", "N": 1 } } } }"#;
        let agents = zed_agents(raw);
        assert_eq!(agents[0].env["API_KEY"], "x");
        assert_eq!(agents[0].to_profile().env["API_KEY"], "x");
        assert!(!agents[0].env.contains_key("N"));
    }

    #[test]
    fn broken_zed_settings_become_a_warning_that_names_the_file() {
        let err = parse_zed_agent_servers_checked("{ \"agent_servers\": ").unwrap_err();
        assert_ne!(err, "");
        let warning = zed_warning(Path::new("/home/u/.config/zed/settings.json"), &err);
        assert!(warning.contains("settings.json"), "{warning}");
        assert!(warning.contains(&err), "{warning}");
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
