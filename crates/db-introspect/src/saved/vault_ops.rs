//! Safe ordering helpers between the OS secret store ([`SecretStore`]) and `connections.json`
//! ([`store`]).
//!
//! Enforces the concurrency invariants from Ticket 22 (C5):
//!
//! - **Save / Update with password:** write the bound secret via [`set_bound`] **first**, then
//!   [`store::commit`]. If `commit` returns `Err`, [`Applied::Noop`], or [`Applied::Conflict`],
//!   roll back by deleting the secret from the vault so no orphaned secret remains.
//! - **Delete connection:** [`store::commit`] **first**, then read the previous bound password
//!   (for in-memory undo trash) and delete the secret from the vault. If `commit` fails or returns
//!   `Noop`/`Conflict`, the vault is never touched.
//! - **Clear password on update (e.g. target changed without a new password):** [`store::commit`]
//!   with `password_saved = false` **first**, then delete the secret from the vault only if the
//!   commit applied.
//! - The secret store is **never** invoked while holding `connections.json.lock`.

use std::path::Path;

use zeroize::Zeroizing;

use crate::secret_store::{SecretStore, SecretStoreError, get_bound, set_bound};

use super::store::{self, StoreError};
use super::{Applied, ConnectionId, Op, SavedConnection, SavedConnections, target_bind_hash};

/// Error returned by [`vault_ops`](self) helpers. Never carries raw secret values.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum VaultOpError {
    /// Persistence failure on `connections.json`.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// Secret store failure before committing to `connections.json`.
    #[error(transparent)]
    Secret(#[from] SecretStoreError),
}

/// Result of a save or update operation coordinated across `connections.json` and [`SecretStore`].
#[derive(Debug)]
pub struct VaultMutationOutcome {
    /// Latest `connections.json` state after the operation.
    pub state: SavedConnections,
    /// Outcome of applying the [`Op`] to `connections.json`.
    pub applied: Applied,
    /// Non-fatal vault cleanup error that occurred *after* `connections.json` was already committed
    /// (for example, deleting a cleared secret when the keychain was locked).
    pub vault_error: Option<SecretStoreError>,
}

/// Result of deleting a connection coordinated across `connections.json` and [`SecretStore`].
#[derive(Debug)]
pub struct VaultDeleteOutcome {
    /// Latest `connections.json` state after the operation.
    pub state: SavedConnections,
    /// Outcome of applying [`Op::RemoveConnection`].
    pub applied: Applied,
    /// Removed connection metadata (present only when `applied` is [`Applied::Applied`]).
    pub removed: Option<SavedConnection>,
    /// Previous plaintext password recovered from the vault before deletion so the caller can keep
    /// it in RAM-only undo trash.
    pub previous_password: Option<Zeroizing<String>>,
    /// Non-fatal vault delete error that occurred *after* `connections.json` was already committed.
    pub vault_error: Option<SecretStoreError>,
}

/// Adds `connection` to `connections.json`, storing `password` in `secrets` bound to the
/// connection's target hash when `password` is `Some`.
///
/// Order: `set_bound` -> `store::commit`. If `commit` fails or returns `Noop`/`Conflict`, the
/// secret is rolled back via `secrets.delete`.
///
/// # Errors
///
/// Returns [`VaultOpError::Secret`] if writing to the vault fails (in which case `connections.json`
/// is untouched) or [`VaultOpError::Store`] if committing to `connections.json` fails (after
/// rolling back the vault entry).
pub fn save_connection_with_secret(
    path: &Path,
    secrets: &dyn SecretStore,
    mut connection: SavedConnection,
    password: Option<&str>,
) -> Result<VaultMutationOutcome, VaultOpError> {
    if let Some(pw) = password {
        connection.password_saved = true;
        let bind = target_bind_hash(&connection);
        let id = connection.id.clone();
        set_bound(secrets, id.as_str(), pw, &bind)?;

        let op = Op::AddConnection { connection };
        match store::commit(path, &op) {
            Ok((state, applied)) => {
                if !matches!(applied, Applied::Applied { .. }) {
                    let _ = secrets.delete(id.as_str());
                }
                Ok(VaultMutationOutcome {
                    state,
                    applied,
                    vault_error: None,
                })
            }
            Err(err) => {
                let _ = secrets.delete(id.as_str());
                Err(VaultOpError::Store(err))
            }
        }
    } else {
        connection.password_saved = false;
        let op = Op::AddConnection { connection };
        let (state, applied) = store::commit(path, &op)?;
        Ok(VaultMutationOutcome {
            state,
            applied,
            vault_error: None,
        })
    }
}

/// Updates an existing connection in `connections.json` at `expected_rev`, coordinating secret
/// writes or removals with `secrets`.
///
/// - When `new_password` is `Some(pw)`: sets `connection.password_saved = true`, calls
///   `set_bound` **first**, then `store::commit`. On `Err`, `Noop`, or `Conflict`, rolls back with
///   `secrets.delete`.
/// - When `new_password` is `None` and `clear_secret` is `true`: sets `connection.password_saved =
///   false`, calls `store::commit` **first**, and deletes the secret only when `commit` applied.
/// - Otherwise: commits `connection` without touching `secrets`.
///
/// # Errors
///
/// Returns [`VaultOpError::Secret`] if `set_bound` fails before commit, or [`VaultOpError::Store`]
/// if `store::commit` fails.
pub fn update_connection_with_secret(
    path: &Path,
    secrets: &dyn SecretStore,
    mut connection: SavedConnection,
    expected_rev: u64,
    new_password: Option<&str>,
    clear_secret: bool,
) -> Result<VaultMutationOutcome, VaultOpError> {
    let id = connection.id.clone();
    if let Some(pw) = new_password {
        connection.password_saved = true;
        let bind = target_bind_hash(&connection);
        set_bound(secrets, id.as_str(), pw, &bind)?;

        let op = Op::UpdateConnection {
            connection,
            expected_rev,
        };
        match store::commit(path, &op) {
            Ok((state, applied)) => {
                if !matches!(applied, Applied::Applied { .. }) {
                    let _ = secrets.delete(id.as_str());
                }
                Ok(VaultMutationOutcome {
                    state,
                    applied,
                    vault_error: None,
                })
            }
            Err(err) => {
                let _ = secrets.delete(id.as_str());
                Err(VaultOpError::Store(err))
            }
        }
    } else if clear_secret {
        connection.password_saved = false;
        let op = Op::UpdateConnection {
            connection,
            expected_rev,
        };
        let (state, applied) = store::commit(path, &op)?;
        let vault_error = if matches!(applied, Applied::Applied { .. }) {
            secrets.delete(id.as_str()).err()
        } else {
            None
        };
        Ok(VaultMutationOutcome {
            state,
            applied,
            vault_error,
        })
    } else {
        let op = Op::UpdateConnection {
            connection,
            expected_rev,
        };
        let (state, applied) = store::commit(path, &op)?;
        Ok(VaultMutationOutcome {
            state,
            applied,
            vault_error: None,
        })
    }
}

/// Removes connection `id` at `expected_rev` from `connections.json` **first**, then reads and
/// deletes its vault secret (when `password_saved` was `true`).
///
/// If `store::commit` fails or returns `Noop`/`Conflict`, `secrets` is never touched.
///
/// # Errors
///
/// Returns [`VaultOpError::Store`] if committing the removal to `connections.json` fails.
pub fn delete_connection_with_secret(
    path: &Path,
    secrets: &dyn SecretStore,
    id: &ConnectionId,
    expected_rev: u64,
) -> Result<VaultDeleteOutcome, VaultOpError> {
    let op = Op::RemoveConnection {
        id: id.clone(),
        expected_rev,
    };
    let (state, applied) = store::commit(path, &op)?;
    let removed = match &applied {
        Applied::Applied { inverse } => match inverse.as_ref() {
            Op::AddConnection { connection } => Some(connection.clone()),
            _ => None,
        },
        Applied::Noop | Applied::Conflict => None,
    };

    let (previous_password, vault_error) = match &removed {
        Some(conn) if conn.password_saved => {
            let bind = target_bind_hash(conn);
            let prev = get_bound(secrets, id.as_str(), &bind).ok().flatten();
            let del_err = secrets.delete(id.as_str()).err();
            (prev, del_err)
        }
        _ => (None, None),
    };

    Ok(VaultDeleteOutcome {
        state,
        applied,
        removed,
        previous_password,
        vault_error,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::*;
    use crate::saved::store::CONNECTIONS_FILE_NAME;
    use crate::secret_store::MemoryStore;
    use crate::{ConnectionParams, Dialect};

    /// Fault-injecting wrapper around [`MemoryStore`] that counts calls and can fail `set` or
    /// `delete` on demand.
    struct FaultStore {
        inner: MemoryStore,
        fail_set: AtomicBool,
        fail_delete: AtomicBool,
        set_calls: AtomicUsize,
        delete_calls: AtomicUsize,
        get_calls: AtomicUsize,
    }

    impl FaultStore {
        fn new() -> Self {
            Self {
                inner: MemoryStore::new(),
                fail_set: AtomicBool::new(false),
                fail_delete: AtomicBool::new(false),
                set_calls: AtomicUsize::new(0),
                delete_calls: AtomicUsize::new(0),
                get_calls: AtomicUsize::new(0),
            }
        }
    }

    impl SecretStore for FaultStore {
        fn available(&self) -> bool {
            self.inner.available()
        }

        fn get(&self, id: &str) -> Result<Option<Zeroizing<String>>, SecretStoreError> {
            self.get_calls.fetch_add(1, Ordering::AcqRel);
            self.inner.get(id)
        }

        fn set(&self, id: &str, secret: &str) -> Result<(), SecretStoreError> {
            self.set_calls.fetch_add(1, Ordering::AcqRel);
            if self.fail_set.load(Ordering::Acquire) {
                return Err(SecretStoreError::Backend("injected set failure".to_owned()));
            }
            self.inner.set(id, secret)
        }

        fn delete(&self, id: &str) -> Result<(), SecretStoreError> {
            self.delete_calls.fetch_add(1, Ordering::AcqRel);
            if self.fail_delete.load(Ordering::Acquire) {
                return Err(SecretStoreError::Backend(
                    "injected delete failure".to_owned(),
                ));
            }
            self.inner.delete(id)
        }
    }

    fn make_conn(id: &str, host: &str) -> SavedConnection {
        let mut p = ConnectionParams::new(Dialect::Postgres);
        p.host = host.to_owned();
        p.port = Some(5432);
        p.database = "app".to_owned();
        p.user = "alice".to_owned();
        SavedConnection::from_params(&p, ConnectionId::new(id), "Prod", None).unwrap()
    }

    #[test]
    fn save_with_password_rolls_back_vault_when_commit_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONNECTIONS_FILE_NAME);
        // Corrupt the file so store::commit returns Err(Malformed).
        atomic_write::atomic_write_strict(&path, b"{corrupt").unwrap();

        let vault = FaultStore::new();
        let conn = make_conn("c1", "db.local");
        let err = save_connection_with_secret(&path, &vault, conn, Some("s3cr3t")).unwrap_err();
        assert!(matches!(err, VaultOpError::Store(_)));
        // set_bound was attempted, then rolled back with delete -> zero orphaned secret.
        assert_eq!(vault.set_calls.load(Ordering::Acquire), 1);
        assert_eq!(vault.delete_calls.load(Ordering::Acquire), 1);
        assert_eq!(vault.inner.get("c1").unwrap(), None);
    }

    #[test]
    fn save_with_password_rolls_back_vault_when_commit_is_noop() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONNECTIONS_FILE_NAME);
        let vault = FaultStore::new();

        // First save succeeds without password.
        let c1 = make_conn("c1", "db.local");
        let first = save_connection_with_secret(&path, &vault, c1.clone(), None).unwrap();
        assert!(matches!(first.applied, Applied::Applied { .. }));

        // Duplicate id with password -> commit returns Noop -> secret must be rolled back.
        let second = save_connection_with_secret(&path, &vault, c1, Some("s3cr3t")).unwrap();
        assert_eq!(second.applied, Applied::Noop);
        assert_eq!(vault.inner.get("c1").unwrap(), None);
        assert!(!store::load(&path).unwrap().connections[0].password_saved);
    }

    #[test]
    fn save_with_password_never_writes_file_when_vault_set_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONNECTIONS_FILE_NAME);
        let vault = FaultStore::new();
        vault.fail_set.store(true, Ordering::Release);

        let err =
            save_connection_with_secret(&path, &vault, make_conn("c1", "db.local"), Some("pw"))
                .unwrap_err();
        assert!(matches!(err, VaultOpError::Secret(_)));
        assert!(!path.exists());
        assert_eq!(store::load(&path).unwrap().connections.len(), 0);
    }

    #[test]
    fn update_password_against_concurrent_delete_rolls_back_orphan_secret() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONNECTIONS_FILE_NAME);
        let vault = FaultStore::new();

        let created =
            save_connection_with_secret(&path, &vault, make_conn("c1", "db.local"), None).unwrap();
        let rev = created.state.connections[0].rev;

        // Another process deletes c1 before our update runs.
        store::commit(
            &path,
            &Op::RemoveConnection {
                id: ConnectionId::new("c1"),
                expected_rev: rev,
            },
        )
        .unwrap();

        // Now updating c1 with a new password hits Noop and must roll back the vault write.
        let updated = update_connection_with_secret(
            &path,
            &vault,
            make_conn("c1", "db.local"),
            rev,
            Some("new-pw"),
            false,
        )
        .unwrap();
        assert_eq!(updated.applied, Applied::Noop);
        assert_eq!(vault.inner.get("c1").unwrap(), None);
    }

    #[test]
    fn update_password_conflict_rolls_back_vault_secret() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONNECTIONS_FILE_NAME);
        let vault = FaultStore::new();

        let created =
            save_connection_with_secret(&path, &vault, make_conn("c1", "db.local"), None).unwrap();
        let stale_rev = created.state.connections[0].rev;

        // Another process bumps rev.
        store::commit(
            &path,
            &Op::Rename {
                id: ConnectionId::new("c1"),
                name: "Renamed".to_owned(),
                expected_rev: stale_rev,
            },
        )
        .unwrap();

        let out = update_connection_with_secret(
            &path,
            &vault,
            make_conn("c1", "db.local"),
            stale_rev,
            Some("pw"),
            false,
        )
        .unwrap();
        assert_eq!(out.applied, Applied::Conflict);
        assert_eq!(vault.inner.get("c1").unwrap(), None);
        assert!(!store::load(&path).unwrap().connections[0].password_saved);
    }

    #[test]
    fn delete_never_touches_vault_on_conflict_noop_or_store_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONNECTIONS_FILE_NAME);
        let vault = FaultStore::new();

        let created =
            save_connection_with_secret(&path, &vault, make_conn("c1", "db.local"), Some("s3cr3t"))
                .unwrap();
        let rev = created.state.connections[0].rev;
        let bind = target_bind_hash(&created.state.connections[0]);

        // 1. Stale rev -> Conflict -> vault untouched.
        let conflict =
            delete_connection_with_secret(&path, &vault, &ConnectionId::new("c1"), rev + 99)
                .unwrap();
        assert_eq!(conflict.applied, Applied::Conflict);
        assert!(conflict.removed.is_none());
        assert!(conflict.previous_password.is_none());
        assert_eq!(vault.delete_calls.load(Ordering::Acquire), 0);
        assert_eq!(
            get_bound(&vault.inner, "c1", &bind)
                .unwrap()
                .as_deref()
                .map(String::as_str),
            Some("s3cr3t")
        );

        // 2. Missing id -> Noop -> vault untouched.
        let noop =
            delete_connection_with_secret(&path, &vault, &ConnectionId::new("missing"), 1).unwrap();
        assert_eq!(noop.applied, Applied::Noop);
        assert_eq!(vault.delete_calls.load(Ordering::Acquire), 0);

        // 3. Successful delete -> commits first, returns previous password, deletes from vault.
        let deleted =
            delete_connection_with_secret(&path, &vault, &ConnectionId::new("c1"), rev).unwrap();
        assert!(matches!(deleted.applied, Applied::Applied { .. }));
        assert_eq!(
            deleted.previous_password.as_deref().map(String::as_str),
            Some("s3cr3t")
        );
        assert!(deleted.vault_error.is_none());
        assert_eq!(vault.inner.get("c1").unwrap(), None);
        assert_eq!(store::load(&path).unwrap().connections.len(), 0);
    }

    #[test]
    fn delete_commit_failure_preserves_vault_secret_and_password_saved_flag() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONNECTIONS_FILE_NAME);
        let vault = FaultStore::new();

        let created =
            save_connection_with_secret(&path, &vault, make_conn("c1", "db.local"), Some("keepme"))
                .unwrap();
        let bind = target_bind_hash(&created.state.connections[0]);

        // Corrupt connections.json so commit fails.
        atomic_write::atomic_write_strict(&path, b"not json").unwrap();
        let err = delete_connection_with_secret(&path, &vault, &ConnectionId::new("c1"), 1)
            .unwrap_err();
        assert!(matches!(err, VaultOpError::Store(_)));
        assert_eq!(vault.delete_calls.load(Ordering::Acquire), 0);
        assert_eq!(
            get_bound(&vault.inner, "c1", &bind)
                .unwrap()
                .as_deref()
                .map(String::as_str),
            Some("keepme")
        );
    }

    #[test]
    fn update_clear_secret_commits_first_and_only_deletes_vault_on_apply() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONNECTIONS_FILE_NAME);
        let vault = FaultStore::new();

        let created =
            save_connection_with_secret(&path, &vault, make_conn("c1", "db1.local"), Some("pw"))
                .unwrap();
        let rev = created.state.connections[0].rev;

        // Stale rev with clear_secret = true -> Conflict -> vault untouched.
        let conflict = update_connection_with_secret(
            &path,
            &vault,
            make_conn("c1", "db2.local"),
            rev + 10,
            None,
            true,
        )
        .unwrap();
        assert_eq!(conflict.applied, Applied::Conflict);
        assert_eq!(vault.delete_calls.load(Ordering::Acquire), 0);
        assert!(vault.inner.get("c1").unwrap().is_some());

        // Valid rev with clear_secret = true -> commits password_saved=false, then deletes secret.
        let applied = update_connection_with_secret(
            &path,
            &vault,
            make_conn("c1", "db2.local"),
            rev,
            None,
            true,
        )
        .unwrap();
        assert!(matches!(applied.applied, Applied::Applied { .. }));
        assert!(!applied.state.connections[0].password_saved);
        assert_eq!(vault.inner.get("c1").unwrap(), None);
    }
}
