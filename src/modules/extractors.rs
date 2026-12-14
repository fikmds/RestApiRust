//! Extractor tervalidasi: membungkus extractor bawaan axum, tapi
//! rejection-nya dipetakan ke envelope [`ApiError`] yang seragam
//! (bukan body teks polos bawaan axum).
//!
//! Pemetaan status/code:
//! - JSON syntax error -> 400 `INVALID_JSON`
//! - JSON data error (tipe/field salah) -> 422 `VALIDATION_ERROR`
//! - Content-Type bukan JSON -> 415 `UNSUPPORTED_MEDIA_TYPE`
//! - Body terlalu besar -> 413 `PAYLOAD_TOO_LARGE`
//! - Query tidak valid -> 400 `INVALID_QUERY`
//! - Path param tidak valid -> 400 `INVALID_PATH`
//! - Rejection 5xx (kesalahan konfigurasi server) -> 500 `INTERNAL_ERROR`
//!   dengan pesan generik; detail aslinya hanya masuk log server.
//!
//! Status asli rejection axum selalu dipertahankan. `message` selalu
//! generik; alasan spesifik dari parser (mis. field yang hilang) ada di
//! `details.reason`, dipotong maksimal 500 karakter.
//!
//! Pemakaian sama seperti extractor bawaan:
//! `ValidatedJson(payload): ValidatedJson<CreateItem>`,
//! `ValidatedQuery(q): ValidatedQuery<ListParams>`,
//! `ValidatedPath(id): ValidatedPath<u64>`.

use std::ops::Deref;

use axum::extract::{FromRequest, FromRequestParts, Json, Path, Query, Request};
use axum::http::{request::Parts, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::json;

use crate::modules::error::ApiError;

const MAX_REASON_LEN: usize = 500;

fn truncate_reason(reason: String) -> String {
    if reason.chars().count() <= MAX_REASON_LEN {
        reason
    } else {
        reason.chars().take(MAX_REASON_LEN).collect()
    }
}

/// Petakan rejection extractor ke ApiError. `code`/`message` dipilih dari
/// status asli rejection; status 5xx tidak pernah membocorkan `reason`
/// ke client.
fn map_rejection(status: StatusCode, reason: String, kind: &str) -> ApiError {
    if status.is_server_error() {
        return ApiError::internal(format!("{kind} extractor rejection: {reason}"));
    }
    let (code, message) = match (kind, status) {
        ("json", StatusCode::UNSUPPORTED_MEDIA_TYPE) => (
            "UNSUPPORTED_MEDIA_TYPE",
            "content-type must be application/json",
        ),
        ("json", StatusCode::UNPROCESSABLE_ENTITY) => {
            ("VALIDATION_ERROR", "request body failed validation")
        }
        ("json", StatusCode::PAYLOAD_TOO_LARGE) => {
            ("PAYLOAD_TOO_LARGE", "request body is too large")
        }
        ("json", _) => ("INVALID_JSON", "request body is not valid JSON"),
        ("query", _) => ("INVALID_QUERY", "query parameters are invalid"),
        ("path", _) => ("INVALID_PATH", "path parameters are invalid"),
        _ => ("BAD_REQUEST", "request is invalid"),
    };
    ApiError::new(status, code, message).with_details(json!({ "reason": truncate_reason(reason) }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValidatedJson<T>(pub T);

impl<T> ValidatedJson<T> {
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T> Deref for ValidatedJson<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<S, T> FromRequest<S> for ValidatedJson<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(request, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            Err(rejection) => Err(map_rejection(
                rejection.status(),
                rejection.body_text(),
                "json",
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValidatedQuery<T>(pub T);

impl<T> ValidatedQuery<T> {
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T> Deref for ValidatedQuery<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<S, T> FromRequestParts<S> for ValidatedQuery<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match Query::<T>::from_request_parts(parts, state).await {
            Ok(Query(value)) => Ok(Self(value)),
            Err(rejection) => Err(map_rejection(
                rejection.status(),
                rejection.body_text(),
                "query",
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValidatedPath<T>(pub T);

impl<T> ValidatedPath<T> {
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T> Deref for ValidatedPath<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<S, T> FromRequestParts<S> for ValidatedPath<T>
where
    T: DeserializeOwned + Send,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match Path::<T>::from_request_parts(parts, state).await {
            Ok(Path(value)) => Ok(Self(value)),
            Err(rejection) => Err(map_rejection(
                rejection.status(),
                rejection.body_text(),
                "path",
            )),
        }
    }
}
