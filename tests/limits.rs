//! Integration tests for injectable limits: per-IP token-bucket rate
//! limiting and the request body limit, both configured through
//! `build_app_with_config(Config)`.
//!
//! Real config API (see `src/modules/config.rs` / `src/modules/limit.rs`):
//! - `Config { host: String, port: u16, static_dir: Option<String>,
//!   limits: LimitConfig }`, `Config::default()` roomy enough that the
//!   pre-existing suites (many requests per app instance) never trip it.
//! - `LimitConfig` carries one per-minute limit per request class
//!   (`read_per_minute`, `list_per_minute`, `write_per_minute`) plus
//!   `global_per_minute` / `global_write_per_minute`, and
//!   `max_body_bytes` among others; it implements `Default`, so tests
//!   override only the fields under test.
//!
//! Rate-limit contract (token bucket, capacity = the per-minute limit,
//! refill = limit/60 tokens per second):
//! - Classes: `List` is exactly `GET /api/items`; `Read` is other
//!   GET/HEAD/OPTIONS/TRACE API requests; `Write` is every other API
//!   method. Each class has its own per-IP bucket, shared across the
//!   routes of that class but not across classes. A global bucket (and
//!   a global-write bucket for writes) binds across IPs on top.
//! - `/api/health` (any method) and all non-API paths (frontend/static)
//!   are exempt: they never consume quota and carry no
//!   `x-ratelimit-*` headers.
//! - Bucket key is the client IP from the `ConnectInfo` extension;
//!   separate app instances never share buckets.
//! - Allowed responses carry `x-ratelimit-limit` (the class limit),
//!   `x-ratelimit-remaining`, and `x-ratelimit-reset`. Rejection is a
//!   429 envelope with code `RATE_LIMITED`, details
//!   `{retry_after_seconds, limit, window_seconds: 60}`, `Retry-After`
//!   (seconds, >= 1), `x-ratelimit-limit` of the binding bucket, and
//!   `x-ratelimit-remaining: 0`.
//! - A 413 from the body limit (declared `Content-Length` guard or the
//!   body extractor) still carries the `x-ratelimit-*` headers: the
//!   request consumed write quota before being rejected.
//! - The global request timeout answers 504 `GATEWAY_TIMEOUT` (unit
//!   test in `src/modules/limit.rs`), not 408.

mod common;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use axum::body::Body;
use axum::http::{header, HeaderMap, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rust_axum_rest_api::build_app_with_config;
use rust_axum_rest_api::modules::config::{Config, LimitConfig};
use serde_json::json;
use tower::ServiceExt;

use common::{
    assert_error_shape, hashed_asset_path, header_str, request_json, require_frontend_dist,
    send_raw,
};

fn app_with_limits(limits: LimitConfig) -> Router {
    build_app_with_config(Config {
        limits,
        ..Config::default()
    })
}

/// App with small per-class limits; the global buckets stay at their
/// roomy defaults (6000 / 300 per minute) so the per-IP class bucket
/// is always the one that binds.
fn rate_limited_app(read_per_minute: u32, list_per_minute: u32, write_per_minute: u32) -> Router {
    app_with_limits(LimitConfig {
        read_per_minute,
        list_per_minute,
        write_per_minute,
        ..LimitConfig::default()
    })
}

fn peer(ip: IpAddr) -> Option<SocketAddr> {
    Some(SocketAddr::new(ip, 49_152))
}

fn ipv4(last: u8) -> Option<SocketAddr> {
    peer(IpAddr::V4(Ipv4Addr::new(203, 0, 113, last)))
}

/// Sends a request with explicit headers (the shared helpers cannot
/// declare a `Content-Length` larger than the actual body, which is
/// what the early body-limit guard keys on).
async fn send_with_headers(
    app: &Router,
    method: &str,
    uri: &str,
    body: &str,
    headers: &[(&str, &str)],
) -> (StatusCode, HeaderMap, serde_json::Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let request = builder
        .body(Body::from(body.to_string()))
        .expect("request must build");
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
        .to_bytes();
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).expect("response body must be JSON");
    (parts.status, parts.headers, value)
}

#[tokio::test]
async fn rate_limit_returns_429_with_retry_after_and_headers() {
    // Read class (`GET /api`): capacity 3 tokens, refill 3/60 per
    // second, so the burst drains 2, 1, 0 remaining and the next
    // request is rejected long before a whole token refills (~20 s).
    let app = rate_limited_app(3, 3, 3);
    let client = ipv4(10);

    for remaining in ["2", "1", "0"] {
        let (status, headers, body) = request_json(&app, "GET", "/api", None, client).await;
        assert_eq!(status, StatusCode::OK, "body: {body}");
        assert_eq!(header_str(&headers, "x-ratelimit-limit"), "3");
        assert_eq!(
            header_str(&headers, "x-ratelimit-remaining"),
            remaining,
            "headers: {headers:?}"
        );
        let reset: u64 = header_str(&headers, "x-ratelimit-reset")
            .parse()
            .expect("x-ratelimit-reset must be epoch seconds");
        assert!(reset > 0, "x-ratelimit-reset: {reset}");
    }

    let (status, headers, body) = request_json(&app, "GET", "/api", None, client).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "body: {body}");
    assert_eq!(assert_error_shape(&body), "RATE_LIMITED", "body: {body}");
    let retry_after: u64 = header_str(&headers, header::RETRY_AFTER.as_str())
        .parse()
        .expect("Retry-After must be whole seconds");
    // One token at 3/minute takes 20 s to refill; the elapsed burst
    // time only shaves a fraction off, so this stays within 1..=20.
    assert!(
        (1..=20).contains(&retry_after),
        "Retry-After must reflect the refill rate, got {retry_after}"
    );
    assert_eq!(header_str(&headers, "x-ratelimit-limit"), "3");
    assert_eq!(header_str(&headers, "x-ratelimit-remaining"), "0");
    assert_eq!(
        header_str(&headers, header::CACHE_CONTROL.as_str()),
        "no-store",
        "429 API response must be no-store"
    );
    // The envelope details mirror the headers.
    assert_eq!(body["error"]["details"]["limit"], json!(3), "body: {body}");
    assert_eq!(
        body["error"]["details"]["retry_after_seconds"],
        json!(retry_after),
        "body: {body}"
    );
    assert_eq!(
        body["error"]["details"]["window_seconds"],
        json!(60),
        "body: {body}"
    );

    // Still limited on the next request (no free reset after a 429,
    // and refill is far too slow to have produced a token already).
    let (status, _headers, _body) = request_json(&app, "GET", "/api", None, client).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn rate_limit_bucket_is_shared_within_a_class_not_across_classes() {
    let app = rate_limited_app(2, 1, 1);
    let client = ipv4(11);

    // The read bucket is shared across read routes: `/api` and
    // `/api/endpoints` drain the same 2 tokens...
    let (status, _h, _b) = request_json(&app, "GET", "/api", None, client).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _h, _b) = request_json(&app, "GET", "/api/endpoints", None, client).await;
    assert_eq!(status, StatusCode::OK);
    // ...so a third read route is rejected before its handler runs
    // (429, not the 404 the unknown item would otherwise produce).
    let (status, _h, body) = request_json(&app, "GET", "/api/items/999999", None, client).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "body: {body}");

    // The list class (`GET /api/items` exactly) has its own bucket:
    // one slot, untouched by the exhausted read bucket.
    let (status, headers, body) = request_json(&app, "GET", "/api/items", None, client).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(header_str(&headers, "x-ratelimit-limit"), "1");
    assert_eq!(header_str(&headers, "x-ratelimit-remaining"), "0");
    let (status, _h, _b) = request_json(&app, "GET", "/api/items", None, client).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);

    // The write class has its own bucket too.
    let (status, headers, body) = request_json(
        &app,
        "POST",
        "/api/items",
        Some(json!({ "name": "Kopi" })),
        client,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "body: {body}");
    assert_eq!(header_str(&headers, "x-ratelimit-limit"), "1");
    assert_eq!(header_str(&headers, "x-ratelimit-remaining"), "0");
    let (status, _h, _b) = request_json(
        &app,
        "POST",
        "/api/items",
        Some(json!({ "name": "Teh" })),
        client,
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn rate_limit_is_per_ip_via_connect_info() {
    // List class, capacity 2.
    let app = rate_limited_app(1200, 2, 60);
    let client_a = ipv4(20);
    let client_b = peer(IpAddr::V6(Ipv6Addr::LOCALHOST));

    for _ in 0..2 {
        let (status, _h, _b) = request_json(&app, "GET", "/api/items", None, client_a).await;
        assert_eq!(status, StatusCode::OK);
    }
    let (status, _h, _b) = request_json(&app, "GET", "/api/items", None, client_a).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);

    // A different client IP has its own full bucket.
    let (status, headers, body) = request_json(&app, "GET", "/api/items", None, client_b).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(header_str(&headers, "x-ratelimit-remaining"), "1");

    // And client A is still limited afterwards.
    let (status, _h, _b) = request_json(&app, "GET", "/api/items", None, client_a).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn rate_limit_buckets_are_not_shared_between_instances() {
    let first = rate_limited_app(1200, 1, 60);
    let second = rate_limited_app(1200, 1, 60);
    let client = ipv4(30);

    let (status, _h, _b) = request_json(&first, "GET", "/api/items", None, client).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _h, _b) = request_json(&first, "GET", "/api/items", None, client).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);

    // Same IP, fresh instance: full bucket again.
    let (status, headers, body) = request_json(&second, "GET", "/api/items", None, client).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(header_str(&headers, "x-ratelimit-remaining"), "0");
}

#[tokio::test]
async fn global_and_global_write_buckets_bind_across_ips() {
    // Global bucket capacity 2: two reads from two different IPs pass,
    // a third IP is rejected even though its own read bucket is full.
    // The reported limit is the binding (global) bucket's.
    let app = app_with_limits(LimitConfig {
        global_per_minute: 2,
        ..LimitConfig::default()
    });
    for last in [81, 82] {
        let (status, _h, body) = request_json(&app, "GET", "/api", None, ipv4(last)).await;
        assert_eq!(status, StatusCode::OK, "body: {body}");
    }
    let (status, headers, body) = request_json(&app, "GET", "/api", None, ipv4(83)).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "body: {body}");
    assert_eq!(header_str(&headers, "x-ratelimit-limit"), "2");
    assert_eq!(header_str(&headers, "x-ratelimit-remaining"), "0");

    // Global-write bucket capacity 1: the first write from any IP
    // passes, the next write (another IP, own write bucket untouched)
    // is rejected; reads are not charged to the global-write bucket.
    let app = app_with_limits(LimitConfig {
        global_write_per_minute: 1,
        ..LimitConfig::default()
    });
    let (status, _h, body) = request_json(
        &app,
        "POST",
        "/api/items",
        Some(json!({ "name": "Kopi" })),
        ipv4(84),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "body: {body}");
    let (status, headers, body) = request_json(
        &app,
        "POST",
        "/api/items",
        Some(json!({ "name": "Teh" })),
        ipv4(85),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "body: {body}");
    assert_eq!(header_str(&headers, "x-ratelimit-limit"), "1");
    let (status, _h, body) = request_json(&app, "GET", "/api", None, ipv4(85)).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
}

#[tokio::test]
async fn rate_limit_can_be_disabled() {
    let app = app_with_limits(LimitConfig {
        rate_limit_enabled: false,
        read_per_minute: 1,
        list_per_minute: 1,
        write_per_minute: 1,
        global_per_minute: 1,
        global_write_per_minute: 1,
        ..LimitConfig::default()
    });
    let client = ipv4(86);
    for _ in 0..3 {
        let (status, headers, body) = request_json(&app, "GET", "/api/items", None, client).await;
        assert_eq!(status, StatusCode::OK, "body: {body}");
        assert!(
            !headers.contains_key("x-ratelimit-limit"),
            "disabled limiter must not stamp headers: {headers:?}"
        );
    }
}

#[tokio::test]
async fn health_is_exempt_and_does_not_consume_quota() {
    // List capacity 2.
    let app = rate_limited_app(1200, 2, 60);
    let client = ipv4(40);

    // Health checks never consume quota, however many arrive, and
    // carry no rate-limit headers.
    for _ in 0..5 {
        let (status, headers, body) = request_json(&app, "GET", "/api/health", None, client).await;
        assert_eq!(status, StatusCode::OK, "body: {body}");
        assert_eq!(body["data"]["status"], json!("ok"));
        assert!(
            !headers.contains_key("x-ratelimit-limit"),
            "health must be exempt: {headers:?}"
        );
    }
    // The full list quota is still available afterwards.
    for _ in 0..2 {
        let (status, _h, _b) = request_json(&app, "GET", "/api/items", None, client).await;
        assert_eq!(status, StatusCode::OK);
    }
    let (status, _h, _b) = request_json(&app, "GET", "/api/items", None, client).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);

    // Health stays reachable while the client is rate limited (that is
    // the point of the exemption: liveness probes must keep working).
    let (status, _h, body) = request_json(&app, "GET", "/api/health", None, client).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
}

#[tokio::test]
async fn frontend_and_static_are_exempt_from_rate_limit() {
    let app = build_app_with_config(Config {
        static_dir: Some(require_frontend_dist().display().to_string()),
        limits: LimitConfig {
            read_per_minute: 1,
            list_per_minute: 1,
            write_per_minute: 1,
            ..LimitConfig::default()
        },
        ..Config::default()
    });
    let client = ipv4(50);

    // Index, SPA fallback, and the hashed asset are all exempt and do
    // not consume the single list slot.
    let (status, headers, index_bytes) = send_raw(&app, "GET", "/", None, client).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !headers.contains_key("x-ratelimit-limit"),
        "static serving must be exempt: {headers:?}"
    );
    let index_html = String::from_utf8(index_bytes).expect("index must be UTF-8");
    let asset_path = hashed_asset_path(&index_html);
    for uri in ["/", "/dashboard", asset_path.as_str(), "/"] {
        let (status, _h, _bytes) = send_raw(&app, "GET", uri, None, client).await;
        assert_eq!(status, StatusCode::OK, "GET {uri} must be exempt");
    }

    // The one list slot is untouched, then the limit bites.
    let (status, _h, _b) = request_json(&app, "GET", "/api/items", None, client).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _h, _b) = request_json(&app, "GET", "/api/items", None, client).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);

    // Static serving still works while the client is rate limited.
    let (status, _h, _bytes) = send_raw(&app, "GET", "/", None, client).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _h, _bytes) = send_raw(&app, "GET", &asset_path, None, client).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn rate_limit_refills_over_time() {
    // Token bucket, not a fixed window: read capacity 60 refills at
    // 60/60 = 1 token per second. Draining the burst takes 60
    // in-process requests (milliseconds), far under the 1 s a token
    // needs to refill, so the 61st request is rejected; after
    // sleeping > 1 s at least one whole token is back.
    let app = rate_limited_app(60, 300, 60);
    let client = ipv4(60);

    for attempt in 0..60 {
        let (status, headers, body) = request_json(&app, "GET", "/api", None, client).await;
        assert_eq!(status, StatusCode::OK, "request {attempt}: {body}");
        assert_eq!(header_str(&headers, "x-ratelimit-limit"), "60");
    }
    let (status, headers, _b) = request_json(&app, "GET", "/api", None, client).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    // Less than one token is missing at 1 token/second, so the
    // whole-second Retry-After is exactly 1.
    let retry_after: u64 = header_str(&headers, header::RETRY_AFTER.as_str())
        .parse()
        .expect("Retry-After must be whole seconds");
    assert_eq!(retry_after, 1, "Retry-After: {retry_after}");

    // 1.25 s of refill at 1 token/s (plus whatever accrued during the
    // burst) guarantees >= 1 token; oversleeping only adds tokens, so
    // this cannot flake on a slow scheduler. The exact remaining count
    // after the sleep depends on scheduling, so only success and the
    // limit header are asserted.
    tokio::time::sleep(Duration::from_millis(1_250)).await;
    let (status, headers, body) = request_json(&app, "GET", "/api", None, client).await;
    assert_eq!(status, StatusCode::OK, "bucket must refill: {body}");
    assert_eq!(header_str(&headers, "x-ratelimit-limit"), "60");
}

#[tokio::test]
async fn default_rate_limit_is_roomy_for_normal_use() {
    // build_app()/Config::default() must not trip on ordinary bursts:
    // the pre-existing suites fire many requests per instance. The
    // list default is 300/minute, so 50 list requests fit easily.
    let app = app_with_limits(LimitConfig::default());
    let client = ipv4(70);
    for attempt in 0..50 {
        let (status, headers, body) = request_json(&app, "GET", "/api/items", None, client).await;
        assert_eq!(status, StatusCode::OK, "request {attempt}: {body}");
        assert_eq!(header_str(&headers, "x-ratelimit-limit"), "300");
    }
}

#[tokio::test]
async fn body_limit_comes_from_config() {
    // A tiny configured limit rejects an otherwise valid payload.
    let app = app_with_limits(LimitConfig {
        max_body_bytes: 32,
        ..LimitConfig::default()
    });
    let payload = json!({ "name": "Kopi arabika sangrai medium" });
    assert!(payload.to_string().len() > 32);
    let (status, _h, body) = request_json(&app, "POST", "/api/items", Some(payload), None).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "body: {body}");
    assert_eq!(assert_error_shape(&body), "PAYLOAD_TOO_LARGE");

    // A raised limit accepts a body far beyond the 16 KiB default
    // (valid JSON padded with insignificant whitespace).
    let app = app_with_limits(LimitConfig {
        max_body_bytes: 64 * 1024,
        ..LimitConfig::default()
    });
    let padded = format!("{{\"name\":\"Kopi\"}}{}", " ".repeat(20_000));
    let (status, _h, bytes) = send_raw(
        &app,
        "POST",
        "/api/items",
        Some((padded, "application/json")),
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "body: {}",
        String::from_utf8_lossy(&bytes)
    );

    // The same padded body is rejected under the default limit.
    let app = app_with_limits(LimitConfig::default());
    let padded = format!("{{\"name\":\"Kopi\"}}{}", " ".repeat(20_000));
    let (status, headers, bytes) = send_raw(
        &app,
        "POST",
        "/api/items",
        Some((padded, "application/json")),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    let body: serde_json::Value = serde_json::from_slice(&bytes).expect("413 body must be JSON");
    assert_eq!(assert_error_shape(&body), "PAYLOAD_TOO_LARGE");
    // The extractor 413 consumed write quota, so it carries the
    // rate-limit headers like any allowed write.
    assert_eq!(header_str(&headers, "x-ratelimit-limit"), "60");
    assert!(headers.contains_key("x-ratelimit-remaining"));
    assert!(headers.contains_key("x-ratelimit-reset"));
}

#[tokio::test]
async fn body_limit_guard_413_carries_rate_limit_headers() {
    // Declared Content-Length over the limit: rejected by the early
    // guard before the body is read, but inside the rate limit, so
    // the 413 still reports the write bucket it consumed.
    let app = app_with_limits(LimitConfig::default());
    let (status, headers, body) = send_with_headers(
        &app,
        "POST",
        "/api/items",
        "{\"name\":\"Kopi\"}",
        &[
            ("content-type", "application/json"),
            ("content-length", "999999"),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "body: {body}");
    assert_eq!(assert_error_shape(&body), "PAYLOAD_TOO_LARGE");
    assert_eq!(header_str(&headers, "x-ratelimit-limit"), "60");
    assert_eq!(header_str(&headers, "x-ratelimit-remaining"), "59");
    assert!(headers.contains_key("x-ratelimit-reset"));
    assert_eq!(
        header_str(&headers, header::CACHE_CONTROL.as_str()),
        "no-store",
        "413 must not be cached"
    );
    assert_eq!(
        body["meta"]["request_id"],
        json!(header_str(&headers, "x-request-id")),
        "413 meta.request_id must equal the header: {body}"
    );
}
