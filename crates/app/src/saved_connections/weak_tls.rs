//! Re-exports of pure remote weak-TLS helpers from `db_introspect::saved`.

pub use db_introspect::saved::{
    WeakTlsAckTracker, is_remote_connection, is_weak_tls, needs_weak_tls_warning,
};
