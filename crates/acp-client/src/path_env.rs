//! Effective `PATH` for finding and launching agents.
//!
//! Apps opened from the desktop menu inherit a minimal `PATH` that misses directories added by
//! shell startup files (nvm, pyenv, Homebrew…). On Unix we ask the user's login shell for its
//! `PATH` and combine it with the one inherited by this process. On Windows the process `PATH`
//! is the one from when the app opened, so we read the registry again (a Node installed since
//! then is found without restarting the app).

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::sync::{Condvar, Mutex, RwLock};
use std::time::Duration;

/// `PATH` read from the user's shell, already merged with the process one.
static USER_PATH: RwLock<Option<OsString>> = RwLock::new(None);

/// How many [`refresh_user_path`] calls are running, so a session can wait for them.
static REFRESHES_RUNNING: Mutex<usize> = Mutex::new(0);
static REFRESH_FINISHED: Condvar = Condvar::new();

/// Marks a refresh as running while it lives.
struct RefreshGuard;

impl RefreshGuard {
    fn begin() -> Self {
        if let Ok(mut running) = REFRESHES_RUNNING.lock() {
            *running += 1;
        }
        Self
    }
}

impl Drop for RefreshGuard {
    fn drop(&mut self) {
        if let Ok(mut running) = REFRESHES_RUNNING.lock() {
            *running = running.saturating_sub(1);
        }
        REFRESH_FINISHED.notify_all();
    }
}

/// Waits (up to `timeout`) for the refreshes in progress to end; `true` when none is left. An
/// agent started while the shell `PATH` is still being read (app opened from the Dock on macOS)
/// would not find `npx`/`node`. Blocks, so never call it on a UI thread.
pub fn wait_for_refresh(timeout: Duration) -> bool {
    let Ok(running) = REFRESHES_RUNNING.lock() else {
        return true;
    };
    REFRESH_FINISHED
        .wait_timeout_while(running, timeout, |running| *running > 0)
        .is_ok_and(|(_, wait)| !wait.timed_out())
}

/// Re-reads the `PATH` the user would have in a new session: the login shell's on Unix, the
/// registry's on Windows. Blocks for up to
/// [`SHELL_PATH_TIMEOUT`](crate::constants::SHELL_PATH_TIMEOUT) on Unix, so never call it on a UI
/// thread.
///
/// Does nothing on Unix when the process was started from a terminal (the shell `PATH` was
/// already inherited). On failure, the previous value is kept.
pub fn refresh_user_path() {
    let _running = RefreshGuard::begin();
    #[cfg(unix)]
    if let Some(shell_path) = unix::read_shell_path() {
        let merged = merge_paths(&shell_path, std::env::var_os("PATH").as_deref());
        store_user_path(merged);
    }
    #[cfg(windows)]
    if let Some(registry_path) = windows::read_registry_path() {
        // The process entries keep their priority; only the missing ones are appended.
        let process = std::env::var_os("PATH").unwrap_or_default();
        store_user_path(merge_paths(&process, Some(&registry_path)));
    }
}

fn store_user_path(merged: Option<OsString>) {
    if let (Some(merged), Ok(mut guard)) = (merged, USER_PATH.write()) {
        *guard = Some(merged);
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

/// Joins both lists without duplicates; the entries of `first` win (the shell's, as in a terminal).
#[cfg_attr(not(any(unix, windows)), allow(dead_code))]
fn merge_paths(first: &OsStr, second: Option<&OsStr>) -> Option<OsString> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let rest = second.into_iter().flat_map(std::env::split_paths);
    for dir in std::env::split_paths(first).chain(rest) {
        if !dir.as_os_str().is_empty() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    std::env::join_paths(dirs).ok()
}

/// Pulls the `Path` value out of `reg query <key> /v Path`:
///
/// ```text
/// HKEY_CURRENT_USER\Environment
///     Path    REG_EXPAND_SZ    %USERPROFILE%\bin;C:\Program Files\nodejs
/// ```
///
/// A `REG_EXPAND_SZ` has its `%VAR%` references expanded through `lookup`; unknown ones stay as
/// they are. `None` when the output has no non-empty `Path` value (for example, the error text of
/// a missing key).
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_reg_query_path(output: &str, lookup: impl Fn(&str) -> Option<String>) -> Option<String> {
    output.lines().find_map(|line| {
        let (name, rest) = line.trim().split_once(char::is_whitespace)?;
        if !name.eq_ignore_ascii_case(crate::constants::WINDOWS_PATH_VALUE) {
            return None;
        }
        let (kind, value) = rest.trim_start().split_once(char::is_whitespace)?;
        let value = value.trim();
        let value = match kind {
            "REG_SZ" => value.to_owned(),
            "REG_EXPAND_SZ" => expand_env_vars(value, &lookup),
            _ => return None,
        };
        (!value.is_empty()).then_some(value)
    })
}

/// Replaces each `%NAME%` that `lookup` knows; the rest of the text is kept as is.
#[cfg_attr(not(windows), allow(dead_code))]
fn expand_env_vars(text: &str, lookup: &impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('%') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let known = after
            .find('%')
            .and_then(|close| lookup(&after[..close]).map(|value| (close, value)));
        if let Some((close, value)) = known {
            out.push_str(&value);
            rest = &after[close + 1..];
        } else {
            out.push('%');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

#[cfg(windows)]
mod windows {
    use std::ffi::OsString;
    use std::os::windows::process::CommandExt as _;
    use std::process::Command;

    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

    use super::parse_reg_query_path;
    use crate::constants::{
        WINDOWS_PATH_REGISTRY_KEYS, WINDOWS_PATH_SEPARATOR, WINDOWS_PATH_VALUE,
    };

    /// Machine `PATH` followed by the user one, as Windows builds it for a new session.
    ///
    /// shortcut: `reg` prints in the console code page, so a non-ASCII folder name comes out
    /// garbled (that entry is lost; the process `PATH` still has the right one). Read the
    /// registry with `RegGetValueW` if this ever matters.
    pub(super) fn read_registry_path() -> Option<OsString> {
        let parts: Vec<String> = WINDOWS_PATH_REGISTRY_KEYS
            .iter()
            .filter_map(|key| query_key(key))
            .collect();
        (!parts.is_empty()).then(|| parts.join(&WINDOWS_PATH_SEPARATOR.to_string()).into())
    }

    fn query_key(key: &str) -> Option<String> {
        let output = Command::new("reg")
            .args(["query", key, "/v", WINDOWS_PATH_VALUE])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()
            .filter(|output| output.status.success())?;
        parse_reg_query_path(&String::from_utf8_lossy(&output.stdout), |name| {
            std::env::var(name).ok()
        })
    }
}

#[cfg(unix)]
mod unix {
    use std::ffi::{OsStr, OsString};
    use std::io::{IsTerminal as _, Read as _};
    use std::os::unix::ffi::OsStringExt as _;
    use std::os::unix::process::CommandExt as _;
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;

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
        let mut command = Command::new(shell);
        command.args(["-l", "-i", "-c", &script]);
        read_marked_path(command, SHELL_PATH_TIMEOUT)
    }

    /// Runs `command` in its own process group and returns the `PATH` it prints between the
    /// markers. When `timeout` expires the whole group is killed: an rc file may start a daemon
    /// that inherits the pipe, and killing only the shell would leave the reader thread blocked.
    pub(super) fn read_marked_path(mut command: Command, timeout: Duration) -> Option<OsString> {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .ok()?;
        let group = libc::pid_t::try_from(child.id()).ok()?;
        let Some(mut stdout) = child.stdout.take() else {
            let _ = child.kill();
            return None;
        };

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
        let path = rx.recv_timeout(timeout).ok();
        // SAFETY: `killpg` só recebe números; o grupo é o do shell que criamos com `process_group(0)`.
        let _ = unsafe { libc::killpg(group, libc::SIGKILL) };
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

#[cfg(test)]
mod common_tests {
    use super::*;

    fn lookup(name: &str) -> Option<String> {
        (name == "USERPROFILE").then(|| r"C:\Users\ana".to_owned())
    }

    #[test]
    fn parses_reg_query_expand_sz_with_spaces_and_unknown_vars() {
        let out = "\r\nHKEY_CURRENT_USER\\Environment\r\n    Path    REG_EXPAND_SZ    \
                   %USERPROFILE%\\bin;C:\\Program Files\\nodejs;%NOPE%\\x\r\n\r\n";
        assert_eq!(
            parse_reg_query_path(out, lookup).as_deref(),
            Some(r"C:\Users\ana\bin;C:\Program Files\nodejs;%NOPE%\x")
        );
    }

    #[test]
    fn reg_sz_is_kept_literal_and_other_values_or_errors_are_ignored() {
        let literal = "HKEY_X\\Environment\r\n    PATH    REG_SZ    C:\\a;%USERPROFILE%\\b\r\n";
        assert_eq!(
            parse_reg_query_path(literal, lookup).as_deref(),
            Some(r"C:\a;%USERPROFILE%\b")
        );
        let other = "    TEMP    REG_EXPAND_SZ    %USERPROFILE%\\tmp\r\n";
        assert_eq!(parse_reg_query_path(other, lookup), None);
        let missing = "ERROR: The system was unable to find the specified registry key or value.";
        assert_eq!(parse_reg_query_path(missing, lookup), None);
        assert_eq!(
            parse_reg_query_path("    Path    REG_SZ    \r\n", lookup),
            None
        );
    }

    #[test]
    fn merge_keeps_the_first_list_order_without_duplicates() {
        let first = std::env::join_paths(["a", "b"]).unwrap();
        let second = std::env::join_paths(["b", "c"]).unwrap();
        let merged = merge_paths(&first, Some(&second)).unwrap();
        let dirs: Vec<_> = std::env::split_paths(&merged).collect();
        assert_eq!(
            dirs,
            [PathBuf::from("a"), PathBuf::from("b"), PathBuf::from("c")]
        );
    }

    #[test]
    fn waits_for_a_running_refresh_and_gives_up_after_the_timeout() {
        let running = RefreshGuard::begin();
        assert!(!wait_for_refresh(Duration::from_millis(50)));

        let releaser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(running);
        });
        assert!(wait_for_refresh(Duration::from_secs(5)));
        releaser.join().unwrap();
    }
}

// `cfg(test)` separado: o clippy só aplica `allow-unwrap-in-tests` quando o atributo é só `test`.
#[cfg(test)]
#[cfg(unix)]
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

    /// Whether `pid` still runs (a zombie waiting for its parent counts as dead).
    fn is_running(pid: &str) -> bool {
        let out = std::process::Command::new("ps")
            .args(["-o", "stat=", "-p", pid])
            .output()
            .expect("ps deve rodar no Unix");
        let state = String::from_utf8_lossy(&out.stdout);
        !state.trim().is_empty() && !state.trim().starts_with('Z')
    }

    #[test]
    fn shell_that_never_ends_is_killed_with_its_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("child.pid");
        // The background `sleep` inherits the pipe, so only killing the group frees it.
        let script = format!("sleep 60 & echo $! > '{}'; wait", pid_file.display());
        let mut command = std::process::Command::new("/bin/sh");
        command.args(["-c", &script]);

        let started = std::time::Instant::now();
        let path = unix::read_marked_path(command, Duration::from_millis(500));

        assert_eq!(path, None);
        assert!(started.elapsed() < Duration::from_secs(10));
        let pid = std::fs::read_to_string(&pid_file).unwrap();
        let gone = (0..50).any(|_| {
            std::thread::sleep(Duration::from_millis(100));
            !is_running(pid.trim())
        });
        assert!(gone, "the shell's child survived the timeout");
    }

    #[test]
    fn missing_shell_yields_none() {
        assert_eq!(unix::query_shell(OsStr::new("/nonexistent/shell")), None);
    }
}
