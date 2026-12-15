//! Shared on-disk persistence for `connections.json` (Desktop and `dbml run`).
//!
//! All mutations go through [`commit`], which acquires an exclusive advisory lock on the sibling
//! `connections.json.lock` file using a bounded `try_lock` polling loop, reloads the latest state
//! from disk, applies a pure [`Op`], and writes the result via [`atomic_write::atomic_write_strict`]
//! (no in-place fallback, retry on transient `rename` failures, `0600` mode on Unix).
//!
//! Readers ([`load`]) acquire a shared lock on `connections.json.lock` (bounded by the same
//! timeout), read the entire file, close the handle immediately (required on Windows), and release
//! the lock. The OS keychain / [`crate::secret_store::SecretStore`] is **never** called while any
//! file lock is held.
//!
//! # Security & Integrity Guarantees
//!
//! - Symbolic links at `connections.json`, `connections.json.lock`, or `connections.json.bak` are
//!   always refused ([`StoreError::Symlink`]).
//! - On Unix, `connections.json`, `.lock`, and `.bak` are created with mode `0600`, and existing
//!   files not owned by the current effective UID or with permissions other than `0600` are
//!   rejected ([`StoreError::InsecurePermissions`]).
//! - Malformed JSON or documents with a future schema version refuse writes without modifying the
//!   existing file.
//! - Before migrating an older schema version (`version < SavedConnections::CURRENT_VERSION`), a
//!   `0600` backup is created at `connections.json.bak` inside the lock without overwriting an
//!   existing `.bak` file.
//!
//! # NFS Caveat
//!
//! Advisory file locks (`flock` / `fs4`) may not be enforced across hosts or may be unreliable on
//! network filesystems such as NFS (for example when `$HOME` is NFS-mounted without `lockd` /
//! `statd` or with `nolock`). On such mounts, concurrent writers from different machines are not
//! serialized by the `.lock` file.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use atomic_write::{StrictWriteOptions, atomic_write_strict_with};
use fs4::{FileExt as Fs4FileExt, TryLockError};

use super::{Applied, Op, SavedConnections, SavedError};

/// Environment variable overriding the shared configuration directory (used by tests and isolated
/// setups).
pub const CONFIG_DIR_ENV_VAR: &str = "DBML_CONFIG_DIR";
/// Application directory name under the OS configuration root.
pub const APP_CONFIG_DIR_NAME: &str = "db-modeling";
/// File name of the saved connections document inside the configuration directory.
pub const CONNECTIONS_FILE_NAME: &str = "connections.json";
/// Suffix appended to the connections file path to form the sibling lock file.
pub const LOCK_FILE_SUFFIX: &str = ".lock";
/// Suffix appended to the connections file path to form the pre-migration backup file.
pub const BACKUP_FILE_SUFFIX: &str = ".bak";

/// Default maximum time to wait for the `.lock` file before returning [`StoreError::LockTimeout`].
pub const DEFAULT_LOCK_TIMEOUT: Duration = Duration::from_secs(5);
/// Sleep interval between `try_lock` attempts while waiting for the `.lock` file.
pub const LOCK_POLL_INTERVAL: Duration = Duration::from_millis(15);
/// Delay before the single retry in [`load`] when a transient `Malformed` parse error occurs.
pub const LOAD_MALFORMED_RETRY_DELAY: Duration = Duration::from_millis(20);

/// Required Unix permission bits (`0600`, owner read/write only) for `connections.json`, `.lock`,
/// and `.bak`.
pub const PRIVATE_FILE_MODE: u32 = atomic_write::PRIVATE_UNIX_MODE;
/// Bitmask for Unix `rwxrwxrwx` permission bits.
#[cfg(unix)]
const UNIX_MODE_MASK: u32 = 0o777;
/// Prefix for the temporary probe file used to determine the process's effective UID on Unix
/// without `unsafe` or `libc`.
#[cfg(unix)]
const OWNER_PROBE_PREFIX: &str = ".dbml-store-uid-probe-";

const ENV_APPDATA: &str = "APPDATA";
const ENV_XDG_CONFIG_HOME: &str = "XDG_CONFIG_HOME";
const ENV_HOME: &str = "HOME";
const UNIX_DEFAULT_CONFIG_SUBDIR: &str = ".config";

/// Errors produced by [`load`] and [`commit`].
///
/// No variant ever carries a password.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StoreError {
    /// Parsing, serialization, schema version, or dialect validation error.
    #[error(transparent)]
    Saved(#[from] SavedError),
    /// Timed out waiting to acquire the shared or exclusive lock on `.lock`.
    #[error("timed out after {timeout:?} waiting for lock on {}", path.display())]
    LockTimeout {
        /// Lock file path.
        path: PathBuf,
        /// Timeout budget that elapsed.
        timeout: Duration,
    },
    /// Refused to follow a symbolic link on the data, lock, or backup file.
    #[error("refusing to follow symlink: {}", path.display())]
    Symlink {
        /// Path that was a symbolic link.
        path: PathBuf,
    },
    /// Unix file ownership or `0600` permission check failed.
    #[error("insecure file permissions or ownership on {}: {reason}", path.display())]
    InsecurePermissions {
        /// File path that failed validation.
        path: PathBuf,
        /// Description of the ownership or mode mismatch.
        reason: String,
    },
    /// Underlying filesystem I/O error.
    #[error("store I/O error: {0}")]
    Io(#[from] io::Error),
}

/// Resolves the shared configuration directory (`~/.config/db-modeling`, `%APPDATA%\db-modeling`,
/// `$XDG_CONFIG_HOME/db-modeling`, or `$DBML_CONFIG_DIR` when set and non-empty).
#[must_use]
pub fn config_dir() -> Option<PathBuf> {
    resolve_config_dir_with(|key| std::env::var_os(key))
}

fn resolve_config_dir_with<F>(get_env: F) -> Option<PathBuf>
where
    F: Fn(&str) -> Option<OsString>,
{
    if let Some(override_dir) = get_env(CONFIG_DIR_ENV_VAR).filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(override_dir));
    }
    let base = get_env(ENV_APPDATA)
        .filter(|v| !v.is_empty())
        .or_else(|| get_env(ENV_XDG_CONFIG_HOME).filter(|v| !v.is_empty()))
        .map(PathBuf::from)
        .or_else(|| {
            get_env(ENV_HOME)
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(UNIX_DEFAULT_CONFIG_SUBDIR))
        })?;
    Some(base.join(APP_CONFIG_DIR_NAME))
}

/// Resolves the default path to `connections.json` inside [`config_dir`].
#[must_use]
pub fn connections_file_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join(CONNECTIONS_FILE_NAME))
}

/// Returns the sibling lock file path (`<path>.lock`, e.g. `connections.json.lock`).
#[must_use]
pub fn lock_path_for(path: &Path) -> PathBuf {
    append_suffix(path, LOCK_FILE_SUFFIX)
}

/// Returns the sibling pre-migration backup path (`<path>.bak`, e.g. `connections.json.bak`).
#[must_use]
pub fn backup_path_for(path: &Path) -> PathBuf {
    append_suffix(path, BACKUP_FILE_SUFFIX)
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(OsStr::new(suffix));
    PathBuf::from(os)
}

#[derive(Clone, Copy)]
enum LockKind {
    Shared,
    Exclusive,
}

struct FileLockGuard {
    file: File,
}

impl Drop for FileLockGuard {
    fn drop(&mut self) {
        let _ = Fs4FileExt::unlock(&self.file);
    }
}

fn reject_symlink(path: &Path) -> Result<Option<fs::Metadata>, StoreError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(StoreError::Symlink {
                    path: path.to_path_buf(),
                });
            }
            Ok(Some(meta))
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(StoreError::Io(err)),
    }
}

#[cfg(unix)]
mod unix_checks {
    use std::fs::{self, Metadata, OpenOptions};
    use std::io;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
    use std::path::Path;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::{OWNER_PROBE_PREFIX, PRIVATE_FILE_MODE, StoreError, UNIX_MODE_MASK};

    static PROBE_SEQ: AtomicU64 = AtomicU64::new(0);
    static EFFECTIVE_UID: OnceLock<u32> = OnceLock::new();

    /// Returns the effective UID of the current process without `unsafe` or `libc`, cached for
    /// the lifetime of the process.
    pub(super) fn current_uid() -> io::Result<u32> {
        if let Some(&uid) = EFFECTIVE_UID.get() {
            return Ok(uid);
        }
        let dir = std::env::temp_dir();
        let pid = std::process::id();
        let (probe_path, file) = loop {
            let seq = PROBE_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate = dir.join(format!("{OWNER_PROBE_PREFIX}{pid}-{seq}"));
            let mut opts = OpenOptions::new();
            opts.write(true).create_new(true).mode(PRIVATE_FILE_MODE);
            match opts.open(&candidate) {
                Ok(file) => break (candidate, file),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
                Err(err) => return Err(err),
            }
        };
        let uid = file.metadata().map(|meta| meta.uid());
        drop(file);
        let _ = fs::remove_file(&probe_path);
        let uid = uid?;
        let _ = EFFECTIVE_UID.set(uid);
        Ok(uid)
    }

    pub(super) fn check_owner_and_mode(
        path: &Path,
        file_uid: u32,
        own_uid: u32,
        mode: u32,
    ) -> Result<(), StoreError> {
        if file_uid != own_uid {
            return Err(StoreError::InsecurePermissions {
                path: path.to_path_buf(),
                reason: format!("owned by uid {file_uid}, expected {own_uid}"),
            });
        }
        let masked = mode & UNIX_MODE_MASK;
        if masked != PRIVATE_FILE_MODE {
            return Err(StoreError::InsecurePermissions {
                path: path.to_path_buf(),
                reason: format!("mode is {masked:04o}, expected {PRIVATE_FILE_MODE:04o}"),
            });
        }
        Ok(())
    }

    pub(super) fn validate_metadata(path: &Path, meta: &Metadata) -> Result<(), StoreError> {
        let own_uid = current_uid()?;
        check_owner_and_mode(path, meta.uid(), own_uid, meta.permissions().mode())
    }
}

fn validate_regular_file(path: &Path, meta: &fs::Metadata) -> Result<(), StoreError> {
    if !meta.is_file() {
        return Err(StoreError::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a regular file", path.display()),
        )));
    }
    #[cfg(unix)]
    unix_checks::validate_metadata(path, meta)?;
    Ok(())
}

fn validate_existing_file(path: &Path) -> Result<bool, StoreError> {
    match reject_symlink(path)? {
        Some(meta) => {
            validate_regular_file(path, &meta)?;
            Ok(true)
        }
        None => Ok(false),
    }
}

fn open_lock_file(lock_path: &Path, create: bool) -> Result<Option<File>, StoreError> {
    if let Some(meta) = reject_symlink(lock_path)? {
        validate_regular_file(lock_path, &meta)?;
    } else if !create {
        return Ok(None);
    }

    let mut opts = OpenOptions::new();
    opts.read(true);
    if create {
        opts.write(true).create(true).truncate(false);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        if create {
            opts.mode(PRIVATE_FILE_MODE);
        }
    }

    let file = match opts.open(lock_path) {
        Ok(file) => file,
        Err(err) if !create && err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(StoreError::Io(err)),
    };

    // Re-check symlink and metadata after opening to guard against races.
    if let Some(meta) = reject_symlink(lock_path)? {
        validate_regular_file(lock_path, &meta)?;
    }
    let fd_meta = file.metadata()?;
    validate_regular_file(lock_path, &fd_meta)?;
    Ok(Some(file))
}

fn acquire_lock(
    lock_path: &Path,
    kind: LockKind,
    timeout: Duration,
    create: bool,
) -> Result<Option<FileLockGuard>, StoreError> {
    let Some(file) = open_lock_file(lock_path, create)? else {
        return Ok(None);
    };
    let deadline = Instant::now() + timeout;
    loop {
        let attempt = match kind {
            LockKind::Shared => Fs4FileExt::try_lock_shared(&file),
            LockKind::Exclusive => Fs4FileExt::try_lock(&file),
        };
        match attempt {
            Ok(()) => return Ok(Some(FileLockGuard { file })),
            Err(TryLockError::WouldBlock) => {
                let now = Instant::now();
                if now >= deadline {
                    return Err(StoreError::LockTimeout {
                        path: lock_path.to_path_buf(),
                        timeout,
                    });
                }
                let remaining = deadline.saturating_duration_since(now);
                thread::sleep(LOCK_POLL_INTERVAL.min(remaining));
            }
            Err(TryLockError::Error(err)) => return Err(StoreError::Io(err)),
        }
    }
}

/// Reads and validates `path`, closing the file handle immediately after reading all bytes.
///
/// Returns `Ok(None)` when `path` does not exist.
fn read_raw_and_parse(path: &Path) -> Result<Option<(SavedConnections, Vec<u8>)>, StoreError> {
    if !validate_existing_file(path)? {
        return Ok(None);
    }
    let bytes = {
        let mut file = match File::open(path) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(StoreError::Io(err)),
        };
        let meta = file.metadata()?;
        validate_regular_file(path, &meta)?;
        let mut buf = Vec::new();
        file.read_to_end(&mut buf)?;
        buf
    };
    let text = String::from_utf8(bytes.clone())
        .map_err(|err| StoreError::Saved(SavedError::Malformed(err.to_string())))?;
    let parsed = SavedConnections::parse(&text)?;
    Ok(Some((parsed, bytes)))
}

/// Loads `connections.json` from `path` using [`DEFAULT_LOCK_TIMEOUT`].
///
/// - A missing file returns an empty [`SavedConnections::default`].
/// - Acquires a shared lock on `<path>.lock` when the parent directory exists, reads the full file
///   and closes the handle immediately (so Windows writers are never blocked), then releases the
///   lock.
/// - If parsing fails with [`SavedError::Malformed`], retries once after
///   [`LOAD_MALFORMED_RETRY_DELAY`] in case of an advisory-lock gap (for example on NFS).
/// - Rejects symlinks and (on Unix) files not owned by the current UID or not in mode `0600`.
///
/// Note: on NFS mounts advisory locks may not serialize remote writers.
///
/// # Errors
///
/// Returns [`StoreError`] on symlink, permission/ownership mismatch, lock timeout, malformed JSON,
/// future schema version, or I/O failure.
pub fn load(path: &Path) -> Result<SavedConnections, StoreError> {
    load_with_timeout(path, DEFAULT_LOCK_TIMEOUT)
}

/// Like [`load`], with an explicit lock wait timeout.
///
/// # Errors
///
/// Same as [`load`].
pub fn load_with_timeout(path: &Path, timeout: Duration) -> Result<SavedConnections, StoreError> {
    // Reject symlink on data path right away.
    let data_exists = validate_existing_file(path)?;
    let lock_path = lock_path_for(path);
    let parent_exists = path
        .parent()
        .is_none_or(|p| p.as_os_str().is_empty() || p.exists());

    if !data_exists && !parent_exists {
        return Ok(SavedConnections::default());
    }

    // Try acquiring a shared lock on `.lock` (creating it if the directory is writable, or opening
    // read-only if the directory is read-only).
    let _lock = match acquire_lock(&lock_path, LockKind::Shared, timeout, true) {
        Ok(guard) => guard,
        Err(StoreError::Io(err)) if err.kind() == io::ErrorKind::PermissionDenied => {
            acquire_lock(&lock_path, LockKind::Shared, timeout, false)?
        }
        Err(err) => return Err(err),
    };

    match read_raw_and_parse(path) {
        Ok(Some((state, _))) => Ok(state),
        Ok(None) => Ok(SavedConnections::default()),
        Err(StoreError::Saved(SavedError::Malformed(_))) => {
            thread::sleep(LOAD_MALFORMED_RETRY_DELAY);
            match read_raw_and_parse(path)? {
                Some((state, _)) => Ok(state),
                None => Ok(SavedConnections::default()),
            }
        }
        Err(err) => Err(err),
    }
}

/// Creates `<path>.bak` with mode `0600` (Unix) inside the exclusive lock without ever overwriting
/// an existing backup or following a symlink.
fn create_migration_backup(path: &Path, original_bytes: &[u8]) -> Result<(), StoreError> {
    let bak_path = backup_path_for(path);
    if reject_symlink(&bak_path)?.is_some() {
        // Backup already exists and is not a symlink: never overwrite it.
        return Ok(());
    }
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(PRIVATE_FILE_MODE);
    }
    let mut file = match opts.open(&bak_path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => return Ok(()),
        Err(err) => return Err(StoreError::Io(err)),
    };
    file.write_all(original_bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(PRIVATE_FILE_MODE))?;
    }
    file.sync_all()?;
    Ok(())
}

/// Applies `op` transactionally to `path` using [`DEFAULT_LOCK_TIMEOUT`].
///
/// Sequence:
/// 1. Acquire an exclusive lock on `<path>.lock` (created `0600` on Unix, rejecting symlinks).
/// 2. Reload `path` from disk (missing file = empty state). Malformed JSON or future schema
///    versions fail immediately without modifying the file.
/// 3. Apply `op` via [`SavedConnections::apply`]. If the outcome is [`Applied::Noop`] or
///    [`Applied::Conflict`], the file is left untouched.
/// 4. If migrating from an older schema version, create `<path>.bak` (`0600`, inside the lock,
///    never overwriting an existing `.bak`) and bump `version` to
///    [`SavedConnections::CURRENT_VERSION`].
/// 5. Persist via [`atomic_write::atomic_write_strict_with`] (`0600` on Unix, retry `rename`, no
///    in-place fallback).
/// 6. Release the lock.
///
/// Callers must run this off async reactors (`spawn_blocking`) / UI threads (`background_executor`)
/// and must **never** invoke the OS keychain while holding the lock.
///
/// Note: on NFS mounts advisory locks may not serialize remote writers.
///
/// # Errors
///
/// Returns [`StoreError`] on symlink, permission/ownership mismatch, lock timeout, malformed JSON,
/// future schema version, unsupported dialect, or strict atomic write failure.
pub fn commit(path: &Path, op: &Op) -> Result<(SavedConnections, Applied), StoreError> {
    commit_with_timeout(path, op, DEFAULT_LOCK_TIMEOUT)
}

/// Like [`commit`], with an explicit lock wait timeout.
///
/// # Errors
///
/// Same as [`commit`].
pub fn commit_with_timeout(
    path: &Path,
    op: &Op,
    timeout: Duration,
) -> Result<(SavedConnections, Applied), StoreError> {
    let _ = validate_existing_file(path)?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let lock_path = lock_path_for(path);
    let _lock = acquire_lock(&lock_path, LockKind::Exclusive, timeout, true)?;

    let (current, raw_bytes) = match read_raw_and_parse(path)? {
        Some((state, bytes)) => (state, Some(bytes)),
        None => (SavedConnections::default(), None),
    };

    let (mut next, applied) = current.apply(op)?;
    if !matches!(applied, Applied::Applied { .. }) {
        return Ok((next, applied));
    }

    if current.version < SavedConnections::CURRENT_VERSION {
        if let Some(bytes) = raw_bytes.as_deref() {
            create_migration_backup(path, bytes)?;
        }
        next.version = SavedConnections::CURRENT_VERSION;
    }

    let json = next.to_json()?;
    atomic_write_strict_with(path, json.as_bytes(), &StrictWriteOptions::default())?;
    Ok((next, applied))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Barrier};

    use super::*;
    use crate::saved::{ConnectionGroup, ConnectionId, GroupId, SavedConnection};
    use crate::{ConnectionParams, Dialect};

    fn make_conn(id: &str, name: &str, host: &str) -> SavedConnection {
        let mut p = ConnectionParams::new(Dialect::Postgres);
        p.host = host.to_owned();
        p.port = Some(5432);
        p.database = "shop".to_owned();
        p.user = "app".to_owned();
        SavedConnection::from_params(&p, ConnectionId::new(id), name, None).unwrap()
    }

    #[test]
    fn resolve_config_dir_respects_override_and_os_fallbacks() {
        let with_override = resolve_config_dir_with(|key| match key {
            CONFIG_DIR_ENV_VAR => Some(OsString::from("/tmp/custom-dbml")),
            ENV_HOME => Some(OsString::from("/home/alice")),
            _ => None,
        });
        assert_eq!(with_override, Some(PathBuf::from("/tmp/custom-dbml")));

        let with_appdata = resolve_config_dir_with(|key| match key {
            ENV_APPDATA => Some(OsString::from("C:\\Users\\Alice\\AppData\\Roaming")),
            _ => None,
        });
        assert_eq!(
            with_appdata,
            Some(PathBuf::from("C:\\Users\\Alice\\AppData\\Roaming").join(APP_CONFIG_DIR_NAME))
        );

        let with_xdg = resolve_config_dir_with(|key| match key {
            ENV_XDG_CONFIG_HOME => Some(OsString::from("/home/alice/.xdg")),
            ENV_HOME => Some(OsString::from("/home/alice")),
            _ => None,
        });
        assert_eq!(
            with_xdg,
            Some(PathBuf::from("/home/alice/.xdg").join(APP_CONFIG_DIR_NAME))
        );

        let with_home = resolve_config_dir_with(|key| match key {
            ENV_HOME => Some(OsString::from("/home/alice")),
            _ => None,
        });
        assert_eq!(
            with_home,
            Some(
                PathBuf::from("/home/alice")
                    .join(UNIX_DEFAULT_CONFIG_SUBDIR)
                    .join(APP_CONFIG_DIR_NAME)
            )
        );
    }

    #[test]
    fn dbml_config_dir_env_is_honored_in_isolated_subprocess() {
        // If invoked as the child probe, verify `connections_file_path()` matches the override.
        if let Some(expected_dir) = std::env::var_os("DBML_STORE_SUBPROCESS_EXPECT") {
            let expected = PathBuf::from(expected_dir).join(CONNECTIONS_FILE_NAME);
            assert_eq!(connections_file_path(), Some(expected));
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let exe = std::env::current_exe().unwrap();
        let status = std::process::Command::new(exe)
            .arg("--exact")
            .arg("saved::store::tests::dbml_config_dir_env_is_honored_in_isolated_subprocess")
            .env(CONFIG_DIR_ENV_VAR, dir.path())
            .env("DBML_STORE_SUBPROCESS_EXPECT", dir.path())
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[test]
    fn missing_file_loads_as_empty_and_commit_creates_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONNECTIONS_FILE_NAME);

        let initial = load(&path).unwrap();
        assert_eq!(initial, SavedConnections::default());
        assert!(!path.exists());

        let (after, applied) = commit(
            &path,
            &Op::AddConnection {
                connection: make_conn("c1", "Prod", "db.local"),
            },
        )
        .unwrap();
        assert!(matches!(applied, Applied::Applied { .. }));
        assert_eq!(after.connections.len(), 1);
        assert_eq!(load(&path).unwrap(), after);
    }

    #[test]
    fn concurrent_commits_delete_a_and_add_b_without_resurrection_or_loss() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONNECTIONS_FILE_NAME);

        let (seeded, _) = commit(
            &path,
            &Op::AddConnection {
                connection: make_conn("conn_a", "A", "a.local"),
            },
        )
        .unwrap();
        let rev_a = seeded.connections[0].rev;

        let barrier = Arc::new(Barrier::new(2));
        let path_del = path.clone();
        let b_del = Arc::clone(&barrier);
        let t_del = thread::spawn(move || {
            b_del.wait();
            commit(
                &path_del,
                &Op::RemoveConnection {
                    id: ConnectionId::new("conn_a"),
                    expected_rev: rev_a,
                },
            )
            .unwrap();
        });

        let path_add = path.clone();
        let b_add = Arc::clone(&barrier);
        let t_add = thread::spawn(move || {
            b_add.wait();
            commit(
                &path_add,
                &Op::AddConnection {
                    connection: make_conn("conn_b", "B", "b.local"),
                },
            )
            .unwrap();
        });

        t_del.join().unwrap();
        t_add.join().unwrap();

        let final_state = load(&path).unwrap();
        let ids: Vec<&str> = final_state
            .connections
            .iter()
            .map(|c| c.id.as_str())
            .collect();
        assert_eq!(ids, vec!["conn_b"]);
    }

    #[test]
    fn concurrent_readers_never_observe_partial_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONNECTIONS_FILE_NAME);
        commit(
            &path,
            &Op::AddConnection {
                connection: make_conn("c0", "Initial", "0.local"),
            },
        )
        .unwrap();

        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut readers = Vec::new();
        for _ in 0..4 {
            let p = path.clone();
            let s = Arc::clone(&stop);
            readers.push(thread::spawn(move || {
                let mut reads = 0usize;
                while !s.load(std::sync::atomic::Ordering::Acquire) {
                    let state =
                        load(&p).expect("reader must never observe partial or invalid JSON");
                    assert_ne!(state.connections.len(), 0);
                    reads += 1;
                }
                reads
            }));
        }

        for i in 1..=25 {
            commit(
                &path,
                &Op::AddConnection {
                    connection: make_conn(&format!("c{i}"), &format!("Conn {i}"), "db.local"),
                },
            )
            .unwrap();
        }
        stop.store(true, std::sync::atomic::Ordering::Release);

        for r in readers {
            let _ = r.join().unwrap();
        }
        assert_eq!(load(&path).unwrap().connections.len(), 26);
    }

    #[test]
    fn corrupted_and_future_version_files_are_preserved_byte_for_byte() {
        let dir = tempfile::tempdir().unwrap();

        // 1. Corrupted JSON.
        let corrupt_path = dir.path().join("corrupt.json");
        let corrupt_bytes = b"{not valid json at all\n";
        atomic_write::atomic_write_strict(&corrupt_path, corrupt_bytes).unwrap();
        assert!(matches!(
            load(&corrupt_path),
            Err(StoreError::Saved(SavedError::Malformed(_)))
        ));
        let err = commit(
            &corrupt_path,
            &Op::AddConnection {
                connection: make_conn("c1", "X", "h"),
            },
        )
        .unwrap_err();
        assert!(matches!(err, StoreError::Saved(SavedError::Malformed(_))));
        assert_eq!(fs::read(&corrupt_path).unwrap(), corrupt_bytes);

        // 2. Future schema version.
        let future_path = dir.path().join("future.json");
        let future_bytes = b"{\"version\":999,\"groups\":[],\"connections\":[]}";
        atomic_write::atomic_write_strict(&future_path, future_bytes).unwrap();
        assert!(matches!(
            load(&future_path),
            Err(StoreError::Saved(SavedError::FutureVersion {
                found: 999,
                ..
            }))
        ));
        let err = commit(
            &future_path,
            &Op::AddConnection {
                connection: make_conn("c1", "X", "h"),
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            StoreError::Saved(SavedError::FutureVersion { found: 999, .. })
        ));
        assert_eq!(fs::read(&future_path).unwrap(), future_bytes);
    }

    #[test]
    fn lock_timeout_returns_typed_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONNECTIONS_FILE_NAME);
        let lock_path = lock_path_for(&path);
        let _held = acquire_lock(
            &lock_path,
            LockKind::Exclusive,
            Duration::from_secs(1),
            true,
        )
        .unwrap()
        .unwrap();

        let timeout = Duration::from_millis(60);
        let err = commit_with_timeout(
            &path,
            &Op::AddGroup {
                group: ConnectionGroup::new(GroupId::new("g1"), "Prod"),
                members: Vec::new(),
            },
            timeout,
        )
        .unwrap_err();
        assert!(matches!(err, StoreError::LockTimeout { .. }));

        let load_err = load_with_timeout(&path, timeout).unwrap_err();
        assert!(matches!(load_err, StoreError::LockTimeout { .. }));
    }

    #[test]
    fn migration_creates_backup_once_and_never_overwrites_existing_bak() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONNECTIONS_FILE_NAME);
        let bak_path = backup_path_for(&path);

        let v0_bytes = b"{\"version\":0,\"groups\":[],\"connections\":[]}";
        atomic_write::atomic_write_strict(&path, v0_bytes).unwrap();

        let (state, _) = commit(
            &path,
            &Op::AddConnection {
                connection: make_conn("c1", "Migrated", "db.local"),
            },
        )
        .unwrap();
        assert_eq!(state.version, SavedConnections::CURRENT_VERSION);
        assert_eq!(fs::read(&bak_path).unwrap(), v0_bytes);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let bak_mode = fs::metadata(&bak_path).unwrap().permissions().mode() & UNIX_MODE_MASK;
            assert_eq!(bak_mode, PRIVATE_FILE_MODE);
        }

        // Now force another migration from v0 while `.bak` already exists: `.bak` must NOT be overwritten!
        let v0_second = b"{\"version\":0,\"groups\":[],\"connections\":[],\"extra\":true}";
        atomic_write::atomic_write_strict(&path, v0_second).unwrap();
        commit(
            &path,
            &Op::AddConnection {
                connection: make_conn("c2", "Second", "db2.local"),
            },
        )
        .unwrap();
        assert_eq!(fs::read(&bak_path).unwrap(), v0_bytes);
    }

    #[cfg(unix)]
    #[test]
    fn unix_creates_0600_files_and_rejects_wrong_mode_owner_and_symlinks() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONNECTIONS_FILE_NAME);
        commit(
            &path,
            &Op::AddConnection {
                connection: make_conn("c1", "Private", "db.local"),
            },
        )
        .unwrap();

        let data_mode = fs::metadata(&path).unwrap().permissions().mode() & UNIX_MODE_MASK;
        let lock_mode = fs::metadata(lock_path_for(&path))
            .unwrap()
            .permissions()
            .mode()
            & UNIX_MODE_MASK;
        assert_eq!(data_mode, PRIVATE_FILE_MODE);
        assert_eq!(lock_mode, PRIVATE_FILE_MODE);

        // Loosening permissions to 0644 causes both load and commit to refuse the file.
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(
            load(&path),
            Err(StoreError::InsecurePermissions { .. })
        ));
        assert!(matches!(
            commit(
                &path,
                &Op::AddConnection {
                    connection: make_conn("c2", "ShouldFail", "db.local"),
                }
            ),
            Err(StoreError::InsecurePermissions { .. })
        ));

        // Different UID check unit test.
        assert!(unix_checks::check_owner_and_mode(&path, 1000, 1000, 0o600).is_ok());
        assert!(matches!(
            unix_checks::check_owner_and_mode(&path, 0, 1000, 0o600),
            Err(StoreError::InsecurePermissions { .. })
        ));

        // Symlink on connections.json is rejected on both load and commit.
        let real = dir.path().join("real.json");
        let link = dir.path().join("link.json");
        atomic_write::atomic_write_strict(
            &real,
            b"{\"version\":1,\"groups\":[],\"connections\":[]}",
        )
        .unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(matches!(load(&link), Err(StoreError::Symlink { .. })));
        assert!(matches!(
            commit(
                &link,
                &Op::AddConnection {
                    connection: make_conn("c3", "ViaLink", "db.local"),
                }
            ),
            Err(StoreError::Symlink { .. })
        ));

        // Symlink on .lock is also rejected.
        let data_with_link_lock = dir.path().join("with_link_lock.json");
        let fake_lock_target = dir.path().join("fake_lock_target");
        atomic_write::atomic_write_strict(&fake_lock_target, b"").unwrap();
        std::os::unix::fs::symlink(&fake_lock_target, lock_path_for(&data_with_link_lock)).unwrap();
        assert!(matches!(
            commit(
                &data_with_link_lock,
                &Op::AddConnection {
                    connection: make_conn("c4", "ViaLockLink", "db.local"),
                }
            ),
            Err(StoreError::Symlink { .. })
        ));
    }
}
