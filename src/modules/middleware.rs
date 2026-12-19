//! Middleware core: `x-request-id` (header + `meta.request_id` body),
//! CORS, header keamanan + `Cache-Control` per route, pengosongan body
//! HEAD, dan query guard.
//!
//! Urutan layer di `build_app_with_config` (luar ke dalam):
//! request_id -> security_headers/cache -> cors -> head_strip ->
//! rate limit -> body guard -> concurrency
//! -> timeout -> trace -> query guard -> catch panic -> handler.
//! Dengan urutan ini respons 413/429/503/504/panic tetap membawa
//! `x-request-id`, header keamanan, dan header CORS; preflight CORS
//! dijawab sebelum rate limit (tidak mengonsumsi kuota); body guard di
//! dalam rate limit supaya respons 413-nya ikut membawa header
//! `x-ratelimit-*`; dan query guard berjalan tepat sebelum handler.

use std::convert::Infallible;
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::{to_bytes, Body};
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::Value;
use tower::{Layer, ServiceExt};
use tower_http::cors::{Any, CorsLayer};

use crate::modules::error::{allow_header_value, ApiError};
use crate::modules::limit::is_api_path;
use crate::modules::registry::Registry;
use crate::modules::validation::{
    check_query_keys, parse_query_pairs, QueryGuardErrors, ValidationErrors,
};
use crate::plugins::params::{HttpMethod, ParamLocation};

/// Batas waktu request default (nilai efektif dari konfigurasi;
/// dipertahankan sebagai konstanta dokumentasi/kompatibilitas).
pub const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Batas konkurensi global default (nilai efektif dari konfigurasi).
pub const MAX_CONCURRENT_REQUESTS: usize = 32;

// ---------------------------------------------------------------------------
// x-request-id
// ---------------------------------------------------------------------------

pub const REQUEST_ID_HEADER: HeaderName = HeaderName::from_static("x-request-id");

const MAX_REQUEST_ID_LEN: usize = 128;

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Id request aktif, tersedia di extensions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestId(pub String);

impl std::fmt::Display for RequestId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn is_valid_request_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_REQUEST_ID_LEN
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
}

fn generate_request_id() -> String {
    let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
    let timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("req-{timestamp_ms:x}-{counter:x}")
}

fn is_json_content_type(headers: &HeaderMap) -> bool {
    let Some(value) = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    let essence = value.split(';').next().unwrap_or("").trim();
    essence.eq_ignore_ascii_case("application/json")
        || essence.to_ascii_lowercase().ends_with("+json")
}

/// Body yang boleh disuntik `meta.request_id`: envelope JSON API, plus
/// envelope error non-API (fallback frontend). File static JSON sukses
/// tidak disentuh supaya isi dan validator cache-nya tidak berubah.
fn should_inject_request_id(path: &str, status: StatusCode, headers: &HeaderMap) -> bool {
    is_json_content_type(headers)
        && (is_api_path(path) || status.is_client_error() || status.is_server_error())
}

/// Gabungkan `meta.request_id` ke envelope JSON `{success, data|error,
/// meta?}`. `meta` object yang sudah ada dipertahankan apa adanya
/// (mis. `meta.pagination`), hanya kunci `request_id` yang
/// ditambah/ditimpa supaya nilainya selalu sama dengan header.
/// Mengembalikan `None` bila body bukan envelope seperti itu atau
/// `meta` bukan object; body asli lalu diteruskan tanpa perubahan.
fn inject_request_id(bytes: &[u8], id: &str) -> Option<Vec<u8>> {
    let mut value: Value = serde_json::from_slice(bytes).ok()?;
    let object = value.as_object_mut()?;
    let success = object.get("success")?.as_bool()?;
    let shaped = if success {
        object.contains_key("data")
    } else {
        object.get("error").is_some_and(Value::is_object)
    };
    if !shaped {
        return None;
    }
    match object.get_mut("meta") {
        None => {
            object.insert("meta".to_string(), serde_json::json!({ "request_id": id }));
        }
        Some(Value::Object(meta)) => {
            meta.insert("request_id".to_string(), Value::String(id.to_string()));
        }
        Some(_) => return None,
    }
    serde_json::to_vec(&value).ok()
}

/// Selisih panjang body envelope tanpa `meta` setelah
/// `meta.request_id` disuntikkan, untuk mengoreksi `Content-Length`
/// HEAD yang dihitung handler sebelum suntikan ada.
fn request_id_meta_delta(id: &str) -> usize {
    const SAMPLE: &[u8] = br#"{"success":true,"data":null}"#;
    inject_request_id(SAMPLE, id)
        .map(|injected| injected.len() - SAMPLE.len())
        .unwrap_or(0)
}

/// Suntikkan `meta.request_id` ke body envelope JSON respons. Body
/// dibaca penuh (envelope API memang sudah terkumpul di memori oleh
/// handler); `Content-Length` disesuaikan dan `ETag` dibuang karena
/// body berubah per request.
async fn inject_request_id_into_response(response: Response, path: &str, id: &str) -> Response {
    if !should_inject_request_id(path, response.status(), response.headers()) {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let bytes = match to_bytes(body, usize::MAX).await {
        Ok(bytes) => bytes,
        Err(err) => {
            tracing::error!(error = %err, "failed to read response body for request_id");
            let mut error = ApiError::internal("failed to read response body").into_response();
            // Envelope 500 pengganti tetap membawa meta.request_id yang
            // sama dengan header yang akan dipasang pemanggil.
            let (mut error_parts, error_body) = error.into_parts();
            if let Ok(error_bytes) = to_bytes(error_body, usize::MAX).await {
                if let Some(injected) = inject_request_id(&error_bytes, id) {
                    error_parts.headers.remove(header::ETAG);
                    if let Ok(value) = HeaderValue::from_str(&injected.len().to_string()) {
                        error_parts.headers.insert(header::CONTENT_LENGTH, value);
                    }
                    return Response::from_parts(error_parts, Body::from(injected));
                }
            }
            error = Response::from_parts(error_parts, Body::empty());
            return error;
        }
    };
    match inject_request_id(&bytes, id) {
        Some(injected) => {
            parts.headers.remove(header::ETAG);
            if let Ok(value) = HeaderValue::from_str(&injected.len().to_string()) {
                parts.headers.insert(header::CONTENT_LENGTH, value);
            }
            Response::from_parts(parts, Body::from(injected))
        }
        None => Response::from_parts(parts, Body::from(bytes)),
    }
}

/// Setiap respons membawa `x-request-id` unik untuk korelasi log, dan
/// envelope JSON API membawa nilai yang sama di `meta.request_id`
/// (sukses maupun error; lihat [`inject_request_id`]). Header dari
/// client dihormati bila wajar (1..=128 karakter ASCII alfanumerik
/// atau `-_.:`); selain itu dibuat id baru. Id juga disimpan di
/// request extensions sebagai [`RequestId`].
///
/// Respons HEAD tidak disuntik di sini karena body-nya sudah
/// dikosongkan `head_strip`; lapisan itu mengukur `Content-Length`
/// dari body yang sudah termasuk `meta.request_id`, jadi HEAD dan GET
/// yang setara tetap konsisten.
pub async fn request_id(mut request: Request, next: Next) -> Response {
    let id = request
        .headers()
        .get(&REQUEST_ID_HEADER)
        .and_then(|value| value.to_str().ok())
        .filter(|value| is_valid_request_id(value))
        .map(str::to_string)
        .unwrap_or_else(generate_request_id);
    let method = request.method().clone();
    let path = request.uri().path().to_string();

    request.extensions_mut().insert(RequestId(id.clone()));

    let response = next.run(request).await;
    let mut response = if method == Method::HEAD {
        response
    } else {
        inject_request_id_into_response(response, &path, &id).await
    };
    if let Ok(value) = HeaderValue::from_str(&id) {
        response.headers_mut().insert(REQUEST_ID_HEADER, value);
    }
    response
}

// ---------------------------------------------------------------------------
// CORS
// ---------------------------------------------------------------------------

/// Layer CORS (`tower-http`) dari origin ternormalisasi
/// (`Config::normalized_cors_allowed_origins`): `["*"]` berarti semua
/// origin tanpa credentials; daftar spesifik dicocokkan persis.
/// Credentials tidak pernah diaktifkan (API ini tanpa cookie/auth),
/// termasuk untuk origin spesifik.
///
/// Method yang diizinkan semua method API (termasuk `TRACE`), header
/// request `content-type` dan `x-request-id`, dan header respons yang
/// diekspos ke JavaScript cross-origin adalah `x-request-id`,
/// `x-ratelimit-*`, dan `retry-after` supaya client bisa membaca id
/// korelasi serta status rate limit dari respons.
pub fn cors_layer(origins: &[String]) -> CorsLayer {
    let layer = CorsLayer::new()
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::HEAD,
            Method::OPTIONS,
            Method::TRACE,
        ])
        .allow_headers([header::CONTENT_TYPE, REQUEST_ID_HEADER])
        .expose_headers([
            REQUEST_ID_HEADER,
            HeaderName::from_static("x-ratelimit-limit"),
            HeaderName::from_static("x-ratelimit-remaining"),
            HeaderName::from_static("x-ratelimit-reset"),
            header::RETRY_AFTER,
        ])
        .allow_credentials(false);
    if origins.iter().any(|origin| origin == "*") {
        layer.allow_origin(Any)
    } else {
        let values: Vec<HeaderValue> = origins
            .iter()
            .map(|origin| {
                HeaderValue::from_str(origin)
                    .expect("CORS origins are normalized before the router is built")
            })
            .collect();
        layer.allow_origin(values)
    }
}

/// State middleware [`cors`]: layer CORS tower-http plus registry
/// untuk header `Allow` preflight.
#[derive(Debug, Clone)]
pub struct CorsState {
    layer: CorsLayer,
    registry: Arc<Registry>,
}

impl CorsState {
    pub fn new(origins: &[String], registry: Arc<Registry>) -> Self {
        Self {
            layer: cors_layer(origins),
            registry,
        }
    }
}

/// Terapkan CORS hanya pada path API, dengan `CorsLayer` tower-http
/// sebagai service di sekeliling respons yang sudah jadi.
///
/// Kenapa tidak dipasang sebagai layer router biasa: `CorsLayer`
/// memperlakukan semua request `OPTIONS` sebagai preflight dan
/// menjawabnya sendiri, sehingga `OPTIONS` biasa ke `/api/items`
/// kehilangan 204 + `Allow` handler-nya dan query guard tidak pernah
/// melihat `OPTIONS ...?bogus=1`. Di sini preflight sejati (`OPTIONS`
/// dengan `Origin` dan `Access-Control-Request-Method`) dijawab
/// `CorsLayer`
/// sebelum routing/rate-limit untuk semua path API secara seragam
/// (termasuk endpoint non-items yang tidak mendaftarkan `OPTIONS`
/// sendiri), dilengkapi header `Allow` dari registry supaya items
/// tetap benar; request lain diteruskan ke handler dulu, lalu
/// responsnya dilewatkan `CorsLayer` untuk header
/// `Access-Control-Allow-Origin`/expose/vary. Untuk `OPTIONS` biasa
/// method pada request tiruan ke `CorsLayer` diganti `GET` semata
/// supaya layer tidak salah mengira itu preflight; header CORS yang
/// ditambahkan untuk request aktual tidak bergantung method.
/// Path non-API (frontend) tidak disentuh CORS sama sekali.
pub async fn cors(State(state): State<Arc<CorsState>>, request: Request, next: Next) -> Response {
    let path = request.uri().path().to_string();
    if !is_api_path(&path) {
        return next.run(request).await;
    }
    let is_preflight = request.method() == Method::OPTIONS
        && request.headers().contains_key(header::ORIGIN)
        && request
            .headers()
            .contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);
    // Salin bagian request yang dibaca CorsLayer sebelum request
    // aslinya dikonsumsi handler.
    let dummy_method = if is_preflight || request.method() != Method::OPTIONS {
        request.method().clone()
    } else {
        Method::GET
    };
    let mut dummy = Request::builder()
        .method(dummy_method)
        .uri(request.uri().clone())
        .version(request.version())
        .body(Body::empty())
        .expect("cloning a valid request cannot fail");
    *dummy.headers_mut() = request.headers().clone();

    let response = if is_preflight {
        // CorsLayer menjawab preflight sendiri; service di dalamnya
        // tidak pernah dipanggil untuk OPTIONS.
        StatusCode::OK.into_response()
    } else {
        next.run(request).await
    };
    let mut response_slot = Some(response);
    let service = state
        .layer
        .clone()
        .layer(tower::service_fn(move |_request: Request| {
            let response = response_slot
                .take()
                .expect("cors dummy service is called at most once");
            async move { Ok::<_, Infallible>(response) }
        }));
    let mut response = service
        .oneshot(dummy)
        .await
        .expect("cors dummy service is infallible");
    if is_preflight {
        let allow = state.registry.methods_for_path(&path);
        if !allow.is_empty() {
            if let Ok(value) = HeaderValue::from_str(&allow_header_value(&allow)) {
                response.headers_mut().insert(header::ALLOW, value);
            }
        }
    }
    response
}

// ---------------------------------------------------------------------------
// Header keamanan + Cache-Control per route
// ---------------------------------------------------------------------------

const CSP_HTML: &str = "default-src 'none'; script-src 'self'; style-src 'self'; \
    img-src 'self' data: https:; media-src 'self' https:; connect-src 'self'; base-uri 'none'; \
    form-action 'none'; frame-ancestors 'none'; object-src 'none'";
const CSP_JSON: &str = "default-src 'none'; sandbox; frame-ancestors 'none'";
const CSP_OTHER: &str = "default-src 'none'; frame-ancestors 'none'";
const PERMISSIONS_POLICY: &str =
    "camera=(), microphone=(), geolocation=(), payment=(), usb=(), interest-cohort=()";

/// Kebijakan `Cache-Control` satu respons, atau `None` untuk
/// mempertahankan header dari handler (aset frontend).
///
/// - Error (4xx/5xx) tidak pernah di-cache: `no-store`, termasuk di
///   route yang suksesnya publik.
/// - `GET /api/endpoints` (katalog statis per build): `public,
///   max-age=300`. `GET /api` (info API): `public, max-age=60`.
/// - `GET` search/facts/downloader (hasil upstream yang sama untuk
///   query yang sama): `public, max-age=60`.
/// - QR SVG deterministik dari query-nya: `public, max-age=86400`.
/// - Sisanya `no-store`: health (status live), password (rahasia
///   acak), items (state berubah), tools lain, semua mutasi
///   (POST/PUT/PATCH/DELETE), HEAD/OPTIONS/TRACE, dan route API lain.
fn cache_control_for(
    method: &Method,
    path: &str,
    query: Option<&str>,
    status: StatusCode,
    content_type: &str,
) -> Option<&'static str> {
    if status.is_client_error() || status.is_server_error() {
        return Some("no-store");
    }
    if !is_api_path(path) {
        return None;
    }
    if *method != Method::GET {
        return Some("no-store");
    }
    Some(match path {
        "/api/endpoints" => "public, max-age=300",
        "/api" => "public, max-age=60",
        "/api/tools/qr" if is_qr_svg(query, content_type) => "public, max-age=86400",
        // random/quotes harus selalu segar; sisanya hasil deterministik per query.
        "/api/facts/random" | "/api/facts/quotes" => "no-store",
        _ if path.starts_with("/api/search/")
            || path.starts_with("/api/facts/")
            || path.starts_with("/api/downloader/") =>
        {
            "public, max-age=60"
        }
        _ => "no-store",
    })
}

/// QR hanya di-cache lama dalam bentuk SVG (deterministik); bentuk
/// JSON-nya tetap `no-store` seperti tools lain.
fn is_qr_svg(query: Option<&str>, content_type: &str) -> bool {
    if !content_type.starts_with("image/svg+xml") {
        return false;
    }
    let Ok(pairs) = parse_query_pairs(query) else {
        return false;
    };
    pairs
        .iter()
        .any(|(key, value)| key == "format" && value.trim().eq_ignore_ascii_case("svg"))
}

/// Header keamanan dipaksa (insert, menimpa nilai handler) pada semua
/// respons. CSP berbeda untuk HTML (frontend boleh memuat script/style
/// sendiri) vs JSON (tidak boleh memuat apa pun); asset static lain
/// mendapat CSP minimal. `nosniff` selalu ada.
///
/// `Cross-Origin-Resource-Policy` mengikuti hasil CORS: respons yang
/// membawa `Access-Control-Allow-Origin` boleh dibaca cross-origin
/// (`cross-origin`), sisanya `same-origin` seperti sebelumnya.
///
/// Cache mengikuti [`cache_control_for`]; respons non-API sukses yang
/// sudah punya `Cache-Control` dari handler frontend (immutable asset
/// / no-cache index) tidak ditimpa, yang belum punya diberi
/// `no-store`, dan error selalu `no-store`.
pub async fn security_headers(request: Request, next: Next) -> Response {
    let method = request.method().clone();
    let path = request.uri().path().to_string();
    let query = request.uri().query().map(str::to_string);
    let mut response = next.run(request).await;

    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let csp = if content_type.starts_with("text/html") {
        CSP_HTML
    } else if content_type.starts_with("application/json") {
        CSP_JSON
    } else {
        CSP_OTHER
    };
    let cors_allowed = response
        .headers()
        .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN);
    let cache_control = cache_control_for(
        &method,
        &path,
        query.as_deref(),
        response.status(),
        &content_type,
    );

    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(csp),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static(PERMISSIONS_POLICY),
    );
    headers.insert(
        HeaderName::from_static("cross-origin-opener-policy"),
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static(if cors_allowed {
            "cross-origin"
        } else {
            "same-origin"
        }),
    );

    match cache_control {
        Some(value) => {
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(value));
        }
        None if !headers.contains_key(header::CACHE_CONTROL) => {
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        }
        None => {}
    }
    response
}

// ---------------------------------------------------------------------------
// HEAD strip
// ---------------------------------------------------------------------------

/// Kosongkan body respons HEAD sambil mempertahankan header-nya,
/// termasuk `Content-Length` dari respons GET yang setara. Untuk
/// envelope JSON API, panjang diukur setelah `meta.request_id`
/// disuntikkan (lapisan `request_id` di luar tidak menyuntik HEAD),
/// supaya `Content-Length` HEAD sama dengan body GET-nya. Bila
/// handler belum menyet `Content-Length`, body dibaca untuk
/// menghitungnya lalu dibuang.
pub async fn head_strip(request: Request, next: Next) -> Response {
    if request.method() != Method::HEAD {
        return next.run(request).await;
    }
    let path = request.uri().path().to_string();
    let request_id = request
        .extensions()
        .get::<RequestId>()
        .map(|id| id.0.clone());
    let response = next.run(request).await;
    let (mut parts, body) = response.into_parts();
    let inject = should_inject_request_id(&path, parts.status, &parts.headers);
    if inject || !parts.headers.contains_key(header::CONTENT_LENGTH) {
        match to_bytes(body, usize::MAX).await {
            Ok(bytes) => {
                let len = if bytes.is_empty() {
                    // Handler HEAD khusus (items) sudah mengosongkan
                    // body dan menghitung Content-Length envelope GET
                    // tanpa meta.request_id; tambahkan selisih
                    // suntikannya supaya tetap sama dengan body GET.
                    // Tanpa Content-Length dari handler, panjangnya 0
                    // seperti sebelumnya.
                    let declared = parts
                        .headers
                        .get(header::CONTENT_LENGTH)
                        .and_then(|value| value.to_str().ok())
                        .and_then(|value| value.parse::<usize>().ok())
                        .unwrap_or(0);
                    match (&request_id, inject, declared) {
                        (Some(id), true, declared) if declared > 0 => {
                            declared + request_id_meta_delta(id)
                        }
                        _ => declared,
                    }
                } else {
                    match (&request_id, inject) {
                        (Some(id), true) => inject_request_id(&bytes, id)
                            .map(|injected| injected.len())
                            .unwrap_or(bytes.len()),
                        _ => bytes.len(),
                    }
                };
                if inject {
                    parts.headers.remove(header::ETAG);
                }
                if let Ok(value) = HeaderValue::from_str(&len.to_string()) {
                    parts.headers.insert(header::CONTENT_LENGTH, value);
                }
            }
            Err(err) => {
                // Tetap tanpa body (HEAD), dengan Content-Length
                // envelope 500 yang setara.
                let error = ApiError::internal(format!("failed to read HEAD response body: {err}"))
                    .into_response();
                let (mut error_parts, error_body) = error.into_parts();
                if let Ok(bytes) = to_bytes(error_body, usize::MAX).await {
                    let len = match &request_id {
                        Some(id) => inject_request_id(&bytes, id)
                            .map(|injected| injected.len())
                            .unwrap_or(bytes.len()),
                        None => bytes.len(),
                    };
                    if let Ok(value) = HeaderValue::from_str(&len.to_string()) {
                        error_parts.headers.insert(header::CONTENT_LENGTH, value);
                    }
                }
                return Response::from_parts(error_parts, Body::empty());
            }
        }
    }
    Response::from_parts(parts, Body::empty())
}

// ---------------------------------------------------------------------------
// Query guard
// ---------------------------------------------------------------------------

/// Tolak query key tak dikenal / duplikat untuk endpoint API yang cocok
/// method+path-nya di registry, berdasarkan parameter `location=query`
/// di metadata endpoint. Ini menutup handler yang tidak memakai
/// extractor query (dan konsisten dengan yang memakai).
///
/// Agregasi: pada `GET`, error key tidak langsung ditolak melainkan
/// dititipkan sebagai [`QueryGuardErrors`] supaya extractor
/// `ValidatedQuery` menggabungkannya dengan error nilai dalam satu
/// respons 400 (mis. `?page=0&per_page=9999&foo=1` melaporkan
/// ketiganya). Bila handler tidak memakai extractor itu, titipan
/// masih ada setelah handler jalan dan responsnya diganti 400 berisi
/// error guard; GET bersifat aman diulang, jadi menjalankan handler
/// dulu tidak mengubah state. Method lain ditolak sebelum handler
/// jalan, supaya mutasi dengan query rusak tidak pernah tereksekusi.
/// Query yang tidak bisa di-parse sama sekali (percent-encoding
/// rusak) juga langsung ditolak: tidak ada pasangan key/value yang
/// bisa divalidasi nilainya. Path/method yang tidak cocok registry
/// diteruskan apa adanya ke handler 404/405 di dalam.
pub async fn query_guard(
    State(registry): State<Arc<Registry>>,
    mut request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    if !is_api_path(path) {
        return next.run(request).await;
    }
    let Ok(method) = HttpMethod::from_str(request.method().as_str()) else {
        return next.run(request).await;
    };
    let Some(endpoint) = registry.match_endpoint(method, path) else {
        return next.run(request).await;
    };
    let allowed: Vec<&str> = endpoint
        .params
        .iter()
        .filter(|param| param.location == ParamLocation::Query)
        .map(|param| param.name.as_str())
        .collect();

    let pairs = match parse_query_pairs(request.uri().query()) {
        Ok(pairs) => pairs,
        Err(errors) => {
            return errors
                .into_api_error(StatusCode::BAD_REQUEST, "INVALID_QUERY")
                .into_response();
        }
    };
    let mut errors = ValidationErrors::new();
    check_query_keys(&pairs, &allowed, &mut errors);
    if errors.is_empty() {
        return next.run(request).await;
    }
    if request.method() != Method::GET {
        return errors
            .into_api_error(StatusCode::BAD_REQUEST, "INVALID_QUERY")
            .into_response();
    }
    let guard = QueryGuardErrors::new(errors.into_errors());
    request.extensions_mut().insert(guard.clone());
    let response = next.run(request).await;
    match guard.take() {
        // Extractor tidak mengambil titipannya: handler tidak
        // memvalidasi query sendiri, jadi error guard yang berlaku.
        Some(guard_errors) => {
            let mut errors = ValidationErrors::new();
            errors.extend(guard_errors);
            errors
                .into_api_error(StatusCode::BAD_REQUEST, "INVALID_QUERY")
                .into_response()
        }
        // Sudah teragregasi extractor ke respons 400-nya.
        None => response,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_incoming_request_id() {
        assert!(is_valid_request_id("abc-123_XYZ.1:2"));
        assert!(!is_valid_request_id(""));
        assert!(!is_valid_request_id("ada spasi"));
        assert!(!is_valid_request_id("emoji-\u{1f600}"));
        assert!(!is_valid_request_id(&"a".repeat(129)));
    }

    #[test]
    fn generated_ids_are_unique_and_valid() {
        let a = generate_request_id();
        let b = generate_request_id();
        assert_ne!(a, b);
        assert!(is_valid_request_id(&a));
    }

    #[test]
    fn injects_request_id_merging_existing_meta() {
        // Sukses tanpa meta: meta dibuat.
        let body = inject_request_id(br#"{"success":true,"data":{"id":1}}"#, "req-1").unwrap();
        let value: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["meta"]["request_id"], serde_json::json!("req-1"));

        // Sukses dengan meta.pagination: pagination utuh, request_id
        // jadi saudaranya.
        let body = inject_request_id(
            br#"{"success":true,"data":[],"meta":{"pagination":{"page":1,"total":0}}}"#,
            "req-2",
        )
        .unwrap();
        let value: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["meta"]["request_id"], serde_json::json!("req-2"));
        assert_eq!(value["meta"]["pagination"]["page"], serde_json::json!(1));
        assert_eq!(value["meta"]["pagination"]["total"], serde_json::json!(0));

        // Error: meta.request_id di level atas, sejajar error.
        let body = inject_request_id(
            br#"{"success":false,"error":{"code":"NOT_FOUND","message":"x"}}"#,
            "req-3",
        )
        .unwrap();
        let value: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["meta"]["request_id"], serde_json::json!("req-3"));
        assert_eq!(value["error"]["code"], serde_json::json!("NOT_FOUND"));

        // Bukan envelope / meta bukan object: tidak disentuh.
        assert!(inject_request_id(br#"{"hello":"world"}"#, "req-4").is_none());
        assert!(inject_request_id(b"bukan json", "req-4").is_none());
        assert!(inject_request_id(br#"{"success":true,"data":1,"meta":"x"}"#, "req-4").is_none());
    }

    #[test]
    fn cache_control_per_route() {
        let get = Method::GET;
        let ok = StatusCode::OK;
        let json = "application/json";
        assert_eq!(
            cache_control_for(&get, "/api/endpoints", None, ok, json),
            Some("public, max-age=300")
        );
        assert_eq!(
            cache_control_for(&get, "/api", None, ok, json),
            Some("public, max-age=60")
        );
        assert_eq!(
            cache_control_for(&get, "/api/health", None, ok, json),
            Some("no-store")
        );
        for path in ["/api/facts/random", "/api/facts/quotes"] {
            assert_eq!(
                cache_control_for(&get, path, None, ok, json),
                Some("no-store"),
                "{path}"
            );
        }
        for path in [
            "/api/search/wikipedia",
            "/api/facts/search",
            "/api/downloader/tiktok",
        ] {
            assert_eq!(
                cache_control_for(&get, path, Some("q=x"), ok, json),
                Some("public, max-age=60"),
                "{path}"
            );
        }
        assert_eq!(
            cache_control_for(
                &get,
                "/api/tools/qr",
                Some("text=x&format=svg"),
                ok,
                "image/svg+xml; charset=utf-8"
            ),
            Some("public, max-age=86400")
        );
        // QR JSON dan password tidak di-cache.
        assert_eq!(
            cache_control_for(&get, "/api/tools/qr", Some("text=x"), ok, json),
            Some("no-store")
        );
        assert_eq!(
            cache_control_for(&get, "/api/tools/password", None, ok, json),
            Some("no-store")
        );
        // Items dan mutasi tidak di-cache.
        assert_eq!(
            cache_control_for(&get, "/api/items", None, ok, json),
            Some("no-store")
        );
        assert_eq!(
            cache_control_for(&Method::POST, "/api/items", None, StatusCode::CREATED, json),
            Some("no-store")
        );
        assert_eq!(
            cache_control_for(
                &Method::DELETE,
                "/api/items/1",
                None,
                StatusCode::NO_CONTENT,
                ""
            ),
            Some("no-store")
        );
        // Error tidak pernah di-cache, termasuk di route publik dan
        // di luar API.
        assert_eq!(
            cache_control_for(&get, "/api/endpoints", None, StatusCode::BAD_REQUEST, json),
            Some("no-store")
        );
        assert_eq!(
            cache_control_for(
                &get,
                "/api/search/wikipedia",
                None,
                StatusCode::BAD_GATEWAY,
                json
            ),
            Some("no-store")
        );
        assert_eq!(
            cache_control_for(&get, "/assets/app.js", None, StatusCode::NOT_FOUND, ""),
            Some("no-store")
        );
        // Sukses non-API mempertahankan header handler frontend.
        assert_eq!(cache_control_for(&get, "/", None, ok, "text/html"), None);
        assert_eq!(
            cache_control_for(&get, "/assets/app-abc.js", None, ok, "text/javascript"),
            None
        );
    }
}
