#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Read-only database introspection: connects to a database, reads its catalog and returns DBML.
//!
//! Only catalog queries are issued and connections are opened read-only. Network and driver
//! dependencies live in this crate so the pure core (`schema`, `dbml-*`) stays free of them.
//!
//! The `drivers` feature (on by default) enables the actual connections. Without it the crate only
//! offers the pure parts (connection URL, form parameters, TLS policy, DBML rendering) and builds
//! for `wasm32-unknown-unknown`.

mod constants;
mod dbml;
mod drift;
mod model;
#[cfg(feature = "drivers")]
mod mysql;
mod params;
#[cfg(feature = "drivers")]
mod postgres;
pub mod saved;
mod secret;
pub mod secret_store;
#[cfg(feature = "drivers")]
mod sqlite;
#[cfg(feature = "drivers")]
mod sqlserver;
mod tls;
mod url;

pub use constants::PASSWORD_MASK;
pub use dbml::{to_dbml, to_dbml_named};
pub use drift::Drift;
pub use model::{Column, EnumType, ForeignKey, Index, Introspected, Table};
pub use params::{ConnectionParams, ParseUrlError, ParsedUrl, UrlErrorCode};
pub use secret::Secret;
pub use tls::{
    TlsMode, apply_default as with_default_tls, apply_mode as with_tls_mode, is_loopback_host,
    weak_tls_warning,
};
pub use url::{Dialect, detect_dialect, mask_url, target_label, with_password};

/// Error raised while connecting to or reading a database. Messages never contain the password.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// The connection target could not be understood.
    #[error("invalid connection target: {0}")]
    InvalidTarget(String),
    /// The engine is recognised but its introspector is not available yet.
    #[error("introspection of {0:?} is not available yet")]
    Unsupported(Dialect),
    /// Credentials were rejected by the database server.
    #[error("authentication failed: {0}")]
    Authentication(String),
    /// Connecting failed (network, missing file, timeout, TLS handshake).
    #[error("could not connect: {0}")]
    Connect(String),
    /// A catalog query failed.
    #[error("could not read the catalog: {0}")]
    Query(String),
}

impl Error {
    /// Classifies a driver connection error into [`Self::Authentication`] or [`Self::Connect`].
    #[must_use]
    pub fn from_connect(message: String) -> Self {
        let lower = message.to_ascii_lowercase();
        if constants::AUTH_ERROR_MARKERS
            .iter()
            .any(|marker| lower.contains(marker))
        {
            Self::Authentication(message)
        } else {
            Self::Connect(message)
        }
    }
}

/// Limits applied while reading a catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// Only read these schemas; empty means every user schema.
    pub schemas: Vec<String>,
    /// Write the real constraint names to the DBML ([`to_dbml_named`]), for comparisons.
    pub constraint_names: bool,
    /// Seconds to wait for the connection and for each query.
    pub timeout_secs: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            schemas: Vec::new(),
            constraint_names: false,
            timeout_secs: 10,
        }
    }
}

/// Result of [`test_connection`]: proof that the credentials work, without reading the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestOutcome {
    /// Server version banner (first line), or the SQLite library version for file databases.
    pub server: String,
    /// User schemas available to pick from (empty for SQLite).
    pub schemas: Vec<String>,
}

/// Result of [`introspect`]: DBML text plus non-fatal warnings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// Generated DBML.
    pub dbml: String,
    /// Non-fatal problems found while reading the catalog.
    pub warnings: Vec<String>,
    /// User schemas available on the server, ignoring [`Options::schemas`] (empty for SQLite).
    pub available_schemas: Vec<String>,
}

/// Connects to `target` (URL or SQLite file path), reads the catalog and renders DBML.
///
/// Network targets follow the TLS policy of [`TlsMode`]: a non-loopback host without an explicit
/// TLS parameter is connected with verified TLS, and a weaker explicit choice is reported in
/// [`Outcome::warnings`].
///
/// # Errors
///
/// Returns [`Error`] when the target is invalid, the engine is not supported yet, the connection
/// fails or a catalog query fails.
#[cfg(feature = "drivers")]
pub async fn introspect(target: &str) -> Result<Outcome, Error> {
    introspect_with(target, &Options::default()).await
}

/// Like [`introspect`] but restricted by [`Options`].
///
/// # Errors
///
/// Same as [`introspect`].
#[cfg(feature = "drivers")]
pub async fn introspect_with(target: &str, options: &Options) -> Result<Outcome, Error> {
    let db = read_catalog_with(target, options).await?;
    Ok(Outcome {
        dbml: if options.constraint_names {
            to_dbml_named(&db)
        } else {
            to_dbml(&db)
        },
        warnings: db.warnings.clone(),
        available_schemas: db.available_schemas.clone(),
    })
}

/// Connects to `target` and returns the neutral catalog model.
///
/// # Errors
///
/// Same as [`introspect`].
#[cfg(feature = "drivers")]
pub async fn read_catalog(target: &str) -> Result<Introspected, Error> {
    read_catalog_with(target, &Options::default()).await
}

/// Like [`read_catalog`] but restricted by [`Options`].
///
/// # Errors
///
/// Same as [`introspect`].
#[cfg(feature = "drivers")]
pub async fn read_catalog_with(target: &str, options: &Options) -> Result<Introspected, Error> {
    let target = with_default_tls(target);
    let target = &*target;
    let mut db = match detect_dialect(target)? {
        Dialect::Sqlite => sqlite::read(target).await,
        Dialect::Postgres => postgres::read(target, options).await,
        Dialect::Mysql => mysql::read(target, options).await,
        Dialect::SqlServer => Box::pin(sqlserver::read(target, options)).await,
        Dialect::Oracle => Err(Error::Unsupported(Dialect::Oracle)),
    }?;
    if let Some(warning) = weak_tls_warning(target) {
        db.warnings.push(warning);
    }
    Ok(db)
}

/// Connects to `target`, runs a trivial query and lists the schemas, without reading any tables.
/// Uses the same read-only connection as [`introspect`].
///
/// # Errors
///
/// Returns [`Error::Connect`] / [`Error::Query`] on failure (never containing the password) and
/// [`Error::Unsupported`] for engines without an introspector.
#[cfg(feature = "drivers")]
pub async fn test_connection(target: &str, options: &Options) -> Result<TestOutcome, Error> {
    let target = with_default_tls(target);
    let target = &*target;
    match detect_dialect(target)? {
        Dialect::Sqlite => sqlite::ping(target).await,
        Dialect::Postgres => postgres::ping(target, options).await,
        Dialect::Mysql => mysql::ping(target, options).await,
        Dialect::SqlServer => Box::pin(sqlserver::ping(target, options)).await,
        Dialect::Oracle => Err(Error::Unsupported(Dialect::Oracle)),
    }
}

/// Removes anything that looks like the target or its password from a driver message.
#[cfg(any(feature = "drivers", test))]
pub(crate) fn sanitize(msg: &str, target: &str) -> String {
    let mut out = msg.replace(target, &mask_url(target));
    for pw in url::extract_passwords(target) {
        if pw.len() >= constants::MIN_SANITIZE_PASSWORD_LEN {
            out = out.replace(&pw, PASSWORD_MASK);
        }
    }
    out
}

#[cfg(test)]
mod error_tests {
    use super::*;

    #[test]
    fn from_connect_distinguishes_authentication_from_network_errors() {
        assert!(matches!(
            Error::from_connect("password authentication failed for user \"app\"".into()),
            Error::Authentication(_)
        ));
        assert!(matches!(
            Error::from_connect("Access denied for user 'root'@'localhost'".into()),
            Error::Authentication(_)
        ));
        assert!(matches!(
            Error::from_connect("connection refused (os error 111)".into()),
            Error::Connect(_)
        ));
    }

    #[test]
    fn sanitize_scrubs_target_and_echoed_driver_password() {
        let target = "postgres://app:my%2Fs3cret%40pw@db.example.com:5432/shop";
        let driver_err = "driver rejected password 'my/s3cret@pw' while connecting";
        let cleaned = sanitize(driver_err, target);
        assert!(!cleaned.contains("my/s3cret@pw"), "{cleaned}");
        assert!(cleaned.contains(PASSWORD_MASK), "{cleaned}");

        let query_target = "sqlserver://sa@h:1433/db?pwd=LongSecret99&encrypt=true";
        let sql_err = "login failed with LongSecret99";
        let cleaned_q = sanitize(sql_err, query_target);
        assert!(!cleaned_q.contains("LongSecret99"), "{cleaned_q}");
        assert!(cleaned_q.contains(PASSWORD_MASK), "{cleaned_q}");

        // Short passwords (< MIN_SANITIZE_PASSWORD_LEN) are not replaced verbatim to avoid
        // mangling unrelated error text.
        let short_target = "postgres://app:ab@db:5432/shop";
        assert_eq!(
            sanitize("table unavailable", short_target),
            "table unavailable"
        );
    }
}
