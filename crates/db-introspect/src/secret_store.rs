//! Secret storage abstraction and OS keychain adapter for saved database connections.
//!
//! Passwords are never persisted in `connections.json`. This module defines the synchronous
//! [`SecretStore`] port, an in-memory [`MemoryStore`] test double, and (when the `keychain`
//! feature is enabled) [`KeyringStore`] backed by the operating system's native credential store:
//!
//! - **Linux / FreeBSD / OpenBSD**: Freedesktop Secret Service via `sync-secret-service` (`libdbus`).
//! - **macOS**: Keychain Services via `apple-native`.
//! - **Windows**: Windows Credential Manager via `windows-native`.
//!
//! Without the `keychain` feature, `db-introspect` stays free of system keychain dependencies and
//! continues compiling for `wasm32-unknown-unknown`.

#[cfg(all(
    feature = "keychain",
    not(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "macos",
        target_os = "windows"
    ))
))]
compile_error!(
    "the `keychain` feature requires a supported OS backend (Linux/BSD Secret Service, macOS Keychain, or Windows Credential Manager)"
);

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;
#[cfg(feature = "keychain")]
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// Service identifier used for all entries stored in the OS keychain.
pub const KEYRING_SERVICE: &str = "dbmodeling";

/// Fixed sentinel account name used to probe whether the OS keychain is reachable.
pub const KEYRING_PROBE_ACCOUNT: &str = "__probe__";

/// Maximum credential blob size in bytes supported by Windows Credential Manager (UTF-16).
pub const WINDOWS_MAX_CREDENTIAL_BLOB_BYTES: usize = 2560;

/// Errors returned by [`SecretStore`] operations.
///
/// Variants never carry raw secret values so errors can be logged or displayed safely.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SecretStoreError {
    /// The backing credential store is unavailable, locked, or denied access.
    #[error("system keychain unavailable: {0}")]
    Unavailable(String),
    /// The connection identifier passed to the store was empty or whitespace-only.
    #[error("invalid secret identifier: {0}")]
    InvalidId(String),
    /// The secret exceeds the cross-platform Windows Credential Manager UTF-16 byte limit.
    #[error("secret exceeds maximum size of {max_bytes} UTF-16 bytes")]
    SecretTooLarge {
        /// Maximum allowed size in UTF-16 bytes.
        max_bytes: usize,
    },
    /// The stored secret was bound to a different connection target (for example, `host` or `tls`
    /// was modified in `connections.json` since the password was saved).
    #[error("connection target changed since the password was saved")]
    TargetChanged,
    /// Another backend failure occurred while reading, writing, or deleting a secret.
    #[error("keychain operation failed: {0}")]
    Backend(String),
}

/// Synchronous port for storing and retrieving connection passwords outside `connections.json`.
///
/// Implementations must be thread-safe (`Send + Sync`). Callers running inside an async runtime
/// (`tokio` in `dbml-cli`) or UI loop (GPUI) should dispatch calls off the reactor/main thread.
pub trait SecretStore: Send + Sync {
    /// Returns `true` when the backing credential store is reachable in the current session.
    fn available(&self) -> bool;

    /// Retrieves the secret associated with `id`, returning `Ok(None)` when absent.
    ///
    /// # Errors
    ///
    /// Returns [`SecretStoreError::InvalidId`] if `id` is empty,
    /// [`SecretStoreError::Unavailable`] if the store is locked or unreachable, or
    /// [`SecretStoreError::Backend`] on other storage failures.
    fn get(&self, id: &str) -> Result<Option<Zeroizing<String>>, SecretStoreError>;

    /// Stores or replaces `secret` under `id`.
    ///
    /// # Errors
    ///
    /// Returns [`SecretStoreError::InvalidId`] if `id` is empty,
    /// [`SecretStoreError::SecretTooLarge`] if `secret` exceeds [`WINDOWS_MAX_CREDENTIAL_BLOB_BYTES`],
    /// [`SecretStoreError::Unavailable`] if the store is locked or unreachable, or
    /// [`SecretStoreError::Backend`] on other storage failures.
    fn set(&self, id: &str, secret: &str) -> Result<(), SecretStoreError>;

    /// Deletes any secret stored under `id`. Succeeds with `Ok(())` when no entry exists.
    ///
    /// # Errors
    ///
    /// Returns [`SecretStoreError::InvalidId`] if `id` is empty,
    /// [`SecretStoreError::Unavailable`] if the store is locked or unreachable, or
    /// [`SecretStoreError::Backend`] on other storage failures.
    fn delete(&self, id: &str) -> Result<(), SecretStoreError>;
}

fn validate_id(id: &str) -> Result<(), SecretStoreError> {
    if id.trim().is_empty() {
        return Err(SecretStoreError::InvalidId(
            "connection id must not be empty".to_owned(),
        ));
    }
    Ok(())
}

/// Validates that `secret` fits within Windows Credential Manager's 2560-byte UTF-16 blob limit.
///
/// Enforced across all platforms so saved credentials remain compatible with Windows limits.
///
/// # Errors
///
/// Returns [`SecretStoreError::SecretTooLarge`] when the UTF-16 encoded byte length exceeds
/// [`WINDOWS_MAX_CREDENTIAL_BLOB_BYTES`].
pub fn validate_secret_size(secret: &str) -> Result<(), SecretStoreError> {
    let utf16_bytes = secret.encode_utf16().count().saturating_mul(2);
    if utf16_bytes > WINDOWS_MAX_CREDENTIAL_BLOB_BYTES {
        return Err(SecretStoreError::SecretTooLarge {
            max_bytes: WINDOWS_MAX_CREDENTIAL_BLOB_BYTES,
        });
    }
    Ok(())
}

/// JSON envelope stored in [`SecretStore`] binding a password to its target hash.
#[derive(Serialize)]
struct BoundSecretPayloadRef<'a> {
    pw: &'a str,
    bind: &'a str,
}

/// Deserialized form of [`BoundSecretPayloadRef`]; `pw` is wrapped in [`Zeroizing`] immediately.
#[derive(Deserialize)]
struct BoundSecretPayload {
    pw: String,
    bind: String,
}

/// Stores `secret` under `id` wrapped in a `{ "pw": ..., "bind": ... }` envelope bound to
/// `bind` (typically [`crate::saved::target_bind_hash`]).
///
/// The encoded envelope is validated against [`WINDOWS_MAX_CREDENTIAL_BLOB_BYTES`] by
/// [`SecretStore::set`].
///
/// # Errors
///
/// Returns [`SecretStoreError::InvalidId`], [`SecretStoreError::SecretTooLarge`],
/// [`SecretStoreError::Unavailable`], or [`SecretStoreError::Backend`]. Never leaks `secret` in
/// error messages.
pub fn set_bound<S: SecretStore + ?Sized>(
    store: &S,
    id: &str,
    secret: &str,
    bind: &str,
) -> Result<(), SecretStoreError> {
    let encoded = Zeroizing::new(
        serde_json::to_string(&BoundSecretPayloadRef { pw: secret, bind })
            .map_err(|_| SecretStoreError::Backend("failed to encode bound secret".to_owned()))?,
    );
    store.set(id, &encoded)
}

/// Retrieves the password stored under `id` via [`set_bound`] only when its recorded `bind` hash
/// matches `expected_bind`.
///
/// Returns `Ok(None)` when no entry exists under `id`. When the stored entry has a different
/// `bind` hash (or is not a valid bound envelope), returns `Err(SecretStoreError::TargetChanged)`
/// without ever returning or logging the password.
///
/// # Errors
///
/// Returns [`SecretStoreError::TargetChanged`] on binding mismatch, or any error from
/// [`SecretStore::get`].
pub fn get_bound<S: SecretStore + ?Sized>(
    store: &S,
    id: &str,
    expected_bind: &str,
) -> Result<Option<Zeroizing<String>>, SecretStoreError> {
    let Some(raw) = store.get(id)? else {
        return Ok(None);
    };
    let Ok(payload) = serde_json::from_str::<BoundSecretPayload>(&raw) else {
        return Err(SecretStoreError::TargetChanged);
    };
    let password = Zeroizing::new(payload.pw);
    if payload.bind != expected_bind {
        drop(password);
        return Err(SecretStoreError::TargetChanged);
    }
    Ok(Some(password))
}

/// Thread-safe in-memory [`SecretStore`] for unit and integration tests.
///
/// Secrets are kept in [`Zeroizing<String>`] and redacted in `Debug` output.
pub struct MemoryStore {
    entries: Mutex<HashMap<String, Zeroizing<String>>>,
    available: AtomicBool,
}

impl MemoryStore {
    /// Creates an available, empty [`MemoryStore`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            available: AtomicBool::new(true),
        }
    }

    /// Creates a [`MemoryStore`] whose [`SecretStore::available`] returns `false` and whose
    /// operations fail with [`SecretStoreError::Unavailable`].
    #[must_use]
    pub fn unavailable() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            available: AtomicBool::new(false),
        }
    }

    /// Updates whether this store simulates an available keychain.
    pub fn set_available(&self, available: bool) {
        self.available.store(available, Ordering::Release);
    }

    fn ensure_available(&self) -> Result<(), SecretStoreError> {
        if !self.available.load(Ordering::Acquire) {
            return Err(SecretStoreError::Unavailable(
                "memory store configured as unavailable".to_owned(),
            ));
        }
        Ok(())
    }

    fn lock_entries(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, HashMap<String, Zeroizing<String>>>, SecretStoreError>
    {
        self.entries
            .lock()
            .map_err(|_| SecretStoreError::Backend("memory store mutex poisoned".to_owned()))
    }
}

impl Default for MemoryStore {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for MemoryStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.entries.lock().map(|guard| guard.len()).ok();
        f.debug_struct("MemoryStore")
            .field("available", &self.available.load(Ordering::Acquire))
            .field("entry_count", &count)
            .finish()
    }
}

impl SecretStore for MemoryStore {
    fn available(&self) -> bool {
        self.available.load(Ordering::Acquire)
    }

    fn get(&self, id: &str) -> Result<Option<Zeroizing<String>>, SecretStoreError> {
        validate_id(id)?;
        self.ensure_available()?;
        let entries = self.lock_entries()?;
        Ok(entries.get(id).cloned())
    }

    fn set(&self, id: &str, secret: &str) -> Result<(), SecretStoreError> {
        validate_id(id)?;
        validate_secret_size(secret)?;
        self.ensure_available()?;
        let mut entries = self.lock_entries()?;
        entries.insert(id.to_owned(), Zeroizing::new(secret.to_owned()));
        Ok(())
    }

    fn delete(&self, id: &str) -> Result<(), SecretStoreError> {
        validate_id(id)?;
        self.ensure_available()?;
        let mut entries = self.lock_entries()?;
        entries.remove(id);
        Ok(())
    }
}

/// [`SecretStore`] backed by the operating system's native credential store via `keyring`.
///
/// Entries are keyed by `service =` [`KEYRING_SERVICE`] (`"dbmodeling"`) and `account = id`.
/// Availability is probed once per instance against [`KEYRING_PROBE_ACCOUNT`] and cached for the
/// session.
#[cfg(feature = "keychain")]
#[derive(Debug)]
pub struct KeyringStore {
    service: &'static str,
    probe_account: &'static str,
    available_cache: OnceLock<bool>,
}

#[cfg(feature = "keychain")]
impl KeyringStore {
    /// Creates a [`KeyringStore`] using [`KEYRING_SERVICE`] and [`KEYRING_PROBE_ACCOUNT`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            service: KEYRING_SERVICE,
            probe_account: KEYRING_PROBE_ACCOUNT,
            available_cache: OnceLock::new(),
        }
    }

    fn probe_availability(service: &str, probe_account: &str) -> bool {
        if matches!(
            keyring::default::default_credential_builder().persistence(),
            keyring::credential::CredentialPersistence::EntryOnly
        ) {
            return false;
        }
        let Ok(entry) = keyring::Entry::new(service, probe_account) else {
            return false;
        };
        matches!(entry.get_password(), Ok(_) | Err(keyring::Error::NoEntry))
    }
}

#[cfg(feature = "keychain")]
impl Default for KeyringStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "keychain")]
impl SecretStore for KeyringStore {
    fn available(&self) -> bool {
        *self
            .available_cache
            .get_or_init(|| Self::probe_availability(self.service, self.probe_account))
    }

    fn get(&self, id: &str) -> Result<Option<Zeroizing<String>>, SecretStoreError> {
        validate_id(id)?;
        let entry = keyring::Entry::new(self.service, id).map_err(map_keyring_error)?;
        match entry.get_password() {
            Ok(password) => Ok(Some(Zeroizing::new(password))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(map_keyring_error(err)),
        }
    }

    fn set(&self, id: &str, secret: &str) -> Result<(), SecretStoreError> {
        validate_id(id)?;
        validate_secret_size(secret)?;
        let entry = keyring::Entry::new(self.service, id).map_err(map_keyring_error)?;
        entry.set_password(secret).map_err(map_keyring_error)
    }

    fn delete(&self, id: &str) -> Result<(), SecretStoreError> {
        validate_id(id)?;
        let entry = keyring::Entry::new(self.service, id).map_err(map_keyring_error)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(map_keyring_error(err)),
        }
    }
}

#[cfg(feature = "keychain")]
fn map_keyring_error(err: keyring::Error) -> SecretStoreError {
    match err {
        keyring::Error::NoStorageAccess(inner) | keyring::Error::PlatformFailure(inner) => {
            SecretStoreError::Unavailable(inner.to_string())
        }
        keyring::Error::TooLong(attr, limit) => {
            SecretStoreError::Backend(format!("attribute '{attr}' exceeds platform limit {limit}"))
        }
        keyring::Error::Invalid(attr, reason) => {
            SecretStoreError::Backend(format!("invalid attribute '{attr}': {reason}"))
        }
        keyring::Error::BadEncoding(_) => {
            SecretStoreError::Backend("stored credential is not valid UTF-8".to_owned())
        }
        keyring::Error::Ambiguous(items) => SecretStoreError::Backend(format!(
            "ambiguous credential entry ({} matches)",
            items.len()
        )),
        keyring::Error::NoEntry => SecretStoreError::Backend("entry not found".to_owned()),
        other => SecretStoreError::Backend(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_round_trip_overwrite_and_delete() {
        let store = MemoryStore::new();
        assert!(store.available());
        assert_eq!(store.get("conn-1").unwrap(), None);

        store.set("conn-1", "s3cr3t!").unwrap();
        assert_eq!(
            store.get("conn-1").unwrap().as_deref().map(String::as_str),
            Some("s3cr3t!")
        );

        store.set("conn-1", "updated-pw").unwrap();
        assert_eq!(
            store.get("conn-1").unwrap().as_deref().map(String::as_str),
            Some("updated-pw")
        );

        store.delete("conn-1").unwrap();
        assert_eq!(store.get("conn-1").unwrap(), None);

        // Deleting a missing entry must succeed idempotently.
        store.delete("conn-1").unwrap();
    }

    #[test]
    fn memory_store_unavailable_rejects_all_operations() {
        let store = MemoryStore::unavailable();
        assert!(!store.available());
        assert!(matches!(
            store.get("conn-1"),
            Err(SecretStoreError::Unavailable(_))
        ));
        assert!(matches!(
            store.set("conn-1", "pw"),
            Err(SecretStoreError::Unavailable(_))
        ));
        assert!(matches!(
            store.delete("conn-1"),
            Err(SecretStoreError::Unavailable(_))
        ));

        store.set_available(true);
        assert!(store.available());
        store.set("conn-1", "pw").unwrap();

        store.set_available(false);
        assert!(!store.available());
        assert!(matches!(
            store.get("conn-1"),
            Err(SecretStoreError::Unavailable(_))
        ));
    }

    #[test]
    fn empty_or_whitespace_id_is_rejected() {
        let store = MemoryStore::new();
        for bad_id in ["", "   ", "\t\n"] {
            assert!(matches!(
                store.get(bad_id),
                Err(SecretStoreError::InvalidId(_))
            ));
            assert!(matches!(
                store.set(bad_id, "pw"),
                Err(SecretStoreError::InvalidId(_))
            ));
            assert!(matches!(
                store.delete(bad_id),
                Err(SecretStoreError::InvalidId(_))
            ));
        }
    }

    #[test]
    fn debug_and_errors_never_leak_secrets() {
        let secret = "SuperSensitivePassword_98765";
        let store = MemoryStore::new();
        store.set("conn-1", secret).unwrap();

        let debug_repr = format!("{store:?}");
        assert!(!debug_repr.contains(secret), "{debug_repr}");

        let oversized = format!("{secret}{}", "x".repeat(WINDOWS_MAX_CREDENTIAL_BLOB_BYTES));
        let err = store.set("conn-1", &oversized).unwrap_err();
        let err_display = err.to_string();
        let err_debug = format!("{err:?}");
        assert!(!err_display.contains(secret), "{err_display}");
        assert!(!err_debug.contains(secret), "{err_debug}");
    }

    #[test]
    fn validates_windows_utf16_blob_size_limit() {
        let max_ascii = "a".repeat(WINDOWS_MAX_CREDENTIAL_BLOB_BYTES / 2);
        assert_eq!(validate_secret_size(&max_ascii), Ok(()));

        let too_long_ascii = "a".repeat(WINDOWS_MAX_CREDENTIAL_BLOB_BYTES / 2 + 1);
        assert_eq!(
            validate_secret_size(&too_long_ascii),
            Err(SecretStoreError::SecretTooLarge {
                max_bytes: WINDOWS_MAX_CREDENTIAL_BLOB_BYTES,
            })
        );

        // Non-BMP characters take 2 UTF-16 code units (4 UTF-16 bytes) each.
        let max_surrogate_pairs = "\u{1F512}".repeat(WINDOWS_MAX_CREDENTIAL_BLOB_BYTES / 4);
        assert_eq!(validate_secret_size(&max_surrogate_pairs), Ok(()));

        let too_many_surrogate_pairs =
            "\u{1F512}".repeat(WINDOWS_MAX_CREDENTIAL_BLOB_BYTES / 4 + 1);
        assert_eq!(
            validate_secret_size(&too_many_surrogate_pairs),
            Err(SecretStoreError::SecretTooLarge {
                max_bytes: WINDOWS_MAX_CREDENTIAL_BLOB_BYTES,
            })
        );

        let store = MemoryStore::new();
        assert!(matches!(
            store.set("conn-1", &too_long_ascii),
            Err(SecretStoreError::SecretTooLarge {
                max_bytes: WINDOWS_MAX_CREDENTIAL_BLOB_BYTES,
            })
        ));
    }

    #[cfg(feature = "keychain")]
    #[test]
    fn keyring_store_enforces_size_limit_before_backend() {
        let store = KeyringStore::new();
        let too_long = "a".repeat(WINDOWS_MAX_CREDENTIAL_BLOB_BYTES / 2 + 1);
        assert_eq!(
            store.set("conn-size-test", &too_long),
            Err(SecretStoreError::SecretTooLarge {
                max_bytes: WINDOWS_MAX_CREDENTIAL_BLOB_BYTES,
            })
        );
    }

    #[cfg(feature = "keychain")]
    #[test]
    fn active_keyring_backend_is_not_mock() {
        let persistence = keyring::default::default_credential_builder().persistence();
        assert!(
            !matches!(
                persistence,
                keyring::credential::CredentialPersistence::EntryOnly
            ),
            "keyring fell back to the in-memory mock backend"
        );
        let entry = keyring::Entry::new(KEYRING_SERVICE, "backend-check").unwrap();
        assert!(
            entry
                .get_credential()
                .downcast_ref::<keyring::mock::MockCredential>()
                .is_none(),
            "keyring Entry resolved to MockCredential instead of a native OS store"
        );
    }

    #[cfg(feature = "keychain")]
    #[test]
    #[ignore = "requires an unlocked OS keychain (Secret Service, macOS Keychain, or Windows Credential Manager)"]
    fn keyring_store_persists_across_instances() {
        let test_id = "dbmodeling-test-keyring-roundtrip";
        let secret = "p@ssw0rd-integration-test";

        let writer = KeyringStore::new();
        assert!(
            writer.available(),
            "OS keychain is unavailable in this environment"
        );
        writer.set(test_id, secret).unwrap();

        let reader = KeyringStore::new();
        let loaded = reader.get(test_id).unwrap();
        assert_eq!(loaded.as_deref().map(String::as_str), Some(secret));

        reader.delete(test_id).unwrap();
        assert_eq!(KeyringStore::new().get(test_id).unwrap(), None);
    }

    #[test]
    fn bound_secret_roundtrip_and_tampered_target_rejected_without_leaking_password() {
        let store = MemoryStore::new();
        let secret = "TopSecretBindPw_42!";
        let bind_good = "a".repeat(64);
        let bind_tampered = "b".repeat(64);

        assert_eq!(get_bound(&store, "conn-1", &bind_good).unwrap(), None);

        set_bound(&store, "conn-1", secret, &bind_good).unwrap();
        let fetched = get_bound(&store, "conn-1", &bind_good).unwrap();
        assert_eq!(fetched.as_deref().map(String::as_str), Some(secret));

        let err = get_bound(&store, "conn-1", &bind_tampered).unwrap_err();
        assert_eq!(err, SecretStoreError::TargetChanged);
        assert!(!err.to_string().contains(secret));
        assert!(!format!("{err:?}").contains(secret));
    }

    #[test]
    fn bound_secret_rejects_unstructured_or_legacy_entry_without_leaking_secret() {
        let store = MemoryStore::new();
        let legacy_secret = "LegacyRawPassword_999";
        store.set("conn-legacy", legacy_secret).unwrap();

        let err = get_bound(&store, "conn-legacy", "expected-hash").unwrap_err();
        assert_eq!(err, SecretStoreError::TargetChanged);
        assert!(!err.to_string().contains(legacy_secret));
        assert!(!format!("{err:?}").contains(legacy_secret));
    }
}
