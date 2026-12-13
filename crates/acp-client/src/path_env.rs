//! Effective `PATH` for finding and launching agents.
//!
//! Apps opened from the desktop menu inherit a minimal `PATH` that misses directories added by
//! shell startup files (nvm, pyenv, Homebrew…). On Unix we ask the user's login shell for its
//! `PATH` and combine it with the one inherited by this process.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::sync::RwLock;

/// `PATH` read from the user's shell, already merged with the process one.
static USER_PATH: RwLock<Option<OsString>> = RwLock::new(None);

/// Re-reads the user's shell `PATH`. Blocks for up to
/// [`SHELL_PATH_TIMEOUT`](crate::constants::SHELL_PATH_TIMEOUT), so never call it on a UI thread.
///
/// Does nothing on Windows or when the process was started from a terminal (the shell `PATH`
/// was already inherited). On failure, the previous value is kept.
pub fn refresh_user_path() {
    #[cfg(unix)]
    if let Some(shell_path) = unix::read_shell_path() {
        let merged = merge_paths(&shell_path, std::env::var_os("PATH").as_deref());
        if let (Some(merged), Ok(mut guard)) = (merged, USER_PATH.write()) {
            *guard = Some(merged);
        }
    }
}

/// `PATH` read from the user's shell, when [`refresh_user_path`] has resolved one.
pub(crate) fn user_path() -> Option<OsString> {
    USER_PATH.read().ok().and_then(|guard| guard.clone())
}

/// `PATH` used to look up executables: the shell one if known, otherwise the process one.
pub(crate) fn effective_path() -> Option<OsString> {
    user_path().or_else(|| std::env::var_os("PATH"))
}

/// Joins both lists without duplicates; the shell entries win, as they would in a terminal.
#[cfg_attr(not(unix), allow(dead_code))]
fn merge_paths(shell: &OsStr, process: Option<&OsStr>) -> Option<OsString> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let inherited = process.into_iter().flat_map(std::env::split_paths);
    for dir in std::env::split_paths(shell).chain(inherited) {
        if !dir.as_os_str().is_empty() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    std::env::join_paths(dirs).ok()
}

#[cfg(unix)]
mod unix {
    use std::ffi::{OsStr, OsString};
    use std::io::{IsTerminal as _, Read as _};
    use std::os::unix::ffi::OsStringExt as _;
    use std::os::unix::process::CommandExt as _;
    use std::process::{Command, Stdio};
    use std::sync::mpsc;

    use crate::constants::{SHELL_FALLBACK, SHELL_PATH_END, SHELL_PATH_START, SHELL_PATH_TIMEOUT};

    pub(super) fn read_shell_path() -> Option<OsString> {
        // An interactive shell would fight over the terminal that launched us.
        if std::io::stdin().is_terminal() || std::io::stderr().is_terminal() {
            return None;
        }
        let shell = std::env::var_os("SHELL")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| SHELL_FALLBACK.into());
        query_shell(&shell)
    }

    /// Runs `shell` as login + interactive (nvm is usually set up in `.zshrc`/`.bashrc`).
    pub(super) fn query_shell(shell: &OsStr) -> Option<OsString> {
        let script = format!(
            "printf '%s' '{SHELL_PATH_START}'; printenv PATH; printf '%s' '{SHELL_PATH_END}'"
        );
        let mut child = Command::new(shell)
            .args(["-l", "-i", "-c", &script])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .ok()?;
        let mut stdout = child.stdout.take()?;

        // Stop at the end marker instead of EOF: a daemon started by the user's rc file may
        // keep the pipe open forever.
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut out = Vec::new();
            let mut buf = [0_u8; 4096];
            while let Ok(n) = stdout.read(&mut buf) {
                if n == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..n]);
                if let Some(path) = extract_marked(&out) {
                    let _ = tx.send(path);
                    break;
                }
            }
        });
        let path = rx.recv_timeout(SHELL_PATH_TIMEOUT).ok();
        let _ = child.kill();
        let _ = child.wait();
        path.map(OsString::from_vec)
    }

    /// Text between the markers, ignoring anything the rc files print around it.
    pub(super) fn extract_marked(out: &[u8]) -> Option<Vec<u8>> {
        let find = |hay: &[u8], needle: &str| {
            hay.windows(needle.len())
                .position(|w| w == needle.as_bytes())
        };
        let start = find(out, SHELL_PATH_START)? + SHELL_PATH_START.len();
        let rest = &out[start..];
        let path = rest[..find(rest, SHELL_PATH_END)?].trim_ascii();
        (!path.is_empty()).then(|| path.to_vec())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::constants::{SHELL_PATH_END, SHELL_PATH_START};

    #[test]
    fn merge_puts_shell_first_without_duplicates() {
        let merged = merge_paths(
            OsStr::new("/nvm/bin:/usr/bin"),
            Some(OsStr::new("/usr/bin:/snap/bin")),
        );
        assert_eq!(merged, Some(OsString::from("/nvm/bin:/usr/bin:/snap/bin")));
    }

    #[test]
    fn extracts_path_between_rc_noise() {
        let out = format!("motd\n{SHELL_PATH_START}/nvm/bin:/usr/bin\n{SHELL_PATH_END}bye");
        assert_eq!(
            unix::extract_marked(out.as_bytes()),
            Some(b"/nvm/bin:/usr/bin".to_vec())
        );
        assert_eq!(unix::extract_marked(b"no markers"), None);
    }

    #[test]
    fn missing_shell_yields_none() {
        assert_eq!(unix::query_shell(OsStr::new("/nonexistent/shell")), None);
    }
}
