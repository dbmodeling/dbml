//! Local ACP cache: installed-agents manifest and on-demand archive download/extraction.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use super::DiscoveredAgent;
use super::local::is_executable_available;
use crate::constants::{
    ACP_CACHE_SUBDIR, ACP_INSTALL_MAX_BYTES, ACP_INSTALL_TIMEOUT, ACP_INSTALLED_MANIFEST,
};
use crate::error::AcpError;
use crate::protocol::{AgentProfile, InstallProgressDto};

fn acp_cache_root() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .or_else(|| std::env::var_os("LOCALAPPDATA"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(base.join("db-modeling").join(ACP_CACHE_SUBDIR))
}

pub(super) fn load_installed_agent_ids() -> HashSet<String> {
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

pub(super) fn cached_agent_binary(id: &str, version: &str, rel_cmd: &str) -> Option<PathBuf> {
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

/// Baixa `url` para `archive_path` em blocos, reportando progresso e respeitando
/// [`ACP_INSTALL_MAX_BYTES`]. Retorna `(bytes baixados, content-length)`.
fn download_archive(
    url: &str,
    archive_path: &Path,
    report: &mut dyn FnMut(&str, u64, Option<u64>),
) -> Result<(u64, Option<u64>), AcpError> {
    report("Connecting to registry…", 0, None);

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
    let mut file = std::fs::File::create(archive_path).map_err(|source| AcpError::Io {
        path: archive_path.to_path_buf(),
        source,
    })?;

    let mut downloaded: u64 = 0;
    let mut buf = vec![0u8; 32 * 1024];
    report("Downloading…", 0, total_bytes);
    loop {
        let n = reader.read(&mut buf).map_err(|source| AcpError::Io {
            path: archive_path.to_path_buf(),
            source,
        })?;
        if n == 0 {
            break;
        }
        downloaded = downloaded.saturating_add(n as u64);
        if downloaded > ACP_INSTALL_MAX_BYTES {
            let _ = std::fs::remove_file(archive_path);
            return Err(AcpError::Protocol(format!(
                "archive `{url}` exceeded maximum allowed size ({ACP_INSTALL_MAX_BYTES} bytes)"
            )));
        }
        file.write_all(&buf[..n]).map_err(|source| AcpError::Io {
            path: archive_path.to_path_buf(),
            source,
        })?;
        report("Downloading…", downloaded, total_bytes);
    }
    drop(file);
    Ok((downloaded, total_bytes))
}

/// Extrai o arquivo baixado em `target_dir` com a ferramenta do sistema (`tar`/`unzip`).
fn extract_archive(
    archive_path: &Path,
    target_dir: &Path,
    is_zip: bool,
) -> Result<std::process::ExitStatus, AcpError> {
    if is_zip {
        #[cfg(windows)]
        {
            std::process::Command::new("tar")
                .args(["-xf"])
                .arg(archive_path)
                .arg("-C")
                .arg(target_dir)
                .status()
        }
        #[cfg(not(windows))]
        {
            std::process::Command::new("unzip")
                .args(["-qo"])
                .arg(archive_path)
                .arg("-d")
                .arg(target_dir)
                .status()
        }
    } else {
        std::process::Command::new("tar")
            .args(["-xzf"])
            .arg(archive_path)
            .arg("-C")
            .arg(target_dir)
            .status()
    }
    .map_err(|source| AcpError::Io {
        path: archive_path.to_path_buf(),
        source,
    })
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

    let (downloaded, total_bytes) =
        download_archive(url, &archive_path, &mut |stage, done, total| {
            emit(&mut on_progress, stage, done, total);
        })?;

    emit(
        &mut on_progress,
        "Extracting archive…",
        downloaded,
        total_bytes.or(Some(downloaded)),
    );

    let status = extract_archive(&archive_path, &target_dir, is_zip)?;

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
