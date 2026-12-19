//! Integration tests for frontend serving: root HTML, SPA fallback,
//! hashed-asset caching, and the boundary that keeps `/api` JSON.
//!
//! Assumes the frontend has been built before `cargo test` (the
//! coordinator builds it on dekstop first); `require_frontend_dist`
//! fails with a clear message when `dist/index.html` is missing instead
//! of asserting a 503.
//!
//! Contract:
//! - `GET|HEAD /` -> `dist/index.html`, `text/html`, `Cache-Control:
//!   no-cache`; HEAD has an empty body and the GET content-length.
//! - SPA fallback: unknown non-API GET/HEAD paths serve the same index.
//! - The fallback never swallows `/api`: unknown API paths stay 404
//!   JSON envelopes. API `Cache-Control` is per route (`/api` public
//!   60s, `/api/endpoints` public 300s, health/items/errors no-store).
//! - Hashed assets (`/assets/<name>-<hash>.js|css`) are immutable:
//!   `Cache-Control: public, max-age=31536000, immutable`.
//! - Non-GET/HEAD methods on frontend paths -> 405 + `Allow`.

mod common;

use axum::http::{header, StatusCode};
use axum::Router;
use rust_axum_rest_api::modules::config::Config;
use rust_axum_rest_api::{build_app, build_app_with_config};
use serde_json::json;

use common::{
    assert_error_shape, cache_max_age, hashed_asset_path, header_str, is_hashed_asset,
    request_json, require_frontend_dist, send_raw,
};

/// App wired to the dist the helper located on disk, so the test does
/// not depend on the process working directory. `static_dir` is an
/// `Option<String>` in the real `Config` (`None` = auto-discover).
fn frontend_app() -> Router {
    build_app_with_config(Config {
        static_dir: Some(require_frontend_dist().display().to_string()),
        ..Config::default()
    })
}

fn assert_index_html(headers: &axum::http::HeaderMap, bytes: &[u8]) -> String {
    let content_type = header_str(headers, header::CONTENT_TYPE.as_str());
    assert!(
        content_type.starts_with("text/html"),
        "index must be text/html, got {content_type}"
    );
    let cache_control = header_str(headers, header::CACHE_CONTROL.as_str());
    assert!(
        cache_control.contains("no-cache"),
        "index must be no-cache, got {cache_control}"
    );
    assert!(
        !cache_control.contains("immutable"),
        "index must not be immutable, got {cache_control}"
    );
    let html = String::from_utf8(bytes.to_vec()).expect("index.html must be UTF-8");
    let lower = html.to_lowercase();
    assert!(
        lower.contains("<!doctype html") || lower.contains("<html"),
        "root must serve HTML, not a JSON envelope: {html:.200}"
    );
    assert!(
        !html.trim_start().starts_with('{'),
        "root must not serve the JSON envelope: {html:.200}"
    );
    html
}

#[tokio::test]
async fn root_get_and_head_serve_frontend_index() {
    let app = frontend_app();

    let (status, headers, bytes) = send_raw(&app, "GET", "/", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let html = assert_index_html(&headers, &bytes);
    assert!(!html.is_empty());

    // HEAD: same headers, empty body, content-length of the GET body.
    let (status, head_headers, head_bytes) = send_raw(&app, "HEAD", "/", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(head_bytes.is_empty(), "HEAD / must not return a body");
    assert!(
        header_str(&head_headers, header::CONTENT_TYPE.as_str()).starts_with("text/html"),
        "HEAD / content-type: {head_headers:?}"
    );
    assert!(
        header_str(&head_headers, header::CACHE_CONTROL.as_str()).contains("no-cache"),
        "HEAD / cache-control: {head_headers:?}"
    );
    let content_length: usize = header_str(&head_headers, header::CONTENT_LENGTH.as_str())
        .parse()
        .expect("HEAD / content-length must be a number");
    assert_eq!(
        content_length,
        bytes.len(),
        "HEAD / content-length must match the GET body length"
    );
}

#[tokio::test]
async fn default_build_app_also_serves_frontend_at_root() {
    // build_app() (default config, `static_dir: None`) must find the
    // built dist on its own via auto-discovery (`frontend/dist`
    // relative to the CWD, which is the package root under
    // `cargo test`, then executable ancestors); only the
    // explicit-config tests above may rely on the helper path.
    require_frontend_dist();
    let app = build_app();
    let (status, headers, bytes) = send_raw(&app, "GET", "/", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_index_html(&headers, &bytes);
}

#[tokio::test]
async fn spa_fallback_serves_index_for_unknown_frontend_routes() {
    let app = frontend_app();
    let (status, _headers, index_bytes) = send_raw(&app, "GET", "/", None, None).await;
    assert_eq!(status, StatusCode::OK);

    for uri in [
        "/dashboard",
        "/dashboard/items/123",
        "/pengaturan/profil?tab=keamanan",
        // Not under the /api segment, so it is a frontend route.
        "/apixyz",
    ] {
        let (status, headers, bytes) = send_raw(&app, "GET", uri, None, None).await;
        assert_eq!(status, StatusCode::OK, "GET {uri}");
        assert_index_html(&headers, &bytes);
        assert_eq!(bytes, index_bytes, "GET {uri} must serve the index");
    }

    // HEAD on an SPA route behaves like HEAD /.
    let (status, headers, bytes) = send_raw(&app, "HEAD", "/dashboard", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(bytes.is_empty(), "HEAD SPA route must not return a body");
    assert!(
        header_str(&headers, header::CACHE_CONTROL.as_str()).contains("no-cache"),
        "HEAD SPA cache-control: {headers:?}"
    );
}

#[tokio::test]
async fn spa_fallback_never_swallows_api_paths() {
    let app = frontend_app();

    // Unknown API paths stay JSON 404 envelopes for every method, never
    // the SPA index.
    for (method, uri) in [
        ("GET", "/api/tidak-ada"),
        ("POST", "/api/tidak-ada"),
        ("DELETE", "/api/tidak-ada/123"),
        ("GET", "/api/items/999999"),
        ("GET", "/api/"),
    ] {
        let (status, headers, body) = request_json(&app, method, uri, None, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {uri} body: {body}");
        assert_eq!(assert_error_shape(&body), "NOT_FOUND", "{method} {uri}");
        assert!(
            header_str(&headers, header::CONTENT_TYPE.as_str()).starts_with("application/json"),
            "{method} {uri} must be JSON: {headers:?}"
        );
        assert_eq!(
            header_str(&headers, header::CACHE_CONTROL.as_str()),
            "no-store",
            "{method} {uri} API error must be no-store"
        );
    }

    // HEAD on an unknown API path: 404 with an empty body, not the index.
    let (status, _headers, bytes) = send_raw(&app, "HEAD", "/api/tidak-ada", None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(bytes.is_empty(), "HEAD API 404 body must be empty");

    // The real API routes still answer JSON next to the fallback.
    let (status, headers, body) = request_json(&app, "GET", "/api", None, None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["success"], json!(true), "body: {body}");
    assert_eq!(
        header_str(&headers, header::CACHE_CONTROL.as_str()),
        "public, max-age=60"
    );
}

#[tokio::test]
async fn hashed_assets_are_immutable_and_index_is_no_cache() {
    let app = frontend_app();

    let (status, headers, bytes) = send_raw(&app, "GET", "/", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let html = assert_index_html(&headers, &bytes);
    let asset_path = hashed_asset_path(&html);
    assert!(is_hashed_asset(&asset_path), "asset path: {asset_path}");

    let (status, headers, asset_bytes) = send_raw(&app, "GET", &asset_path, None, None).await;
    assert_eq!(status, StatusCode::OK, "GET {asset_path}");
    assert!(!asset_bytes.is_empty(), "asset body must not be empty");
    let content_type = header_str(&headers, header::CONTENT_TYPE.as_str());
    if asset_path.ends_with(".js") {
        assert!(
            content_type.contains("javascript"),
            "JS asset content-type: {content_type}"
        );
    } else {
        assert!(
            content_type.starts_with("text/css"),
            "CSS asset content-type: {content_type}"
        );
    }
    let cache_control = header_str(&headers, header::CACHE_CONTROL.as_str());
    assert!(
        cache_control.contains("immutable"),
        "hashed asset must be immutable, got {cache_control}"
    );
    let max_age = cache_max_age(cache_control)
        .unwrap_or_else(|| panic!("hashed asset needs max-age, got {cache_control}"));
    assert!(
        max_age >= 2_592_000,
        "hashed asset max-age must be long-lived (>= 30 days), got {max_age}"
    );

    // HEAD on the asset: same cache headers, empty body.
    let (status, headers, bytes) = send_raw(&app, "HEAD", &asset_path, None, None).await;
    assert_eq!(status, StatusCode::OK, "HEAD {asset_path}");
    assert!(bytes.is_empty(), "HEAD asset must not return a body");
    assert!(
        header_str(&headers, header::CACHE_CONTROL.as_str()).contains("immutable"),
        "HEAD asset cache-control: {headers:?}"
    );
}

#[tokio::test]
async fn missing_hashed_asset_is_404_not_spa_index() {
    let app = frontend_app();
    // A stale index referencing a deleted bundle must fail as an asset
    // miss, not silently receive HTML with a JS content type expected.
    let (status, headers, bytes) =
        send_raw(&app, "GET", "/assets/index-zzzzzzzz.js", None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let content_type = header_str(&headers, header::CONTENT_TYPE.as_str());
    assert!(
        !content_type.starts_with("text/html"),
        "missing asset must not serve the SPA index: {headers:?}"
    );
    let body = String::from_utf8_lossy(&bytes).to_lowercase();
    assert!(
        !body.contains("<!doctype html"),
        "missing asset body must not be the index HTML"
    );
    assert_eq!(
        header_str(&headers, header::CACHE_CONTROL.as_str()),
        "no-store",
        "a 404 asset must not be cached as immutable"
    );
}

#[tokio::test]
async fn api_cache_control_is_per_route_while_index_is_no_cache() {
    let app = frontend_app();

    for (uri, expected) in [
        ("/api", "public, max-age=60"),
        ("/api/health", "no-store"),
        ("/api/endpoints", "public, max-age=300"),
        ("/api/items", "no-store"),
    ] {
        let (status, headers, body) = request_json(&app, "GET", uri, None, None).await;
        assert_eq!(status, StatusCode::OK, "GET {uri} body: {body}");
        assert_eq!(
            header_str(&headers, header::CACHE_CONTROL.as_str()),
            expected,
            "GET {uri} cache-control"
        );
    }

    let (status, headers, _bytes) = send_raw(&app, "GET", "/", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let cache_control = header_str(&headers, header::CACHE_CONTROL.as_str());
    assert!(
        cache_control.contains("no-cache") && !cache_control.contains("no-store"),
        "index must be no-cache (revalidate), not no-store: {cache_control}"
    );
}

#[tokio::test]
async fn wrong_method_on_frontend_paths_is_405_with_allow() {
    let app = frontend_app();

    for (method, uri) in [
        ("POST", "/"),
        ("PUT", "/"),
        ("DELETE", "/dashboard"),
        ("POST", "/dashboard/items"),
    ] {
        let (status, headers, body) = request_json(&app, method, uri, None, None).await;
        assert_eq!(
            status,
            StatusCode::METHOD_NOT_ALLOWED,
            "{method} {uri} body: {body}"
        );
        assert_error_shape(&body);
        let allow = header_str(&headers, header::ALLOW.as_str());
        assert!(
            allow.contains("GET") && allow.contains("HEAD"),
            "{method} {uri} Allow must list GET and HEAD: {allow}"
        );
    }
}
