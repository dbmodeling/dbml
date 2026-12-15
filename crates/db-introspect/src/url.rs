//! Connection target parsing and secret masking.

use crate::{
    Error,
    constants::{PASSWORD_MASK, SECRET_PARAM_KEYS},
};
#[cfg(any(feature = "drivers", test))]
use percent_encoding::percent_decode_str;
use std::fmt::Write as _;

/// Database engine behind a connection target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dialect {
    /// PostgreSQL.
    Postgres,
    /// MySQL / MariaDB.
    Mysql,
    /// SQLite (file).
    Sqlite,
    /// Microsoft SQL Server.
    SqlServer,
    /// Oracle Database.
    Oracle,
}

/// Detects the engine from a URL scheme (`postgres://`, `mysql://`, `sqlite:`, `sqlserver://`,
/// `oracle://`). A target without a known scheme is treated as an SQLite file path.
///
/// # Errors
///
/// Returns [`Error::InvalidTarget`] when the scheme is present but unknown.
pub fn detect_dialect(target: &str) -> Result<Dialect, Error> {
    let lower = target.trim().to_ascii_lowercase();
    let scheme = lower.split_once(':').map(|(s, _)| s);
    match scheme {
        Some("postgres" | "postgresql") => Ok(Dialect::Postgres),
        Some("mysql" | "mariadb") => Ok(Dialect::Mysql),
        Some("sqlite") => Ok(Dialect::Sqlite),
        Some("sqlserver" | "mssql") => Ok(Dialect::SqlServer),
        Some("oracle") => Ok(Dialect::Oracle),
        // `C:\data\app.db` has a one-letter "scheme": treat as a path.
        Some(s) if s.len() > 1 && lower.contains("://") => {
            Err(Error::InvalidTarget(format!("unknown scheme `{s}`")))
        }
        _ => Ok(Dialect::Sqlite),
    }
}

/// Replaces the `user:password@` part and any `password=`/`pwd=` query parameters of a URL with
/// [`PASSWORD_MASK`] so it is safe to show or log. Handles raw passwords containing `/`, `@` and `:`.
#[must_use]
pub fn mask_url(target: &str) -> String {
    let Some((scheme, rest)) = target.split_once("://") else {
        return target.to_owned();
    };
    let (before_params, sep, after_params) = split_params(rest);
    let masked_before = match before_params.rsplit_once('@') {
        Some((userinfo, host_and_path)) => {
            let user = userinfo.split_once(':').map_or(userinfo, |(u, _)| u);
            format!("{user}:{PASSWORD_MASK}@{host_and_path}")
        }
        None => before_params.to_owned(),
    };
    if let Some(sep_char) = sep {
        let masked_after = mask_params_tail(after_params);
        format!("{scheme}://{masked_before}{sep_char}{masked_after}")
    } else {
        format!("{scheme}://{masked_before}")
    }
}

/// Splits `rest` (after `scheme://`) at the first `?`, `;` or `#`.
fn split_params(rest: &str) -> (&str, Option<char>, &str) {
    match rest.find(['?', ';', '#']) {
        Some(idx) => {
            let sep = rest[idx..].chars().next();
            let next_idx = idx + sep.map_or(0, char::len_utf8);
            (&rest[..idx], sep, &rest[next_idx..])
        }
        None => (rest, None, ""),
    }
}

/// Masks `password=` / `pwd=` values in a query or semicolon parameter tail (before any `#` fragment).
fn mask_params_tail(tail: &str) -> String {
    let (params, frag) = match tail.split_once('#') {
        Some((p, f)) => (p, Some(f)),
        None => (tail, None),
    };
    let mut out = String::with_capacity(tail.len());
    let mut start = 0;
    for (idx, ch) in params.char_indices() {
        if ch == '&' || ch == ';' {
            push_masked_param(&mut out, &params[start..idx]);
            out.push(ch);
            start = idx + ch.len_utf8();
        }
    }
    push_masked_param(&mut out, &params[start..]);
    if let Some(f) = frag {
        out.push('#');
        out.push_str(f);
    }
    out
}

fn push_masked_param(out: &mut String, pair: &str) {
    if let Some((key, _value)) = pair.split_once('=')
        && SECRET_PARAM_KEYS
            .iter()
            .any(|secret_key| key.trim().eq_ignore_ascii_case(secret_key))
    {
        out.push_str(key);
        out.push('=');
        out.push_str(PASSWORD_MASK);
        return;
    }
    out.push_str(pair);
}

/// Extracts raw and percent-decoded passwords from `target` (authority and query/semicolon params)
/// so error sanitizers can scrub driver errors that echo the password.
#[cfg(any(feature = "drivers", test))]
pub(crate) fn extract_passwords(target: &str) -> Vec<String> {
    let Some((_, rest)) = target.split_once("://") else {
        return Vec::new();
    };
    let mut secrets = Vec::new();
    let mut push_secret = |raw: &str| {
        if raw.is_empty() || raw == PASSWORD_MASK {
            return;
        }
        if !secrets.iter().any(|s: &String| s == raw) {
            secrets.push(raw.to_owned());
        }
        if let Ok(decoded) = percent_decode_str(raw).decode_utf8()
            && !decoded.is_empty()
            && decoded != PASSWORD_MASK
            && !secrets.iter().any(|s| s == decoded.as_ref())
        {
            secrets.push(decoded.into_owned());
        }
    };

    let (before_params, sep, after_params) = split_params(rest);
    if let Some((userinfo, _)) = before_params.rsplit_once('@')
        && let Some((_, pw)) = userinfo.split_once(':')
    {
        push_secret(pw);
    }
    if matches!(sep, Some('?' | ';')) {
        let params = after_params
            .split_once('#')
            .map_or(after_params, |(p, _)| p);
        for pair in params.split(['&', ';']) {
            if let Some((key, value)) = pair.split_once('=')
                && SECRET_PARAM_KEYS
                    .iter()
                    .any(|secret_key| key.trim().eq_ignore_ascii_case(secret_key))
            {
                push_secret(value);
            }
        }
    }
    secrets
}

/// Connection parameters that carry a secret.
const SECRET_PARAMS: [&str; 2] = ["password=", "pwd="];

/// Short description of a target for reports: `postgres://host:port/db`, without user, password or
/// query parameters, or the file name of an SQLite database.
#[must_use]
pub fn target_label(target: &str) -> String {
    let target = target.trim();
    let file_name = |path: &str| {
        path.rsplit(['/', '\\'])
            .next()
            .unwrap_or_default()
            .to_owned()
    };
    match target.split_once("://") {
        Some((scheme, rest)) if !scheme.eq_ignore_ascii_case("sqlite") => {
            // O usuário vai até o último `@` da autoridade; senhas cruas podem ter `/` ou `?`.
            let (secret, host) = rest.rsplit_once('@').unwrap_or(("", rest));
            // Esse `@` pode ser de uma senha nos parâmetros: aí não dá para saber onde ela acaba.
            let secret = secret.to_ascii_lowercase();
            if SECRET_PARAMS.iter().any(|p| secret.contains(p)) {
                return format!("{scheme}://");
            }
            let host = host.split(['?', '#', ';']).next().unwrap_or_default();
            format!("{scheme}://{host}")
        }
        Some((_, path)) => file_name(path.split('?').next().unwrap_or_default()),
        None => {
            let path = target.split('?').next().unwrap_or_default();
            file_name(path.strip_prefix("sqlite:").unwrap_or(path))
        }
    }
}

/// Adds `password` to a URL that has a user but no password (`scheme://user@host/db`), so the
/// secret can come from stdin or the environment instead of the shell history. URLs that already
/// carry a password, or have no user, are returned unchanged.
#[must_use]
pub fn with_password(target: &str, password: &str) -> String {
    let Some((scheme, rest)) = target.split_once("://") else {
        return target.to_owned();
    };
    let (authority, tail) = rest
        .split_once('/')
        .map_or((rest, None), |(a, t)| (a, Some(t)));
    let Some((userinfo, host)) = authority.rsplit_once('@') else {
        return target.to_owned();
    };
    if userinfo.contains(':') {
        return target.to_owned();
    }
    let mut enc = String::new();
    for b in password.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            enc.push(char::from(b));
        } else {
            let _ = write!(enc, "%{b:02X}");
        }
    }
    let tail = tail.map_or_else(String::new, |t| format!("/{t}"));
    format!("{scheme}://{userinfo}:{enc}@{host}{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_dialects() {
        assert_eq!(detect_dialect("postgres://u:p@h/db"), Ok(Dialect::Postgres));
        assert_eq!(detect_dialect("mysql://u@h/db"), Ok(Dialect::Mysql));
        assert_eq!(detect_dialect("sqlserver://u@h"), Ok(Dialect::SqlServer));
        assert_eq!(detect_dialect("oracle://u@h/x"), Ok(Dialect::Oracle));
        assert_eq!(detect_dialect("sqlite:app.db"), Ok(Dialect::Sqlite));
        assert_eq!(detect_dialect("./app.db"), Ok(Dialect::Sqlite));
        assert_eq!(detect_dialect("C:\\data\\app.db"), Ok(Dialect::Sqlite));
        assert!(detect_dialect("ftp://x").is_err());
    }

    #[test]
    fn injects_password_only_when_missing() {
        assert_eq!(
            with_password("postgres://admin@localhost:5432/app", "p@ss/w:rd"),
            "postgres://admin:p%40ss%2Fw%3Ard@localhost:5432/app"
        );
        assert_eq!(
            with_password("postgres://admin:old@h/app", "new"),
            "postgres://admin:old@h/app"
        );
        assert_eq!(with_password("postgres://h/app", "x"), "postgres://h/app");
        assert_eq!(with_password("./a.db", "x"), "./a.db");
        assert_eq!(with_password("postgres://u@h", "x"), "postgres://u:x@h");
    }

    #[test]
    fn masks_password() {
        assert_eq!(
            mask_url("postgres://admin:s3cret@localhost:5432/app"),
            "postgres://admin:***@localhost:5432/app"
        );
        assert_eq!(
            mask_url("postgres://admin@localhost/app"),
            "postgres://admin:***@localhost/app"
        );
        assert_eq!(mask_url("./app.db"), "./app.db");
        assert_eq!(
            mask_url("postgres://localhost/app"),
            "postgres://localhost/app"
        );
        assert_eq!(
            mask_url("postgres://admin:p/a@s:s@localhost:5432/app"),
            "postgres://admin:***@localhost:5432/app"
        );
        assert_eq!(
            mask_url("sqlserver://sa@h:1433/db?pwd=my/secret&encrypt=true"),
            "sqlserver://sa:***@h:1433/db?pwd=***&encrypt=true"
        );
        assert_eq!(
            mask_url("sqlserver://sa:x@h:1433/db;password=y"),
            "sqlserver://sa:***@h:1433/db;password=***"
        );
        assert_eq!(
            mask_url("postgres://h/db?password=a@b&sslmode=require"),
            "postgres://h/db?password=***&sslmode=require"
        );
    }

    #[test]
    fn target_label_shows_host_and_database_only() {
        for (target, label) in [
            (
                "postgres://ci:s3cret@db:5432/app?sslmode=require",
                "postgres://db:5432/app",
            ),
            ("postgres://ci@db/app", "postgres://db/app"),
            ("mysql://u:p/a@ss?w@db/app", "mysql://db/app"),
            (
                "sqlserver://sa:x@h:1433/dbi;password=y",
                "sqlserver://h:1433/dbi",
            ),
            ("postgres://h/db?password=a@b", "postgres://"),
            ("/home/ana/dados/app.db", "app.db"),
            ("sqlite:/home/ana/app.db?mode=ro", "app.db"),
            ("sqlite:///home/ana/app.db", "app.db"),
        ] {
            assert_eq!(target_label(target), label);
        }
    }
}
