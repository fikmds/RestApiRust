//! Integration tests for the full application router (`build_app()`).
//!
//! Written against the public contract:
//! - success envelope `{ success: true, data, meta? }`
//! - error envelope `{ success: false, error: { code, message, details? } }`
//! - endpoints: `GET /`, `GET /api/health`, `GET /api/endpoints`
//!   (filters `method`/`plugin`/`search`), `TRACE /api/system/trace`,
//!   `GET|POST|OPTIONS /api/items`,
//!   `GET|PUT|PATCH|DELETE|HEAD|OPTIONS /api/items/{id}`
//! - item `{ id, name, description, quantity, tags, created_at, updated_at }`
//! - `POST` -> 201 + `Location`, `DELETE`/`OPTIONS` -> 204 (+ `Allow`),
//!   validation -> 422, malformed JSON -> 400, unknown route/item -> 404
//!   envelope, wrong method -> 405 envelope + `Allow`.
//!
//! Each test builds a fresh `build_app()`, so in-memory state never leaks
//! between tests. Requests go through `tower::ServiceExt::oneshot`; no
//! socket is opened.

use std::collections::BTreeSet;

use axum::body::Body;
use axum::http::{header, HeaderMap, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rust_axum_rest_api::build_app;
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
// Root & health
// ---------------------------------------------------------------------------

#[tokio::test]
async fn root_and_health_return_success_envelope() {
    let app = build_app();

    let (status, _headers, body) = request(&app, "GET", "/", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_success(&body);
    assert!(
        body["data"].is_object(),
        "root data must be an object: {body}"
    );

    let (status, _headers, body) = request(&app, "GET", "/api/health", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_success(&body);
    assert_eq!(body["data"]["status"], json!("ok"), "body: {body}");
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
        assert_error_shape(&body);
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

    // Invalid list query values are validation errors too.
    let (status, _headers, body) = request(&app, "GET", "/api/items?page=0", None).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "body: {body}");
    assert_error_shape(&body);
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

    let (status, _headers, body) = request(&app, "GET", "/tidak-ada", None).await;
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
    let (status_404, _h, body_404) = request(&app, "GET", "/tidak-ada", None).await;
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

    // The full contract surface: 4 system + 9 items endpoints.
    let expected: BTreeSet<(String, String)> = [
        ("GET", "/"),
        ("GET", "/api/health"),
        ("GET", "/api/endpoints"),
        ("TRACE", "/api/system/trace"),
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
    assert_eq!(entries.len(), 13, "body: {body}");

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

    // Every entry is well formed and owned by a known plugin.
    for entry in entries {
        for field in ["method", "path", "plugin"] {
            let value = entry[field]
                .as_str()
                .unwrap_or_else(|| panic!("entry.{field} must be a string: {entry}"));
            assert!(
                !value.is_empty(),
                "entry.{field} must not be empty: {entry}"
            );
        }
        assert!(
            ["system", "items"].contains(&entry["plugin"].as_str().expect("plugin")),
            "unknown plugin in entry: {entry}"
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

    // Plugin ownership: system endpoints vs items endpoints.
    assert_eq!(
        find_endpoint(entries, "GET", "/api/health")["plugin"],
        json!("system")
    );
    assert_eq!(
        find_endpoint(entries, "TRACE", "/api/system/trace")["plugin"],
        json!("system")
    );
    assert_eq!(
        find_endpoint(entries, "POST", "/api/items")["plugin"],
        json!("items")
    );
    assert_eq!(
        find_endpoint(entries, "DELETE", "/api/items/{id}")["plugin"],
        json!("items")
    );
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
    for param_name in ["page", "per_page", "search"] {
        let param = find_param(list, param_name);
        assert_eq!(param["location"], json!("query"), "param: {param}");
        assert_eq!(param["required"], json!(false), "param: {param}");
    }
    let catalog = find_endpoint(entries, "GET", "/api/endpoints");
    for param_name in ["method", "plugin", "search"] {
        let param = find_param(catalog, param_name);
        assert_eq!(param["location"], json!("query"), "param: {param}");
        assert_eq!(param["required"], json!(false), "param: {param}");
    }
}

#[tokio::test]
async fn endpoints_filters_by_method_plugin_and_search() {
    let app = build_app();

    // method=POST: only POST entries (exactly the create endpoint).
    let (status, _headers, body) = request(&app, "GET", "/api/endpoints?method=POST", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_success(&body);
    let entries = endpoint_entries(&body);
    assert_eq!(body["data"]["total"], json!(entries.len()), "body: {body}");
    assert_eq!(entries.len(), 1, "body: {body}");
    assert!(entries.iter().all(|entry| entry["method"] == json!("POST")));
    assert_eq!(entries[0]["path"], json!("/api/items"));

    // The method filter is case-insensitive.
    let (status, _headers, body) = request(&app, "GET", "/api/endpoints?method=get", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let entries = endpoint_entries(&body);
    assert!(!entries.is_empty(), "body: {body}");
    assert!(entries.iter().all(|entry| entry["method"] == json!("GET")));

    // plugin=items: only items entries (3 collection + 6 item = 9).
    let (status, _headers, body) = request(&app, "GET", "/api/endpoints?plugin=items", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let entries = endpoint_entries(&body);
    assert_eq!(body["data"]["total"], json!(entries.len()), "body: {body}");
    assert_eq!(entries.len(), 9, "body: {body}");
    assert!(entries
        .iter()
        .all(|entry| entry["plugin"] == json!("items")));

    // plugin=system: the 4 system endpoints.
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
            "{} {} {} {} {}",
            entry["method"].as_str().unwrap_or_default(),
            entry["path"].as_str().unwrap_or_default(),
            entry["plugin"].as_str().unwrap_or_default(),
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
    let (status, _headers, body) =
        request(&app, "GET", "/api/endpoints?method=GET&plugin=items", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let entries = endpoint_entries(&body);
    assert_eq!(entries.len(), 2, "body: {body}");
    assert!(entries
        .iter()
        .all(|entry| entry["method"] == json!("GET") && entry["plugin"] == json!("items")));

    // A filter that matches nothing is an empty list, not an error.
    let (status, _headers, body) =
        request(&app, "GET", "/api/endpoints?plugin=tidak-ada", None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_success(&body);
    assert_eq!(body["data"]["total"], json!(0), "body: {body}");
    assert!(endpoint_entries(&body).is_empty(), "body: {body}");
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
    // Regression: GET registrations must not implicitly serve HEAD;
    // only HEAD /api/items/{id} exists in the catalog.
    let app = build_app();
    for uri in ["/", "/api/health", "/api/endpoints"] {
        let (status, headers, _body) = request(&app, "HEAD", uri, None).await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "HEAD {uri}");
        assert_eq!(
            allow_set(&headers),
            method_set(&["GET"]),
            "HEAD {uri} Allow must be exactly GET"
        );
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
        ("GET", "/", &[]),
        ("GET", "/api/health", &[]),
        (
            "GET",
            "/api/endpoints",
            &[
                "query:method:string:false",
                "query:plugin:string:false",
                "query:search:string:false",
            ],
        ),
        ("TRACE", "/api/system/trace", &[]),
        (
            "GET",
            "/api/items",
            &[
                "query:page:integer:false",
                "query:per_page:integer:false",
                "query:search:string:false",
                "query:sort:string:false",
                "query:order:string:false",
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

    // Over-long search needle -> 422, not a free CPU scan.
    let uri = format!("/api/items?search={}", "a".repeat(101));
    let (status, _h, body) = request(&app, "GET", &uri, None).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "body: {body}");
}
