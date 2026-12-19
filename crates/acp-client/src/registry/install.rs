//! Local ACP cache: installed-agents manifest and on-demand archive download/extraction.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};

use super::DiscoveredAgent;
use super::local::is_executable_available;
use crate::constants::{
    ACP_CACHE_SUBDIR, ACP_DOWNLOAD_CHUNK_BYTES, ACP_DOWNLOAD_FILE, ACP_FIND_BINARY_MAX_DEPTH,
    ACP_INSTALL_CONNECT_TIMEOUT, ACP_INSTALL_MAX_BYTES, ACP_INSTALL_READ_TIMEOUT,
    ACP_INSTALLED_MANIFEST, ACP_PARTIAL_SUFFIX, MAGIC_TAR_COMPRESSED, MAGIC_ZIP,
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
    find_extracted_binary(&dir, rel_cmd)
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

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

/// Baixa `url` para `archive_path` em blocos, reportando progresso e respeitando
/// `max_bytes`. Falha se o servidor ficar `read_timeout` sem enviar dados ou se o SHA-256 do
/// conteúdo diferir de `expected_sha256` (quando informado). `cancel` é conferido a cada bloco lido
/// ([`AcpError::Cancelled`]). Quem chama apaga o arquivo no erro.
/// Retorna `(bytes baixados, content-length)`.
fn download_archive(
    url: &str,
    archive_path: &Path,
    max_bytes: u64,
    read_timeout: Duration,
    expected_sha256: Option<&str>,
    cancel: &AtomicBool,
    report: &mut dyn FnMut(&str, u64, Option<u64>),
) -> Result<(u64, Option<u64>), AcpError> {
    report("Connecting to registry…", 0, None);

    let http = ureq::Agent::config_builder()
        .timeout_connect(Some(ACP_INSTALL_CONNECT_TIMEOUT))
        .timeout_per_read(Some(read_timeout))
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
    let io_err = |source| AcpError::Io {
        path: archive_path.to_path_buf(),
        source,
    };
    let mut file = std::fs::File::create(archive_path).map_err(io_err)?;

    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut buf = vec![0u8; ACP_DOWNLOAD_CHUNK_BYTES];
    report("Downloading…", 0, total_bytes);
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(AcpError::Cancelled);
        }
        let n = reader.read(&mut buf).map_err(io_err)?;
        if n == 0 {
            break;
        }
        downloaded = downloaded.saturating_add(n as u64);
        if downloaded > max_bytes {
            return Err(AcpError::Protocol(format!(
                "archive `{url}` exceeded maximum allowed size ({max_bytes} bytes)"
            )));
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(io_err)?;
        report("Downloading…", downloaded, total_bytes);
    }
    if let Some(expected) = expected_sha256 {
        let actual = hex(&hasher.finalize());
        if !actual.eq_ignore_ascii_case(expected.trim()) {
            return Err(AcpError::Protocol(format!(
                "sha256 mismatch for `{url}`: expected {expected}, got {actual}"
            )));
        }
    }
    Ok((downloaded, total_bytes))
}

/// Formato do arquivo baixado, decidido pelos primeiros bytes (a URL não diz: há
/// `?file=…`, `.exe` e `.tar.bz2` no registry).
#[derive(Debug, PartialEq, Eq)]
enum ArchiveFormat {
    Zip,
    /// `tar` com ou sem compressão (gzip, bzip2, xz): o `tar` do sistema detecta sozinho.
    Tar,
    /// Executável solto.
    Raw,
}

fn detect_format(head: &[u8]) -> ArchiveFormat {
    if head.starts_with(MAGIC_ZIP) {
        ArchiveFormat::Zip
    } else if MAGIC_TAR_COMPRESSED.iter().any(|m| head.starts_with(m)) {
        ArchiveFormat::Tar
    } else {
        ArchiveFormat::Raw
    }
}

/// Extrai `ACP_DOWNLOAD_FILE` dentro de `dir` com a ferramenta do sistema. Roda com `dir` como
/// diretório atual e nome relativo: o GNU tar lê `C:\...` como host remoto.
fn extract_archive(dir: &Path, format: &ArchiveFormat) -> Result<(), AcpError> {
    let mut cmd = if cfg!(windows) || *format == ArchiveFormat::Tar {
        let mut c = std::process::Command::new("tar");
        c.args(["-xf", ACP_DOWNLOAD_FILE]);
        c
    } else {
        let mut c = std::process::Command::new("unzip");
        c.args(["-qo", ACP_DOWNLOAD_FILE]);
        c
    };
    let status = cmd
        .current_dir(dir)
        .status()
        .map_err(|source| AcpError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
    if status.success() {
        Ok(())
    } else {
        Err(AcpError::Protocol(format!(
            "failed to extract archive (exit status {status})"
        )))
    }
}

/// Same as [`ensure_agent_installed`], reporting live download and extraction progress
/// via `on_progress`.
///
/// # Errors
///
/// Returns [`AcpError::Protocol`] if the agent cannot be installed or extracted.
pub fn ensure_agent_installed_with_progress<F>(
    agent: &DiscoveredAgent,
    on_progress: F,
) -> Result<AgentProfile, AcpError>
where
    F: FnMut(InstallProgressDto),
{
    ensure_agent_installed_cancellable(agent, &AtomicBool::new(false), on_progress)
}

/// Same as [`ensure_agent_installed_with_progress`], stopping when `cancel` becomes `true`: the
/// download ends at the next block read, the `.partial` directory is removed and the call
/// returns [`AcpError::Cancelled`].
///
/// # Errors
///
/// Returns [`AcpError::Cancelled`] when cancelled, or [`AcpError::Protocol`] if the agent cannot
/// be installed or extracted.
pub fn ensure_agent_installed_cancellable<F>(
    agent: &DiscoveredAgent,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<AgentProfile, AcpError>
where
    F: FnMut(InstallProgressDto),
{
    let mut emit = |stage: &str, downloaded_bytes: u64, total_bytes: Option<u64>| {
        on_progress(InstallProgressDto {
            agent_id: agent.id.clone(),
            label: agent.label.clone(),
            stage: stage.to_owned(),
            downloaded_bytes,
            total_bytes,
        });
    };

    // npx / uvx agents are fetched on demand by the package runner; mark installed only after handshake succeeds.
    if matches!(agent.command.as_str(), "npx" | "uvx") && is_executable_available(&agent.command) {
        emit(&format!("Preparing via {}…", agent.command), 0, None);
        return Ok(agent.to_profile());
    }

    if is_executable_available(&agent.command) {
        emit("Starting agent…", 1, Some(1));
        return Ok(agent.to_profile());
    }

    let version = agent.version.as_deref().unwrap_or("latest");
    if let Some(cached) = cached_agent_binary(&agent.id, version, &agent.command) {
        emit("Starting cached agent…", 1, Some(1));
        return Ok(AgentProfile {
            command: cached.display().to_string(),
            ..agent.to_profile()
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
    let binary_path = install_from_url(
        agent,
        url,
        &cache_root,
        ACP_INSTALL_MAX_BYTES,
        ACP_INSTALL_READ_TIMEOUT,
        cancel,
        &mut emit,
    )?;
    mark_agent_installed(&agent.id);

    Ok(AgentProfile {
        command: binary_path.display().to_string(),
        ..agent.to_profile()
    })
}

/// Instala em `<cache_root>/<id>/<versão>/` e devolve o caminho do executável. Tudo acontece em
/// `<versão>.partial/`, que só vira `<versão>/` no fim: uma falha nunca deixa um agente pela
/// metade que `cached_agent_binary` aceitaria. `max_bytes` e `read_timeout` vêm por parâmetro
/// para os testes não dependerem de 1 GiB nem de 60 s.
fn install_from_url(
    agent: &DiscoveredAgent,
    url: &str,
    cache_root: &Path,
    max_bytes: u64,
    read_timeout: Duration,
    cancel: &AtomicBool,
    report: &mut dyn FnMut(&str, u64, Option<u64>),
) -> Result<PathBuf, AcpError> {
    let version = sanitize_segment(agent.version.as_deref().unwrap_or("latest"));
    let agent_dir = cache_root.join(sanitize_segment(&agent.id));
    let final_dir = agent_dir.join(&version);
    let partial_dir = agent_dir.join(format!("{version}{ACP_PARTIAL_SUFFIX}"));

    let io_err = |path: &Path| {
        let path = path.to_path_buf();
        move |source| AcpError::Io { path, source }
    };
    // Sobra de uma instalação interrompida.
    let _ = std::fs::remove_dir_all(&partial_dir);
    std::fs::create_dir_all(&partial_dir).map_err(io_err(&partial_dir))?;

    let result = download_and_unpack(
        agent,
        url,
        &partial_dir,
        max_bytes,
        read_timeout,
        cancel,
        report,
    )
    .and_then(|binary| {
        let relative = binary
            .strip_prefix(&partial_dir)
            .unwrap_or(&binary)
            .to_owned();
        if final_dir.exists() {
            std::fs::remove_dir_all(&final_dir).map_err(io_err(&final_dir))?;
        }
        std::fs::rename(&partial_dir, &final_dir).map_err(io_err(&final_dir))?;
        Ok(final_dir.join(relative))
    });
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&partial_dir);
    }
    result
}

/// Baixa `url` para dentro de `dir`, extrai (ou move, se for executável solto) e devolve o
/// caminho do executável dentro de `dir`.
fn download_and_unpack(
    agent: &DiscoveredAgent,
    url: &str,
    dir: &Path,
    max_bytes: u64,
    read_timeout: Duration,
    cancel: &AtomicBool,
    report: &mut dyn FnMut(&str, u64, Option<u64>),
) -> Result<PathBuf, AcpError> {
    let archive_path = dir.join(ACP_DOWNLOAD_FILE);
    let (downloaded, total_bytes) = download_archive(
        url,
        &archive_path,
        max_bytes,
        read_timeout,
        agent.sha256.as_deref(),
        cancel,
        report,
    )?;

    report(
        "Extracting archive…",
        downloaded,
        total_bytes.or(Some(downloaded)),
    );

    let mut head = [0u8; 8];
    let head_len = std::fs::File::open(&archive_path)
        .and_then(|mut f| f.read(&mut head))
        .map_err(|source| AcpError::Io {
            path: archive_path.clone(),
            source,
        })?;
    let format = detect_format(&head[..head_len]);
    let binary_path = if format == ArchiveFormat::Raw {
        // O `cmd` vem da rede: só caminho relativo, sem `..`.
        if !Path::new(&agent.command)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
        {
            return Err(AcpError::Protocol(format!(
                "invalid executable path `{}` for `{}`",
                agent.command, agent.label
            )));
        }
        let dest = dir.join(&agent.command);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|source| AcpError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        std::fs::rename(&archive_path, &dest).map_err(|source| AcpError::Io {
            path: dest.clone(),
            source,
        })?;
        dest
    } else {
        extract_archive(dir, &format)
            .map_err(|err| AcpError::Protocol(format!("{} ({})", err, agent.label)))?;
        let _ = std::fs::remove_file(&archive_path);
        find_extracted_binary(dir, &agent.command).ok_or_else(|| {
            AcpError::Protocol(format!(
                "extracted archive for `{}` did not contain `{}`",
                agent.label, agent.command
            ))
        })?
    };

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(&binary_path) {
            let mut perms = meta.permissions();
            perms.set_mode(perms.mode() | 0o111);
            let _ = std::fs::set_permissions(&binary_path, perms);
        }
    }

    report("Connecting…", downloaded, total_bytes.or(Some(downloaded)));
    Ok(binary_path)
}

/// Procura o executável em `root`: primeiro o caminho exato do registry, depois o nome do
/// arquivo em até [`ACP_FIND_BINARY_MAX_DEPTH`] níveis de subpastas.
fn find_extracted_binary(root: &Path, rel_cmd: &str) -> Option<PathBuf> {
    let direct = root.join(rel_cmd);
    if direct.is_file() {
        return Some(direct);
    }
    find_by_name(
        root,
        Path::new(rel_cmd).file_name()?,
        ACP_FIND_BINARY_MAX_DEPTH,
    )
}

fn find_by_name(dir: &Path, name: &OsStr, depth: usize) -> Option<PathBuf> {
    let mut subdirs = Vec::new();
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_file() && path.file_name() == Some(name) {
            return Some(path);
        }
        if path.is_dir() {
            subdirs.push(path);
        }
    }
    if depth == 0 {
        return None;
    }
    subdirs
        .into_iter()
        .find_map(|sub| find_by_name(&sub, name, depth - 1))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};

    use tempfile::tempdir;

    use super::*;

    const BZ2_FIXTURE: &[u8] = include_bytes!("../../tests/fixtures/agent.tar.bz2");
    const RAW_EXE: &[u8] = b"MZ not an archive, just an executable";

    /// Serves `body` to a single HTTP request on a free local port and returns the base URL.
    fn serve(body: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut chunk = [0u8; 512];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => return,
                    Ok(n) => request.extend_from_slice(&chunk[..n]),
                }
            }
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        });
        format!("http://{addr}")
    }

    /// Promete `claimed_len` bytes, envia só `sent` e então para de responder (servidor travado).
    fn serve_stalling(sent: Vec<u8>, claimed_len: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {claimed_len}\r\n\r\n");
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&sent);
            std::thread::sleep(Duration::from_secs(10));
        });
        format!("http://{addr}")
    }

    fn sha256_hex(data: &[u8]) -> String {
        hex(&sha2::Sha256::digest(data))
    }

    fn agent(cmd: &str) -> DiscoveredAgent {
        DiscoveredAgent {
            id: "test-agent".to_owned(),
            label: "Test Agent".to_owned(),
            command: cmd.to_owned(),
            args: Vec::new(),
            installed: false,
            source: "registry".to_owned(),
            version: Some("1.0".to_owned()),
            download_url: None,
            sha256: None,
            env: BTreeMap::new(),
        }
    }

    fn install(agent: &DiscoveredAgent, url: &str, root: &Path) -> Result<PathBuf, AcpError> {
        install_from_url(
            agent,
            url,
            root,
            ACP_INSTALL_MAX_BYTES,
            ACP_INSTALL_READ_TIMEOUT,
            &AtomicBool::new(false),
            &mut |_, _, _| {},
        )
    }

    #[test]
    fn detects_format_from_content_not_from_url() {
        assert_eq!(detect_format(b"PK\x03\x04rest"), ArchiveFormat::Zip);
        assert_eq!(detect_format(&[0x1F, 0x8B, 8, 0]), ArchiveFormat::Tar);
        assert_eq!(detect_format(b"BZh91AY"), ArchiveFormat::Tar);
        assert_eq!(
            detect_format(&[0xFD, 0x37, 0x7A, 0x58, 0x5A, 0]),
            ArchiveFormat::Tar
        );
        assert_eq!(detect_format(RAW_EXE), ArchiveFormat::Raw);
        assert_eq!(detect_format(b""), ArchiveFormat::Raw);
    }

    #[test]
    fn installs_raw_executable_from_url_with_query_string() {
        let url = format!(
            "{}/download/?channel=muse&file=muse-x86-windows.exe",
            serve(RAW_EXE.to_vec())
        );
        let root = tempdir().unwrap();
        let bin = install(&agent("muse.exe"), &url, root.path()).unwrap();
        assert!(bin.starts_with(root.path()));
        assert_eq!(bin.file_name().unwrap(), "muse.exe");
        assert_eq!(std::fs::read(&bin).unwrap(), RAW_EXE);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_ne!(
                std::fs::metadata(&bin).unwrap().permissions().mode() & 0o111,
                0
            );
        }
    }

    #[test]
    fn installs_tar_bz2_and_finds_executable_in_subfolder() {
        let url = format!("{}/goose.bin?token=1", serve(BZ2_FIXTURE.to_vec()));
        let root = tempdir().unwrap();
        let bin = install(&agent("agent-cmd"), &url, root.path()).unwrap();
        assert_eq!(std::fs::read(&bin).unwrap(), b"agent");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_ne!(
                std::fs::metadata(&bin).unwrap().permissions().mode() & 0o111,
                0
            );
        }
    }

    /// Nada do agente pode ficar no cache (nem `<versão>`, nem `.partial`).
    fn assert_cache_empty(root: &Path) {
        let left: Vec<_> = std::fs::read_dir(root.join("test-agent"))
            .map(|d| d.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        assert!(left.is_empty(), "sobrou no cache: {left:?}");
    }

    #[test]
    fn download_over_the_size_limit_fails_and_leaves_nothing() {
        let url = serve(vec![7u8; 4096]);
        let root = tempdir().unwrap();
        let err = install_from_url(
            &agent("agent.exe"),
            &url,
            root.path(),
            1024,
            ACP_INSTALL_READ_TIMEOUT,
            &AtomicBool::new(false),
            &mut |_, _, _| {},
        )
        .unwrap_err();
        assert!(err.to_string().contains("maximum allowed size"), "{err}");
        assert_cache_empty(root.path());
    }

    #[test]
    fn server_that_stops_sending_fails_by_read_timeout() {
        let url = serve_stalling(vec![1u8; 100], 10_000);
        let root = tempdir().unwrap();
        let started = std::time::Instant::now();
        let err = install_from_url(
            &agent("agent.exe"),
            &url,
            root.path(),
            ACP_INSTALL_MAX_BYTES,
            Duration::from_millis(300),
            &AtomicBool::new(false),
            &mut |_, _, _| {},
        );
        assert!(err.is_err());
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_cache_empty(root.path());
    }

    #[test]
    fn cancel_during_the_download_stops_it_and_leaves_nothing() {
        let url = serve(vec![7u8; 4 * ACP_DOWNLOAD_CHUNK_BYTES]);
        let root = tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let err = install_from_url(
            &agent("agent.exe"),
            &url,
            root.path(),
            ACP_INSTALL_MAX_BYTES,
            ACP_INSTALL_READ_TIMEOUT,
            &cancel,
            // o usuário cancela assim que chega o primeiro bloco
            &mut |_, done, _| {
                if done > 0 {
                    cancel.store(true, Ordering::Relaxed);
                }
            },
        )
        .unwrap_err();
        assert!(matches!(err, AcpError::Cancelled), "{err}");
        assert_cache_empty(root.path());
    }

    #[test]
    fn wrong_sha256_fails_and_right_sha256_installs() {
        let root = tempdir().unwrap();
        let mut a = agent("agent.exe");
        a.sha256 = Some(sha256_hex(b"outro conteudo"));
        let err = install(&a, &serve(RAW_EXE.to_vec()), root.path()).unwrap_err();
        assert!(err.to_string().contains("sha256"), "{err}");
        assert_cache_empty(root.path());

        // Maiúsculas também valem: o registry não fixa a caixa.
        a.sha256 = Some(sha256_hex(RAW_EXE).to_ascii_uppercase());
        let bin = install(&a, &serve(RAW_EXE.to_vec()), root.path()).unwrap();
        assert_eq!(std::fs::read(bin).unwrap(), RAW_EXE);
    }

    #[test]
    fn failed_extraction_keeps_previous_install_and_drops_partial() {
        let root = tempdir().unwrap();
        let versions = root.path().join("test-agent");
        let old = versions.join("1.0");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("old.exe"), b"old").unwrap();
        // Sobra de uma instalação interrompida.
        std::fs::create_dir_all(versions.join("1.0.partial")).unwrap();
        std::fs::write(versions.join("1.0.partial").join("junk"), b"x").unwrap();

        // Começa como gzip mas não é um tar: a extração falha.
        let broken = [&[0x1F, 0x8B][..], &[0u8; 64]].concat();
        let err = install(&agent("agent.exe"), &serve(broken), root.path());
        assert!(err.is_err());
        assert_eq!(std::fs::read(old.join("old.exe")).unwrap(), b"old");
        assert!(!versions.join("1.0.partial").exists());
    }

    #[test]
    fn successful_install_replaces_previous_version_dir() {
        let root = tempdir().unwrap();
        let old = root.path().join("test-agent").join("1.0");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("stale.exe"), b"old").unwrap();

        let bin = install(&agent("agent.exe"), &serve(RAW_EXE.to_vec()), root.path()).unwrap();
        assert_eq!(bin, old.join("agent.exe"));
        assert!(!old.join("stale.exe").exists());
        assert!(!root.path().join("test-agent").join("1.0.partial").exists());
    }

    /// Manual (rede e centenas de MiB): instala os dois maiores agentes do registry da plataforma
    /// atual, conferindo o `sha256` do registry. `cargo test -p acp-client -- --ignored big_agents`
    #[test]
    #[ignore = "baixa ~700 MiB"]
    fn big_agents_install_from_the_real_registry() {
        const SNAPSHOT: &str = include_str!("../../tests/fixtures/registry-2026-12-19.json");
        let root = tempdir().unwrap();
        for id in ["antigravity-acp", "muse-code"] {
            let agent = crate::registry::parse_registry_json(SNAPSHOT)
                .unwrap()
                .into_iter()
                .find(|a| a.id == id)
                .unwrap_or_else(|| panic!("{id} sem binário nesta plataforma"));
            assert!(agent.sha256.is_some(), "{id}: registry sem sha256");
            let url = agent.download_url.clone().unwrap();
            let mut last_mib = 0;
            let bin = install_from_url(
                &agent,
                &url,
                root.path(),
                ACP_INSTALL_MAX_BYTES,
                ACP_INSTALL_READ_TIMEOUT,
                &AtomicBool::new(false),
                &mut |_, done, _| {
                    if done / (50 << 20) > last_mib {
                        last_mib = done / (50 << 20);
                        eprintln!("{id}: {} MiB", done >> 20);
                    }
                },
            )
            .unwrap();
            let size = std::fs::metadata(&bin).unwrap().len();
            eprintln!("{id}: instalado em {} ({} MiB)", bin.display(), size >> 20);
            assert!(size > 100 << 20);
        }
    }

    #[test]
    fn executable_search_stops_at_depth_limit() {
        let root = tempdir().unwrap();
        let mut dir = root.path().to_path_buf();
        for level in 1..=ACP_FIND_BINARY_MAX_DEPTH + 1 {
            dir = dir.join(format!("d{level}"));
            std::fs::create_dir_all(&dir).unwrap();
            let name = format!("tool{level}");
            std::fs::write(dir.join(&name), b"x").unwrap();
            let found = find_extracted_binary(root.path(), &name);
            assert_eq!(
                found.is_some(),
                level <= ACP_FIND_BINARY_MAX_DEPTH,
                "{level}"
            );
        }
    }
}
