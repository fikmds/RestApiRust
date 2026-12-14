//! Penyajian frontend static (hasil build, mis. `frontend/dist`) dan
//! fallback SPA, dipasang sebagai `Router::fallback`.
//!
//! Root `GET /` adalah frontend, bukan katalog API (info API ada di
//! `GET /api` milik plugin system). Aturan fallback untuk path yang
//! tidak cocok route plugin mana pun:
//! - `/api` dan `/api/*` tak dikenal -> 404 envelope JSON (method apa
//!   pun; method salah pada path API yang dikenal ditangani loader
//!   sebagai 405, bukan di sini).
//! - Non-API selain GET/HEAD -> 405 envelope dengan `Allow: GET, HEAD`.
//! - GET/HEAD non-API: coba file static lewat `ServeDir` dulu
//!   (`/` melayani `index.html`). Bila tidak ada file dan path tidak
//!   berekstensi -> `index.html` (routing SPA di client). Bila path
//!   berekstensi (asset hilang) -> 404 envelope.
//!
//! Cache: `/assets/*` (nama file ber-hash dari bundler) ->
//! `public, max-age=31536000, immutable`; file static lain termasuk
//! index/SPA -> `no-cache`. Header dipasang lewat
//! `SetResponseHeaderLayer` yang membungkus service `ServeDir` /
//! `ServeFile`; middleware security headers tidak menimpanya.
//!
//! Lokasi static: `STATIC_DIR` bila diset; selain itu cari
//! `frontend/dist` relatif direktori kerja, lalu `frontend/dist` di
//! setiap ancestor path executable. Kandidat otomatis hanya diterima
//! bila `index.html` ada di dalamnya. Bila tidak ditemukan, API tetap
//! jalan dan path frontend menjawab 404 envelope.

use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Extension;
use tower::{Layer, ServiceExt};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;

use crate::modules::error::ApiError;
use crate::modules::limit::is_api_path;
use crate::plugins::params::HttpMethod;

const CACHE_IMMUTABLE: &str = "public, max-age=31536000, immutable";
const CACHE_NO_CACHE: &str = "no-cache";

/// Frontend static terkonfigurasi untuk satu instance aplikasi.
#[derive(Debug, Clone)]
pub struct Frontend {
    root: Option<PathBuf>,
}

impl Frontend {
    /// Tentukan direktori static dari konfigurasi / pencarian otomatis
    /// (lihat dokumentasi modul). Tidak pernah gagal: tanpa direktori,
    /// frontend menjawab 404 dan API tidak terpengaruh.
    pub fn discover(configured: Option<&str>) -> Self {
        if let Some(dir) = configured {
            let root = PathBuf::from(dir);
            if root.join("index.html").is_file() {
                tracing::info!(static_dir = %root.display(), "serving frontend from STATIC_DIR");
            } else {
                tracing::warn!(
                    static_dir = %root.display(),
                    "STATIC_DIR has no index.html; frontend routes will 404"
                );
            }
            return Self { root: Some(root) };
        }

        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join("frontend").join("dist"));
        }
        if let Ok(exe) = std::env::current_exe() {
            let mut dir = exe.parent().map(|parent| parent.to_path_buf());
            while let Some(current) = dir {
                candidates.push(current.join("frontend").join("dist"));
                dir = current.parent().map(|parent| parent.to_path_buf());
            }
        }
        for candidate in candidates {
            if candidate.join("index.html").is_file() {
                tracing::info!(
                    static_dir = %candidate.display(),
                    "serving frontend from discovered directory"
                );
                return Self {
                    root: Some(candidate),
                };
            }
        }
        tracing::warn!("no frontend/dist with index.html found; frontend routes will 404");
        Self { root: None }
    }

    /// Direktori static yang dipakai, bila ada.
    pub fn root(&self) -> Option<&PathBuf> {
        self.root.as_ref()
    }

    /// Tangani satu request fallback sesuai aturan di dokumentasi modul.
    pub async fn handle(&self, request: Request) -> Response {
        let method = request.method().clone();
        let raw_path = request.uri().path().to_string();
        // Klasifikasi memakai path ter-decode supaya bentuk ter-encode
        // seperti /%61pi/... tidak lolos dari aturan API.
        let path = decode_path(&raw_path);

        if is_api_path(&path) {
            return ApiError::not_found("route not found").into_response();
        }
        if method != Method::GET && method != Method::HEAD {
            return ApiError::method_not_allowed(&[HttpMethod::Get, HttpMethod::Head])
                .into_response();
        }
        let Some(root) = &self.root else {
            return ApiError::not_found("route not found").into_response();
        };

        let cache = if path.starts_with("/assets/") {
            CACHE_IMMUTABLE
        } else {
            CACHE_NO_CACHE
        };
        let service = SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            HeaderValue::from_static(cache),
        )
        .layer(ServeDir::new(root).append_index_html_on_directories(true));

        match service.oneshot(clone_request(&request)).await {
            Ok(response) if response.status() != StatusCode::NOT_FOUND => {
                return convert_response(response);
            }
            Ok(_) => {}
            Err(err) => {
                return ApiError::internal(format!("static file service failed: {err}"))
                    .into_response();
            }
        }

        // Tidak ada file static untuk path ini.
        if has_extension(&path) {
            return ApiError::not_found("route not found").into_response();
        }
        // Path SPA tanpa ekstensi: serahkan ke index.html.
        let index_service = SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            HeaderValue::from_static(CACHE_NO_CACHE),
        )
        .layer(ServeFile::new(root.join("index.html")));
        match index_service.oneshot(clone_request(&request)).await {
            Ok(response) if response.status() != StatusCode::NOT_FOUND => {
                convert_response(response)
            }
            Ok(_) => ApiError::not_found("route not found").into_response(),
            Err(err) => {
                ApiError::internal(format!("static file service failed: {err}")).into_response()
            }
        }
    }
}

/// Handler fallback router: delegasikan ke [`Frontend`] dari extension.
pub async fn frontend_fallback(
    Extension(frontend): Extension<Arc<Frontend>>,
    request: Request,
) -> Response {
    frontend.handle(request).await
}

/// Salin method/URI/header request untuk service static (body tidak
/// diteruskan: GET/HEAD static tidak membaca body).
fn clone_request(request: &Request) -> Request {
    let mut cloned = Request::builder()
        .method(request.method().clone())
        .uri(request.uri().clone())
        .body(Body::empty())
        .expect("cloning a valid request cannot fail");
    *cloned.headers_mut() = request.headers().clone();
    cloned
}

fn convert_response<B>(response: axum::http::Response<B>) -> Response
where
    B: axum::body::HttpBody<Data = axum::body::Bytes> + Send + 'static,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let (parts, body) = response.into_parts();
    Response::from_parts(parts, Body::new(body))
}

/// Apakah segmen terakhir path punya ekstensi file (`app.js`,
/// `favicon.ico`)? File dotfile seperti `.gitignore` dianggap tanpa
/// ekstensi sehingga jatuh ke SPA index, bukan membocorkan keberadaan
/// file.
fn has_extension(path: &str) -> bool {
    let segment = path.rsplit('/').next().unwrap_or("");
    match segment.rsplit_once('.') {
        Some((stem, extension)) => !stem.is_empty() && !extension.is_empty(),
        None => false,
    }
}

/// Percent-decode path untuk klasifikasi; byte tidak valid dibiarkan
/// apa adanya dan hasil akhir di-decode lossy.
fn decode_path(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;

    fn temp_frontend(name: &str) -> (PathBuf, Frontend) {
        let root = std::env::temp_dir().join(format!(
            "rust-axum-frontend-test-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::write(root.join("index.html"), "<html>spa</html>").unwrap();
        std::fs::write(root.join("assets").join("app-abc123.js"), "console.log(1)").unwrap();
        let frontend = Frontend::discover(Some(root.to_str().unwrap()));
        (root, frontend)
    }

    fn request(method: &str, uri: &str) -> Request {
        Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .unwrap()
    }

    #[tokio::test]
    async fn serves_index_assets_and_spa_fallback() {
        let (root, frontend) = temp_frontend("spa");

        let response = frontend.handle(request("GET", "/")).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get(header::CACHE_CONTROL).unwrap(),
            "no-cache"
        );
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        assert_eq!(&body[..], b"<html>spa</html>");

        let response = frontend
            .handle(request("GET", "/assets/app-abc123.js"))
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get(header::CACHE_CONTROL).unwrap(),
            "public, max-age=31536000, immutable"
        );

        let response = frontend.handle(request("GET", "/items/42")).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get(header::CACHE_CONTROL).unwrap(),
            "no-cache"
        );
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        assert_eq!(&body[..], b"<html>spa</html>");

        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn api_unknown_asset_missing_and_method_rules() {
        let (root, frontend) = temp_frontend("rules");

        let response = frontend.handle(request("GET", "/api/tidak-ada")).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            response.headers().get(header::CONTENT_TYPE).unwrap(),
            "application/json"
        );

        let response = frontend.handle(request("DELETE", "/api/tidak-ada")).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        let response = frontend.handle(request("GET", "/assets/hilang.js")).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        let response = frontend.handle(request("POST", "/")).await;
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(response.headers().get(header::ALLOW).unwrap(), "GET, HEAD");

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn extension_detection() {
        assert!(has_extension("/assets/app.js"));
        assert!(has_extension("/favicon.ico"));
        assert!(!has_extension("/items/42"));
        assert!(!has_extension("/"));
        assert!(!has_extension("/.gitignore"));
        assert!(!has_extension("/file."));
    }
}
