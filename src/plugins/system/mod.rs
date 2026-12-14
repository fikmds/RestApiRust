//! Plugin sistem: info API (`GET /api`), health check, katalog endpoint
//! dari registry, dan TRACE yang aman. Root `/` milik frontend.
//!
//! Registrasi route + metadata ada di [`routes`], logika handler di
//! [`handlers`]; modul ini hanya mendefinisikan [`SystemPlugin`] dan
//! mendelegasikan registrasi ke `routes::register`.

pub mod handlers;
pub mod routes;

use crate::modules::loader::{Plugin, PluginBuilder};

pub(crate) const PLUGIN_NAME: &str = "system";

pub struct SystemPlugin;

impl Plugin for SystemPlugin {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn register(&self, builder: &mut PluginBuilder) {
        routes::register(builder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Arc;

    use axum::body::Body;
    use axum::http::{header, Request, StatusCode};
    use axum::Router;
    use http_body_util::BodyExt;
    use serde_json::{json, Value};
    use tower::ServiceExt;

    use crate::modules::state::AppState;

    fn app() -> Router {
        let mut builder = PluginBuilder::new();
        SystemPlugin.register(&mut builder);
        let (router, registry) = builder.build().expect("system plugin must register");
        router.with_state(AppState::new(Arc::new(registry)))
    }

    async fn request_json(
        app: Router,
        method: &str,
        uri: &str,
        headers: &[(&str, &str)],
    ) -> (StatusCode, Value) {
        let mut builder = Request::builder().method(method).uri(uri);
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        let response = app
            .oneshot(builder.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        (status, value)
    }

    #[test]
    fn plugin_name_is_system() {
        assert_eq!(SystemPlugin.name(), "system");
    }

    #[tokio::test]
    async fn api_info_and_health_return_envelope() {
        // Info API pindah dari GET / ke GET /api; root milik frontend,
        // jadi plugin ini sendiri tidak lagi melayani `/`.
        let response = app()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        let (status, body) = request_json(app(), "GET", "/api", &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["success"], json!(true));
        assert_eq!(body["data"]["name"], json!(env!("CARGO_PKG_NAME")));
        assert_eq!(body["data"]["version"], json!(env!("CARGO_PKG_VERSION")));
        assert!(body["data"]["description"]
            .as_str()
            .is_some_and(|d| !d.is_empty()));
        assert_eq!(body["data"]["endpoints_url"], json!("/api/endpoints"));
        assert_eq!(body["data"]["health_url"], json!("/api/health"));
        assert_eq!(body["data"]["frontend_url"], json!("/"));

        let (status, body) = request_json(app(), "GET", "/api/health", &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["data"]["status"], json!("ok"));
        assert_eq!(body["data"]["version"], json!(env!("CARGO_PKG_VERSION")));
    }

    #[tokio::test]
    async fn endpoints_lists_registry_with_params_and_filters() {
        let (status, body) = request_json(app(), "GET", "/api/endpoints", &[]).await;
        assert_eq!(status, StatusCode::OK);
        // Plugin system sendiri: 4 endpoint (katalog penuh 13 dengan items).
        assert_eq!(body["data"]["total"], json!(4));
        let endpoints = body["data"]["endpoints"].as_array().unwrap();
        assert_eq!(endpoints.len(), 4);
        assert!(
            endpoints
                .iter()
                .all(|e| e["plugin"] == json!("system") && e["category"] == json!("system")),
            "all system endpoints carry plugin/category system: {endpoints:?}"
        );
        assert!(
            endpoints.iter().any(|e| e["path"] == json!("/api")),
            "API info lives at /api: {endpoints:?}"
        );
        assert!(
            endpoints.iter().all(|e| e["path"] != json!("/")),
            "root / is the frontend, not a system endpoint: {endpoints:?}"
        );

        // Endpoint katalog mendeklarasikan filter query-nya sendiri.
        let catalog = endpoints
            .iter()
            .find(|e| e["path"] == json!("/api/endpoints"))
            .expect("catalog endpoint must list itself");
        assert_eq!(catalog["method"], json!("GET"));
        assert_eq!(catalog["plugin"], json!("system"));
        assert_eq!(catalog["category"], json!("system"));
        let param_names: Vec<&str> = catalog["params"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap())
            .collect();
        assert_eq!(param_names, vec!["method", "plugin", "category", "search"]);
        assert_eq!(catalog["params"][0]["location"], json!("query"));
        assert_eq!(catalog["params"][0]["type"], json!("string"));
        assert_eq!(catalog["params"][0]["required"], json!(false));
        assert_eq!(catalog["params"][0]["example"], json!("GET"));

        // Filter method case-insensitive + plugin: 3 endpoint GET system.
        // Nilai query di-trim sebelum dipakai.
        let (status, body) = request_json(
            app(),
            "GET",
            "/api/endpoints?method=%20get%20&plugin=system",
            &[],
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["data"]["total"], json!(3));

        // Filter category: cocok semua system; category/plugin tak dikenal
        // adalah filter kosong (200 total 0), bukan error.
        let (status, body) =
            request_json(app(), "GET", "/api/endpoints?category=system", &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["data"]["total"], json!(4));

        for uri in [
            "/api/endpoints?category=items",
            "/api/endpoints?category=tidak-ada",
            "/api/endpoints?plugin=tidak-ada",
        ] {
            let (status, body) = request_json(app(), "GET", uri, &[]).await;
            assert_eq!(status, StatusCode::OK, "{uri}");
            assert_eq!(body["data"]["total"], json!(0), "{uri}");
            assert_eq!(body["data"]["endpoints"], json!([]), "{uri}");
        }

        // Search case-insensitive mengenai summary/path. ("health" juga kena
        // deskripsi info API, jadi pakai kata yang unik untuk satu endpoint.)
        let (_, body) = request_json(app(), "GET", "/api/endpoints?search=SAFE", &[]).await;
        assert_eq!(body["data"]["total"], json!(1));
        assert_eq!(
            body["data"]["endpoints"][0]["path"],
            json!("/api/system/trace")
        );
    }

    #[tokio::test]
    async fn endpoints_rejects_invalid_query_with_aggregated_field_errors() {
        // Method tak dikenal: 400, field error INVALID_VALUE yang menyebut
        // method yang diizinkan.
        let (status, body) = request_json(app(), "GET", "/api/endpoints?method=FETCH", &[]).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["success"], json!(false));
        let errors = body["error"]["details"]["errors"].as_array().unwrap();
        assert_eq!(errors.len(), 1, "{body}");
        assert_eq!(errors[0]["field"], json!("method"));
        assert_eq!(errors[0]["code"], json!("INVALID_VALUE"));
        let message = errors[0]["message"].as_str().unwrap();
        for allowed in [
            "GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "TRACE",
        ] {
            assert!(
                message.contains(allowed),
                "message must name {allowed}: {message}"
            );
        }

        // Agregasi: dua field salah sekaligus -> dua field error dalam satu
        // respons, bukan berhenti di yang pertama.
        let long_search = "x".repeat(101);
        let uri = format!("/api/endpoints?method=FETCH&search={long_search}");
        let (status, body) = request_json(app(), "GET", &uri, &[]).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let errors = body["error"]["details"]["errors"].as_array().unwrap();
        assert_eq!(errors.len(), 2, "{body}");
        let fields: Vec<&str> = errors
            .iter()
            .map(|e| e["field"].as_str().unwrap())
            .collect();
        assert!(fields.contains(&"method"), "{fields:?}");
        assert!(fields.contains(&"search"), "{fields:?}");
        let search_error = errors
            .iter()
            .find(|e| e["field"] == json!("search"))
            .unwrap();
        assert_eq!(search_error["code"], json!("TOO_LONG"));

        // Batas panjang per field setelah trim: plugin/category/search 100,
        // method 16.
        let long_plugin = "p".repeat(101);
        let uri = format!("/api/endpoints?plugin={long_plugin}");
        let (status, body) = request_json(app(), "GET", &uri, &[]).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            body["error"]["details"]["errors"][0]["field"],
            json!("plugin")
        );
        assert_eq!(
            body["error"]["details"]["errors"][0]["code"],
            json!("TOO_LONG")
        );

        // Parameter tak dikenal dan duplikat ditolak handler sendiri, tanpa
        // bergantung middleware core.
        for uri in [
            "/api/endpoints?foo=1",
            "/api/endpoints?method=GET&method=POST",
        ] {
            let (status, body) = request_json(app(), "GET", uri, &[]).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}: {body}");
            assert_eq!(body["success"], json!(false), "{uri}");
            assert!(
                body["error"]["details"]["errors"]
                    .as_array()
                    .is_some_and(|errors| !errors.is_empty()),
                "{uri}: {body}"
            );
        }
    }

    #[tokio::test]
    async fn trace_never_echoes_headers() {
        let (status, body) = request_json(
            app(),
            "TRACE",
            "/api/system/trace",
            &[
                (header::AUTHORIZATION.as_str(), "Bearer <redacted>"),
                (header::COOKIE.as_str(), "session=super-secret-cookie"),
            ],
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body["data"],
            json!({ "method": "TRACE", "path": "/api/system/trace" })
        );
        let rendered = body.to_string();
        assert!(!rendered.contains("super-secret"), "{rendered}");
    }
}
