//! Middleware core: `x-request-id`, header keamanan, pengosongan body
//! HEAD, dan query guard.
//!
//! Urutan layer di `build_app_with_config` (luar ke dalam):
//! request_id -> security_headers -> head_strip -> body guard ->
//! rate limit -> concurrency -> timeout -> trace -> catch panic ->
//! query guard -> handler. Dengan urutan ini respons 429/503/timeout/
//! panic tetap membawa `x-request-id` dan header keamanan, dan query
//! guard berjalan di dalam rate limit tepat sebelum handler.

use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::{to_bytes, Body};
use axum::extract::{Request, State};
use axum::http::{header, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::modules::error::ApiError;
use crate::modules::limit::is_api_path;
use crate::modules::registry::Registry;
use crate::modules::validation::{check_query_keys, parse_query_pairs, ValidationErrors};
use crate::plugins::params::{HttpMethod, ParamLocation};

/// Batas waktu request default (nilai efektif dari konfigurasi;
/// dipertahankan sebagai konstanta dokumentasi/kompatibilitas).
pub const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Batas konkurensi global default (nilai efektif dari konfigurasi).
pub const MAX_CONCURRENT_REQUESTS: usize = 32;

// ---------------------------------------------------------------------------
// x-request-id
// ---------------------------------------------------------------------------

pub const REQUEST_ID_HEADER: HeaderName = HeaderName::from_static("x-request-id");

const MAX_REQUEST_ID_LEN: usize = 128;

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Id request aktif, tersedia di extensions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestId(pub String);

impl std::fmt::Display for RequestId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn is_valid_request_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_REQUEST_ID_LEN
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
}

fn generate_request_id() -> String {
    let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
    let timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("req-{timestamp_ms:x}-{counter:x}")
}

/// Setiap respons membawa `x-request-id` unik untuk korelasi log.
/// Header dari client dihormati bila wajar (1..=128 karakter ASCII
/// alfanumerik atau `-_.:`); selain itu dibuat id baru. Id juga
/// disimpan di request extensions sebagai [`RequestId`].
pub async fn request_id(mut request: Request, next: Next) -> Response {
    let id = request
        .headers()
        .get(&REQUEST_ID_HEADER)
        .and_then(|value| value.to_str().ok())
        .filter(|value| is_valid_request_id(value))
        .map(str::to_string)
        .unwrap_or_else(generate_request_id);

    request.extensions_mut().insert(RequestId(id.clone()));

    let mut response = next.run(request).await;
    if let Ok(value) = HeaderValue::from_str(&id) {
        response.headers_mut().insert(REQUEST_ID_HEADER, value);
    }
    response
}

// ---------------------------------------------------------------------------
// Header keamanan
// ---------------------------------------------------------------------------

const CSP_HTML: &str = "default-src 'none'; script-src 'self'; style-src 'self'; \
    img-src 'self' data: https:; media-src 'self' https:; connect-src 'self'; base-uri 'none'; \
    form-action 'none'; frame-ancestors 'none'; object-src 'none'";
const CSP_JSON: &str = "default-src 'none'; sandbox; frame-ancestors 'none'";
const CSP_OTHER: &str = "default-src 'none'; frame-ancestors 'none'";
const PERMISSIONS_POLICY: &str =
    "camera=(), microphone=(), geolocation=(), payment=(), usb=(), interest-cohort=()";

/// Header keamanan dipaksa (insert, menimpa nilai handler) pada semua
/// respons. CSP berbeda untuk HTML (frontend boleh memuat script/style
/// sendiri) vs JSON (tidak boleh memuat apa pun); asset static lain
/// mendapat CSP minimal. `nosniff` selalu ada.
///
/// Cache: respons API selalu `no-store`. Respons non-API yang sudah
/// punya `Cache-Control` dari handler frontend (immutable asset /
/// no-cache index) tidak ditimpa; yang belum punya diberi `no-store`.
pub async fn security_headers(request: Request, next: Next) -> Response {
    let api = is_api_path(request.uri().path());
    let mut response = next.run(request).await;

    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let csp = if content_type.starts_with("text/html") {
        CSP_HTML
    } else if content_type.starts_with("application/json") {
        CSP_JSON
    } else {
        CSP_OTHER
    };

    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(csp),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static(PERMISSIONS_POLICY),
    );
    headers.insert(
        HeaderName::from_static("cross-origin-opener-policy"),
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static("same-origin"),
    );

    // API selalu no-store; non-API hanya bila belum ada Cache-Control
    // (mis. aset frontend ber-hash yang immutable tidak ditimpa).
    if api || !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

// ---------------------------------------------------------------------------
// HEAD strip
// ---------------------------------------------------------------------------

/// Kosongkan body respons HEAD sambil mempertahankan header-nya,
/// termasuk `Content-Length` dari respons GET yang setara. Bila handler
/// belum menyet `Content-Length`, body dibaca untuk menghitungnya lalu
/// dibuang.
pub async fn head_strip(request: Request, next: Next) -> Response {
    if request.method() != Method::HEAD {
        return next.run(request).await;
    }
    let response = next.run(request).await;
    let (mut parts, body) = response.into_parts();
    if !parts.headers.contains_key(header::CONTENT_LENGTH) {
        match to_bytes(body, usize::MAX).await {
            Ok(bytes) => {
                if let Ok(value) = HeaderValue::from_str(&bytes.len().to_string()) {
                    parts.headers.insert(header::CONTENT_LENGTH, value);
                }
            }
            Err(err) => {
                return ApiError::internal(format!("failed to read HEAD response body: {err}"))
                    .into_response();
            }
        }
    }
    Response::from_parts(parts, Body::empty())
}

// ---------------------------------------------------------------------------
// Query guard
// ---------------------------------------------------------------------------

/// Tolak query key tak dikenal / duplikat untuk endpoint API yang cocok
/// method+path-nya di registry, berdasarkan parameter `location=query`
/// di metadata endpoint. Ini menutup handler yang tidak memakai
/// extractor query (dan konsisten dengan yang memakai: extractor tetap
/// memvalidasi nilai). Path/method yang tidak cocok registry diteruskan
/// apa adanya ke handler 404/405 di dalam.
pub async fn query_guard(
    State(registry): State<Arc<Registry>>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    if !is_api_path(path) {
        return next.run(request).await;
    }
    let Ok(method) = HttpMethod::from_str(request.method().as_str()) else {
        return next.run(request).await;
    };
    let Some(endpoint) = registry.match_endpoint(method, path) else {
        return next.run(request).await;
    };
    let allowed: Vec<&str> = endpoint
        .params
        .iter()
        .filter(|param| param.location == ParamLocation::Query)
        .map(|param| param.name.as_str())
        .collect();

    let pairs = match parse_query_pairs(request.uri().query()) {
        Ok(pairs) => pairs,
        Err(errors) => {
            return errors
                .into_api_error(StatusCode::BAD_REQUEST, "INVALID_QUERY")
                .into_response();
        }
    };
    let mut errors = ValidationErrors::new();
    check_query_keys(&pairs, &allowed, &mut errors);
    if errors.is_empty() {
        next.run(request).await
    } else {
        errors
            .into_api_error(StatusCode::BAD_REQUEST, "INVALID_QUERY")
            .into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_incoming_request_id() {
        assert!(is_valid_request_id("abc-123_XYZ.1:2"));
        assert!(!is_valid_request_id(""));
        assert!(!is_valid_request_id("ada spasi"));
        assert!(!is_valid_request_id("emoji-\u{1f600}"));
        assert!(!is_valid_request_id(&"a".repeat(129)));
    }

    #[test]
    fn generated_ids_are_unique_and_valid() {
        let a = generate_request_id();
        let b = generate_request_id();
        assert_ne!(a, b);
        assert!(is_valid_request_id(&a));
    }
}
