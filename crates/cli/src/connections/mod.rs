//! Saved connections runtime state, RAM-only undo trash, rate limiting, and HTTP API.

pub mod http;

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use db_introspect::saved::store;
use db_introspect::saved::{KeyringStore, SavedConnection, SecretStore};
use zeroize::Zeroizing;

use crate::constants::{
    INTROSPECT_CONN_RATE_LIMIT_MAX, INTROSPECT_CONN_RATE_LIMIT_WINDOW_SECS, UNDO_TOAST_TTL_SECS,
};
use crate::state::compute_hash;

/// Deleted connection held briefly in RAM so `POST /api/connections/{id}/restore` can undo a
/// deletion (including its password) without ever sending secrets to the browser.
pub struct TrashedConnection {
    /// Full saved connection metadata at the time of deletion.
    pub connection: SavedConnection,
    /// Previous plaintext password recovered from the keychain, kept only in zeroizing RAM.
    pub password: Option<Zeroizing<String>>,
    /// Expiration instant aligned with the undo toast TTL.
    pub expires_at: Instant,
}

struct ConnectionRateLimiter {
    max_requests: usize,
    window: Duration,
    hits: VecDeque<Instant>,
}

impl ConnectionRateLimiter {
    fn new(max_requests: usize, window: Duration) -> Self {
        Self {
            max_requests,
            window,
            hits: VecDeque::new(),
        }
    }

    fn try_acquire(&mut self, now: Instant) -> bool {
        while let Some(&front) = self.hits.front() {
            if now.saturating_duration_since(front) >= self.window {
                self.hits.pop_front();
            } else {
                break;
            }
        }
        if self.hits.len() >= self.max_requests {
            return false;
        }
        self.hits.push_back(now);
        true
    }
}

/// Shared runtime state for saved connections inside [`crate::state::AppState`].
#[derive(Clone)]
pub struct ConnectionsRuntime {
    /// Optional explicit path override for `connections.json` (used in tests; `None` resolves
    /// [`store::connections_file_path`] dynamically so `DBML_CONFIG_DIR` is honored).
    connections_path: Option<PathBuf>,
    /// Secret store adapter (`KeyringStore` in production, `MemoryStore` in tests).
    secrets: Arc<dyn SecretStore>,
    /// Short-lived RAM trash for undo-delete (`id -> TrashedConnection`), cleared on shutdown.
    trash: Arc<Mutex<HashMap<String, TrashedConnection>>>,
    /// TTL for entries placed into `trash`.
    trash_ttl: Duration,
    /// Sliding-window rate limiter for `POST /api/introspect{,/test}` using `connection_id`.
    rate_limiter: Arc<Mutex<ConnectionRateLimiter>>,
    /// Content hash of the last `connections.json` written by this CLI process (watcher echo
    /// suppression).
    last_written_hash: Arc<AtomicU64>,
    /// Whether the `/api/connections*` routes and `connection_id` introspection are permitted.
    /// Enabled only on loopback bind, without extra `DBML_ALLOWED_HOSTS`, and without `--public-demo`.
    api_enabled: bool,
}

impl Default for ConnectionsRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl ConnectionsRuntime {
    /// Creates a default [`ConnectionsRuntime`] backed by the OS [`KeyringStore`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            connections_path: None,
            secrets: Arc::new(KeyringStore::new()),
            trash: Arc::new(Mutex::new(HashMap::new())),
            trash_ttl: Duration::from_secs(UNDO_TOAST_TTL_SECS),
            rate_limiter: Arc::new(Mutex::new(ConnectionRateLimiter::new(
                INTROSPECT_CONN_RATE_LIMIT_MAX,
                Duration::from_secs(INTROSPECT_CONN_RATE_LIMIT_WINDOW_SECS),
            ))),
            last_written_hash: Arc::new(AtomicU64::new(0)),
            api_enabled: true,
        }
    }

    /// Overrides the `connections.json` path (primarily for isolated integration tests).
    #[must_use]
    pub fn with_path(mut self, path: PathBuf) -> Self {
        self.connections_path = Some(path);
        self
    }

    /// Overrides the [`SecretStore`] implementation (primarily for `MemoryStore` in tests).
    #[must_use]
    pub fn with_secret_store(mut self, secrets: Arc<dyn SecretStore>) -> Self {
        self.secrets = secrets;
        self
    }

    /// Overrides the RAM undo-trash TTL (primarily for fast TTL-expiry tests).
    #[must_use]
    pub const fn with_trash_ttl(mut self, ttl: Duration) -> Self {
        self.trash_ttl = ttl;
        self
    }

    /// Overrides the rate limiter parameters for `connection_id` introspection (primarily for tests).
    #[must_use]
    pub fn with_rate_limit(mut self, max_requests: usize, window: Duration) -> Self {
        self.rate_limiter = Arc::new(Mutex::new(ConnectionRateLimiter::new(max_requests, window)));
        self
    }

    /// Enables or disables the saved connections API and `connection_id` introspection.
    #[must_use]
    pub const fn with_api_enabled(mut self, enabled: bool) -> Self {
        self.api_enabled = enabled;
        self
    }

    /// Returns whether the saved connections API is enabled on this server instance.
    #[must_use]
    pub const fn api_enabled(&self) -> bool {
        self.api_enabled
    }

    /// Resolves the `connections.json` file path (explicit override or `store::connections_file_path`).
    #[must_use]
    pub fn resolve_path(&self) -> Option<PathBuf> {
        self.connections_path
            .clone()
            .or_else(store::connections_file_path)
    }

    /// Returns the shared [`SecretStore`] handle.
    #[must_use]
    pub fn secrets(&self) -> Arc<dyn SecretStore> {
        Arc::clone(&self.secrets)
    }

    /// Inserts a deleted connection and its optional password into RAM trash with the configured TTL.
    pub fn put_trash(&self, connection: SavedConnection, password: Option<Zeroizing<String>>) {
        let now = Instant::now();
        let expires_at = now + self.trash_ttl;
        if let Ok(mut guard) = self.trash.lock() {
            guard.retain(|_, entry| entry.expires_at > now);
            guard.insert(
                connection.id.as_str().to_owned(),
                TrashedConnection {
                    connection,
                    password,
                    expires_at,
                },
            );
        }
    }

    /// Removes and returns a non-expired entry from RAM trash, or `None` if missing/expired.
    #[must_use]
    pub fn take_trash(&self, id: &str) -> Option<TrashedConnection> {
        let now = Instant::now();
        let mut guard = self.trash.lock().ok()?;
        guard.retain(|_, entry| entry.expires_at > now);
        guard.remove(id)
    }

    /// Empties the RAM trash immediately (called on server shutdown so no secrets linger).
    pub fn clear_trash(&self) {
        if let Ok(mut guard) = self.trash.lock() {
            guard.clear();
        }
    }

    /// Checks and consumes one slot in the `connection_id` introspection rate limiter.
    #[must_use]
    pub fn allow_introspect_by_id(&self) -> bool {
        self.rate_limiter
            .lock()
            .is_ok_and(|mut limiter| limiter.try_acquire(Instant::now()))
    }

    /// Records the content hash of `connections.json` after a local write so the watcher can
    /// suppress echoes of our own commits.
    pub fn record_written_hash_from_path(&self, path: &Path) {
        if let Ok(content) = std::fs::read_to_string(path) {
            self.last_written_hash
                .store(compute_hash(&content), Ordering::Release);
        }
    }

    /// Returns the last content hash written by this CLI instance.
    #[must_use]
    pub fn last_written_hash(&self) -> u64 {
        self.last_written_hash.load(Ordering::Acquire)
    }

    /// Updates the last observed hash (used by the watcher after broadcasting an external change).
    pub fn set_last_observed_hash(&self, hash: u64) {
        self.last_written_hash.store(hash, Ordering::Release);
    }
}

/// Generates a random RFC 4122 UUID v4 string (`xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx`) using
/// OS entropy via `getrandom`.
#[must_use]
pub fn generate_uuid_v4() -> String {
    let mut bytes = [0u8; 16];
    let _ = getrandom::fill(&mut bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;

    let mut out = String::with_capacity(36);
    for (i, b) in bytes.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_v4_has_valid_format_and_version_bits() {
        let a = generate_uuid_v4();
        let b = generate_uuid_v4();
        assert_eq!(a.len(), 36);
        assert_ne!(a, b);
        assert_eq!(a.as_bytes()[14], b'4');
        assert!(matches!(a.as_bytes()[19], b'8' | b'9' | b'a' | b'b'));
    }

    #[test]
    fn rate_limiter_blocks_after_max_and_recovers_after_window() {
        let mut limiter = ConnectionRateLimiter::new(2, Duration::from_secs(10));
        let t0 = Instant::now();
        assert!(limiter.try_acquire(t0));
        assert!(limiter.try_acquire(t0 + Duration::from_secs(1)));
        assert!(!limiter.try_acquire(t0 + Duration::from_secs(2)));
        assert!(limiter.try_acquire(t0 + Duration::from_secs(11)));
    }
}
