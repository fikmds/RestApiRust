//! Plugin sistem: info API, health check, katalog endpoint dari registry,
//! dan TRACE yang aman.
//!
//! Keamanan TRACE: handler-nya sengaja tidak mengambil extractor request,
//! header, maupun body sama sekali, jadi tidak ada data request yang bisa
//! terpantul ke respons (menghindari kebocoran cookie/token lewat echo).

use std::str::FromStr;

use axum::extract::State;
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::modules::error::{ApiError, ApiResult};
use crate::modules::extractors::ValidatedQuery;
use crate::modules::response::{ok, SuccessEnvelope};
use crate::modules::state::AppState;

use super::loader::{Plugin, PluginBuilder};
use super::params::{EndpointMeta, HttpMethod, ParamDef, ParamType};

const PLUGIN_NAME: &str = "system";
const API_NAME: &str = env!("CARGO_PKG_NAME");
const API_VERSION: &str = env!("CARGO_PKG_VERSION");
const API_DESCRIPTION: &str =
    "REST API Rust + Axum dengan plugin registry sebagai sumber kebenaran endpoint.";

pub struct SystemPlugin;

impl Plugin for SystemPlugin {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn register(&self, builder: &mut PluginBuilder) {
        builder.route(
            EndpointMeta::new(HttpMethod::Get, "/", PLUGIN_NAME, "API info").description(
                "Informasi dasar API: nama, versi, deskripsi, serta URL health check \
                 dan daftar endpoint.",
            ),
            root,
        );

        builder.route(
            EndpointMeta::new(HttpMethod::Get, "/api/health", PLUGIN_NAME, "Health check")
                .description("Memastikan server hidup; mengembalikan status \"ok\" dan versi API."),
            health,
        );

        builder.route(
            EndpointMeta::new(
                HttpMethod::Get,
                "/api/endpoints",
                PLUGIN_NAME,
                "List endpoints",
            )
            .description(
                "Daftar semua endpoint yang terdaftar di registry beserta metadata \
                 parameternya. Filter method, plugin, dan search digabung dengan AND; \
                 tanpa filter, semua endpoint dikembalikan.",
            )
            .param(
                ParamDef::query("method", ParamType::String)
                    .required(false)
                    .description(
                        "Filter berdasarkan HTTP method (case-insensitive): GET, POST, \
                         PUT, PATCH, DELETE, HEAD, OPTIONS, atau TRACE. Nilai yang \
                         tidak dikenal ditolak dengan 400.",
                    )
                    .example(json!("GET")),
            )
            .param(
                ParamDef::query("plugin", ParamType::String)
                    .required(false)
                    .description(
                        "Filter berdasarkan nama plugin persis, misalnya \"system\" \
                         atau \"items\".",
                    )
                    .example(json!("system")),
            )
            .param(
                ParamDef::query("search", ParamType::String)
                    .required(false)
                    .description(
                        "Kata kunci pencarian case-insensitive pada method, path, \
                         plugin, summary, dan description endpoint.",
                    )
                    .example(json!("item")),
            ),
            list_endpoints,
        );

        builder.route(
            EndpointMeta::new(
                HttpMethod::Trace,
                "/api/system/trace",
                PLUGIN_NAME,
                "Safe TRACE",
            )
            .description(
                "Mengembalikan hanya method dan path request. Header dan body \
                 request tidak pernah di-echo, jadi cookie/token tidak bocor.",
            ),
            system_trace,
        );
    }
}

#[derive(Debug, Serialize)]
struct ApiInfo {
    name: &'static str,
    version: &'static str,
    description: &'static str,
    endpoints_url: &'static str,
    health_url: &'static str,
}

async fn root() -> Json<SuccessEnvelope<ApiInfo>> {
    ok(ApiInfo {
        name: API_NAME,
        version: API_VERSION,
        description: API_DESCRIPTION,
        endpoints_url: "/api/endpoints",
        health_url: "/api/health",
    })
}

#[derive(Debug, Serialize)]
struct Health {
    status: &'static str,
    version: &'static str,
}

async fn health() -> Json<SuccessEnvelope<Health>> {
    ok(Health {
        status: "ok",
        version: API_VERSION,
    })
}

/// Query filter katalog endpoint; ketiganya opsional.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EndpointsQuery {
    method: Option<String>,
    plugin: Option<String>,
    search: Option<String>,
}

#[derive(Debug, Serialize)]
struct EndpointsData {
    total: usize,
    endpoints: Vec<EndpointMeta>,
}

async fn list_endpoints(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<EndpointsQuery>,
) -> ApiResult<Json<SuccessEnvelope<EndpointsData>>> {
    // Batasi panjang filter supaya input raksasa tidak jadi kerja CPU
    // gratis; nilai sah jauh lebih pendek dari batas ini.
    for (param, value, max) in [
        ("method", query.method.as_deref(), 16usize),
        ("plugin", query.plugin.as_deref(), 100),
        ("search", query.search.as_deref(), 100),
    ] {
        if value.is_some_and(|v| v.chars().count() > max) {
            return Err(ApiError::bad_request(format!(
                "query parameter {param} is too long (max {max} characters)"
            ))
            .with_details(json!({ "param": param, "max_length": max })));
        }
    }

    // Method divalidasi manual (bukan lewat Deserialize enum) supaya nilai
    // tidak dikenal menjadi 400 envelope yang jelas, bukan error parsing
    // query generik. Parsing HttpMethod case-insensitive.
    let method = match query.method.as_deref() {
        None => None,
        Some(raw) => Some(HttpMethod::from_str(raw).map_err(|_| {
            ApiError::bad_request(
                "invalid method filter: expected one of GET, POST, PUT, PATCH, \
                 DELETE, HEAD, OPTIONS, TRACE",
            )
            .with_details(json!({
                "param": "method",
                "allowed": [
                    "GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS",
                    "TRACE"
                ],
            }))
        })?),
    };

    // Serialisasi EndpointMeta apa adanya: katalog tidak punya bentuk
    // salinan yang bisa drift dari metadata registry.
    let endpoints: Vec<EndpointMeta> = state
        .registry
        .filter(method, query.plugin.as_deref(), query.search.as_deref())
        .into_iter()
        .cloned()
        .collect();

    Ok(ok(EndpointsData {
        total: endpoints.len(),
        endpoints,
    }))
}

#[derive(Debug, Serialize)]
struct TraceInfo {
    method: &'static str,
    path: &'static str,
}

/// TRACE aman: tanpa extractor request/header/body, respons hanya berisi
/// method dan path tetap endpoint ini.
async fn system_trace() -> Json<SuccessEnvelope<TraceInfo>> {
    ok(TraceInfo {
        method: "TRACE",
        path: "/api/system/trace",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Arc;

    use axum::body::Body;
    use axum::http::{header, Request, StatusCode};
    use axum::Router;
    use http_body_util::BodyExt;
    use serde_json::Value;
    use tower::ServiceExt;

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
    async fn root_and_health_return_envelope() {
        let (status, body) = request_json(app(), "GET", "/", &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["success"], json!(true));
        assert_eq!(body["data"]["name"], json!(env!("CARGO_PKG_NAME")));
        assert_eq!(body["data"]["version"], json!(env!("CARGO_PKG_VERSION")));
        assert!(body["data"]["description"]
            .as_str()
            .is_some_and(|d| !d.is_empty()));
        assert_eq!(body["data"]["endpoints_url"], json!("/api/endpoints"));
        assert_eq!(body["data"]["health_url"], json!("/api/health"));

        let (status, body) = request_json(app(), "GET", "/api/health", &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["data"]["status"], json!("ok"));
        assert_eq!(body["data"]["version"], json!(env!("CARGO_PKG_VERSION")));
    }

    #[tokio::test]
    async fn endpoints_lists_registry_with_params_and_filters() {
        let (status, body) = request_json(app(), "GET", "/api/endpoints", &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["data"]["total"], json!(4));
        let endpoints = body["data"]["endpoints"].as_array().unwrap();
        assert_eq!(endpoints.len(), 4);

        // Endpoint katalog mendeklarasikan filter query-nya sendiri.
        let catalog = endpoints
            .iter()
            .find(|e| e["path"] == json!("/api/endpoints"))
            .expect("catalog endpoint must list itself");
        assert_eq!(catalog["method"], json!("GET"));
        assert_eq!(catalog["plugin"], json!("system"));
        let param_names: Vec<&str> = catalog["params"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap())
            .collect();
        assert_eq!(param_names, vec!["method", "plugin", "search"]);
        assert_eq!(catalog["params"][0]["location"], json!("query"));
        assert_eq!(catalog["params"][0]["type"], json!("string"));
        assert_eq!(catalog["params"][0]["required"], json!(false));
        assert_eq!(catalog["params"][0]["example"], json!("GET"));

        // Filter method case-insensitive + plugin: 3 endpoint GET system.
        let (status, body) =
            request_json(app(), "GET", "/api/endpoints?method=get&plugin=system", &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["data"]["total"], json!(3));

        // Search case-insensitive mengenai summary/path. ("health" juga kena
        // deskripsi root, jadi pakai kata yang unik untuk satu endpoint.)
        let (_, body) = request_json(app(), "GET", "/api/endpoints?search=SAFE", &[]).await;
        assert_eq!(body["data"]["total"], json!(1));
        assert_eq!(
            body["data"]["endpoints"][0]["path"],
            json!("/api/system/trace")
        );
    }

    #[tokio::test]
    async fn endpoints_rejects_unknown_method_with_400_envelope() {
        let (status, body) = request_json(app(), "GET", "/api/endpoints?method=FETCH", &[]).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["success"], json!(false));
        assert_eq!(body["error"]["code"], json!("BAD_REQUEST"));
    }

    #[tokio::test]
    async fn trace_never_echoes_headers() {
        let (status, body) = request_json(
            app(),
            "TRACE",
            "/api/system/trace",
            &[
                (header::AUTHORIZATION.as_str(), "Bearer super-secret-token"),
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
