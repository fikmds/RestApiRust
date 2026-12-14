//! Handler HTTP plugin `items`: hanya urusan HTTP (parsing id path,
//! status, header, envelope). Logika + store ada di [`super::service`],
//! validasi body/query di [`super::types`] lewat extractor core.
//!
//! Id path diambil sebagai `Path<String>` dan diparsing manual supaya
//! id rusak (`abc`, `-1`, `0`, melebihi u64) menghasilkan 400 envelope
//! dengan `details.errors: [{field: "id", code: "INVALID_PATH", ...}]`,
//! bukan rejection extractor generik. Untuk HEAD, error tetap tanpa
//! body: hanya status + header `content-type`/`x-item-id` (middleware
//! core juga membuang body HEAD sebagai lapis kedua).
//!
//! Urutan validasi: extractor body/query core berjalan sebelum handler,
//! jadi body rusak (422) dilaporkan sebelum id path rusak (400) pada
//! PUT/PATCH; id rusak dengan body sah tetap 400.

use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

use crate::modules::error::{ApiError, ApiResult};
use crate::modules::extractors::{ValidatedBody, ValidatedQuery};
use crate::modules::response::{
    created, no_content, ok, options_response, paginated, SuccessEnvelope,
};
use crate::modules::state::AppState;

use super::service::{self, ServiceError};
use super::types::{CreateItem, Item, ListItemsQuery, PatchItem, ReplaceItem};
use super::{COLLECTION_PATH, ITEM_PATH};

/// Parse id path manual: integer positif u64. `abc`, `-1`, `0`, dan
/// angka melebihi u64 semuanya 400 `INVALID_PATH` dengan detail field.
fn parse_id(raw: &str) -> ApiResult<u64> {
    match raw.parse::<u64>() {
        Ok(id) if id > 0 => Ok(id),
        _ => Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "INVALID_PATH",
            "id must be a positive integer",
        )
        .with_details(json!({
            "errors": [{
                "field": "id",
                "code": "INVALID_PATH",
                "message": "id must be a positive integer",
            }],
        }))),
    }
}

/// Petakan kegagalan service ke status + envelope HTTP.
fn map_service_error(error: ServiceError) -> ApiError {
    match error {
        ServiceError::NotFound(id) => {
            ApiError::not_found(format!("item {id} not found")).with_details(json!({ "id": id }))
        }
        ServiceError::StoreFull { max } => ApiError::new(
            StatusCode::INSUFFICIENT_STORAGE,
            "STORE_FULL",
            format!("item store is full (max {max} items)"),
        ),
        // Error query semantik sekarang 400 (bukan 422), bentuk detail
        // sama dengan error query dari extractor core.
        ServiceError::InvalidQueryField {
            field,
            code,
            message,
        } => ApiError::new(
            StatusCode::BAD_REQUEST,
            "INVALID_QUERY",
            "query parameters are invalid",
        )
        .with_details(json!({
            "errors": [{ "field": field, "code": code, "message": message }],
        })),
        ServiceError::NoFields => {
            ApiError::validation("patch body must contain at least one field to update")
                .with_details(json!({
                    "errors": [{
                        "field": "body",
                        "code": "NO_FIELDS",
                        "message": "patch body must contain at least one field to update",
                    }],
                }))
        }
        ServiceError::Internal(message) => ApiError::internal(message),
    }
}

pub(crate) async fn list_items(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<ListItemsQuery>,
) -> ApiResult<Json<SuccessEnvelope<Vec<Item>>>> {
    let page = service::list(&state, &query)
        .await
        .map_err(map_service_error)?;
    Ok(paginated(page.items, page.page, page.per_page, page.total))
}

pub(crate) async fn create_item(
    State(state): State<AppState>,
    ValidatedBody(payload): ValidatedBody<CreateItem>,
) -> ApiResult<(StatusCode, HeaderMap, Json<SuccessEnvelope<Item>>)> {
    let item = service::create(&state, payload)
        .await
        .map_err(map_service_error)?;
    let location = format!("{COLLECTION_PATH}/{}", item.id);
    Ok(created(item, location))
}

pub(crate) async fn get_item(
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
) -> ApiResult<Json<SuccessEnvelope<Item>>> {
    let id = parse_id(&raw_id)?;
    let item = service::get(&state, id).await.map_err(map_service_error)?;
    Ok(ok(item))
}

pub(crate) async fn replace_item(
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
    ValidatedBody(payload): ValidatedBody<ReplaceItem>,
) -> ApiResult<Json<SuccessEnvelope<Item>>> {
    let id = parse_id(&raw_id)?;
    let item = service::replace(&state, id, payload)
        .await
        .map_err(map_service_error)?;
    Ok(ok(item))
}

pub(crate) async fn patch_item(
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
    ValidatedBody(payload): ValidatedBody<PatchItem>,
) -> ApiResult<Json<SuccessEnvelope<Item>>> {
    let id = parse_id(&raw_id)?;
    let item = service::patch(&state, id, payload)
        .await
        .map_err(map_service_error)?;
    Ok(ok(item))
}

pub(crate) async fn delete_item(
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
) -> ApiResult<StatusCode> {
    let id = parse_id(&raw_id)?;
    service::delete(&state, id)
        .await
        .map_err(map_service_error)?;
    Ok(no_content())
}

/// Header HEAD: `content-type` JSON + `x-item-id` (nilai mentah segmen
/// path bila tidak bisa diparsing, selama sah sebagai header value).
fn head_headers(raw_id: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    if let Ok(value) = HeaderValue::from_str(raw_id) {
        headers.insert("x-item-id", value);
    }
    headers
}

/// HEAD: header saja, tanpa body — termasuk untuk id rusak (400) dan
/// item tidak ada (404), bukan envelope error. Sukses membawa
/// `content-length` sebesar body envelope yang akan dikirim GET.
pub(crate) async fn head_item(
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
) -> Response {
    let headers = head_headers(&raw_id);
    let id = match parse_id(&raw_id) {
        Ok(id) => id,
        Err(_) => return (StatusCode::BAD_REQUEST, headers).into_response(),
    };
    match service::find(&state, id).await {
        Some(item) => {
            let body_len = serde_json::to_vec(&SuccessEnvelope::new(&item))
                .map(|bytes| bytes.len())
                .unwrap_or(0);
            let mut headers = headers;
            if let Ok(value) = HeaderValue::from_str(&body_len.to_string()) {
                headers.insert(header::CONTENT_LENGTH, value);
            }
            (StatusCode::OK, headers).into_response()
        }
        None => (StatusCode::NOT_FOUND, headers).into_response(),
    }
}

/// Respons OPTIONS dari registry (`methods_for_path`), bukan konstanta
/// manual, supaya `Allow` tidak bisa drift dari method yang benar-benar
/// terdaftar. `Accept-Patch: application/json` di koleksi maupun item:
/// PATCH parsial JSON diterima pada resource item.
fn options_for(state: &AppState, path: &str) -> Response {
    let mut response = options_response(&state.registry.methods_for_path(path));
    response
        .headers_mut()
        .insert("accept-patch", HeaderValue::from_static("application/json"));
    response
}

pub(crate) async fn options_collection(State(state): State<AppState>) -> Response {
    options_for(&state, COLLECTION_PATH)
}

pub(crate) async fn options_item(
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
) -> ApiResult<Response> {
    // Id rusak tetap 400; keberadaan item sengaja tidak diperiksa:
    // OPTIONS mendeskripsikan method pada template path, bukan state
    // resource saat ini.
    parse_id(&raw_id)?;
    Ok(options_for(&state, ITEM_PATH))
}
