//! Error API seragam: semua kegagalan keluar sebagai envelope
//! `{ "success": false, "error": { "code", "message", "details"? },
//! "meta": { "request_id" } }`. `meta.request_id` disuntikkan middleware
//! `request_id` (nilai yang sama dengan header `x-request-id`), sejajar
//! dengan `meta.request_id` pada envelope sukses; konstruktor di sini
//! tidak mengisinya karena id baru diketahui di middleware terluar.
//!
//! Handler cukup mengembalikan `ApiResult<T>` dan memakai operator `?`
//! dengan konstruktor di sini, misalnya
//! `return Err(ApiError::not_found("item not found"))`.
//!
//! Error validasi memakai [`ApiError::validation_fields`]: `details`
//! selalu berbentuk `{ "errors": [{field, code, message}] }` dan message
//! atas selalu `"validation failed"` (rincian per field ada di errors).
//!
//! Untuk loader/router:
//! - [`not_found_handler`] sebagai handler 404.
//! - [`method_not_allowed_handler`] untuk `MethodRouter::fallback(...)`
//!   per path dengan daftar Allow yang sudah diketahui saat registrasi.

use axum::http::{header, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;
use serde_json::{json, Value};

use crate::modules::validation::FieldError;
use crate::plugins::params::HttpMethod;

pub type ApiResult<T> = Result<T, ApiError>;

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: String,
    pub message: String,
    /// Di-box supaya `ApiError` tetap kecil sebagai varian `Err`
    /// (clippy::result_large_err); detail hanya ada pada sebagian error.
    pub details: Option<Box<Value>>,
    /// Method yang diizinkan untuk respons 405; dirender sebagai header
    /// `Allow`. Kosong untuk error lain.
    pub allow: Vec<HttpMethod>,
    /// Header tambahan yang ikut dirender, mis. `Retry-After` dan
    /// `X-RateLimit-*` pada 429, `Retry-After` pada 503.
    pub headers: Vec<(HeaderName, HeaderValue)>,
}

impl ApiError {
    pub fn new(status: StatusCode, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status,
            code: code.into(),
            message: message.into(),
            details: None,
            allow: Vec::new(),
            headers: Vec::new(),
        }
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(Box::new(details));
        self
    }

    /// Tambah satu header respons. Nilai yang tidak valid sebagai header
    /// value diabaikan (error tetap dirender tanpa header itu).
    pub fn with_header(mut self, name: HeaderName, value: impl AsRef<str>) -> Self {
        if let Ok(value) = HeaderValue::from_str(value.as_ref()) {
            self.headers.push((name, value));
        }
        self
    }

    /// 400 — request tidak valid secara umum.
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "BAD_REQUEST", message)
    }

    /// 404 — resource/route tidak ditemukan.
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "NOT_FOUND", message)
    }

    /// 405 — method tidak didukung pada path ini. Header `Allow` diisi
    /// dari `allow` (deduplikasi, urutan dipertahankan) dan daftar yang
    /// sama disertakan di `details.allow`.
    pub fn method_not_allowed(allow: &[HttpMethod]) -> Self {
        let mut deduped: Vec<HttpMethod> = Vec::new();
        for method in allow {
            if !deduped.contains(method) {
                deduped.push(*method);
            }
        }
        let allow_names: Vec<&str> = deduped.iter().map(|m| m.as_str()).collect();
        Self {
            status: StatusCode::METHOD_NOT_ALLOWED,
            code: "METHOD_NOT_ALLOWED".to_string(),
            message: "method not allowed".to_string(),
            details: Some(Box::new(json!({ "allow": allow_names }))),
            allow: deduped,
            headers: Vec::new(),
        }
    }

    /// 504 — request melewati batas waktu global server. Ini kegagalan
    /// di sisi gateway/server menyelesaikan request tepat waktu, bukan
    /// 408 (client terlalu lama mengirim request), jadi status dan
    /// code-nya `504 GATEWAY_TIMEOUT`.
    pub fn gateway_timeout() -> Self {
        Self::new(
            StatusCode::GATEWAY_TIMEOUT,
            "GATEWAY_TIMEOUT",
            "gateway timeout",
        )
    }

    /// 409 — konflik state, mis. resource sudah ada.
    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, "CONFLICT", message)
    }

    /// 413 — body request terlalu besar.
    pub fn payload_too_large() -> Self {
        Self::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "PAYLOAD_TOO_LARGE",
            "request body is too large",
        )
    }

    /// 415 — Content-Type bukan `application/json`.
    pub fn unsupported_media_type() -> Self {
        Self::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "UNSUPPORTED_MEDIA_TYPE",
            "content-type must be application/json",
        )
    }

    /// 422 — body/query lolos parsing tapi gagal validasi semantik.
    /// Untuk rincian per field pakai [`ApiError::validation_fields`].
    pub fn validation(message: impl Into<String>) -> Self {
        Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "VALIDATION_ERROR",
            message,
        )
    }

    /// 422 validasi dengan rincian per field:
    /// `details.errors = [{field, code, message}]`, message atas
    /// `"validation failed"`.
    pub fn validation_fields(errors: Vec<FieldError>) -> Self {
        Self::validation_fields_with(
            StatusCode::UNPROCESSABLE_ENTITY,
            "VALIDATION_ERROR",
            "validation failed",
            errors,
        )
    }

    /// Seperti [`ApiError::validation_fields`] tapi status, code, dan
    /// message atas pilihan pemanggil (mis. 400 `INVALID_QUERY` untuk
    /// query, 400 `INVALID_JSON` untuk sintaks body). Bentuk `details`
    /// tetap `{ "errors": [...] }`.
    pub fn validation_fields_with(
        status: StatusCode,
        code: impl Into<String>,
        message: impl Into<String>,
        errors: Vec<FieldError>,
    ) -> Self {
        Self::new(status, code, message).with_details(json!({ "errors": errors }))
    }

    /// 429 — rate limit tercapai. `details` membawa
    /// `{retry_after_seconds, limit, window_seconds}` dan header
    /// `Retry-After` + `X-RateLimit-*` ikut dirender.
    pub fn rate_limited(
        retry_after_seconds: u64,
        limit: u32,
        remaining: u32,
        reset_epoch_seconds: u64,
    ) -> Self {
        Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            "RATE_LIMITED",
            "rate limit exceeded, retry later",
        )
        .with_details(json!({
            "retry_after_seconds": retry_after_seconds,
            "limit": limit,
            "window_seconds": 60,
        }))
        .with_header(header::RETRY_AFTER, retry_after_seconds.to_string())
        .with_header(
            HeaderName::from_static("x-ratelimit-limit"),
            limit.to_string(),
        )
        .with_header(
            HeaderName::from_static("x-ratelimit-remaining"),
            remaining.to_string(),
        )
        .with_header(
            HeaderName::from_static("x-ratelimit-reset"),
            reset_epoch_seconds.to_string(),
        )
    }

    /// 503 — server sibuk (batas konkurensi tercapai), coba lagi nanti.
    pub fn service_busy() -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "SERVICE_BUSY",
            "server is busy, retry later",
        )
        .with_details(json!({ "retry_after_seconds": 1 }))
        .with_header(header::RETRY_AFTER, "1")
    }

    /// 500 — kesalahan internal. Pesan asli hanya ditulis ke log server,
    /// respons ke client selalu generik agar detail internal (query,
    /// path file, dsb.) tidak bocor.
    pub fn internal(message: impl Into<String>) -> Self {
        let message = message.into();
        tracing::error!(error = %message, "internal api error");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "INTERNAL_ERROR",
            "internal server error",
        )
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} {}: {}",
            self.status.as_u16(),
            self.code,
            self.message
        )
    }
}

impl std::error::Error for ApiError {}

/// Nilai header `Allow`, mis. `"GET, POST"`. String kosong bila `allow`
/// kosong.
pub fn allow_header_value(allow: &[HttpMethod]) -> String {
    allow
        .iter()
        .map(|m| m.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Serialize)]
struct ErrorEnvelope<'a> {
    success: bool,
    error: ErrorBody<'a>,
}

#[derive(Serialize)]
struct ErrorBody<'a> {
    code: &'a str,
    message: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    details: Option<&'a Value>,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let envelope = ErrorEnvelope {
            success: false,
            error: ErrorBody {
                code: &self.code,
                message: &self.message,
                details: self.details.as_deref(),
            },
        };
        let mut response = (self.status, Json(envelope)).into_response();
        if !self.allow.is_empty() {
            if let Ok(value) = HeaderValue::from_str(&allow_header_value(&self.allow)) {
                response.headers_mut().insert(header::ALLOW, value);
            }
        }
        for (name, value) in self.headers {
            response.headers_mut().insert(name, value);
        }
        response
    }
}

/// Handler 404 untuk route API yang tidak dikenal.
pub async fn not_found_handler() -> ApiError {
    ApiError::not_found("route not found")
}

/// Alias singkat [`not_found_handler`].
pub async fn not_found() -> ApiError {
    not_found_handler().await
}

/// Buat handler 405 dengan daftar Allow tetap, untuk dipasang per path
/// oleh loader. Loader memasangnya sekali per path setelah merge semua
/// method path itu.
pub fn method_not_allowed_handler(
    allow: Vec<HttpMethod>,
) -> impl Fn() -> std::future::Ready<ApiError> + Clone + Send + Sync + 'static {
    move || std::future::ready(ApiError::method_not_allowed(&allow))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;

    #[tokio::test]
    async fn validation_fields_render_errors_array() {
        let err = ApiError::validation_fields(vec![FieldError::new(
            "name",
            "REQUIRED",
            "name is required",
        )]);
        assert_eq!(err.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(err.message, "validation failed");
        let response = err.into_response();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let value: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["success"], json!(false));
        assert_eq!(value["error"]["code"], json!("VALIDATION_ERROR"));
        assert_eq!(
            value["error"]["details"]["errors"][0]["field"],
            json!("name")
        );
        assert_eq!(
            value["error"]["details"]["errors"][0]["code"],
            json!("REQUIRED")
        );
    }

    #[test]
    fn gateway_timeout_is_504_not_408() {
        let err = ApiError::gateway_timeout();
        assert_eq!(err.status, StatusCode::GATEWAY_TIMEOUT);
        assert_eq!(err.code, "GATEWAY_TIMEOUT");
    }

    #[test]
    fn rate_limited_carries_headers_and_details() {
        let response = ApiError::rate_limited(7, 60, 0, 1_700_000_000).into_response();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers().get(header::RETRY_AFTER).unwrap(), "7");
        assert_eq!(response.headers().get("x-ratelimit-limit").unwrap(), "60");
        assert_eq!(
            response.headers().get("x-ratelimit-remaining").unwrap(),
            "0"
        );
        assert_eq!(
            response.headers().get("x-ratelimit-reset").unwrap(),
            "1700000000"
        );
    }
}
