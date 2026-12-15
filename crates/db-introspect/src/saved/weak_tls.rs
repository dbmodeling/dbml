//! Weak TLS detection on remote hosts and per-revision acknowledgement tracking (ticket 14).
//!
//! When a saved connection targets a non-local host with plaintext (`TlsMode::Disable`) or
//! unverified TLS (`TlsMode::Require`, or SQL Server `trust_server_certificate = true`), connecting
//! automatically with a saved password exposes the credential to MITM interception.
//!
//! These pure helpers identify remote weak-TLS targets and track per-`(ConnectionId, rev)` user
//! acknowledgements in memory so any change to the connection target or TLS settings (which bumps
//! `rev`) automatically invalidates prior confirmations.

use std::collections::HashMap;

use crate::{Dialect, TlsMode, is_loopback_host};

use super::{ConnectionId, SavedConnection};

/// Path prefix identifying a local Unix domain socket path instead of a network host.
const UNIX_SOCKET_PREFIX: char = '/';

/// Returns `true` when `(dialect, host)` reaches a remote host over the network.
///
/// Returns `false` for SQLite (local file), Unix domain sockets (hosts starting with `/`), empty
/// hosts, and loopback addresses (`localhost`, `127.0.0.0/8`, `::1`).
#[must_use]
pub fn is_remote_connection(dialect: Dialect, host: &str) -> bool {
    if dialect == Dialect::Sqlite {
        return false;
    }
    let trimmed = host.trim();
    if trimmed.starts_with(UNIX_SOCKET_PREFIX) {
        return false;
    }
    !is_loopback_host(trimmed)
}

/// Returns `true` when the configured TLS settings allow plaintext traffic or skip server
/// certificate verification.
///
/// - [`Dialect::Sqlite`] is always `false` (local file, no network transport).
/// - [`TlsMode::Disable`] (plaintext) and [`TlsMode::Require`] (encrypted without certificate
///   verification) are always weak.
/// - [`Dialect::SqlServer`] with `trust_server_certificate == true` skips certificate verification
///   and is therefore weak regardless of [`TlsMode`].
/// - [`TlsMode::Auto`] (including PostgreSQL `Auto`, which enforces verified TLS on remote hosts)
///   and [`TlsMode::Verify`] are not weak unless SQL Server `trust_server_certificate` is enabled.
#[must_use]
pub const fn is_weak_tls(
    dialect: Dialect,
    tls: TlsMode,
    trust_server_certificate: bool,
) -> bool {
    if matches!(dialect, Dialect::Sqlite) {
        return false;
    }
    matches!(tls, TlsMode::Disable | TlsMode::Require)
        || (matches!(dialect, Dialect::SqlServer) && trust_server_certificate)
}

/// Returns `true` when `conn` targets a remote host with weak TLS settings and should display a
/// warning and require inline confirmation before connecting.
#[must_use]
pub fn needs_weak_tls_warning(conn: &SavedConnection) -> bool {
    is_remote_connection(conn.dialect, &conn.host)
        && is_weak_tls(conn.dialect, conn.tls, conn.trust_server_certificate)
}

/// In-memory tracker of per-connection weak-TLS confirmations keyed by `(ConnectionId, rev)`.
///
/// Storing the `rev` alongside each [`ConnectionId`] ensures that editing the connection's target
/// or TLS configuration (which increments `rev`) automatically invalidates any prior
/// acknowledgement.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WeakTlsAckTracker {
    acked_revs: HashMap<ConnectionId, u64>,
}

impl WeakTlsAckTracker {
    /// Creates an empty acknowledgement tracker.
    #[must_use]
    pub fn new() -> Self {
        Self {
            acked_revs: HashMap::new(),
        }
    }

    /// Records that the user confirmed connecting to `id` at revision `rev`.
    pub fn acknowledge(&mut self, id: ConnectionId, rev: u64) {
        self.acked_revs.insert(id, rev);
    }

    /// Returns `true` if `id` was acknowledged at the exact revision `rev`.
    #[must_use]
    pub fn is_acknowledged(&self, id: &ConnectionId, rev: u64) -> bool {
        self.acked_revs.get(id).copied() == Some(rev)
    }

    /// Returns `true` if `conn` requires an inline weak-TLS confirmation before connecting.
    #[must_use]
    pub fn needs_confirmation(&self, conn: &SavedConnection) -> bool {
        needs_weak_tls_warning(conn) && !self.is_acknowledged(&conn.id, conn.rev)
    }

    /// Removes any recorded acknowledgement for `id`.
    pub fn revoke(&mut self, id: &ConnectionId) {
        self.acked_revs.remove(id);
    }

    /// Retains only acknowledgements whose connection still exists at the exact same `rev`.
    ///
    /// Call this after reloading `connections.json` to prune deleted or modified entries.
    pub fn retain_connections(&mut self, connections: &[SavedConnection]) {
        self.acked_revs.retain(|id, ack_rev| {
            connections
                .iter()
                .any(|conn| conn.id == *id && conn.rev == *ack_rev)
        });
    }

    /// Clears all recorded acknowledgements.
    pub fn clear(&mut self) {
        self.acked_revs.clear();
    }

    /// Returns the number of currently tracked acknowledgements.
    #[must_use]
    pub fn len(&self) -> usize {
        self.acked_revs.len()
    }

    /// Returns `true` when no acknowledgements are currently stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.acked_revs.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ConnectionParams;

    fn make_conn(
        id: &str,
        dialect: Dialect,
        host: &str,
        tls: TlsMode,
        trust_server_certificate: bool,
        rev: u64,
    ) -> SavedConnection {
        let mut params = ConnectionParams::new(dialect);
        params.host = host.to_owned();
        params.database = "app".to_owned();
        params.user = "reader".to_owned();
        params.tls = tls;
        params.trust_server_certificate = trust_server_certificate;
        let mut conn =
            SavedConnection::from_params(&params, ConnectionId::new(id), "Test", None).unwrap();
        conn.rev = rev;
        conn
    }

    #[test]
    fn remote_detection_excludes_sqlite_unix_sockets_and_loopback() {
        assert!(!is_remote_connection(Dialect::Sqlite, "db.example.com"));
        assert!(!is_remote_connection(Dialect::Sqlite, "/tmp/app.db"));
        assert!(!is_remote_connection(
            Dialect::Postgres,
            "/var/run/postgresql"
        ));
        assert!(!is_remote_connection(
            Dialect::Mysql,
            "  /tmp/mysql.sock  "
        ));
        assert!(!is_remote_connection(Dialect::Postgres, ""));
        assert!(!is_remote_connection(Dialect::Postgres, "localhost"));
        assert!(!is_remote_connection(Dialect::Postgres, "LOCALHOST"));
        assert!(!is_remote_connection(Dialect::Postgres, "127.0.0.1"));
        assert!(!is_remote_connection(Dialect::Postgres, "127.0.1.1"));
        assert!(!is_remote_connection(Dialect::Postgres, "::1"));
        assert!(!is_remote_connection(Dialect::Postgres, "[::1]"));

        assert!(is_remote_connection(Dialect::Postgres, "db.example.com"));
        assert!(is_remote_connection(Dialect::Mysql, "10.0.0.12"));
        assert!(is_remote_connection(Dialect::SqlServer, "2001:db8::1"));
    }

    #[test]
    fn weak_tls_detection_matches_policy() {
        assert!(!is_weak_tls(Dialect::Sqlite, TlsMode::Disable, true));

        assert!(is_weak_tls(Dialect::Postgres, TlsMode::Disable, false));
        assert!(is_weak_tls(Dialect::Postgres, TlsMode::Require, false));
        assert!(!is_weak_tls(Dialect::Postgres, TlsMode::Auto, false));
        assert!(!is_weak_tls(Dialect::Postgres, TlsMode::Verify, false));

        assert!(is_weak_tls(Dialect::Mysql, TlsMode::Disable, false));
        assert!(is_weak_tls(Dialect::Mysql, TlsMode::Require, false));
        assert!(!is_weak_tls(Dialect::Mysql, TlsMode::Auto, false));
        assert!(!is_weak_tls(Dialect::Mysql, TlsMode::Verify, false));

        assert!(is_weak_tls(Dialect::SqlServer, TlsMode::Auto, true));
        assert!(is_weak_tls(Dialect::SqlServer, TlsMode::Verify, true));
        assert!(!is_weak_tls(Dialect::SqlServer, TlsMode::Auto, false));
        assert!(!is_weak_tls(Dialect::SqlServer, TlsMode::Verify, false));
        assert!(is_weak_tls(Dialect::SqlServer, TlsMode::Disable, false));
        assert!(is_weak_tls(Dialect::SqlServer, TlsMode::Require, false));
    }

    #[test]
    fn needs_weak_tls_warning_combines_remote_and_weak_tls() {
        let remote_disable = make_conn(
            "c1",
            Dialect::Postgres,
            "db.prod.internal",
            TlsMode::Disable,
            false,
            1,
        );
        assert!(needs_weak_tls_warning(&remote_disable));

        let remote_auto = make_conn(
            "c2",
            Dialect::Postgres,
            "db.prod.internal",
            TlsMode::Auto,
            false,
            1,
        );
        assert!(!needs_weak_tls_warning(&remote_auto));

        let local_disable = make_conn(
            "c3",
            Dialect::Postgres,
            "127.0.0.1",
            TlsMode::Disable,
            false,
            1,
        );
        assert!(!needs_weak_tls_warning(&local_disable));

        let remote_mssql_trust = make_conn(
            "c4",
            Dialect::SqlServer,
            "sql.prod.internal",
            TlsMode::Auto,
            true,
            1,
        );
        assert!(needs_weak_tls_warning(&remote_mssql_trust));
    }

    #[test]
    fn ack_tracker_remembers_per_id_and_invalidates_on_rev_bump() {
        let mut tracker = WeakTlsAckTracker::new();
        let conn_v1 = make_conn(
            "c1",
            Dialect::Postgres,
            "db.prod.internal",
            TlsMode::Require,
            false,
            1,
        );
        assert!(tracker.needs_confirmation(&conn_v1));

        tracker.acknowledge(conn_v1.id.clone(), conn_v1.rev);
        assert!(tracker.is_acknowledged(&conn_v1.id, 1));
        assert!(!tracker.needs_confirmation(&conn_v1));

        let mut conn_v2 = conn_v1.clone();
        conn_v2.rev = 2;
        assert!(!tracker.is_acknowledged(&conn_v2.id, 2));
        assert!(tracker.needs_confirmation(&conn_v2));

        tracker.retain_connections(&[conn_v2]);
        assert!(tracker.is_empty());
    }
}
