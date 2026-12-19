//! Helper respons sukses seragam: `{ "success": true, "data": ... }`
//! dengan `meta` opsional. Middleware `request_id` selalu menggabungkan
//! `meta.request_id` (sama dengan header `x-request-id`) ke envelope
//! JSON API: `meta` yang sudah ada (mis. `meta.pagination` dari
//! [`paginated`]) dipertahankan, hanya kunci `request_id` yang
//! ditambah/ditimpa. Envelope error memakai tempat yang sama,
//! `meta.request_id` di level atas. Pengecualian: 204 No Content
//! memang tanpa body sama sekali (sesuai HTTP), jadi [`no_content`]
//! dan [`options_response`] tidak memakai envelope dan tidak membawa
//! `request_id` di body (header-nya tetap ada).

use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;
use serde_json::Value;

use crate::modules::error::allow_header_value;
use crate::plugins::params::HttpMethod;

#[derive(Debug, Clone, Serialize)]
pub struct SuccessEnvelope<T> {
    pub success: bool,
    pub data: T,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Value>,
}

impl<T> SuccessEnvelope<T> {
    pub fn new(data: T) -> Self {
        Self {
            success: true,
            data,
            meta: None,
        }
    }

    pub fn with_meta(data: T, meta: Value) -> Self {
        Self {
            success: true,
            data,
            meta: Some(meta),
        }
    }
}

/// 200 OK dengan envelope sukses.
pub fn ok<T: Serialize>(data: T) -> Json<SuccessEnvelope<T>> {
    Json(SuccessEnvelope::new(data))
}

/// 201 Created dengan header `Location` (path resource baru, mis.
/// `/items/42`). Location yang tidak valid sebagai header value diabaikan
/// headernya, respons tetap 201.
pub fn created<T: Serialize>(
    data: T,
    location: impl Into<String>,
) -> (StatusCode, HeaderMap, Json<SuccessEnvelope<T>>) {
    let mut headers = HeaderMap::new();
    if let Ok(value) = HeaderValue::from_str(&location.into()) {
        headers.insert(header::LOCATION, value);
    }
    (
        StatusCode::CREATED,
        headers,
        Json(SuccessEnvelope::new(data)),
    )
}

/// 204 No Content, tanpa body. Untuk DELETE yang berhasil, dsb.
pub fn no_content() -> StatusCode {
    StatusCode::NO_CONTENT
}

/// 200 OK untuk daftar terpaginasi:
/// `{ success, data, meta: { pagination: { page, per_page, total, total_pages } } }`.
///
/// `page`/`per_page` diteruskan apa adanya (normalisasi/clamp adalah
/// tanggung jawab handler); `total_pages` dihitung ceil(total/per_page),
/// dan 0 bila `per_page == 0` atau `total == 0`.
pub fn paginated<T: Serialize>(
    data: T,
    page: u64,
    per_page: u64,
    total: u64,
) -> Json<SuccessEnvelope<T>> {
    let total_pages = if per_page == 0 {
        0
    } else {
        total.div_ceil(per_page)
    };
    let meta = serde_json::json!({
        "pagination": {
            "page": page,
            "per_page": per_page,
            "total": total,
            "total_pages": total_pages,
        }
    });
    Json(SuccessEnvelope::with_meta(data, meta))
}

/// Respons OPTIONS: 204 dengan header `Allow` berisi method terdaftar
/// untuk path tersebut.
pub fn options_response(allow: &[HttpMethod]) -> Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    if !allow.is_empty() {
        if let Ok(value) = HeaderValue::from_str(&allow_header_value(allow)) {
            response.headers_mut().insert(header::ALLOW, value);
        }
    }
    response
}
