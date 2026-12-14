//! Error API seragam: semua kegagalan keluar sebagai envelope
//! `{ "success": false, "error": { "code", "message", "details"? } }`.
//!
//! Handler cukup mengembalikan `ApiResult<T>` dan memakai operator `?`
//! dengan konstruktor di sini, misalnya
//! `return Err(ApiError::not_found("item not found"))`.
//!
//! Untuk loader/router:
//! - [`not_found_handler`] sebagai `Router::fallback(...)` (404).
//! - [`method_not_allowed_handler`] untuk `MethodRouter::fallback(...)`
//!   per path dengan daftar Allow yang sudah diketahui saat registrasi.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;
use serde_json::{json, Value};

use crate::plugins::params::HttpMethod;

pub type ApiResult<T> = Result<T, ApiError>;

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: String,
    pub message: String,
    pub details: Option<Value>,
    /// Method yang diizinkan untuk respons 405; dirender sebagai header
    /// `Allow`. Kosong untuk error lain.
    pub allow: Vec<HttpMethod>,
}

impl ApiError {
    pub fn new(status: StatusCode, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status,
            code: code.into(),
            message: message.into(),
            details: None,
            allow: Vec::new(),
        }
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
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
            details: Some(json!({ "allow": allow_names })),
            allow: deduped,
        }
    }

    /// 409 — konflik state, mis. resource sudah ada.
    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, "CONFLICT", message)
    }

    /// 422 — body/query lolos parsing tapi gagal validasi semantik.
    pub fn validation(message: impl Into<String>) -> Self {
        Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "VALIDATION_ERROR",
            message,
        )
    }

    /// 500 — kesalahan internal. Pesan asli hanya ditulis ke log server
    /// (log server), respons ke client selalu generik agar detail internal
    /// (query, path file, dsb.) tidak bocor.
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
                details: self.details.as_ref(),
            },
        };
        let mut response = (self.status, Json(envelope)).into_response();
        if !self.allow.is_empty() {
            if let Ok(value) = HeaderValue::from_str(&allow_header_value(&self.allow)) {
                response.headers_mut().insert(header::ALLOW, value);
            }
        }
        response
    }
}

/// Handler 404 untuk `Router::fallback(not_found_handler)`.
pub async fn not_found_handler() -> ApiError {
    ApiError::not_found("route not found")
}

/// Alias singkat [`not_found_handler`] untuk `Router::fallback(...)`.
pub async fn not_found() -> ApiError {
    not_found_handler().await
}

/// Buat handler 405 dengan daftar Allow tetap, untuk dipasang per path
/// oleh loader, mis.:
///
/// Loader memasangnya sekali per path setelah merge semua method path itu.
pub fn method_not_allowed_handler(
    allow: Vec<HttpMethod>,
) -> impl Fn() -> std::future::Ready<ApiError> + Clone + Send + Sync + 'static {
    move || std::future::ready(ApiError::method_not_allowed(&allow))
}
