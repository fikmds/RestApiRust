//! Shared helpers for the frontend and limits integration tests
//! (`tests/api.rs` keeps its own long-standing helpers).
//!
//! Core contract these helpers are written against (see
//! `src/modules/config.rs`, `src/modules/limit.rs`, `src/lib.rs`):
//! - `rust_axum_rest_api::build_app_with_config(Config) -> Router`
//! - `Config { host: String, port: u16, static_dir: Option<String>,
//!   limits: LimitConfig }`. `Config::default()` has
//!   `static_dir: None`, meaning the frontend directory is
//!   auto-discovered (`frontend/dist` relative to the CWD, then under
//!   each ancestor of the executable); tests that need a known dist
//!   pass `static_dir: Some(require_frontend_dist()...)` explicitly.
//! - `LimitConfig { rate_limit_enabled: bool, read_per_minute: u32,
//!   list_per_minute: u32, write_per_minute: u32,
//!   global_per_minute: u32, global_write_per_minute: u32,
//!   trusted_proxy_ips: Vec<IpAddr>, trust_proxy_hops: usize,
//!   max_body_bytes: usize, request_timeout_secs: u64,
//!   max_concurrent: usize, max_concurrent_per_ip: usize,
//!   max_concurrent_list: usize, max_items: usize,
//!   max_per_page: usize, max_tracked_ips: usize }`, also `Default`
//!   (read 1200 / list 300 / write 60 / global 6000 /
//!   global-write 300 per minute, 16 KiB body limit).

#![allow(dead_code)]

use std::net::SocketAddr;
use std::path::PathBuf;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, HeaderMap, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

/// Sends one request through `app` (cloned, sharing in-memory state) and
/// returns `(status, headers, raw body bytes)`. `payload` is
/// `(body_text, content_type)`; `peer` injects the `ConnectInfo`
/// extension a real TCP listener would provide (per-IP rate limiting).
pub async fn send_raw(
    app: &Router,
    method: &str,
    uri: &str,
    payload: Option<(String, &str)>,
    peer: Option<SocketAddr>,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut builder = Request::builder().method(method).uri(uri);
    let body = match payload {
        Some((text, content_type)) => {
            builder = builder.header(header::CONTENT_TYPE, content_type);
            Body::from(text)
        }
        None => Body::empty(),
    };
    let mut request = builder.body(body).expect("request must build");
    if let Some(peer) = peer {
        request.extensions_mut().insert(ConnectInfo(peer));
    }

    let response = app
        .clone()
        .oneshot(request)
        .await
        .expect("router must not fail at the service layer");
    let (parts, body) = response.into_parts();
    let bytes = body
        .collect()
        .await
        .expect("response body must collect")
        .to_bytes()
        .to_vec();
    (parts.status, parts.headers, bytes)
}

/// JSON variant of [`send_raw`]: empty body parses as `Value::Null`.
pub async fn request_json(
    app: &Router,
    method: &str,
    uri: &str,
    json_body: Option<Value>,
    peer: Option<SocketAddr>,
) -> (StatusCode, HeaderMap, Value) {
    let payload = json_body.map(|value| (value.to_string(), "application/json"));
    let (status, headers, bytes) = send_raw(app, method, uri, payload, peer).await;
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|err| panic!("response body must be JSON ({err}): {bytes:?}"))
    };
    (status, headers, body)
}

/// Asserts the standard error envelope and returns `error.code`.
pub fn assert_error_shape(body: &Value) -> String {
    assert_eq!(body["success"], serde_json::json!(false), "body: {body}");
    let error = body
        .get("error")
        .unwrap_or_else(|| panic!("error body needs `error`: {body}"));
    let code = error["code"]
        .as_str()
        .unwrap_or_else(|| panic!("error.code must be a string: {body}"));
    assert!(!code.is_empty(), "error.code must not be empty: {body}");
    let message = error["message"]
        .as_str()
        .unwrap_or_else(|| panic!("error.message must be a string: {body}"));
    assert!(
        !message.is_empty(),
        "error.message must not be empty: {body}"
    );
    code.to_string()
}

pub fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers
        .get(name)
        .unwrap_or_else(|| panic!("response must carry a {name} header: {headers:?}"))
        .to_str()
        .unwrap_or_else(|_| panic!("{name} header must be ASCII: {headers:?}"))
}

/// Locates the built frontend output. The coordinator builds the
/// frontend before `cargo test` on dekstop, so a missing dist is a setup
/// error: fail loudly with the paths that were checked instead of
/// asserting against a 503 and masking a broken build.
pub fn require_frontend_dist() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let candidates = [root.join("frontend/dist"), root.join("dist")];
    for candidate in &candidates {
        if candidate.join("index.html").is_file() {
            return candidate.clone();
        }
    }
    panic!(
        "frontend dist belum dibangun: index.html tidak ditemukan di {:?} \
         maupun {:?}. Build frontend dulu sebelum cargo test \
         (root GET / mengasumsikan dist ada).",
        candidates[0], candidates[1]
    );
}

/// Extracts the first hashed asset path (`/assets/<name>-<hash>.js|css`)
/// referenced by the index HTML, so cache tests follow whatever the
/// frontend build actually emitted.
pub fn hashed_asset_path(index_html: &str) -> String {
    for quote in ['"', '\''] {
        for part in index_html.split(quote) {
            let path = part.trim();
            if (path.starts_with("/assets/") || path.starts_with("assets/"))
                && (path.ends_with(".js") || path.ends_with(".css"))
            {
                let normalized = if path.starts_with('/') {
                    path.to_string()
                } else {
                    format!("/{path}")
                };
                assert!(
                    is_hashed_asset(&normalized),
                    "asset {normalized} referenced by index.html must carry a \
                     content hash in its filename"
                );
                return normalized;
            }
        }
    }
    panic!(
        "index.html tidak mereferensikan asset /assets/*.js|css; \
         frontend build harus menghasilkan hashed asset. HTML: {index_html:.500}"
    );
}

/// A hashed asset filename looks like `index-a1b2c3d4.js`: a `-` (or `.`)
/// followed by at least 6 hash characters before the extension.
pub fn is_hashed_asset(path: &str) -> bool {
    let file = path.rsplit('/').next().unwrap_or(path);
    let stem = file.rsplit_once('.').map_or(file, |(stem, _ext)| stem);
    match stem.rfind(['-', '.']) {
        Some(idx) => {
            let hash = &stem[idx + 1..];
            hash.len() >= 6
                && hash
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        }
        None => false,
    }
}

/// Parses `max-age=<seconds>` out of a Cache-Control header value.
pub fn cache_max_age(cache_control: &str) -> Option<u64> {
    cache_control.split(',').find_map(|directive| {
        directive
            .trim()
            .strip_prefix("max-age=")
            .and_then(|value| value.parse::<u64>().ok())
    })
}
