use crate::constants::{
    API_PATH_PREFIX, API_PATH_ROOT, CACHE_CONTROL_IMMUTABLE, CACHE_CONTROL_NO_CACHE,
    CONTENT_TYPE_HTML, CSP_PREFIX, CSP_SUFFIX, DEMO_META_TAG, ETAG_HEADER_CAPACITY, HEAD_OPEN_TAG,
    HEADER_FRAME_DENY, HEADER_NOSNIFF, HEADER_REFERRER_NO_REFERRER, IMMUTABLE_ASSETS_PREFIX,
    INDEX_HTML_PATH, MISSING_BUNDLE_HTML,
};
use axum::{
    body::Body,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use rust_embed::RustEmbed;
use std::fmt::Write as _;

#[derive(RustEmbed)]
#[folder = "web/"]
pub struct WebAssets;

/// O `index.html` do bundle, ou a página que manda gerá-lo (clone novo, sem `build-web-assets.sh`).
fn index_html() -> std::borrow::Cow<'static, [u8]> {
    WebAssets::get(INDEX_HTML_PATH)
        .map_or(std::borrow::Cow::Borrowed(MISSING_BUNDLE_HTML), |f| f.data)
}

/// Script injetado no `index.html`: lê `?token=` da URL aberta pelo terminal uma única vez,
/// guarda em `sessionStorage` e em memória (`window.__DBML_TOKEN__`), remove o parâmetro com
/// `history.replaceState` e anexa `X-DBML-Token` apenas nos cabeçalhos de `fetch('/api/...')`.
/// Nunca recoloca o token em query strings nem em URLs de `WebSocket` (o `/ws` autentica na
/// primeira mensagem JSON em `WebSocketTransport`).
const TOKEN_SHIM_BODY: &str = r#"(function(){try{var k="dbml-token",g="__DBML_TOKEN__",q=new URLSearchParams(location.search),t=q.get("token");if(t){try{sessionStorage.setItem(k,t)}catch(_){}q.delete("token");var s=q.toString();history.replaceState(null,"",location.pathname+(s?"?"+s:"")+location.hash)}if(!t){try{t=sessionStorage.getItem(k)}catch(_){}}if(!t)return;window[g]=t;var F=window.fetch;window.fetch=function(i,o){var u=new URL(typeof i==="string"?i:i.url||String(i),location.href);if(u.host===location.host&&u.pathname.indexOf("/api/")===0){o=Object.assign({},o);var h=new Headers(o.headers||(typeof i==="object"&&i.headers)||undefined);h.set("X-DBML-Token",t);o.headers=h}return F.call(this,i,o)}}catch(e){}})();"#;

/// Insere o shim com `nonce` logo após `<head>` (e, na demo pública, a meta `dbml-mode=demo` que o
/// canvas lê para trocar o aviso de desconexão e guardar rascunho local); devolve o HTML intacto se
/// não houver `<head>`.
fn inject_token_shim(html: &[u8], nonce: &str, demo: bool) -> Vec<u8> {
    let text = String::from_utf8_lossy(html);
    match text.find(HEAD_OPEN_TAG) {
        Some(at) => {
            let at = at + HEAD_OPEN_TAG.len();
            let meta = if demo { DEMO_META_TAG } else { "" };
            format!(
                "{}{meta}<script nonce=\"{nonce}\">{TOKEN_SHIM_BODY}</script>{}",
                &text[..at],
                &text[at..]
            )
            .into_bytes()
        }
        None => html.to_vec(),
    }
}

fn csp_header(nonce: &str) -> String {
    format!("{CSP_PREFIX}{nonce}{CSP_SUFFIX}")
}

fn format_etag(sha256: &[u8; 32]) -> String {
    let mut out = String::with_capacity(ETAG_HEADER_CAPACITY);
    out.push('"');
    for b in sha256 {
        let _ = write!(out, "{b:02x}");
    }
    out.push('"');
    out
}

fn if_none_match_hits(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|raw| raw.split(',').any(|tag| tag.trim() == etag))
}

fn cache_control_for(path: &str) -> &'static str {
    if path.starts_with(IMMUTABLE_ASSETS_PREFIX) {
        CACHE_CONTROL_IMMUTABLE
    } else {
        CACHE_CONTROL_NO_CACHE
    }
}

fn html_response(html: &[u8], demo: bool) -> Response {
    let nonce = crate::state::generate_token();
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, CONTENT_TYPE_HTML)
        .header(header::CONTENT_SECURITY_POLICY, csp_header(&nonce))
        .header(header::CACHE_CONTROL, CACHE_CONTROL_NO_CACHE)
        .header(header::X_CONTENT_TYPE_OPTIONS, HEADER_NOSNIFF)
        .header(header::X_FRAME_OPTIONS, HEADER_FRAME_DENY)
        .header(header::REFERRER_POLICY, HEADER_REFERRER_NO_REFERRER)
        .body(Body::from(inject_token_shim(html, &nonce, demo)))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

pub async fn static_handler(uri: axum::http::Uri, headers: HeaderMap) -> Response {
    static_response(&uri, &headers, false)
}

/// Como [`static_handler`], marcando o `index.html` como demo pública (`--public-demo`).
pub async fn demo_static_handler(uri: axum::http::Uri, headers: HeaderMap) -> Response {
    static_response(&uri, &headers, true)
}

fn static_response(uri: &axum::http::Uri, headers: &HeaderMap, demo: bool) -> Response {
    let mut path = uri.path().trim_start_matches('/').to_string();
    if path.is_empty() {
        path = INDEX_HTML_PATH.to_string();
    }

    if path == INDEX_HTML_PATH {
        return html_response(&index_html(), demo);
    }

    let Some(content) = WebAssets::get(&path) else {
        if path.starts_with(API_PATH_PREFIX) || path == API_PATH_ROOT {
            return StatusCode::NOT_FOUND.into_response();
        }
        // Fallback para index.html (SPA routing)
        return html_response(&index_html(), demo);
    };
    let etag = format_etag(&content.metadata.sha256_hash());
    let cache_control = cache_control_for(&path);
    if if_none_match_hits(headers, &etag) {
        return Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(header::ETAG, etag)
            .header(header::CACHE_CONTROL, cache_control)
            .body(Body::empty())
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    }
    let mime = mime_guess::from_path(&path).first_or_octet_stream();
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime.as_ref())
        .header(header::ETAG, etag)
        .header(header::CACHE_CONTROL, cache_control)
        .header(header::X_CONTENT_TYPE_OPTIONS, HEADER_NOSNIFF)
        .header(header::X_FRAME_OPTIONS, HEADER_FRAME_DENY)
        .header(header::REFERRER_POLICY, HEADER_REFERRER_NO_REFERRER)
        .body(Body::from(content.data))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_response_sets_csp_nonce_and_security_headers() {
        let resp = html_response(
            b"<!doctype html><html><head></head><body></body></html>",
            false,
        );
        assert_eq!(resp.status(), StatusCode::OK);
        let headers = resp.headers();
        assert_eq!(
            headers
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        assert_eq!(
            headers
                .get(header::X_FRAME_OPTIONS)
                .and_then(|v| v.to_str().ok()),
            Some("DENY")
        );
        let csp = headers
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok())
            .expect("CSP header must be present");
        assert!(csp.contains("script-src 'self' 'nonce-"), "{csp}");
        assert!(csp.contains("'wasm-unsafe-eval'"), "{csp}");
        assert!(csp.contains("frame-ancestors 'none'"), "{csp}");
    }

    async fn index_body(demo: bool) -> String {
        let uri: axum::http::Uri = "/".parse().unwrap();
        let resp = if demo {
            demo_static_handler(uri, HeaderMap::new()).await
        } else {
            static_handler(uri, HeaderMap::new()).await
        };
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    #[tokio::test]
    async fn demo_marks_index_html_with_demo_meta() {
        assert!(index_body(true).await.contains(DEMO_META_TAG));
    }

    #[tokio::test]
    async fn regular_index_html_has_no_demo_meta() {
        assert!(!index_body(false).await.contains(DEMO_META_TAG));
    }

    #[test]
    fn token_shim_never_puts_token_in_websocket_or_query() {
        assert!(TOKEN_SHIM_BODY.contains("history.replaceState"));
        assert!(TOKEN_SHIM_BODY.contains("sessionStorage"));
        assert!(TOKEN_SHIM_BODY.contains("__DBML_TOKEN__"));
        assert!(TOKEN_SHIM_BODY.contains("X-DBML-Token"));
        assert!(!TOKEN_SHIM_BODY.contains("WebSocket"));
        assert!(!TOKEN_SHIM_BODY.contains("searchParams.set"));
    }

    #[tokio::test]
    async fn static_assets_emit_etag_cache_control_and_304() {
        // Com o bundle gerado, um asset com hash (imutável); sem ele, o favicon versionado.
        let asset_path = WebAssets::iter()
            .find(|p| p.starts_with(IMMUTABLE_ASSETS_PREFIX))
            .or_else(|| WebAssets::iter().find(|p| p.as_ref() != INDEX_HTML_PATH))
            .expect("crates/cli/web must hold at least the committed favicon")
            .into_owned();
        let uri: axum::http::Uri = format!("/{asset_path}").parse().unwrap();
        let resp = static_handler(uri.clone(), HeaderMap::new()).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let etag = resp
            .headers()
            .get(header::ETAG)
            .and_then(|v| v.to_str().ok())
            .expect("ETag header must be present")
            .to_owned();
        assert_eq!(
            resp.headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some(cache_control_for(&asset_path))
        );
        let mut req_headers = HeaderMap::new();
        req_headers.insert(header::IF_NONE_MATCH, etag.parse().unwrap());
        let not_modified = static_handler(uri, req_headers).await;
        assert_eq!(not_modified.status(), StatusCode::NOT_MODIFIED);
    }
}
