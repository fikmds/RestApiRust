//! Extractor tervalidasi: rejection selalu envelope [`ApiError`] yang
//! seragam dengan `details.errors = [{field, code, message}]`, bukan
//! body teks polos bawaan axum dan bukan `details.reason`.
//!
//! - [`ValidatedBody<T>`]: Content-Type harus `application/json`
//!   (parameter seperti `charset` boleh; `application/*+json` diterima),
//!   selain itu 415. Body dibaca lewat extractor `Bytes` sehingga
//!   `DefaultBodyLimit` konfigurasi berlaku (413 bila terlalu besar).
//!   Sintaks JSON rusak -> 400 `INVALID_JSON` (field `body`). Key JSON
//!   duplikat (di level mana pun) -> `DUPLICATE_FIELD`. Setelah itu
//!   `T::from_value` mengumpulkan error field; ada error -> 422
//!   `VALIDATION_ERROR`.
//! - [`ValidatedQuery<T>`]: query di-parse menjadi pasangan key/value
//!   ter-decode (duplikat dipertahankan), lalu `T::from_pairs`
//!   mengumpulkan error; ada error -> 400 `INVALID_QUERY`. Error key
//!   tak dikenal/duplikat dari middleware query guard
//!   ([`QueryGuardErrors`]) digabungkan ke agregator yang sama, jadi
//!   `?page=0&per_page=9999&foo=1` melaporkan ketiga masalahnya dalam
//!   satu respons, bukan hanya `foo`.
//! - [`ValidatedPath<T>`]: seperti `Path<T>` axum, rejection dipetakan
//!   ke 400 `INVALID_PATH` dengan errors[]. Handler yang butuh pesan
//!   path lebih spesifik bisa parse manual (mis.
//!   [`crate::modules::validation::parse_path_id`]).
//!
//! Alasan mentah dari parser tidak pernah dikirim ke client; ia hanya
//! ditulis ke log server pada level debug.

use std::collections::HashSet;
use std::fmt;
use std::ops::Deref;

use axum::body::Bytes;
use axum::extract::{FromRequest, FromRequestParts, Path, Request};
use axum::http::{header, request::Parts, StatusCode};
use axum::response::IntoResponse;
use serde::de::{DeserializeOwned, MapAccess, SeqAccess, Visitor};
use serde::Deserialize;
use serde_json::{Map, Number, Value};

use crate::modules::error::ApiError;
use crate::modules::state::AppState;
use crate::modules::validation::{
    parse_query_pairs, FieldError, QueryGuardErrors, ValidateBody, ValidateQuery, ValidationErrors,
};

/// Body JSON tervalidasi. Pemakaian:
/// `ValidatedBody(payload): ValidatedBody<CreateItem>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValidatedBody<T>(pub T);

/// Alias nama lama [`ValidatedBody`].
pub type ValidatedJson<T> = ValidatedBody<T>;

impl<T> ValidatedBody<T> {
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T> Deref for ValidatedBody<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

/// Apakah nilai Content-Type adalah JSON (`application/json` dengan
/// parameter opsional, atau `application/<vendor>+json`)?
fn is_json_content_type(value: Option<&str>) -> bool {
    let Some(value) = value else {
        return false;
    };
    let essence = value.split(';').next().unwrap_or("").trim();
    essence.eq_ignore_ascii_case("application/json")
        || (essence
            .get(.."application/".len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("application/"))
            && essence.to_ascii_lowercase().ends_with("+json"))
}

impl<S, T> FromRequest<S> for ValidatedBody<T>
where
    T: ValidateBody,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        let content_type = request
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok());
        if !is_json_content_type(content_type) {
            return Err(ApiError::validation_fields_with(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "UNSUPPORTED_MEDIA_TYPE",
                "content-type must be application/json",
                vec![FieldError::new(
                    "content-type",
                    "INVALID_VALUE",
                    "content-type must be application/json",
                )],
            ));
        }

        // Bytes menghormati DefaultBodyLimit dari konfigurasi.
        let bytes = Bytes::from_request(request, state)
            .await
            .map_err(|rejection| {
                let status = rejection.into_response().status();
                if status == StatusCode::PAYLOAD_TOO_LARGE {
                    ApiError::validation_fields_with(
                        StatusCode::PAYLOAD_TOO_LARGE,
                        "PAYLOAD_TOO_LARGE",
                        "request body is too large",
                        vec![FieldError::new(
                            "body",
                            "TOO_LONG",
                            "request body is too large",
                        )],
                    )
                } else {
                    ApiError::internal(format!("failed to read request body (status {status})"))
                }
            })?;

        let (value, duplicate_errors) = parse_json_body(&bytes).map_err(|err| {
            tracing::debug!(error = %err, "invalid JSON request body");
            ApiError::validation_fields_with(
                StatusCode::BAD_REQUEST,
                "INVALID_JSON",
                "request body is not valid JSON",
                vec![FieldError::new(
                    "body",
                    "INVALID_JSON",
                    "request body is not valid JSON",
                )],
            )
        })?;

        let mut errors = ValidationErrors::new();
        errors.extend(duplicate_errors);
        let payload = T::from_value(value, &mut errors);
        errors.finish_with(Self(payload))
    }
}

/// Query tervalidasi. Pemakaian:
/// `ValidatedQuery(q): ValidatedQuery<ListParams>`.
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

// State sengaja `AppState` (bukan generik): validasi query butuh batas
// konfigurasi instance (`limits.max_per_page`) untuk agregasi error.
impl<T> FromRequestParts<AppState> for ValidatedQuery<T>
where
    T: ValidateQuery,
{
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let pairs = parse_query_pairs(parts.uri.query())
            .map_err(|errors| errors.into_api_error(StatusCode::BAD_REQUEST, "INVALID_QUERY"))?;
        let mut errors = ValidationErrors::new();
        let query = T::from_pairs(&pairs, &mut errors);
        query.check_limits(state.limits.max_per_page, &mut errors);
        // Error key dari query guard (unknown/duplicate) ikut satu
        // respons dengan error nilai di atas; yang sudah dilaporkan
        // `from_pairs` sendiri tidak didobelkan.
        if let Some(guard_errors) = parts
            .extensions
            .get::<QueryGuardErrors>()
            .and_then(|guard| guard.take())
        {
            errors.extend_guard_errors(guard_errors);
        }
        if errors.is_empty() {
            Ok(Self(query))
        } else {
            Err(errors.into_api_error(StatusCode::BAD_REQUEST, "INVALID_QUERY"))
        }
    }
}

/// Path param tervalidasi (rejection jadi envelope errors[]).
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
            Err(rejection) => {
                let status = rejection.into_response().status();
                if status.is_server_error() {
                    Err(ApiError::internal(format!(
                        "path extractor rejection (status {status})"
                    )))
                } else {
                    Err(ApiError::validation_fields_with(
                        StatusCode::BAD_REQUEST,
                        "INVALID_PATH",
                        "path parameters are invalid",
                        vec![FieldError::new(
                            "path",
                            "INVALID_PATH",
                            "path parameters are invalid",
                        )],
                    ))
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Parse JSON dengan deteksi key duplikat
// ---------------------------------------------------------------------------

/// Parse body JSON menjadi [`Value`] sambil mencatat key object yang
/// duplikat di level mana pun. `serde_json::Value` biasa diam-diam
/// menimpa key duplikat dengan nilai terakhir; di sini duplikat adalah
/// error validasi `DUPLICATE_FIELD` (nilai terakhir tetap dipertahankan
/// di `Value` supaya validasi field lain tetap bisa jalan).
fn parse_json_body(bytes: &[u8]) -> Result<(Value, Vec<FieldError>), serde_json::Error> {
    let checked: CheckedValue = serde_json::from_slice(bytes)?;
    let errors = checked
        .duplicates
        .into_iter()
        .map(|field| {
            let message = format!("duplicate field {field:?}");
            FieldError::new(field, "DUPLICATE_FIELD", message)
        })
        .collect();
    Ok((checked.value, errors))
}

struct CheckedValue {
    value: Value,
    /// Path key duplikat, mis. `name`, `address.city`, `tags[0].id`.
    duplicates: Vec<String>,
}

impl CheckedValue {
    fn leaf(value: Value) -> Self {
        Self {
            value,
            duplicates: Vec::new(),
        }
    }
}

fn join_path(parent: &str, child: &str) -> String {
    if parent.is_empty() {
        child.to_string()
    } else if child.starts_with('[') {
        format!("{parent}{child}")
    } else {
        format!("{parent}.{child}")
    }
}

impl<'de> Deserialize<'de> for CheckedValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_any(CheckedVisitor)
    }
}

struct CheckedVisitor;

impl<'de> Visitor<'de> for CheckedVisitor {
    type Value = CheckedValue;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("any JSON value")
    }

    fn visit_bool<E>(self, value: bool) -> Result<CheckedValue, E> {
        Ok(CheckedValue::leaf(Value::Bool(value)))
    }

    fn visit_i64<E>(self, value: i64) -> Result<CheckedValue, E> {
        Ok(CheckedValue::leaf(Value::Number(Number::from(value))))
    }

    fn visit_u64<E>(self, value: u64) -> Result<CheckedValue, E> {
        Ok(CheckedValue::leaf(Value::Number(Number::from(value))))
    }

    fn visit_f64<E>(self, value: f64) -> Result<CheckedValue, E> {
        Ok(CheckedValue::leaf(
            Number::from_f64(value).map_or(Value::Null, Value::Number),
        ))
    }

    fn visit_str<E>(self, value: &str) -> Result<CheckedValue, E>
    where
        E: serde::de::Error,
    {
        Ok(CheckedValue::leaf(Value::String(value.to_string())))
    }

    fn visit_string<E>(self, value: String) -> Result<CheckedValue, E> {
        Ok(CheckedValue::leaf(Value::String(value)))
    }

    fn visit_unit<E>(self) -> Result<CheckedValue, E> {
        Ok(CheckedValue::leaf(Value::Null))
    }

    fn visit_seq<A>(self, mut seq: A) -> Result<CheckedValue, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut items = Vec::new();
        let mut duplicates = Vec::new();
        let mut index = 0usize;
        while let Some(element) = seq.next_element::<CheckedValue>()? {
            let prefix = format!("[{index}]");
            duplicates.extend(
                element
                    .duplicates
                    .into_iter()
                    .map(|path| join_path(&prefix, &path)),
            );
            items.push(element.value);
            index += 1;
        }
        Ok(CheckedValue {
            value: Value::Array(items),
            duplicates,
        })
    }

    fn visit_map<A>(self, mut map: A) -> Result<CheckedValue, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut object = Map::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut duplicates = Vec::new();
        while let Some((key, element)) = map.next_entry::<String, CheckedValue>()? {
            if !seen.insert(key.clone()) {
                duplicates.push(key.clone());
            }
            duplicates.extend(
                element
                    .duplicates
                    .into_iter()
                    .map(|path| join_path(&key, &path)),
            );
            object.insert(key, element.value);
        }
        Ok(CheckedValue {
            value: Value::Object(object),
            duplicates,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn content_type_rules() {
        assert!(is_json_content_type(Some("application/json")));
        assert!(is_json_content_type(Some(
            "application/json; charset=utf-8"
        )));
        assert!(is_json_content_type(Some("Application/JSON")));
        assert!(is_json_content_type(Some("application/vnd.api+json")));
        assert!(!is_json_content_type(Some("text/plain")));
        assert!(!is_json_content_type(Some("application/jsonx")));
        assert!(!is_json_content_type(None));
    }

    #[test]
    fn duplicate_keys_detected_at_any_depth() {
        let (value, errors) =
            parse_json_body(br#"{"name":"a","name":"b","tags":[{"id":1,"id":2}]}"#).unwrap();
        // Nilai terakhir dipertahankan, tapi duplikat dilaporkan.
        assert_eq!(value["name"], json!("b"));
        let fields: Vec<&str> = errors.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(fields, vec!["name", "tags[0].id"]);
        assert!(errors.iter().all(|e| e.code == "DUPLICATE_FIELD"));
    }

    #[test]
    fn syntax_error_and_scalars() {
        assert!(parse_json_body(b"{bukan json").is_err());
        assert!(parse_json_body(b"").is_err());
        let (value, errors) = parse_json_body(b"[1, 2.5, null, true]").unwrap();
        assert_eq!(value, json!([1, 2.5, null, true]));
        assert!(errors.is_empty());
    }
}
