//! Middleware `x-request-id`: setiap respons membawa header
//! `x-request-id` unik untuk korelasi log.
//!
//! Pasang dengan:
//! `Router::layer(axum::middleware::from_fn(crate::modules::middleware::request_id))`
//!
//! Header `x-request-id` dari client dihormati (diteruskan apa adanya)
//! bila wajar: 1..=128 karakter ASCII alfanumerik atau `-_.:` saja.
//! Selain itu dibuat id baru berbentuk `req-<timestamp_ms hex>-<counter hex>`
//! dari counter atomik proses + timestamp, tanpa crate uuid.
//! Id juga disimpan di request extensions sebagai [`RequestId`] supaya
//! handler bisa membacanya lewat `Extension<RequestId>`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::Request;
use axum::http::{header::HeaderName, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;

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

/// Batas waktu satu request. Handler yang melewati batas diputus dan
/// dijawab 408 dengan error envelope yang sama seperti error lain.
pub const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

pub async fn timeout(request: Request, next: Next) -> Response {
    match tokio::time::timeout(REQUEST_TIMEOUT, next.run(request)).await {
        Ok(response) => response,
        Err(_elapsed) => {
            use axum::response::IntoResponse;
            crate::modules::error::ApiError::new(
                axum::http::StatusCode::REQUEST_TIMEOUT,
                "REQUEST_TIMEOUT",
                "request timed out",
            )
            .into_response()
        }
    }
}

/// Header keamanan murah untuk respons API JSON: cegah MIME sniffing dan
/// jangan cache respons API (termasuk TRACE dan katalog endpoint).
pub async fn security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers
        .entry(axum::http::header::X_CONTENT_TYPE_OPTIONS)
        .or_insert(HeaderValue::from_static("nosniff"));
    headers
        .entry(axum::http::header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    response
}

/// Batas request bersamaan. Di atas batas ini request langsung dijawab
/// 503 envelope (bukan diantrekan tanpa batas), supaya banjir request
/// tidak menghabiskan CPU/memori proses yang berbagi mesin dengan
/// layanan lain.
pub const MAX_CONCURRENT_REQUESTS: usize = 64;

static REQUEST_SEMAPHORE: tokio::sync::Semaphore =
    tokio::sync::Semaphore::const_new(MAX_CONCURRENT_REQUESTS);

pub async fn concurrency_limit(request: Request, next: Next) -> Response {
    match REQUEST_SEMAPHORE.try_acquire() {
        Ok(_permit) => next.run(request).await,
        Err(_) => {
            use axum::response::IntoResponse;
            crate::modules::error::ApiError::new(
                axum::http::StatusCode::SERVICE_UNAVAILABLE,
                "SERVICE_BUSY",
                "server is busy, retry later",
            )
            .into_response()
        }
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
