//! Integration tests untuk seluruh plugin All-in-One:
//! `tools`, `facts`, `search`, dan `downloader` (beserta proteksi SSRF).
//!
//! Seluruh pengujian jaringan berjalan secara deterministik dan offline
//! melawan mock server HTTP lokal di `127.0.0.1` lewat `UpstreamConfig`.

mod common;

use std::net::SocketAddr;

use axum::extract::Query;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Redirect};
use axum::routing::{get, head};
use axum::{Json, Router};
use rust_axum_rest_api::modules::config::Config;
use rust_axum_rest_api::modules::upstream::UpstreamConfig;
use rust_axum_rest_api::{build_app, build_app_with_config};
use serde_json::json;
use tokio::net::TcpListener;

use common::{assert_error_shape, header_str, request_json, send_raw};

async fn spawn_mock_upstream() -> String {
    let app = Router::new()
        // TikWM mock
        .route(
            "/api/",
            get(|Query(params): Query<std::collections::HashMap<String, String>>| async move {
                let url = params.get("url").cloned().unwrap_or_default();
                if url.contains("fallbackcase") {
                    let mut headers = HeaderMap::new();
                    headers.insert(header::RETRY_AFTER, HeaderValue::from_static("3"));
                    return (StatusCode::TOO_MANY_REQUESTS, headers, "secret-preview-body")
                        .into_response();
                }
                if url.contains("slowfail") {
                    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                    return (StatusCode::INTERNAL_SERVER_ERROR, "secret-preview-body")
                        .into_response();
                }
                Json(json!({
                    "code": 0,
                    "msg": "success",
                    "data": {
                        "id": "6718335390845095173",
                        "region": "ID",
                        "title": "Demo TikTok Kopi",
                        "duration": 15,
                        "cover": "https://cdn.example.com/cover.jpg",
                        "play": "https://cdn.example.com/nowm.mp4",
                        "hdplay": "https://cdn.example.com/hd.mp4",
                        "wmplay": "https://cdn.example.com/wm.mp4",
                        "music": "https://cdn.example.com/audio.mp3",
                        "play_count": 1200,
                        "digg_count": 95,
                        "comment_count": 12,
                        "share_count": 7,
                        "author": {
                            "nickname": "Barista",
                            "unique_id": "barista_id",
                            "avatar": "https://cdn.example.com/avatar.jpg"
                        }
                    }
                }))
                .into_response()
            }),
        )
        // TikTok oEmbed mock
        .route(
            "/oembed",
            get(|Query(params): Query<std::collections::HashMap<String, String>>| async move {
                let url = params.get("url").cloned().unwrap_or_default();
                if url.contains("slowfail") {
                    tokio::time::sleep(std::time::Duration::from_millis(2000)).await;
                }
                if url.contains("youtube.com") {
                    Json(json!({
                        "title": "Belajar Rust Axum",
                        "author_name": "Rust Indonesia",
                        "author_url": "https://www.youtube.com/@rustid",
                        "thumbnail_url": "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg"
                    }))
                } else {
                    Json(json!({
                        "title": "Fallback TikTok",
                        "author_name": "Creator",
                        "author_unique_id": "creator",
                        "thumbnail_url": "https://cdn.example.com/tt.jpg",
                        "embed_product_id": "12345"
                    }))
                }
            }),
        )
        // YouTube watch page mock
        .route(
            "/watch",
            get(|| async {
                Html(
                    r#"<html><head><title>YouTube</title></head><body><script>var ytInitialPlayerResponse = {"videoDetails":{"lengthSeconds":"213","viewCount":"999999","isLiveContent":false,"shortDescription":"Deskripsi video demo","keywords":["rust","axum"]},"streamingData":{"formats":[{"itag":18,"mimeType":"video/mp4; codecs=\"avc1.42001E\"","qualityLabel":"360p","bitrate":500000,"url":"https://video.example.com/stream.mp4"}]}};</script></body></html>"#,
                )
            }),
        )
        // Wikipedia search & summary & onthisday mock
        .route(
            "/w/api.php",
            get(|| async {
                Json(json!({
                    "query": {
                        "searchinfo": { "totalhits": 42 },
                        "search": [
                            {
                                "title": "Kopi",
                                "pageid": 1001,
                                "snippet": "<span class=\"searchmatch\">Kopi</span> adalah minuman seduhan biji sangrai &amp; populer.",
                                "wordcount": 1500,
                                "timestamp": "2026-12-01T00:00:00Z"
                            }
                        ]
                    }
                }))
            }),
        )
        .route(
            "/api/rest_v1/page/summary/{slug}",
            get(|| async {
                Json(json!({
                    "title": "Kopi",
                    "description": "Minuman seduhan",
                    "extract": "Kopi adalah minuman hasil seduhan biji kopi yang telah disangrai dan dihaluskan.",
                    "thumbnail": { "source": "https://upload.wikimedia.org/kopi.jpg" },
                    "content_urls": { "desktop": { "page": "https://id.wikipedia.org/wiki/Kopi" } }
                }))
            }),
        )
        .route(
            "/api/rest_v1/page/random/summary",
            get(|| async {
                Json(json!({
                    "pageid": 777,
                    "title": "Nusantara",
                    "extract": "Nusantara adalah sebutan wilayah kepulauan Indonesia.",
                    "content_urls": { "desktop": { "page": "https://id.wikipedia.org/wiki/Nusantara" } }
                }))
            }),
        )
        .route(
            "/api/rest_v1/feed/onthisday/{kind}/{m}/{d}",
            get(|| async {
                Json(json!({
                    "events": [
                        {
                            "year": 1945,
                            "text": "Proklamasi Kemerdekaan Indonesia dibacakan.",
                            "pages": [
                                {
                                    "normalizedtitle": "Proklamasi Kemerdekaan Indonesia",
                                    "description": "Peristiwa bersejarah",
                                    "content_urls": { "desktop": { "page": "https://en.wikipedia.org/wiki/Proclamation" } }
                                }
                            ]
                        }
                    ]
                }))
            }),
        )
        // GitHub repos mock
        .route(
            "/search/repositories",
            get(|| async {
                Json(json!({
                    "total_count": 2,
                    "items": [{
                        "full_name": "tokio-rs/axum",
                        "description": "Ergonomic web framework",
                        "html_url": "https://github.com/tokio-rs/axum",
                        "homepage": "https://docs.rs/axum",
                        "language": "Rust",
                        "stargazers_count": 21000,
                        "forks_count": 1200,
                        "open_issues_count": 40,
                        "license": { "spdx_id": "MIT" },
                        "topics": ["rust", "web", "async"],
                        "updated_at": "2026-12-10T00:00:00Z",
                        "owner": { "login": "tokio-rs", "avatar_url": "https://avatars.example.com/1.png" }
                    }]
                }))
            }),
        )
        // Crates.io mock
        .route(
            "/api/v1/crates",
            get(|| async {
                Json(json!({
                    "meta": { "total": 1 },
                    "crates": [{
                        "name": "axum",
                        "max_version": "0.8.9",
                        "description": "Web framework that focuses on ergonomics",
                        "downloads": 50000000,
                        "recent_downloads": 5000000,
                        "repository": "https://github.com/tokio-rs/axum",
                        "documentation": "https://docs.rs/axum",
                        "homepage": null,
                        "updated_at": "2026-12-10T00:00:00Z"
                    }]
                }))
            }),
        )
        // iTunes mock
        .route(
            "/search",
            get(|| async {
                Json(json!({
                    "resultCount": 1,
                    "results": [{
                        "kind": "song",
                        "trackName": "Yellow",
                        "artistName": "Coldplay",
                        "collectionName": "Parachutes",
                        "primaryGenreName": "Alternative",
                        "releaseDate": "2000-07-10T07:00:00Z",
                        "trackTimeMillis": 266000,
                        "previewUrl": "https://audio.example.com/yellow.m4a",
                        "artworkUrl100": "https://is1.mzstatic.com/image/100x100bb.jpg",
                        "trackViewUrl": "https://music.apple.com/track/1"
                    }]
                }))
            }),
        )
        // OpenLibrary mock
        .route(
            "/search.json",
            get(|| async {
                Json(json!({
                    "numFound": 1,
                    "docs": [{
                        "title": "The Rust Programming Language",
                        "author_name": ["Steve Klabnik", "Carol Nichols"],
                        "first_publish_year": 2018,
                        "edition_count": 5,
                        "isbn": ["9781718500440"],
                        "cover_i": 8231990,
                        "key": "/works/OL20000W"
                    }]
                }))
            }),
        )
        // Dictionary mock
        .route(
            "/api/v2/entries/en/{word}",
            get(|axum::extract::Path(word): axum::extract::Path<String>| async move {
                if word == "ratelimited" {
                    let mut headers = HeaderMap::new();
                    headers.insert(header::RETRY_AFTER, HeaderValue::from_static("7"));
                    return (StatusCode::TOO_MANY_REQUESTS, headers, "secret-preview-body")
                        .into_response();
                }
                if word == "boom" {
                    return (StatusCode::INTERNAL_SERVER_ERROR, "secret-preview-body")
                        .into_response();
                }
                if word == "notfoundword" {
                    return (StatusCode::NOT_FOUND, Json(json!({ "title": "No Definitions Found" })))
                        .into_response();
                }
                (
                    StatusCode::OK,
                    Json(json!([{
                        "word": word,
                        "phonetic": "/ˌsɛrənˈdɪpɪti/",
                        "phonetics": [{ "text": "/ˌsɛrənˈdɪpɪti/", "audio": "https://dict.example.com/a.mp3" }],
                        "sourceUrls": ["https://en.wiktionary.org/wiki/serendipity"],
                        "meanings": [{
                            "partOfSpeech": "noun",
                            "synonyms": ["luck", "fortune"],
                            "definitions": [{
                                "definition": "Finding valuable things not sought for.",
                                "example": "A fortunate stroke of serendipity."
                            }]
                        }]
                    }])),
                )
                    .into_response()
            }),
        )
        // UselessFacts mock
        .route(
            "/api/v2/facts/random",
            get(|| async {
                Json(json!({
                    "id": "uf-1",
                    "text": "Octopuses have three hearts.",
                    "source": "Smithsonian",
                    "source_url": "https://ocean.si.edu"
                }))
            }),
        )
        // ZenQuotes mock
        .route(
            "/api/random",
            get(|| async {
                Json(json!([{
                    "q": "Simplicity is the soul of efficiency.",
                    "a": "Austin Freeman"
                }]))
            }),
        )
        // Web page & direct file & probe mock
        .route(
            "/sample-page",
            get(|| async {
                Html(
                    r#"<html>
                    <head>
                        <title>Halaman Media Demo</title>
                        <meta name="description" content="Halaman uji ekstraktor media">
                        <meta property="og:site_name" content="DemoSite">
                        <meta property="og:image" content="/assets/hero.png">
                        <link rel="canonical" href="/sample-page">
                    </head>
                    <body>
                        <video src="/media/clip.mp4"></video>
                        <audio src="https://cdn.example.com/sound.mp3"></audio>
                        <a href="/files/manual.pdf">Unduh Manual PDF</a>
                    </body>
                    </html>"#,
                )
            }),
        )
        .route(
            "/redirect-file",
            get(|| async { Redirect::temporary("/files/archive.zip") }),
        )
        .route(
            "/files/archive.zip",
            head(|| async {
                let mut headers = HeaderMap::new();
                headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
                headers.insert(header::CONTENT_LENGTH, HeaderValue::from_static("4096"));
                headers.insert(
                    header::CONTENT_DISPOSITION,
                    HeaderValue::from_static("attachment; filename=\"bundle.zip\""),
                );
                (StatusCode::OK, headers)
            })
            .get(|| async {
                let mut headers = HeaderMap::new();
                headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
                (StatusCode::OK, headers, b"PK\x03\x04demo".to_vec())
            }),
        )
        .route(
            "/head-reject",
            head(|| async { StatusCode::METHOD_NOT_ALLOWED }).get(|| async {
                let mut headers = HeaderMap::new();
                headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
                headers.insert(
                    header::CONTENT_RANGE,
                    HeaderValue::from_static("bytes 0-0/4096"),
                );
                (StatusCode::PARTIAL_CONTENT, headers, vec![0u8])
            }),
        )
        .route("/gone", head(|| async { StatusCode::NOT_FOUND }));

    let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    format!("http://{addr}")
}

fn app_with_mock_upstream(base: &str) -> axum::Router {
    app_with_mock_timeout(base, UpstreamConfig::default().timeout_ms)
}

fn app_with_mock_timeout(base: &str, timeout_ms: u64) -> axum::Router {
    build_app_with_config(Config {
        upstream: UpstreamConfig {
            timeout_ms,
            allow_private_urls: true,
            tikwm_base: base.to_string(),
            tiktok_oembed_base: base.to_string(),
            youtube_base: base.to_string(),
            wikipedia_base_override: Some(base.to_string()),
            github_api_base: base.to_string(),
            crates_io_base: base.to_string(),
            itunes_base: base.to_string(),
            openlibrary_base: base.to_string(),
            dictionary_base: base.to_string(),
            uselessfacts_base: base.to_string(),
            zenquotes_base: base.to_string(),
            ..UpstreamConfig::default()
        },
        ..Config::default()
    })
}

#[tokio::test]
async fn tools_endpoints_work_end_to_end() {
    let app = build_app();

    // 1. QR JSON & SVG
    let (status, _h, body) = request_json(
        &app,
        "GET",
        "/api/tools/qr?text=https://rust-lang.org",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["success"], json!(true));
    assert!(body["data"]["svg"].as_str().unwrap().contains("<svg"));
    assert!(body["data"]["svg_data_uri"]
        .as_str()
        .unwrap()
        .starts_with("data:image/svg+xml;base64,"));

    let (status, headers, bytes) = send_raw(
        &app,
        "GET",
        "/api/tools/qr?text=Halo&format=svg&size=200",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(header_str(&headers, header::CONTENT_TYPE.as_str()).starts_with("image/svg+xml"));
    assert!(String::from_utf8_lossy(&bytes).contains("<svg"));

    // 2. Hash & HMAC
    let (status, _h, body) = request_json(
        &app,
        "POST",
        "/api/tools/hash",
        Some(json!({ "text": "abc", "algorithm": "sha256" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(
        body["data"]["digests"]["sha256"]["hex"],
        json!("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    );

    let (status, _h, body) = request_json(
        &app,
        "POST",
        "/api/tools/hash",
        Some(json!({ "text": "abc", "algorithm": "hmac-sha256" })),
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "missing secret: {body}"
    );
    assert_eq!(assert_error_shape(&body), "VALIDATION_ERROR");

    // 3. Encode / Decode + JWT
    let (status, _h, body) = request_json(
        &app,
        "POST",
        "/api/tools/encode",
        Some(json!({ "input": "RestApiRust", "mode": "base64-encode" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let b64 = body["data"]["output"].as_str().unwrap().to_string();

    let (status, _h, body) = request_json(
        &app,
        "POST",
        "/api/tools/encode",
        Some(json!({ "input": b64, "mode": "base64-decode" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["data"]["output"], json!("RestApiRust"));

    // JWT decode
    let sample_jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NSJ9.sig";
    let (status, _h, body) = request_json(
        &app,
        "POST",
        "/api/tools/encode",
        Some(json!({ "input": sample_jwt, "mode": "jwt-decode" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"]["output"]["payload"]["sub"], json!("12345"));
    assert_eq!(body["data"]["output"]["verified"], json!(false));

    // 4. Password & UUID
    let (status, _h, body) = request_json(
        &app,
        "GET",
        "/api/tools/password?format=uuid&count=3",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"]["items"].as_array().unwrap().len(), 3);

    // 5. Text analyzer & cases
    let (status, _h, body) = request_json(
        &app,
        "POST",
        "/api/tools/text",
        Some(json!({ "text": "Halo Dunia\nHalo Dunia", "deduplicate_lines": true })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"]["slug"], json!("halo-dunia-halo-dunia"));
    assert_eq!(body["data"]["cleaned"], json!("Halo Dunia"));

    // 6. Time converter
    let (status, _h, body) =
        request_json(&app, "GET", "/api/tools/time?input=1700000000", None, None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"]["unix_seconds"], json!(1700000000));
    assert!(body["data"]["wib"].as_str().unwrap().contains("+07:00"));
}

#[tokio::test]
async fn facts_endpoints_work_offline_and_with_mock_wiki() {
    let base = spawn_mock_upstream().await;
    let app = app_with_mock_upstream(&base);

    // Search facts hybrid (curated + wiki)
    let (status, _h, body) =
        request_json(&app, "GET", "/api/facts/search?q=kopi", None, None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert!(body["data"]["total_local"].as_u64().unwrap() >= 1);
    assert_eq!(body["data"]["wiki_status"], json!("ok"));
    assert!(body["data"]["total_wiki"].as_u64().unwrap() >= 1);
    assert_eq!(
        body["data"]["total"].as_u64().unwrap(),
        body["data"]["total_local"].as_u64().unwrap()
            + body["data"]["total_wiki"].as_u64().unwrap()
    );
    assert_eq!(
        body["data"]["items"].as_array().unwrap().len() as u64,
        body["data"]["total"].as_u64().unwrap()
    );
    assert_eq!(body["meta"]["limit"], json!(10));
    assert_eq!(body["meta"]["total"], body["data"]["total"]);
    assert_eq!(body["meta"]["returned"], body["data"]["total"]);

    // Random curated & live
    let (status, _h, body) = request_json(
        &app,
        "GET",
        "/api/facts/random?lang=id&source=curated",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"]["origin"], json!("curated"));

    let (status, _h, body) = request_json(
        &app,
        "GET",
        "/api/facts/random?lang=en&source=live",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"]["origin"], json!("live-uselessfacts"));

    // On this day + invalid calendar date -> 400
    let (status, _h, body) = request_json(
        &app,
        "GET",
        "/api/facts/onthisday?month=8&day=17",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"]["entries"][0]["year"], json!(1945));
    assert_eq!(body["data"]["items"], body["data"]["entries"]);
    assert_eq!(body["data"]["total"], json!(1));
    assert_eq!(body["meta"]["limit"], json!(10));
    assert_eq!(body["meta"]["returned"], json!(1));
    assert_eq!(body["meta"]["total"], json!(1));
    assert!(body["meta"]["request_id"].as_str().is_some());

    let (status, _h, body) = request_json(
        &app,
        "GET",
        "/api/facts/onthisday?month=2&day=30",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "body: {body}");
    assert_eq!(assert_error_shape(&body), "INVALID_QUERY");

    // Quotes
    let (status, _h, body) =
        request_json(&app, "GET", "/api/facts/quotes?q=kode", None, None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert!(body["data"]["total"].as_u64().unwrap() >= 1);
    assert_eq!(body["data"]["items"], body["data"]["quotes"]);
    assert_eq!(body["meta"]["total"], body["data"]["total"]);
    assert_eq!(body["meta"]["limit"], json!(5));
}

#[tokio::test]
async fn search_endpoints_work_against_mock_upstreams() {
    let base = spawn_mock_upstream().await;
    let app = app_with_mock_upstream(&base);

    let (status, _h, body) = request_json(
        &app,
        "GET",
        "/api/search/wikipedia?q=kopi&lang=id",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"]["items"][0]["title"], json!("Kopi"));
    assert_eq!(body["data"]["total"], json!(42));
    assert_eq!(body["data"]["total_hits"], json!(42));
    assert_eq!(body["meta"]["limit"], json!(10));
    assert_eq!(body["meta"]["returned"], json!(1));
    assert_eq!(body["meta"]["total"], json!(42));
    assert!(body["meta"]["request_id"].as_str().is_some());
    assert!(!body["data"]["items"][0]["snippet"]
        .as_str()
        .unwrap()
        .contains("<span"));

    let (status, _h, body) = request_json(
        &app,
        "GET",
        "/api/search/github?q=axum&sort=stars",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(
        body["data"]["items"][0]["full_name"],
        json!("tokio-rs/axum")
    );
    assert_eq!(body["data"]["total"], json!(2));
    assert_eq!(body["data"]["total_count"], json!(2));
    assert_eq!(body["meta"]["total"], json!(2));

    let (status, _h, body) =
        request_json(&app, "GET", "/api/search/crates?q=axum", None, None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"]["crates"][0]["name"], json!("axum"));
    assert_eq!(body["data"]["items"], body["data"]["crates"]);
    assert_eq!(body["data"]["total"], json!(1));
    assert_eq!(body["meta"]["returned"], json!(1));

    let (status, _h, body) =
        request_json(&app, "GET", "/api/search/music?q=coldplay", None, None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"]["results"][0]["track_name"], json!("Yellow"));
    assert_eq!(body["data"]["items"], body["data"]["results"]);
    assert_eq!(body["data"]["total"], json!(1));

    let (status, _h, body) =
        request_json(&app, "GET", "/api/search/books?q=rust", None, None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(
        body["data"]["books"][0]["title"],
        json!("The Rust Programming Language")
    );
    assert_eq!(body["data"]["items"], body["data"]["books"]);
    assert_eq!(body["data"]["total"], json!(1));
    assert_eq!(body["data"]["num_found"], json!(1));

    let (status, _h, body) = request_json(
        &app,
        "GET",
        "/api/search/dictionary?word=serendipity",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"]["word"], json!("serendipity"));
    assert!(
        body["meta"].get("limit").is_none(),
        "dictionary non-list: {body}"
    );
    assert!(body["meta"]["request_id"].as_str().is_some());

    let (status, _h, body) = request_json(
        &app,
        "GET",
        "/api/search/dictionary?word=notfoundword",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "body: {body}");
}

#[tokio::test]
async fn downloader_endpoints_and_ssrf_protection_work() {
    let base = spawn_mock_upstream().await;
    let app = app_with_mock_upstream(&base);

    // TikTok
    let (status, _h, body) = request_json(
        &app,
        "GET",
        "/api/downloader/tiktok?url=https://www.tiktok.com/@barista_id/video/6718335390845095173",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"]["source"], json!("tikwm"));
    assert_eq!(
        body["data"]["media"]["video_no_watermark"],
        json!("https://cdn.example.com/nowm.mp4")
    );

    // YouTube
    let (status, _h, body) = request_json(
        &app,
        "GET",
        "/api/downloader/youtube?url=https://youtu.be/dQw4w9WgXcQ",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"]["video_id"], json!("dQw4w9WgXcQ"));
    assert_eq!(body["data"]["duration_secs"], json!(213));
    assert_eq!(body["data"]["direct_formats"].as_array().unwrap().len(), 1);

    // Universal extract HTML
    let extract_uri = format!("/api/downloader/extract?url={base}/sample-page");
    let (status, _h, body) = request_json(&app, "GET", &extract_uri, None, None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"]["kind"], json!("html_page"));
    assert_eq!(body["data"]["title"], json!("Halaman Media Demo"));
    assert_eq!(
        body["data"]["media"]["videos"][0],
        json!(format!("{base}/media/clip.mp4"))
    );
    assert_eq!(body["data"]["media"]["files"][0]["extension"], json!("pdf"));

    // Probe with redirect
    let probe_uri = format!("/api/downloader/probe?url={base}/redirect-file");
    let (status, _h, body) = request_json(&app, "GET", &probe_uri, None, None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"]["filename"], json!("bundle.zip"));
    assert_eq!(body["data"]["content_length"], json!(4096));
    assert_eq!(body["data"]["redirects"].as_array().unwrap().len(), 1);

    // SSRF protection on default production build_app()!
    let prod_app = build_app();
    for blocked in [
        "/api/downloader/extract?url=http://127.0.0.1:3000/api",
        "/api/downloader/extract?url=http://169.254.169.254/latest/meta-data/",
        "/api/downloader/probe?url=http://localhost/secret",
        "/api/downloader/probe?url=file:///etc/passwd",
    ] {
        let (status, _h, body) = request_json(&prod_app, "GET", blocked, None, None).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{blocked}: {body}"
        );
        assert_eq!(assert_error_shape(&body), "URL_BLOCKED", "{blocked}");
    }
}

#[tokio::test]
async fn upstream_errors_degraded_and_deadline_budget() {
    let base = spawn_mock_upstream().await;
    let app = app_with_mock_upstream(&base);

    // Upstream 429 -> client 429 + Retry-After, tanpa preview body.
    let (status, headers, body) = request_json(
        &app,
        "GET",
        "/api/search/dictionary?word=ratelimited",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "body: {body}");
    assert_eq!(header_str(&headers, header::RETRY_AFTER.as_str()), "7");
    assert_eq!(body["error"]["details"]["upstream_status"], json!(429));
    assert!(body["error"]["details"].get("preview").is_none());
    assert!(!body.to_string().contains("secret-preview-body"));

    // Upstream 5xx lain -> 502 UPSTREAM_ERROR, tanpa preview.
    let (status, _h, body) =
        request_json(&app, "GET", "/api/search/dictionary?word=boom", None, None).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "body: {body}");
    assert_eq!(assert_error_shape(&body), "UPSTREAM_ERROR");
    assert_eq!(body["error"]["details"]["upstream_status"], json!(500));
    assert!(body["error"]["details"].get("preview").is_none());
    assert!(!body.to_string().contains("secret-preview-body"));

    // TikTok fallback oEmbed ditandai degraded + status upstream pemicu.
    let (status, _h, body) = request_json(
        &app,
        "GET",
        "/api/downloader/tiktok?url=https://www.tiktok.com/@x/video/fallbackcase",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"]["source"], json!("tiktok-oembed-fallback"));
    assert_eq!(body["meta"]["degraded"], json!(true));
    assert_eq!(body["meta"]["upstream_status"], json!(429));

    // Probe HEAD 405 -> GET Range fallback ditandai degraded.
    let uri = format!("/api/downloader/probe?url={base}/head-reject");
    let (status, _h, body) = request_json(&app, "GET", &uri, None, None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"]["status"], json!(206));
    assert_eq!(body["data"]["content_length"], json!(4096));
    assert_eq!(body["meta"]["degraded"], json!(true));
    assert_eq!(body["meta"]["upstream_status"], json!(405));

    // Probe status non-2xx tetap sukses terdegradasi, bukan error.
    let uri = format!("/api/downloader/probe?url={base}/gone");
    let (status, _h, body) = request_json(&app, "GET", &uri, None, None).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["data"]["status"], json!(404));
    assert_eq!(body["meta"]["degraded"], json!(true));
    assert_eq!(body["meta"]["upstream_status"], json!(404));

    // Budget total: tikwm gagal 150ms + fallback oEmbed lambat 2 dtk,
    // timeout per-request 200ms -> budget 1,2 dtk -> 504, bukan menunggu fallback.
    let app = app_with_mock_timeout(&base, 200);
    let started = std::time::Instant::now();
    let (status, _h, body) = request_json(
        &app,
        "GET",
        "/api/downloader/tiktok?url=https://www.tiktok.com/@x/video/slowfail",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT, "body: {body}");
    assert_eq!(assert_error_shape(&body), "UPSTREAM_TIMEOUT");
    assert!(
        started.elapsed() < std::time::Duration::from_millis(1900),
        "deadline budget tidak memotong fallback: {:?}",
        started.elapsed()
    );
}
