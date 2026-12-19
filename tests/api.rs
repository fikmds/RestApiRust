//! Integration tests for the full application router (`build_app()`).
//!
//! Written against the public contract:
//! - success envelope `{ success: true, data, meta: { request_id, ... } }`
//! - error envelope `{ success: false, error: { code, message, details? },
//!   meta: { request_id } }`, with `meta.request_id` equal to the
//!   `x-request-id` header
//! - CORS preflight on every `/api/*` path, per-route `Cache-Control`,
//!   and query errors aggregated across unknown/duplicate keys and
//!   invalid values in one 400
//! - root `GET|HEAD /` serves the frontend HTML (see `tests/frontend.rs`);
//!   API info is `GET /api`, plus `GET /api/health`, `GET /api/endpoints`
//!   (filters `method`/`plugin`/`category`/`search`),
//!   `TRACE /api/system/trace`,
//!   `GET|POST|OPTIONS /api/items`,
//!   `GET|PUT|PATCH|DELETE|HEAD|OPTIONS /api/items/{id}`
//! - item `{ id, name, description, quantity, tags, created_at, updated_at }`
//! - `POST` -> 201 + `Location`, `DELETE`/`OPTIONS` -> 204 (+ `Allow`),
//!   body validation -> 422, query semantic errors -> 400, malformed JSON
//!   -> 400, unknown/duplicate query params on any `/api` route -> 400,
//!   unknown API route/item -> 404 envelope, wrong method -> 405 envelope
//!   + `Allow`. Validation errors carry
//!     `error.details.errors: [{field, code, message}]` (aggregated;
//!     tag element errors use field `tags[i]`).
//!
//! Each test builds a fresh `build_app()`, so in-memory state never leaks
//! between tests. Requests go through `tower::ServiceExt::oneshot`; no
//! socket is opened.

use std::collections::BTreeSet;

use axum::body::Body;
use axum::http::{header, HeaderMap, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rust_axum_rest_api::modules::config::Config;
use rust_axum_rest_api::{build_app, build_app_with_config};
use serde_json::{json, Value};
use tower::ServiceExt;

// ---------------------------------------------------------------------------
// Request helpers
// ---------------------------------------------------------------------------

/// Lowest-level helper: sends one request through `app` (cloned, so the same
/// in-memory state is shared across a whole flow) and returns the raw body
/// bytes. `payload` is `(body_text, content_type)`.
async fn send_raw(
    app: &Router,
    method: &str,
    uri: &str,
    payload: Option<(String, &str)>,
    extra_headers: &[(&str, &str)],
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in extra_headers {
        builder = builder.header(*name, *value);
    }
    let body = match payload {
        Some((text, content_type)) => {
            builder = builder.header(header::CONTENT_TYPE, content_type);
            Body::from(text)
        }
        None => Body::empty(),
    };
    let request = builder.body(body).expect("request must build");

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

/// Contract helper: `request(method, uri, optional JSON body)` returning
/// `(status, headers, parsed JSON body)`. An empty body (204/HEAD) parses
/// as `Value::Null`.
async fn request(
    app: &Router,
    method: &str,
    uri: &str,
    json_body: Option<Value>,
) -> (StatusCode, HeaderMap, Value) {
    let payload = json_body.map(|value| (value.to_string(), "application/json"));
    let (status, headers, bytes) = send_raw(app, method, uri, payload, &[]).await;
    (status, headers, parse_body(&bytes))
}

/// Same as [`request`] but with extra request headers (e.g. `Authorization`
/// for the TRACE test).
async fn request_with_headers(
    app: &Router,
    method: &str,
    uri: &str,
    json_body: Option<Value>,
    extra_headers: &[(&str, &str)],
) -> (StatusCode, HeaderMap, Value) {
    let payload = json_body.map(|value| (value.to_string(), "application/json"));
    let (status, headers, bytes) = send_raw(app, method, uri, payload, extra_headers).await;
    (status, headers, parse_body(&bytes))
}

/// Sends a literal (possibly malformed) text body with a JSON content type.
async fn request_text(
    app: &Router,
    method: &str,
    uri: &str,
    text: &str,
) -> (StatusCode, HeaderMap, Value) {
    let payload = Some((text.to_string(), "application/json"));
    let (status, headers, bytes) = send_raw(app, method, uri, payload, &[]).await;
    (status, headers, parse_body(&bytes))
}

fn parse_body(bytes: &[u8]) -> Value {
    if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(bytes)
            .unwrap_or_else(|err| panic!("response body must be JSON ({err}): {bytes:?}"))
    }
}

// ---------------------------------------------------------------------------
// Assertion helpers
// ---------------------------------------------------------------------------

fn assert_success(body: &Value) {
    assert_eq!(body["success"], json!(true), "body: {body}");
    assert!(
        body.get("data").is_some(),
        "success body needs data: {body}"
    );
    assert!(
        body.get("error").is_none(),
        "success body has error: {body}"
    );
}

/// Asserts the standard error envelope and returns `error.code`.
fn assert_error_shape(body: &Value) -> String {
    assert_eq!(body["success"], json!(false), "body: {body}");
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

/// Asserts `error.details.errors` is a non-empty array of
/// `{field, code, message}` (all non-empty strings) and returns the fields
/// in order.
fn validation_fields(body: &Value) -> Vec<String> {
    assert_error_shape(body);
    let errors = body["error"]["details"]["errors"]
        .as_array()
        .unwrap_or_else(|| panic!("details.errors must be an array: {body}"));
    assert!(
        !errors.is_empty(),
        "details.errors must not be empty: {body}"
    );
    errors
        .iter()
        .map(|error| {
            for key in ["field", "code", "message"] {
                let value = error[key]
                    .as_str()
                    .unwrap_or_else(|| panic!("details.errors[].{key} must be a string: {body}"));
                assert!(
                    !value.is_empty(),
                    "details.errors[].{key} must not be empty: {body}"
                );
            }
            error["field"]
                .as_str()
                .expect("field checked above")
                .to_string()
        })
        .collect()
}

/// Parses an `Allow` header into a set of method names.
fn allow_set(headers: &HeaderMap) -> BTreeSet<String> {
    let raw = headers
        .get(header::ALLOW)
        .expect("response must carry an Allow header")
        .to_str()
        .expect("Allow header must be ASCII");
    raw.split(',')
        .map(|method| method.trim().to_string())
        .filter(|method| !method.is_empty())
        .collect()
}

fn method_set(methods: &[&str]) -> BTreeSet<String> {
    methods.iter().map(|method| method.to_string()).collect()
}

fn header_value<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers
        .get(name)
        .unwrap_or_else(|| panic!("response must carry a {name} header: {headers:?}"))
        .to_str()
        .unwrap_or_else(|_| panic!("{name} header must be ASCII: {headers:?}"))
}

/// Parses a comma-separated header (Allow, Access-Control-Allow-Methods,
/// ...) into a set of trimmed values, lowercased for header names.
fn header_set(headers: &HeaderMap, name: &str) -> BTreeSet<String> {
    header_value(headers, name)
        .split(',')
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty())
        .collect()
}

/// Reads a pagination counter from `meta.pagination` (the one true shape;
/// a flat `meta.total` would be contract drift and must fail here).
fn meta_u64(body: &Value, key: &str) -> Option<u64> {
    assert!(
        body["meta"].get(key).is_none(),
        "pagination must be nested under meta.pagination, not flat: {body}"
    );
    body["meta"]["pagination"][key].as_u64()
}

/// Creates one item, asserting the 201 contract, and returns `(id, data)`.
async fn create_item(app: &Router, payload: Value) -> (u64, Value) {
    let (status, headers, body) = request(app, "POST", "/api/items", Some(payload)).await;
    assert_eq!(status, StatusCode::CREATED, "body: {body}");
    assert_success(&body);
    let data = body["data"].clone();
    let id = data["id"]
        .as_u64()
        .unwrap_or_else(|| panic!("created item needs a numeric id: {data}"));
    let location = headers
        .get(header::LOCATION)
        .expect("201 response must carry a Location header")
        .to_str()
        .expect("Location header must be ASCII");
    assert_eq!(location, format!("/api/items/{id}"));
    (id, data)
}

fn assert_item_shape(item: &Value) {
    assert!(item["id"].is_u64(), "item.id: {item}");
    assert!(item["name"].is_string(), "item.name: {item}");
    assert!(
        item["description"].is_string() || item["description"].is_null(),
        "item.description: {item}"
    );
    assert!(item["quantity"].is_u64(), "item.quantity: {item}");
    assert!(item["tags"].is_array(), "item.tags: {item}");
    let created_at = item["created_at"]
        .as_u64()
        .unwrap_or_else(|| panic!("item.created_at must be a number: {item}"));
    let updated_at = item["updated_at"]
        .as_u64()
        .unwrap_or_else(|| panic!("item.updated_at must be a number: {item}"));
    assert!(created_at > 0, "created_at must be set: {item}");
    assert!(
        updated_at >= created_at,
        "updated_at must not precede created_at: {item}"
    );
}

fn endpoint_entries(body: &Value) -> &Vec<Value> {
    body["data"]["endpoints"]
        .as_array()
        .unwrap_or_else(|| panic!("data.endpoints must be an array: {body}"))
}

fn find_endpoint<'a>(entries: &'a [Value], method: &str, path: &str) -> &'a Value {
    entries
        .iter()
        .find(|entry| entry["method"] == json!(method) && entry["path"] == json!(path))
        .unwrap_or_else(|| panic!("endpoint {method} {path} missing from {entries:?}"))
}

fn find_param<'a>(endpoint: &'a Value, name: &str) -> &'a Value {
    endpoint["params"]
        .as_array()
        .unwrap_or_else(|| panic!("endpoint params must be an array: {endpoint}"))
        .iter()
        .find(|param| param["name"] == json!(name))
        .unwrap_or_else(|| panic!("param {name} missing from {endpoint}"))
}

// ---------------------------------------------------------------------------
// API info & health (root `/` is the frontend, see tests/frontend.rs)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn api_info_and_health_return_success_envelope() {
    let app = build_app();

    let (status, headers, body) = request(&app, "GET", "/api", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_success(&body);
    assert!(
        body["data"].is_object(),
        "api info data must be an object: {body}"
    );
    for field in ["name", "version", "description"] {
        assert!(
            body["data"][field]
                .as_str()
                .is_some_and(|value| !value.is_empty()),
            "api info data.{field} must be a non-empty string: {body}"
        );
    }
    assert_eq!(body["data"]["endpoints_url"], json!("/api/endpoints"));
    assert_eq!(body["data"]["health_url"], json!("/api/health"));
    assert_eq!(
        headers.get(header::CACHE_CONTROL).unwrap(),
        "public, max-age=60",
        "GET /api is public for 60s: {headers:?}"
    );
    assert_eq!(
        body["meta"]["request_id"],
        json!(header_value(&headers, "x-request-id")),
        "meta.request_id must equal the x-request-id header: {body}"
    );

    let (status, headers, body) = request(&app, "GET", "/api/health", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_success(&body);
    assert_eq!(body["data"]["status"], json!("ok"), "body: {body}");
    assert_eq!(
        headers.get(header::CACHE_CONTROL).unwrap(),
        "no-store",
        "health is live status and must not be cached: {headers:?}"
    );
}

// ---------------------------------------------------------------------------
// CRUD flow
// ---------------------------------------------------------------------------

#[tokio::test]
async fn crud_full_flow() {
    let app = build_app();

    // Create -> 201 + Location + full item shape.
    let (id, created) = create_item(
        &app,
        json!({
            "name": "Kopi arabika",
            "description": "Biji kopi sangrai medium",
            "quantity": 12,
            "tags": ["kopi", "minuman"]
        }),
    )
    .await;
    assert_item_shape(&created);
    assert_eq!(created["name"], json!("Kopi arabika"));
    assert_eq!(created["description"], json!("Biji kopi sangrai medium"));
    assert_eq!(created["quantity"], json!(12));
    assert_eq!(created["tags"], json!(["kopi", "minuman"]));
    let item_uri = format!("/api/items/{id}");

    // List contains the new item, with pagination meta.
    let (status, _headers, body) = request(&app, "GET", "/api/items", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_success(&body);
    let items = body["data"]
        .as_array()
        .unwrap_or_else(|| panic!("list data must be an array: {body}"));
    assert_eq!(items.len(), 1, "body: {body}");
    assert_eq!(items[0]["id"], json!(id));
    assert_eq!(meta_u64(&body, "total"), Some(1), "body: {body}");

    // Get one.
    let (status, _headers, body) = request(&app, "GET", &item_uri, None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_success(&body);
    assert_eq!(body["data"]["id"], json!(id));
    assert_eq!(body["data"]["name"], json!("Kopi arabika"));

    // PUT replaces fully: omitted optional fields fall back to defaults,
    // they do not keep the old values.
    let (status, _headers, body) = request(
        &app,
        "PUT",
        &item_uri,
        Some(json!({ "name": "Kopi robusta", "quantity": 8 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_success(&body);
    assert_item_shape(&body["data"]);
    assert_eq!(body["data"]["id"], json!(id));
    assert_eq!(body["data"]["name"], json!("Kopi robusta"));
    assert_eq!(body["data"]["quantity"], json!(8));
    assert_eq!(body["data"]["description"], Value::Null, "body: {body}");
    assert_eq!(body["data"]["tags"], json!([]), "body: {body}");
    assert_eq!(
        body["data"]["created_at"], created["created_at"],
        "PUT must preserve created_at: {body}"
    );

    // PATCH changes only the fields sent.
    let (status, _headers, body) = request(
        &app,
        "PATCH",
        &item_uri,
        Some(json!({ "quantity": 10, "description": "Sangrai dark" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_success(&body);
    assert_eq!(body["data"]["name"], json!("Kopi robusta"), "body: {body}");
    assert_eq!(body["data"]["quantity"], json!(10));
    assert_eq!(body["data"]["description"], json!("Sangrai dark"));

    // HEAD: 200 with no body at all.
    let (status, _headers, bytes) = send_raw(&app, "HEAD", &item_uri, None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert!(bytes.is_empty(), "HEAD must not return a body: {bytes:?}");

    // OPTIONS on the item path: 204 + Allow with every item method.
    let (status, headers, bytes) = send_raw(&app, "OPTIONS", &item_uri, None, &[]).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(bytes.is_empty(), "OPTIONS 204 must not return a body");
    assert_eq!(
        allow_set(&headers),
        method_set(&["GET", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"])
    );

    // OPTIONS on the collection path.
    let (status, headers, _bytes) = send_raw(&app, "OPTIONS", "/api/items", None, &[]).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(allow_set(&headers), method_set(&["GET", "POST", "OPTIONS"]));

    // DELETE -> 204, empty body; afterwards the item is gone.
    let (status, _headers, bytes) = send_raw(&app, "DELETE", &item_uri, None, &[]).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(bytes.is_empty(), "DELETE 204 must not return a body");

    let (status, _headers, body) = request(&app, "GET", &item_uri, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "body: {body}");
    assert_error_shape(&body);

    // A second DELETE and a HEAD on the deleted item are also 404
    // (HEAD still without a body).
    let (status, _headers, body) = request(&app, "DELETE", &item_uri, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "body: {body}");
    assert_error_shape(&body);

    let (status, _headers, bytes) = send_raw(&app, "HEAD", &item_uri, None, &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(bytes.is_empty(), "HEAD 404 must not return a body");
}

#[tokio::test]
async fn create_with_minimal_payload_uses_defaults() {
    let app = build_app();
    let (_id, created) = create_item(&app, json!({ "name": "Teh" })).await;
    assert_item_shape(&created);
    assert_eq!(created["quantity"], json!(0));
    assert_eq!(created["tags"], json!([]));
    assert_eq!(created["description"], Value::Null);
}

#[tokio::test]
async fn list_starts_empty() {
    let app = build_app();
    let (status, _headers, body) = request(&app, "GET", "/api/items", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_success(&body);
    assert_eq!(body["data"], json!([]));
    assert_eq!(meta_u64(&body, "total"), Some(0), "body: {body}");
}

#[tokio::test]
async fn list_pagination_search_and_sort() {
    let app = build_app();
    create_item(&app, json!({ "name": "banana", "tags": ["buah"] })).await;
    create_item(
        &app,
        json!({ "name": "Apple", "description": "buah segar" }),
    )
    .await;
    create_item(&app, json!({ "name": "cherry" })).await;

    // Page 1 of 2, sorted by name ascending (case-insensitive).
    let (status, _headers, body) = request(
        &app,
        "GET",
        "/api/items?sort=name&order=asc&page=1&per_page=2",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_success(&body);
    let names: Vec<&str> = body["data"]
        .as_array()
        .expect("list data must be an array")
        .iter()
        .map(|item| item["name"].as_str().expect("item name"))
        .collect();
    assert_eq!(names, vec!["Apple", "banana"], "body: {body}");
    assert_eq!(meta_u64(&body, "total"), Some(3), "body: {body}");
    assert_eq!(meta_u64(&body, "page"), Some(1), "body: {body}");
    assert_eq!(meta_u64(&body, "per_page"), Some(2), "body: {body}");
    assert_eq!(meta_u64(&body, "total_pages"), Some(2), "body: {body}");

    // Page 2 holds the remainder.
    let (status, _headers, body) = request(
        &app,
        "GET",
        "/api/items?sort=name&order=asc&page=2&per_page=2",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let items = body["data"].as_array().expect("list data must be an array");
    assert_eq!(items.len(), 1, "body: {body}");
    assert_eq!(items[0]["name"], json!("cherry"));
    assert_eq!(meta_u64(&body, "total"), Some(3), "body: {body}");

    // Search is a case-insensitive substring over name/description/tags.
    let (status, _headers, body) = request(&app, "GET", "/api/items?search=APPLE", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(meta_u64(&body, "total"), Some(1), "body: {body}");
    assert_eq!(body["data"][0]["name"], json!("Apple"));

    let (status, _headers, body) = request(&app, "GET", "/api/items?search=buah", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(
        meta_u64(&body, "total"),
        Some(2),
        "search must match tags and description too: {body}"
    );

    let (status, _headers, body) = request(&app, "GET", "/api/items?search=tidak-ada", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"], json!([]));
    assert_eq!(meta_u64(&body, "total"), Some(0), "body: {body}");
}

#[tokio::test]
async fn app_instances_do_not_share_state() {
    let first = build_app();
    let second = build_app();
    create_item(&first, json!({ "name": "Hanya di app pertama" })).await;

    let (status, _headers, body) = request(&second, "GET", "/api/items", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(meta_u64(&body, "total"), Some(0), "body: {body}");
}

// ---------------------------------------------------------------------------
// Validation & malformed input
// ---------------------------------------------------------------------------

#[tokio::test]
async fn validation_failures_return_422_envelope() {
    let app = build_app();

    for payload in [
        json!({ "name": "" }),
        json!({ "name": "   " }),
        json!({ "name": "Kopi", "quantity": -1 }),
        json!({ "quantity": 1 }),
        json!({ "name": "Kopi", "quantity": "banyak" }),
        json!({ "name": "Kopi", "unknown_field": 1 }),
    ] {
        let (status, _headers, body) =
            request(&app, "POST", "/api/items", Some(payload.clone())).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "payload {payload} -> body: {body}"
        );
        // Every body validation failure names the offending field(s).
        validation_fields(&body);
    }

    // Nothing was created by the rejected payloads.
    let (status, _headers, body) = request(&app, "GET", "/api/items", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(meta_u64(&body, "total"), Some(0), "body: {body}");

    // PUT/PATCH validate the same way.
    let (id, _created) = create_item(&app, json!({ "name": "Kopi" })).await;
    let item_uri = format!("/api/items/{id}");

    let (status, _headers, body) = request(
        &app,
        "PUT",
        &item_uri,
        Some(json!({ "name": "  ", "quantity": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "body: {body}");
    assert_error_shape(&body);

    let (status, _headers, body) = request(&app, "PATCH", &item_uri, Some(json!({}))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "body: {body}");
    assert_error_shape(&body);

    // Query semantic errors are 400 (not 422), still with field details.
    let (status, _headers, body) = request(&app, "GET", "/api/items?page=0", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "body: {body}");
    assert_eq!(validation_fields(&body), vec!["page".to_string()]);
}

#[tokio::test]
async fn malformed_json_and_bad_query_return_400_envelope() {
    let app = build_app();

    let (status, _headers, body) =
        request_text(&app, "POST", "/api/items", "{ini bukan json").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "body: {body}");
    assert_error_shape(&body);

    let (status, _headers, body) = request(&app, "GET", "/api/items?page=abc", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "body: {body}");
    assert_error_shape(&body);
}

#[tokio::test]
async fn invalid_item_id_returns_400_envelope() {
    let app = build_app();
    let (status, _headers, body) = request(&app, "GET", "/api/items/abc", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "body: {body}");
    assert_error_shape(&body);
}

// ---------------------------------------------------------------------------
// 404 / 405
// ---------------------------------------------------------------------------

#[tokio::test]
async fn unknown_route_and_missing_item_return_404_envelope() {
    let app = build_app();

    let (status, _headers, body) = request(&app, "GET", "/api/tidak-ada", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "body: {body}");
    assert_error_shape(&body);

    for (method, payload) in [
        ("GET", None),
        ("PUT", Some(json!({ "name": "Kopi", "quantity": 1 }))),
        ("PATCH", Some(json!({ "quantity": 1 }))),
        ("DELETE", None),
    ] {
        let (status, _headers, body) = request(&app, method, "/api/items/999999", payload).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} body: {body}");
        assert_error_shape(&body);
    }
}

#[tokio::test]
async fn wrong_method_returns_405_envelope_with_allow() {
    let app = build_app();

    // POST on a GET-only endpoint.
    let (status, headers, body) = request(&app, "POST", "/api/health", None).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "body: {body}");
    assert_error_shape(&body);
    assert!(
        allow_set(&headers).contains("GET"),
        "Allow must list GET: {headers:?}"
    );

    // DELETE on the collection (only allowed on a single item).
    let (status, headers, body) = request(&app, "DELETE", "/api/items", None).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "body: {body}");
    assert_error_shape(&body);
    let allow = allow_set(&headers);
    assert!(
        allow.contains("GET") && allow.contains("POST"),
        "Allow: {allow:?}"
    );
    assert!(!allow.contains("DELETE"), "Allow: {allow:?}");

    // TRACE on an item path.
    let (status, headers, body) = request(&app, "TRACE", "/api/items/1", None).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "body: {body}");
    assert_error_shape(&body);
    let allow = allow_set(&headers);
    for method in ["GET", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"] {
        assert!(allow.contains(method), "Allow missing {method}: {allow:?}");
    }
}

#[tokio::test]
async fn options_returns_204_with_exact_allow() {
    let app = build_app();

    let (status, headers, bytes) = send_raw(&app, "OPTIONS", "/api/items", None, &[]).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(bytes.is_empty());
    assert_eq!(allow_set(&headers), method_set(&["GET", "POST", "OPTIONS"]));

    // OPTIONS describes the path template, so it answers even for an id
    // that does not exist.
    let (status, headers, bytes) = send_raw(&app, "OPTIONS", "/api/items/999999", None, &[]).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(bytes.is_empty());
    assert_eq!(
        allow_set(&headers),
        method_set(&["GET", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"])
    );
}

#[tokio::test]
async fn error_shape_is_consistent_across_statuses() {
    let app = build_app();

    let (status_400, _h, body_400) = request_text(&app, "POST", "/api/items", "{rusak").await;
    let (status_404, _h, body_404) = request(&app, "GET", "/api/tidak-ada", None).await;
    let (status_405, headers_405, body_405) = request(&app, "POST", "/api/health", None).await;
    let (status_422, _h, body_422) =
        request(&app, "POST", "/api/items", Some(json!({ "name": "" }))).await;

    assert_eq!(status_400, StatusCode::BAD_REQUEST);
    assert_eq!(status_404, StatusCode::NOT_FOUND);
    assert_eq!(status_405, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(status_422, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(allow_set(&headers_405).contains("GET"));

    let codes: BTreeSet<String> = [&body_400, &body_404, &body_405, &body_422]
        .into_iter()
        .map(assert_error_shape)
        .collect();
    assert_eq!(
        codes.len(),
        4,
        "each status should carry its own stable error code: {codes:?}"
    );
}

// ---------------------------------------------------------------------------
// Endpoint catalog
// ---------------------------------------------------------------------------

#[tokio::test]
async fn endpoints_catalog_is_complete_and_well_formed() {
    let app = build_app();
    let (status, _headers, body) = request(&app, "GET", "/api/endpoints", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_success(&body);

    let entries = endpoint_entries(&body);
    let total = body["data"]["total"]
        .as_u64()
        .unwrap_or_else(|| panic!("data.total must be a number: {body}"));
    assert_eq!(
        total as usize,
        entries.len(),
        "total must match the number of entries: {body}"
    );

    // The full contract surface: 4 system + 4 downloader + 6 search + 4 facts + 6 tools + 9 items = 33 endpoints.
    let expected: BTreeSet<(String, String)> = [
        ("GET", "/api"),
        ("GET", "/api/health"),
        ("GET", "/api/endpoints"),
        ("TRACE", "/api/system/trace"),
        ("GET", "/api/downloader/tiktok"),
        ("GET", "/api/downloader/youtube"),
        ("GET", "/api/downloader/extract"),
        ("GET", "/api/downloader/probe"),
        ("GET", "/api/search/wikipedia"),
        ("GET", "/api/search/github"),
        ("GET", "/api/search/crates"),
        ("GET", "/api/search/music"),
        ("GET", "/api/search/books"),
        ("GET", "/api/search/dictionary"),
        ("GET", "/api/facts/search"),
        ("GET", "/api/facts/random"),
        ("GET", "/api/facts/onthisday"),
        ("GET", "/api/facts/quotes"),
        ("GET", "/api/tools/qr"),
        ("POST", "/api/tools/hash"),
        ("POST", "/api/tools/encode"),
        ("GET", "/api/tools/password"),
        ("POST", "/api/tools/text"),
        ("GET", "/api/tools/time"),
        ("GET", "/api/items"),
        ("POST", "/api/items"),
        ("OPTIONS", "/api/items"),
        ("GET", "/api/items/{id}"),
        ("PUT", "/api/items/{id}"),
        ("PATCH", "/api/items/{id}"),
        ("DELETE", "/api/items/{id}"),
        ("HEAD", "/api/items/{id}"),
        ("OPTIONS", "/api/items/{id}"),
    ]
    .into_iter()
    .map(|(method, path)| (method.to_string(), path.to_string()))
    .collect();
    let actual: BTreeSet<(String, String)> = entries
        .iter()
        .map(|entry| {
            (
                entry["method"].as_str().expect("method").to_string(),
                entry["path"].as_str().expect("path").to_string(),
            )
        })
        .collect();
    assert_eq!(actual, expected, "body: {body}");
    assert_eq!(entries.len(), 33, "body: {body}");

    // Every HTTP method in the contract appears at least once.
    let methods: BTreeSet<&str> = entries
        .iter()
        .map(|entry| entry["method"].as_str().expect("method"))
        .collect();
    for method in [
        "GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "TRACE",
    ] {
        assert!(methods.contains(method), "method {method} missing: {body}");
    }

    // Every entry is well formed and carries both its owning `plugin`
    // and its catalog `category` (the two are independent fields;
    // category defaults to the plugin name, and both plugins here use
    // their own name as the category).
    for entry in entries {
        for field in ["method", "path", "plugin", "category"] {
            let value = entry[field]
                .as_str()
                .unwrap_or_else(|| panic!("entry.{field} must be a string: {entry}"));
            assert!(
                !value.is_empty(),
                "entry.{field} must not be empty: {entry}"
            );
        }
        assert!(
            ["system", "downloader", "search", "facts", "tools", "items"]
                .contains(&entry["plugin"].as_str().expect("plugin")),
            "unknown plugin in entry: {entry}"
        );
        assert!(
            ["system", "downloader", "search", "facts", "tools", "items"]
                .contains(&entry["category"].as_str().expect("category")),
            "unknown category in entry: {entry}"
        );
        let params = entry["params"]
            .as_array()
            .unwrap_or_else(|| panic!("entry.params must be an array: {entry}"));
        for param in params {
            for field in ["name", "location", "type"] {
                assert!(
                    param[field].is_string(),
                    "param.{field} must be a string: {param}"
                );
            }
            assert!(
                param["required"].is_boolean(),
                "param.required must be a boolean: {param}"
            );
        }
    }

    // Plugin/category ownership: system endpoints vs items endpoints.
    for (method, path, owner) in [
        ("GET", "/api", "system"),
        ("GET", "/api/health", "system"),
        ("TRACE", "/api/system/trace", "system"),
        ("POST", "/api/items", "items"),
        ("DELETE", "/api/items/{id}", "items"),
    ] {
        let entry = find_endpoint(entries, method, path);
        assert_eq!(entry["plugin"], json!(owner), "{method} {path}: {entry}");
        assert_eq!(entry["category"], json!(owner), "{method} {path}: {entry}");
    }
}

#[tokio::test]
async fn endpoints_param_metadata_matches_contract() {
    let app = build_app();
    let (status, _headers, body) = request(&app, "GET", "/api/endpoints", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let entries = endpoint_entries(&body);

    // POST /api/items: body param `name` is required.
    let create = find_endpoint(entries, "POST", "/api/items");
    let name = find_param(create, "name");
    assert_eq!(name["location"], json!("body"), "param: {name}");
    assert_eq!(name["type"], json!("string"), "param: {name}");
    assert_eq!(name["required"], json!(true), "param: {name}");
    let quantity = find_param(create, "quantity");
    assert_eq!(quantity["location"], json!("body"), "param: {quantity}");
    assert_eq!(quantity["type"], json!("integer"), "param: {quantity}");

    // GET /api/items/{id}: path param `id` is a required integer.
    let get_one = find_endpoint(entries, "GET", "/api/items/{id}");
    let id = find_param(get_one, "id");
    assert_eq!(id["location"], json!("path"), "param: {id}");
    assert_eq!(id["type"], json!("integer"), "param: {id}");
    assert_eq!(id["required"], json!(true), "param: {id}");

    // List + catalog query params are documented as optional query params.
    let list = find_endpoint(entries, "GET", "/api/items");
    for param_name in ["page", "per_page", "search", "tag", "has_description"] {
        let param = find_param(list, param_name);
        assert_eq!(param["location"], json!("query"), "param: {param}");
        assert_eq!(param["required"], json!(false), "param: {param}");
    }
    let catalog = find_endpoint(entries, "GET", "/api/endpoints");
    for param_name in ["method", "plugin", "category", "search"] {
        let param = find_param(catalog, param_name);
        assert_eq!(param["location"], json!("query"), "param: {param}");
        assert_eq!(param["required"], json!(false), "param: {param}");
    }
}

#[tokio::test]
async fn endpoints_filters_by_method_plugin_category_and_search() {
    let app = build_app();

    // method=POST: all POST endpoints (tools hash/encode/text + items create).
    let (status, _headers, body) = request(&app, "GET", "/api/endpoints?method=POST", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_success(&body);
    let entries = endpoint_entries(&body);
    assert_eq!(body["data"]["total"], json!(entries.len()), "body: {body}");
    assert_eq!(entries.len(), 4, "body: {body}");
    assert!(entries.iter().all(|entry| entry["method"] == json!("POST")));
    assert!(entries
        .iter()
        .any(|entry| entry["path"] == json!("/api/items")));

    // The method filter is case-insensitive.
    let (status, _headers, body) = request(&app, "GET", "/api/endpoints?method=get", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let entries = endpoint_entries(&body);
    assert!(!entries.is_empty(), "body: {body}");
    assert!(entries.iter().all(|entry| entry["method"] == json!("GET")));

    // category=items: only items entries (3 collection + 6 item = 9).
    let (status, _headers, body) =
        request(&app, "GET", "/api/endpoints?category=items", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let entries = endpoint_entries(&body);
    assert_eq!(body["data"]["total"], json!(entries.len()), "body: {body}");
    assert_eq!(entries.len(), 9, "body: {body}");
    assert!(entries
        .iter()
        .all(|entry| { entry["category"] == json!("items") && entry["plugin"] == json!("items") }));

    // plugin=items: the same 9 entries, filtered by owning plugin.
    let (status, _headers, body) = request(&app, "GET", "/api/endpoints?plugin=items", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let entries = endpoint_entries(&body);
    assert_eq!(body["data"]["total"], json!(entries.len()), "body: {body}");
    assert_eq!(entries.len(), 9, "body: {body}");
    assert!(entries
        .iter()
        .all(|entry| entry["plugin"] == json!("items")));

    // plugin and category combine with AND: no endpoint is owned by
    // the items plugin under the system category (or vice versa).
    let (status, _headers, body) = request(
        &app,
        "GET",
        "/api/endpoints?plugin=items&category=system",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"]["total"], json!(0), "body: {body}");
    assert!(endpoint_entries(&body).is_empty(), "body: {body}");

    // category=system: the 4 system endpoints (info, health, catalog, trace).
    let (status, _headers, body) =
        request(&app, "GET", "/api/endpoints?category=system", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let entries = endpoint_entries(&body);
    assert_eq!(entries.len(), 4, "body: {body}");
    assert!(entries.iter().all(|entry| {
        entry["category"] == json!("system") && entry["plugin"] == json!("system")
    }));

    // plugin=system: the same 4 endpoints, filtered by owning plugin.
    let (status, _headers, body) = request(&app, "GET", "/api/endpoints?plugin=system", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let entries = endpoint_entries(&body);
    assert_eq!(entries.len(), 4, "body: {body}");
    assert!(entries
        .iter()
        .all(|entry| entry["plugin"] == json!("system")));

    // search=health: finds the health endpoint, everything returned
    // actually mentions the needle somewhere in its metadata.
    let (status, _headers, body) = request(&app, "GET", "/api/endpoints?search=health", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let entries = endpoint_entries(&body);
    assert_eq!(body["data"]["total"], json!(entries.len()), "body: {body}");
    assert!(
        entries
            .iter()
            .any(|entry| entry["method"] == json!("GET") && entry["path"] == json!("/api/health")),
        "search=health must find GET /api/health: {body}"
    );
    for entry in entries {
        let haystack = format!(
            "{} {} {} {} {} {}",
            entry["method"].as_str().unwrap_or_default(),
            entry["path"].as_str().unwrap_or_default(),
            entry["plugin"].as_str().unwrap_or_default(),
            entry["category"].as_str().unwrap_or_default(),
            entry["summary"].as_str().unwrap_or_default(),
            entry["description"].as_str().unwrap_or_default()
        )
        .to_lowercase();
        assert!(
            haystack.contains("health"),
            "entry does not match search: {entry}"
        );
    }

    // Filters combine with AND.
    let (status, _headers, body) = request(
        &app,
        "GET",
        "/api/endpoints?method=GET&category=items",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let entries = endpoint_entries(&body);
    assert_eq!(entries.len(), 2, "body: {body}");
    assert!(entries
        .iter()
        .all(|entry| entry["method"] == json!("GET") && entry["category"] == json!("items")));

    // A filter that matches nothing is an empty list, not an error
    // (for both the category and the plugin filter).
    for uri in [
        "/api/endpoints?category=tidak-ada",
        "/api/endpoints?plugin=tidak-ada",
    ] {
        let (status, _headers, body) = request(&app, "GET", uri, None).await;
        assert_eq!(status, StatusCode::OK, "GET {uri} body: {body}");
        assert_success(&body);
        assert_eq!(body["data"]["total"], json!(0), "GET {uri} body: {body}");
        assert!(endpoint_entries(&body).is_empty(), "GET {uri} body: {body}");
    }
}

#[tokio::test]
async fn endpoints_unknown_method_filter_returns_400() {
    let app = build_app();
    let (status, _headers, body) = request(&app, "GET", "/api/endpoints?method=FETCH", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "body: {body}");
    assert_error_shape(&body);
}

// ---------------------------------------------------------------------------
// TRACE safety
// ---------------------------------------------------------------------------

#[tokio::test]
async fn trace_does_not_echo_authorization_header() {
    let app = build_app();
    let secret = "Bearer super-secret-token-xyz";
    let cookie = "session=super-secret-cookie";

    let (status, headers, body) = request_with_headers(
        &app,
        "TRACE",
        "/api/system/trace",
        None,
        &[("authorization", secret), ("cookie", cookie)],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_success(&body);
    assert_eq!(body["data"]["method"], json!("TRACE"), "body: {body}");
    assert_eq!(
        body["data"]["path"],
        json!("/api/system/trace"),
        "body: {body}"
    );

    // Neither the header values nor the header names may leak into the
    // response body or response headers.
    let body_text = body.to_string().to_lowercase();
    assert!(
        !body_text.contains("super-secret-token-xyz"),
        "body: {body}"
    );
    assert!(!body_text.contains("super-secret-cookie"), "body: {body}");
    assert!(!body_text.contains("authorization"), "body: {body}");
    assert!(!body_text.contains("cookie"), "body: {body}");
    let headers_text = format!("{headers:?}").to_lowercase();
    assert!(
        !headers_text.contains("super-secret"),
        "headers: {headers:?}"
    );
}

#[tokio::test]
async fn head_on_system_routes_is_405_not_served() {
    // Regression: GET registrations must not implicitly serve HEAD.
    // HEAD exists only on `/` (frontend), SPA fallback paths, and
    // `/api/items/{id}`; the GET-only API routes answer 405, body empty.
    let app = build_app();
    for uri in ["/api", "/api/health", "/api/endpoints", "/api/items"] {
        let (status, headers, bytes) = send_raw(&app, "HEAD", uri, None, &[]).await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "HEAD {uri}");
        assert!(bytes.is_empty(), "HEAD {uri} error body must be empty");
        let expected = if uri == "/api/items" {
            method_set(&["GET", "POST", "OPTIONS"])
        } else {
            method_set(&["GET"])
        };
        assert_eq!(allow_set(&headers), expected, "HEAD {uri} Allow");
    }
}

#[tokio::test]
async fn endpoints_rejects_unknown_query_and_bad_id_is_400() {
    let app = build_app();
    let (status, _headers, body) = request(&app, "GET", "/api/endpoints?bogus=1", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "body: {body}");
    assert_eq!(assert_error_shape(&body), "INVALID_QUERY");

    let (status, _headers, body) = request(&app, "GET", "/api/items/0", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "body: {body}");
    assert_eq!(assert_error_shape(&body), "INVALID_PATH");
}

#[tokio::test]
async fn media_type_and_body_limit_and_headers() {
    let app = build_app();

    // Wrong content type -> 415 envelope.
    let (status, _headers, bytes) = send_raw(
        &app,
        "POST",
        "/api/items",
        Some(("name=x".to_string(), "text/plain")),
        &[],
    )
    .await;
    let body = parse_body(&bytes);
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "body: {body}");
    assert_eq!(assert_error_shape(&body), "UNSUPPORTED_MEDIA_TYPE");

    // Body over the 16 KiB limit -> 413 envelope.
    let big = json!({ "name": "x".repeat(20_000) });
    let (status, _headers, body) = request(&app, "POST", "/api/items", Some(big)).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "body: {body}");
    assert_eq!(assert_error_shape(&body), "PAYLOAD_TOO_LARGE");

    // Every response carries x-request-id + security headers.
    let (status, headers, _body) = request(&app, "GET", "/api/health", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers.contains_key("x-request-id"), "headers: {headers:?}");
    assert_eq!(
        headers.get(header::X_CONTENT_TYPE_OPTIONS).unwrap(),
        "nosniff"
    );
    assert_eq!(headers.get(header::CACHE_CONTROL).unwrap(), "no-store");
}

#[tokio::test]
async fn endpoints_param_metadata_is_exact_per_endpoint() {
    let app = build_app();
    let (status, _headers, body) = request(&app, "GET", "/api/endpoints", None).await;
    assert_eq!(status, StatusCode::OK);
    let endpoints = body["data"]["endpoints"].as_array().unwrap();

    // (method, path) -> exact set of "location:name:type:required".
    let expected: &[(&str, &str, &[&str])] = &[
        ("GET", "/api", &[]),
        ("GET", "/api/health", &[]),
        (
            "GET",
            "/api/endpoints",
            &[
                "query:method:string:false",
                "query:plugin:string:false",
                "query:category:string:false",
                "query:search:string:false",
            ],
        ),
        ("TRACE", "/api/system/trace", &[]),
        (
            "GET",
            "/api/downloader/tiktok",
            &["query:url:string:true", "query:hd:boolean:false"],
        ),
        ("GET", "/api/downloader/youtube", &["query:url:string:true"]),
        (
            "GET",
            "/api/downloader/extract",
            &["query:url:string:true", "query:max_links:integer:false"],
        ),
        ("GET", "/api/downloader/probe", &["query:url:string:true"]),
        (
            "GET",
            "/api/search/wikipedia",
            &[
                "query:q:string:true",
                "query:lang:string:false",
                "query:limit:integer:false",
            ],
        ),
        (
            "GET",
            "/api/search/github",
            &[
                "query:q:string:true",
                "query:sort:string:false",
                "query:limit:integer:false",
            ],
        ),
        (
            "GET",
            "/api/search/crates",
            &["query:q:string:true", "query:limit:integer:false"],
        ),
        (
            "GET",
            "/api/search/music",
            &[
                "query:q:string:true",
                "query:media:string:false",
                "query:limit:integer:false",
            ],
        ),
        (
            "GET",
            "/api/search/books",
            &["query:q:string:true", "query:limit:integer:false"],
        ),
        ("GET", "/api/search/dictionary", &["query:word:string:true"]),
        (
            "GET",
            "/api/facts/search",
            &[
                "query:q:string:true",
                "query:lang:string:false",
                "query:category:string:false",
                "query:include_wiki:boolean:false",
                "query:limit:integer:false",
            ],
        ),
        (
            "GET",
            "/api/facts/random",
            &[
                "query:lang:string:false",
                "query:category:string:false",
                "query:source:string:false",
            ],
        ),
        (
            "GET",
            "/api/facts/onthisday",
            &[
                "query:month:integer:false",
                "query:day:integer:false",
                "query:kind:string:false",
                "query:lang:string:false",
                "query:limit:integer:false",
            ],
        ),
        (
            "GET",
            "/api/facts/quotes",
            &[
                "query:q:string:false",
                "query:lang:string:false",
                "query:limit:integer:false",
            ],
        ),
        (
            "GET",
            "/api/tools/qr",
            &[
                "query:text:string:true",
                "query:format:string:false",
                "query:size:integer:false",
            ],
        ),
        (
            "POST",
            "/api/tools/hash",
            &[
                "body:text:string:true",
                "body:algorithm:string:false",
                "body:secret:string:false",
            ],
        ),
        (
            "POST",
            "/api/tools/encode",
            &["body:input:string:true", "body:mode:string:true"],
        ),
        (
            "GET",
            "/api/tools/password",
            &[
                "query:format:string:false",
                "query:length:integer:false",
                "query:count:integer:false",
                "query:symbols:boolean:false",
                "query:numbers:boolean:false",
                "query:uppercase:boolean:false",
            ],
        ),
        (
            "POST",
            "/api/tools/text",
            &[
                "body:text:string:true",
                "body:operation:string:false",
                "body:deduplicate_lines:boolean:false",
            ],
        ),
        ("GET", "/api/tools/time", &["query:input:string:false"]),
        (
            "GET",
            "/api/items",
            &[
                "query:page:integer:false",
                "query:per_page:integer:false",
                "query:search:string:false",
                "query:sort:string:false",
                "query:order:string:false",
                "query:tag:string:false",
                "query:has_description:boolean:false",
            ],
        ),
        (
            "POST",
            "/api/items",
            &[
                "body:name:string:true",
                "body:description:string:false",
                "body:quantity:integer:false",
                "body:tags:array:false",
            ],
        ),
        ("OPTIONS", "/api/items", &[]),
        ("GET", "/api/items/{id}", &["path:id:integer:true"]),
        (
            "PUT",
            "/api/items/{id}",
            &[
                "path:id:integer:true",
                "body:name:string:true",
                "body:description:string:false",
                "body:quantity:integer:false",
                "body:tags:array:false",
            ],
        ),
        (
            "PATCH",
            "/api/items/{id}",
            &[
                "path:id:integer:true",
                "body:name:string:false",
                "body:description:string:false",
                "body:quantity:integer:false",
                "body:tags:array:false",
            ],
        ),
        ("DELETE", "/api/items/{id}", &["path:id:integer:true"]),
        ("HEAD", "/api/items/{id}", &["path:id:integer:true"]),
        ("OPTIONS", "/api/items/{id}", &["path:id:integer:true"]),
    ];
    assert_eq!(endpoints.len(), expected.len(), "body: {body}");
    for (method, path, params) in expected {
        let endpoint = endpoints
            .iter()
            .find(|e| e["method"] == json!(method) && e["path"] == json!(path))
            .unwrap_or_else(|| panic!("missing endpoint {method} {path} in {body}"));
        let actual: BTreeSet<String> = endpoint["params"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                format!(
                    "{}:{}:{}:{}",
                    p["location"].as_str().unwrap(),
                    p["name"].as_str().unwrap(),
                    p["type"].as_str().unwrap(),
                    p["required"].as_bool().unwrap()
                )
            })
            .collect();
        let want: BTreeSet<String> = params.iter().map(|p| p.to_string()).collect();
        assert_eq!(actual, want, "params for {method} {path}");
    }
}

#[tokio::test]
async fn guard_regressions_control_chars_and_search_cap() {
    let app = build_app();
    // Control characters in name -> 422.
    let (status, _h, body) = request(
        &app,
        "POST",
        "/api/items",
        Some(json!({ "name": "bad\u{0007}name" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "body: {body}");

    // Over-long search needle -> 400 query semantic error, not a free
    // CPU scan and not a 422 (422 is for request bodies).
    let uri = format!("/api/items?search={}", "a".repeat(101));
    let (status, _h, body) = request(&app, "GET", &uri, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "body: {body}");
    assert_eq!(validation_fields(&body), vec!["search".to_string()]);
}

// ---------------------------------------------------------------------------
// Query semantics: 400 (not 422), aggregated field details
// ---------------------------------------------------------------------------

#[tokio::test]
async fn query_semantic_errors_are_400_with_field_details() {
    let app = build_app();

    for (uri, field) in [
        ("/api/items?page=0", "page"),
        ("/api/items?per_page=0", "per_page"),
        ("/api/items?per_page=101", "per_page"),
        ("/api/items?sort=bogus", "sort"),
        ("/api/items?order=sideways", "order"),
        ("/api/items?has_description=maybe", "has_description"),
        ("/api/endpoints?method=FETCH", "method"),
    ] {
        let (status, _headers, body) = request(&app, "GET", uri, None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "GET {uri} body: {body}");
        assert!(
            validation_fields(&body).iter().any(|f| f == field),
            "GET {uri} must name field {field}: {body}"
        );
    }

    // Over-long tag filter value is a query semantic error too.
    let uri = format!("/api/items?tag={}", "a".repeat(51));
    let (status, _headers, body) = request(&app, "GET", &uri, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "body: {body}");
    assert!(
        validation_fields(&body).iter().any(|f| f == "tag"),
        "{body}"
    );

    // Query errors aggregate: every bad parameter is reported at once.
    let (status, _headers, body) = request(
        &app,
        "GET",
        "/api/items?page=0&per_page=101&sort=bogus&order=sideways",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "body: {body}");
    let fields: BTreeSet<String> = validation_fields(&body).into_iter().collect();
    for field in ["page", "per_page", "sort", "order"] {
        assert!(fields.contains(field), "missing {field} in {body}");
    }
}

#[tokio::test]
async fn unknown_and_duplicate_query_rejected_on_all_api_routes() {
    let app = build_app();
    let (id, _created) = create_item(&app, json!({ "name": "Kopi" })).await;
    let item_uri = format!("/api/items/{id}");

    // Unknown query parameter: every /api route rejects it with 400,
    // including routes that take no query parameters at all.
    let unknown_cases: Vec<(&str, String, Option<Value>)> = vec![
        ("GET", "/api?bogus=1".to_string(), None),
        ("GET", "/api/health?bogus=1".to_string(), None),
        ("GET", "/api/endpoints?bogus=1".to_string(), None),
        ("GET", "/api/items?bogus=1".to_string(), None),
        (
            "POST",
            "/api/items?bogus=1".to_string(),
            Some(json!({ "name": "Tidak boleh tercipta" })),
        ),
        ("OPTIONS", "/api/items?bogus=1".to_string(), None),
        ("GET", format!("{item_uri}?bogus=1"), None),
        (
            "PUT",
            format!("{item_uri}?bogus=1"),
            Some(json!({ "name": "Kopi", "quantity": 1 })),
        ),
        (
            "PATCH",
            format!("{item_uri}?bogus=1"),
            Some(json!({ "quantity": 2 })),
        ),
        ("DELETE", format!("{item_uri}?bogus=1"), None),
        ("OPTIONS", format!("{item_uri}?bogus=1"), None),
        ("TRACE", "/api/system/trace?bogus=1".to_string(), None),
    ];
    for (method, uri, payload) in unknown_cases {
        let (status, _headers, body) = request(&app, method, &uri, payload).await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "{method} {uri} body: {body}"
        );
        assert_eq!(assert_error_shape(&body), "INVALID_QUERY", "{method} {uri}");
        assert!(
            validation_fields(&body)
                .iter()
                .any(|field| field == "bogus"),
            "{method} {uri} must name the unknown parameter: {body}"
        );
    }

    // The rejected POST created nothing and the rejected DELETE/PATCH
    // changed nothing.
    let (status, _headers, body) = request(&app, "GET", "/api/items", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(meta_u64(&body, "total"), Some(1), "body: {body}");
    assert_eq!(body["data"][0]["name"], json!("Kopi"));

    // HEAD with an unknown query parameter: 400, still an empty body.
    let (status, _headers, bytes) =
        send_raw(&app, "HEAD", &format!("{item_uri}?bogus=1"), None, &[]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(bytes.is_empty(), "HEAD error body must be empty");

    // Duplicate query parameters are rejected even when the parameter
    // itself is known and each value is individually valid.
    for uri in [
        "/api/items?page=1&page=2",
        "/api/items?search=a&search=b",
        "/api/endpoints?method=GET&method=POST",
        "/api/endpoints?plugin=items&plugin=system",
        "/api/endpoints?category=items&category=system",
        "/api/health?bogus=1&bogus=2",
    ] {
        let (status, _headers, body) = request(&app, "GET", uri, None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "GET {uri} body: {body}");
        assert_eq!(assert_error_shape(&body), "INVALID_QUERY", "GET {uri}");
        validation_fields(&body);
    }
}

// ---------------------------------------------------------------------------
// Body validation aggregation, tags[i], PATCH null
// ---------------------------------------------------------------------------

#[tokio::test]
async fn validation_aggregates_all_fields_including_tag_indexes() {
    let app = build_app();

    // Semantic errors in every field at once, including individual tag
    // elements addressed as tags[i].
    let payload = json!({
        "name": "   ",
        "description": "x".repeat(501),
        "quantity": 1_000_001,
        "tags": ["ok", "  ", "y".repeat(51), "bad\u{0007}tag"]
    });
    let (status, _headers, body) = request(&app, "POST", "/api/items", Some(payload)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "body: {body}");
    let fields: BTreeSet<String> = validation_fields(&body).into_iter().collect();
    for field in [
        "name",
        "description",
        "quantity",
        "tags[1]",
        "tags[2]",
        "tags[3]",
    ] {
        assert!(fields.contains(field), "missing {field} in {body}");
    }
    assert!(
        !fields.contains("tags[0]"),
        "the valid tag must not be flagged: {body}"
    );

    // Type errors aggregate the same way (wrong JSON types, nulls inside
    // tags), instead of failing on the first one.
    let payload = json!({
        "name": 123,
        "quantity": "banyak",
        "tags": [1, "ok", null]
    });
    let (status, _headers, body) = request(&app, "POST", "/api/items", Some(payload)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "body: {body}");
    let fields: BTreeSet<String> = validation_fields(&body).into_iter().collect();
    for field in ["name", "quantity", "tags[0]", "tags[2]"] {
        assert!(fields.contains(field), "missing {field} in {body}");
    }

    // Missing required name aggregates with the other field errors.
    let (status, _headers, body) = request(
        &app,
        "POST",
        "/api/items",
        Some(json!({ "quantity": -1, "tags": [""] })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "body: {body}");
    let fields: BTreeSet<String> = validation_fields(&body).into_iter().collect();
    for field in ["name", "quantity", "tags[0]"] {
        assert!(fields.contains(field), "missing {field} in {body}");
    }

    // Too many tags is an error on the array itself.
    let many_tags: Vec<&str> = vec!["t"; 11];
    let payload = json!({ "name": "Kopi", "tags": many_tags });
    let (status, _headers, body) = request(&app, "POST", "/api/items", Some(payload)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "body: {body}");
    assert!(
        validation_fields(&body).iter().any(|field| field == "tags"),
        "{body}"
    );

    // Nothing was created by any rejected payload.
    let (status, _headers, body) = request(&app, "GET", "/api/items", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(meta_u64(&body, "total"), Some(0), "body: {body}");
}

#[tokio::test]
async fn patch_null_name_is_field_error_and_patch_is_atomic() {
    let app = build_app();
    let (id, _created) = create_item(
        &app,
        json!({ "name": "Kopi", "description": "Arabika", "quantity": 3 }),
    )
    .await;
    let item_uri = format!("/api/items/{id}");

    // Explicit null for a non-nullable field is a 422 naming that field,
    // not silently "field absent".
    for (payload, field) in [
        (json!({ "name": null }), "name"),
        (json!({ "quantity": null }), "quantity"),
        (json!({ "tags": null }), "tags"),
    ] {
        let (status, _headers, body) =
            request(&app, "PATCH", &item_uri, Some(payload.clone())).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "payload {payload} body: {body}"
        );
        assert!(
            validation_fields(&body).iter().any(|f| f == field),
            "payload {payload} must name field {field}: {body}"
        );
    }

    // A patch mixing a valid change with null name changes nothing.
    let (status, _headers, body) = request(
        &app,
        "PATCH",
        &item_uri,
        Some(json!({ "name": null, "quantity": 99 })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "body: {body}");
    let (status, _headers, body) = request(&app, "GET", &item_uri, None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"]["name"], json!("Kopi"));
    assert_eq!(body["data"]["quantity"], json!(3), "patch must be atomic");

    // PUT with null name is the same field error.
    let (status, _headers, body) = request(
        &app,
        "PUT",
        &item_uri,
        Some(json!({ "name": null, "quantity": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "body: {body}");
    assert!(
        validation_fields(&body).iter().any(|f| f == "name"),
        "{body}"
    );

    // description:null remains the one legal null: it clears the field.
    let (status, _headers, body) = request(
        &app,
        "PATCH",
        &item_uri,
        Some(json!({ "description": null })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"]["description"], Value::Null);
    assert_eq!(body["data"]["name"], json!("Kopi"));
}

// ---------------------------------------------------------------------------
// List sort quantity/created_at, tag filter, has_description
// ---------------------------------------------------------------------------

#[tokio::test]
async fn list_sort_quantity_created_at_tag_and_has_description() {
    let app = build_app();

    let (_id_a, _a) = create_item(
        &app,
        json!({ "name": "alpha", "quantity": 30, "tags": ["Kopi", "panas"] }),
    )
    .await;
    // created_at has one-second resolution; cross a second boundary so
    // sort=created_at has an observable order distinct from insertion.
    tokio::time::sleep(std::time::Duration::from_millis(1_100)).await;
    create_item(
        &app,
        json!({
            "name": "beta",
            "description": "ada deskripsi",
            "quantity": 10,
            "tags": ["kopi", "dingin"]
        }),
    )
    .await;
    create_item(
        &app,
        json!({ "name": "gamma", "description": "juga ada", "quantity": 20, "tags": ["teh"] }),
    )
    .await;

    let names = |body: &Value| -> Vec<String> {
        body["data"]
            .as_array()
            .expect("list data must be an array")
            .iter()
            .map(|item| item["name"].as_str().expect("item name").to_string())
            .collect()
    };

    // sort=quantity, both directions.
    let (status, _h, body) = request(&app, "GET", "/api/items?sort=quantity&order=asc", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(names(&body), vec!["beta", "gamma", "alpha"], "body: {body}");
    let (status, _h, body) =
        request(&app, "GET", "/api/items?sort=quantity&order=desc", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(names(&body), vec!["alpha", "gamma", "beta"], "body: {body}");

    // sort=created_at: alpha is a full second older than the rest.
    let (status, _h, body) =
        request(&app, "GET", "/api/items?sort=created_at&order=asc", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(names(&body)[0], "alpha", "body: {body}");
    let stamps: Vec<u64> = body["data"]
        .as_array()
        .expect("list data")
        .iter()
        .map(|item| item["created_at"].as_u64().expect("created_at"))
        .collect();
    assert!(
        stamps.windows(2).all(|pair| pair[0] <= pair[1]),
        "created_at asc must be non-decreasing: {stamps:?}"
    );
    let (status, _h, body) =
        request(&app, "GET", "/api/items?sort=created_at&order=desc", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(names(&body)[2], "alpha", "body: {body}");

    // tag filter: exact tag match, case-insensitive, not a substring.
    let (status, _h, body) = request(&app, "GET", "/api/items?tag=KOPI", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(meta_u64(&body, "total"), Some(2), "body: {body}");
    let (status, _h, body) = request(&app, "GET", "/api/items?tag=kop", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(
        meta_u64(&body, "total"),
        Some(0),
        "tag filter must be exact, not substring: {body}"
    );

    // has_description true/false partition the list.
    let (status, _h, body) = request(&app, "GET", "/api/items?has_description=true", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(names(&body), vec!["beta", "gamma"], "body: {body}");
    let (status, _h, body) = request(&app, "GET", "/api/items?has_description=false", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(names(&body), vec!["alpha"], "body: {body}");

    // Filters combine with AND (tag + has_description + search).
    let (status, _h, body) = request(
        &app,
        "GET",
        "/api/items?tag=kopi&has_description=true",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(names(&body), vec!["beta"], "body: {body}");
    let (status, _h, body) = request(
        &app,
        "GET",
        "/api/items?tag=kopi&has_description=false&search=alpha",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(names(&body), vec!["alpha"], "body: {body}");
}

// ---------------------------------------------------------------------------
// HEAD errors: empty body, headers still describe the error
// ---------------------------------------------------------------------------

#[tokio::test]
async fn head_error_responses_have_empty_body() {
    let app = build_app();

    for (uri, expected) in [
        ("/api/items/999999", StatusCode::NOT_FOUND),
        ("/api/items/abc", StatusCode::BAD_REQUEST),
        ("/api/items/0", StatusCode::BAD_REQUEST),
        ("/api/tidak-ada", StatusCode::NOT_FOUND),
        ("/api/health", StatusCode::METHOD_NOT_ALLOWED),
        ("/api", StatusCode::METHOD_NOT_ALLOWED),
    ] {
        let (status, headers, bytes) = send_raw(&app, "HEAD", uri, None, &[]).await;
        assert_eq!(status, expected, "HEAD {uri}");
        assert!(
            bytes.is_empty(),
            "HEAD {uri} error body must be empty: {bytes:?}"
        );
        assert_eq!(
            headers.get(header::CACHE_CONTROL).unwrap(),
            "no-store",
            "HEAD {uri} API error must be no-store: {headers:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// CORS, request_id in body, per-route Cache-Control
// ---------------------------------------------------------------------------

#[tokio::test]
async fn cors_preflight_is_uniform_and_items_keep_allow() {
    let app = build_app();
    let preflight = |method: &'static str| {
        [
            ("origin", "https://example.com"),
            ("access-control-request-method", method),
            (
                "access-control-request-headers",
                "content-type, x-request-id",
            ),
        ]
    };

    // Non-items endpoint: preflight succeeds uniformly even though the
    // route itself only registers GET, and Allow lists exactly the
    // registered methods.
    let (status, headers, bytes) = send_raw(
        &app,
        "OPTIONS",
        "/api/search/wikipedia",
        None,
        &preflight("GET"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "preflight must succeed");
    assert!(bytes.is_empty(), "preflight must not return a body");
    assert_eq!(
        header_value(&headers, "access-control-allow-origin"),
        "*",
        "default CORS origin is wildcard: {headers:?}"
    );
    assert!(
        !headers.contains_key("access-control-allow-credentials"),
        "wildcard CORS must not allow credentials: {headers:?}"
    );
    assert_eq!(
        header_set(&headers, "access-control-allow-methods"),
        method_set(&["get", "post", "put", "patch", "delete", "head", "options", "trace",])
    );
    assert_eq!(
        header_set(&headers, "access-control-allow-headers"),
        method_set(&["content-type", "x-request-id"])
    );
    assert_eq!(allow_set(&headers), method_set(&["GET"]));
    assert_eq!(header_value(&headers, "cache-control"), "no-store");
    assert!(headers.contains_key("x-request-id"));

    // Items preflight keeps the exact Allow of the registered OPTIONS
    // handlers, collection and item alike.
    let (status, headers, _bytes) =
        send_raw(&app, "OPTIONS", "/api/items", None, &preflight("POST")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(header_value(&headers, "access-control-allow-origin"), "*");
    assert_eq!(allow_set(&headers), method_set(&["GET", "POST", "OPTIONS"]));
    let (status, headers, _bytes) = send_raw(
        &app,
        "OPTIONS",
        "/api/items/999999",
        None,
        &preflight("DELETE"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        allow_set(&headers),
        method_set(&["GET", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"])
    );

    // Plain OPTIONS (no preflight headers) is unchanged: items answer
    // 204 + Allow from their handler.
    let (status, headers, bytes) = send_raw(&app, "OPTIONS", "/api/items", None, &[]).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(bytes.is_empty());
    assert_eq!(allow_set(&headers), method_set(&["GET", "POST", "OPTIONS"]));

    // Actual cross-origin request: wildcard origin plus the exposed
    // headers JavaScript needs (request id, rate limit, retry-after).
    let (status, headers, body) = request_with_headers(
        &app,
        "GET",
        "/api",
        None,
        &[("origin", "https://example.com")],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(header_value(&headers, "access-control-allow-origin"), "*");
    assert_eq!(
        header_set(&headers, "access-control-expose-headers"),
        method_set(&[
            "x-request-id",
            "x-ratelimit-limit",
            "x-ratelimit-remaining",
            "x-ratelimit-reset",
            "retry-after",
        ])
    );
    assert_eq!(
        body["meta"]["request_id"],
        json!(header_value(&headers, "x-request-id"))
    );
}

#[tokio::test]
async fn cors_specific_origins_match_exactly() {
    let app = build_app_with_config(Config {
        cors_allowed_origins: vec![
            "https://app.example.com".to_string(),
            "http://localhost:5173".to_string(),
        ],
        ..Config::default()
    });

    for (origin, allowed) in [
        ("https://app.example.com", true),
        ("http://localhost:5173", true),
        ("https://sub.app.example.com", false),
        ("https://app.example.com.evil.example", false),
        ("http://app.example.com", false),
        ("https://evil.example.com", false),
    ] {
        let (status, headers, _bytes) = send_raw(
            &app,
            "OPTIONS",
            "/api/items",
            None,
            &[
                ("origin", origin),
                ("access-control-request-method", "POST"),
            ],
        )
        .await;
        assert_eq!(status, StatusCode::OK, "preflight from {origin}");
        if allowed {
            assert_eq!(
                header_value(&headers, "access-control-allow-origin"),
                origin,
                "allowed origin must be echoed exactly: {headers:?}"
            );
            assert!(
                header_set(&headers, "vary").contains("origin"),
                "specific-origin responses must Vary on Origin: {headers:?}"
            );
            assert!(
                !headers.contains_key("access-control-allow-credentials"),
                "credentials stay off for specific origins too: {headers:?}"
            );
        } else {
            assert!(
                !headers.contains_key("access-control-allow-origin"),
                "origin {origin} must not be allowed: {headers:?}"
            );
        }

        let (status, headers, _body) =
            request_with_headers(&app, "GET", "/api", None, &[("origin", origin)]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            headers.contains_key("access-control-allow-origin"),
            allowed,
            "actual request from {origin}: {headers:?}"
        );
    }
}

#[test]
#[should_panic(expected = "invalid CORS_ALLOWED_ORIGINS")]
fn invalid_cors_origin_fails_startup() {
    let _app = build_app_with_config(Config {
        cors_allowed_origins: vec!["https://example.com/path".to_string()],
        ..Config::default()
    });
}

#[tokio::test]
async fn request_id_in_success_and_error_bodies() {
    let app = build_app();
    let (id, _created) = create_item(&app, json!({ "name": "Kopi" })).await;
    let item_uri = format!("/api/items/{id}");

    // List: meta.request_id merges with meta.pagination, and a valid
    // client-supplied id is honored in header and body alike.
    let (status, headers, body) = request_with_headers(
        &app,
        "GET",
        "/api/items",
        None,
        &[("x-request-id", "client-req-1")],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(header_value(&headers, "x-request-id"), "client-req-1");
    assert_eq!(body["meta"]["request_id"], json!("client-req-1"));
    assert_eq!(meta_u64(&body, "total"), Some(1), "body: {body}");
    assert_eq!(body["meta"]["pagination"]["page"], json!(1));

    // Error: meta.request_id at the top level, equal to the header.
    let (status, headers, body) = request(&app, "GET", "/api/items/999999", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "body: {body}");
    assert_eq!(assert_error_shape(&body), "NOT_FOUND");
    assert_eq!(
        body["meta"]["request_id"],
        json!(header_value(&headers, "x-request-id")),
        "error meta.request_id must equal the header: {body}"
    );
    assert_eq!(header_value(&headers, "cache-control"), "no-store");

    // HEAD: empty body, but Content-Length matches the GET body
    // including meta.request_id (same client id on both).
    let (status, _headers, get_bytes) = send_raw(
        &app,
        "GET",
        &item_uri,
        None,
        &[("x-request-id", "client-req-2")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, headers, head_bytes) = send_raw(
        &app,
        "HEAD",
        &item_uri,
        None,
        &[("x-request-id", "client-req-2")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(head_bytes.is_empty(), "HEAD must not return a body");
    assert_eq!(
        header_value(&headers, "content-length"),
        get_bytes.len().to_string(),
        "HEAD content-length must match the GET body length"
    );
    assert_eq!(header_value(&headers, "x-request-id"), "client-req-2");
}

#[tokio::test]
async fn cache_control_is_per_route_and_errors_never_cached() {
    let app = build_app();

    for (uri, expected) in [
        ("/api/endpoints", "public, max-age=300"),
        ("/api", "public, max-age=60"),
        ("/api/health", "no-store"),
        ("/api/items", "no-store"),
        ("/api/tools/password", "no-store"),
        ("/api/tools/qr?text=halo", "no-store"),
        ("/api/facts/random?source=curated", "no-store"),
        ("/api/facts/quotes", "no-store"),
    ] {
        let (status, headers, body) = request(&app, "GET", uri, None).await;
        assert_eq!(status, StatusCode::OK, "GET {uri} body: {body}");
        assert_eq!(
            header_value(&headers, "cache-control"),
            expected,
            "GET {uri}"
        );
    }

    // QR SVG is deterministic: cached for a day.
    let (status, headers, bytes) =
        send_raw(&app, "GET", "/api/tools/qr?text=halo&format=svg", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        header_value(&headers, "content-type").starts_with("image/svg+xml"),
        "headers: {headers:?}"
    );
    assert_eq!(
        header_value(&headers, "cache-control"),
        "public, max-age=86400"
    );
    assert!(!bytes.is_empty());

    // Mutations are never cached.
    let (status, headers, body) =
        request(&app, "POST", "/api/items", Some(json!({ "name": "Kopi" }))).await;
    assert_eq!(status, StatusCode::CREATED, "body: {body}");
    assert_eq!(header_value(&headers, "cache-control"), "no-store");

    // Errors on otherwise-public routes are no-store.
    for uri in [
        "/api/endpoints?method=FETCH",
        "/api/search/wikipedia?foo=1",
        "/api/facts/random?source=bogus",
        "/api/downloader/tiktok?foo=1",
    ] {
        let (status, headers, body) = request(&app, "GET", uri, None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "GET {uri} body: {body}");
        assert_eq!(
            header_value(&headers, "cache-control"),
            "no-store",
            "GET {uri} error must not be cached"
        );
    }
}

#[tokio::test]
async fn query_guard_and_value_errors_aggregate_in_one_400() {
    let app = build_app();

    // The reported bug: unknown key plus two invalid values must all
    // be reported at once, exactly once each.
    let (status, _headers, body) =
        request(&app, "GET", "/api/items?page=0&per_page=9999&foo=1", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "body: {body}");
    assert_eq!(assert_error_shape(&body), "INVALID_QUERY");
    let fields = validation_fields(&body);
    assert_eq!(
        fields.iter().cloned().collect::<BTreeSet<_>>(),
        ["foo", "page", "per_page"]
            .iter()
            .map(|field| field.to_string())
            .collect::<BTreeSet<_>>(),
        "body: {body}"
    );
    assert_eq!(fields.len(), 3, "no duplicated errors: {body}");

    // Duplicate key plus invalid value plus unknown key.
    let (status, _headers, body) =
        request(&app, "GET", "/api/items?page=0&page=2&foo=1", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "body: {body}");
    let codes: BTreeSet<String> = body["error"]["details"]["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|error| {
            format!(
                "{}:{}",
                error["field"].as_str().unwrap(),
                error["code"].as_str().unwrap()
            )
        })
        .collect();
    for expected in [
        "page:INVALID_VALUE",
        "page:DUPLICATE_FIELD",
        "foo:UNKNOWN_FIELD",
    ] {
        assert!(codes.contains(expected), "missing {expected} in {body}");
    }

    // Same aggregation on catalog and search routes (no upstream call
    // happens: validation rejects first).
    for (uri, expected_fields) in [
        ("/api/endpoints?method=FETCH&foo=1", vec!["foo", "method"]),
        (
            "/api/search/wikipedia?limit=0&foo=1",
            vec!["foo", "limit", "q"],
        ),
    ] {
        let (status, _headers, body) = request(&app, "GET", uri, None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "GET {uri} body: {body}");
        let fields: BTreeSet<String> = validation_fields(&body).into_iter().collect();
        for field in expected_fields {
            assert!(fields.contains(field), "GET {uri} missing {field}: {body}");
        }
    }
}
