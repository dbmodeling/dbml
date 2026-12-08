//! Autenticação e guarda de host: token de sessão (`require_token`) e allowlist de `Host`/`Origin`
//! contra DNS rebinding (`guard`).

use crate::state::AppState;
use axum::{
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};

/// Compara em tempo constante (para o comprimento do menor) para não vazar o token por timing.
fn token_matches(expected: &str, given: &str) -> bool {
    let (a, b) = (expected.as_bytes(), given.as_bytes());
    let mut diff = a.len() ^ b.len();
    for (x, y) in a.iter().zip(b) {
        diff |= usize::from(x ^ y);
    }
    diff == 0
}

/// Extrai o token de `X-DBML-Token`, `Authorization: Bearer` ou `?token=` (o WebSocket do
/// navegador não permite cabeçalhos próprios, então usa a query string).
fn request_token(headers: &HeaderMap, query: Option<&str>) -> Option<String> {
    if let Some(v) = headers.get("x-dbml-token").and_then(|v| v.to_str().ok()) {
        return Some(v.to_owned());
    }
    if let Some(v) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    {
        return Some(v.to_owned());
    }
    query?
        .split('&')
        .find_map(|pair| pair.strip_prefix("token="))
        .map(str::to_owned)
}

pub(super) async fn require_token(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    if state.public_demo {
        return next.run(req).await;
    }
    let given = request_token(req.headers(), req.uri().query());
    if given.is_some_and(|g| token_matches(state.token(), &g)) {
        next.run(req).await
    } else {
        (StatusCode::UNAUTHORIZED, "missing or invalid session token").into_response()
    }
}

/// `Host` values (lowercase `name:port`) this server answers to. Anything else is refused, which
/// defeats DNS rebinding: the attacker's name never matches the allowlist.
#[must_use]
pub fn allowed_hosts(bind_host: &str, port: u16) -> Vec<String> {
    allowed_hosts_with_extra(bind_host, port, &[])
}

/// Como [`allowed_hosts`], mais `extra` (ex.: domínio público atrás de proxy). Cada item aceita
/// com ou sem porta: sem porta vale exatamente aquele `Host` (proxy HTTPS não envia a porta);
/// com porta, só aquela. Curingas e itens vazios são ignorados, então os demais hosts seguem
/// recusados (proteção contra DNS rebinding intacta).
#[must_use]
pub fn allowed_hosts_with_extra(bind_host: &str, port: u16, extra: &[String]) -> Vec<String> {
    let mut hosts = base_allowed_hosts(bind_host, port);
    for raw in extra {
        let entry = raw.trim().to_ascii_lowercase();
        let entry = entry
            .strip_prefix("https://")
            .or_else(|| entry.strip_prefix("http://"))
            .unwrap_or(&entry)
            .trim_end_matches('/')
            .to_owned();
        if entry.is_empty() || entry.contains('*') || entry.contains('/') {
            continue;
        }
        if !hosts.contains(&entry) {
            hosts.push(entry);
        }
    }
    hosts
}

fn base_allowed_hosts(bind_host: &str, port: u16) -> Vec<String> {
    let mut hosts: Vec<String> = ["127.0.0.1", "localhost", "[::1]"]
        .iter()
        .map(|h| format!("{h}:{port}"))
        .collect();
    let bind = bind_host.trim().to_ascii_lowercase();
    if !matches!(bind.as_str(), "" | "0.0.0.0" | "::" | "[::]") {
        let bind = if bind.contains(':') && !bind.starts_with('[') {
            format!("[{bind}]")
        } else {
            bind
        };
        let entry = format!("{bind}:{port}");
        if !hosts.contains(&entry) {
            hosts.push(entry);
        }
    }
    hosts
}

/// `Host` must be allowlisted; when `Origin` is present it must name the same allowlisted
/// authority. Requests without `Origin` (curl, native clients) pass the Origin check.
#[must_use]
pub fn request_allowed(headers: &HeaderMap, allowed: &[String]) -> bool {
    let Some(Ok(host)) = headers.get(header::HOST).map(|h| h.to_str()) else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    if !allowed.contains(&host) {
        return false;
    }
    let Some(origin) = headers.get(header::ORIGIN) else {
        return true;
    };
    origin
        .to_str()
        .ok()
        .and_then(|o| {
            o.strip_prefix("http://")
                .or_else(|| o.strip_prefix("https://"))
        })
        .is_some_and(|authority| authority.eq_ignore_ascii_case(&host))
}

pub(super) async fn guard(
    State(allowed): State<std::sync::Arc<Vec<String>>>,
    req: Request,
    next: Next,
) -> Response {
    if request_allowed(req.headers(), &allowed) {
        next.run(req).await
    } else {
        (StatusCode::FORBIDDEN, "forbidden host or origin").into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::{request_token, token_matches};
    use axum::http::{HeaderMap, HeaderValue};

    #[test]
    fn token_comparison_and_extraction() {
        assert!(token_matches("abc", "abc"));
        assert!(!token_matches("abc", "abd"));
        assert!(!token_matches("abc", "ab"));
        assert!(!token_matches("abc", ""));
        let mut h = HeaderMap::new();
        assert_eq!(
            request_token(&h, Some("a=1&token=xyz")).as_deref(),
            Some("xyz")
        );
        assert_eq!(request_token(&h, None), None);
        h.insert("authorization", HeaderValue::from_static("Bearer tk"));
        assert_eq!(request_token(&h, None).as_deref(), Some("tk"));
        h.insert("x-dbml-token", HeaderValue::from_static("hh"));
        assert_eq!(request_token(&h, None).as_deref(), Some("hh"));
    }
}

#[cfg(test)]
mod exposure_tests {
    use super::*;
    use axum::http::HeaderValue;

    fn hdr(origin: Option<&str>, host: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, HeaderValue::from_str(host).unwrap());
        if let Some(o) = origin {
            h.insert(header::ORIGIN, HeaderValue::from_str(o).unwrap());
        }
        h
    }

    fn extra(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn default_stays_loopback_only() {
        let a = allowed_hosts_with_extra("0.0.0.0", 3000, &[]);
        assert_eq!(a, allowed_hosts("0.0.0.0", 3000));
        assert!(!request_allowed(&hdr(None, "meu-app.onrender.com"), &a));
    }

    #[test]
    fn extra_host_without_port_is_accepted_behind_https_proxy() {
        let a = allowed_hosts_with_extra("0.0.0.0", 3000, &extra(&["Meu-App.onrender.com"]));
        assert!(request_allowed(&hdr(None, "meu-app.onrender.com"), &a));
        assert!(request_allowed(
            &hdr(Some("https://meu-app.onrender.com"), "meu-app.onrender.com"),
            &a
        ));
        assert!(!request_allowed(
            &hdr(Some("https://evil.example"), "meu-app.onrender.com"),
            &a
        ));
    }

    #[test]
    fn extra_host_only_matches_declared_form_and_others_stay_refused() {
        let a = allowed_hosts_with_extra("0.0.0.0", 3000, &extra(&["demo.example.com:8080"]));
        assert!(request_allowed(&hdr(None, "demo.example.com:8080"), &a));
        assert!(!request_allowed(&hdr(None, "demo.example.com"), &a));
        assert!(!request_allowed(&hdr(None, "evil.example"), &a));
    }

    #[test]
    fn extra_host_ignores_wildcards_empty_and_url_forms() {
        let a = allowed_hosts_with_extra(
            "0.0.0.0",
            3000,
            &extra(&["*", "", "  ", "*.example.com", "https://ok.example.com/"]),
        );
        assert!(!request_allowed(&hdr(None, "anything.example.com"), &a));
        assert!(request_allowed(&hdr(None, "ok.example.com"), &a));
    }

    #[test]
    fn fixed_token_is_compared_like_any_other() {
        assert!(token_matches("fixed-token-1234567", "fixed-token-1234567"));
        assert!(!token_matches("fixed-token-1234567", "random"));
    }
}

#[cfg(test)]
mod guard_tests {
    use super::*;
    use axum::http::HeaderValue;

    fn hdr(origin: Option<&str>, host: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, HeaderValue::from_str(host).unwrap());
        if let Some(o) = origin {
            h.insert(header::ORIGIN, HeaderValue::from_str(o).unwrap());
        }
        h
    }

    #[test]
    fn foreign_origin_is_refused() {
        let a = allowed_hosts("127.0.0.1", 3000);
        assert!(request_allowed(&hdr(None, "127.0.0.1:3000"), &a));
        assert!(request_allowed(
            &hdr(Some("http://localhost:3000"), "localhost:3000"),
            &a
        ));
        assert!(!request_allowed(
            &hdr(Some("https://evil.example"), "127.0.0.1:3000"),
            &a
        ));
        assert!(!request_allowed(
            &hdr(Some("http://127.0.0.1:3000"), "localhost:3000"),
            &a
        ));
    }

    #[test]
    fn rebound_host_is_refused_even_with_matching_origin() {
        let a = allowed_hosts("127.0.0.1", 3000);
        assert!(!request_allowed(
            &hdr(Some("http://evil.example:3000"), "evil.example:3000"),
            &a
        ));
        assert!(!request_allowed(&hdr(None, "evil.example:3000"), &a));
    }

    #[test]
    fn custom_bind_host_is_allowed_and_wildcard_is_not() {
        let a = allowed_hosts("192.168.0.5", 3000);
        assert!(request_allowed(&hdr(None, "192.168.0.5:3000"), &a));
        assert!(!allowed_hosts("0.0.0.0", 3000).contains(&"0.0.0.0:3000".to_string()));
    }
}
