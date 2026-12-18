//! Handler plugin system: info API, health check, katalog endpoint dari
//! registry, dan TRACE yang aman. Registrasi route + metadata ada di
//! [`super::routes`]; file ini hanya logika handler dan validasi query-nya.
//!
//! Keamanan TRACE: handler-nya sengaja tidak mengambil extractor request,
//! header, maupun body sama sekali, jadi tidak ada data request yang bisa
//! terpantul ke respons (menghindari kebocoran cookie/token lewat echo).

use std::str::FromStr;

use axum::extract::State;
use axum::Json;
use serde::{Deserialize, Serialize};

use crate::modules::extractors::ValidatedQuery;
use crate::modules::response::{ok, SuccessEnvelope};
use crate::modules::state::AppState;
use crate::modules::validation::{ValidateQuery, ValidationErrors};
use crate::plugins::params::{EndpointMeta, HttpMethod};

const API_NAME: &str = env!("CARGO_PKG_NAME");
const API_VERSION: &str = env!("CARGO_PKG_VERSION");
const API_DESCRIPTION: &str =
    "REST API All-in-One multi-fungsi (Downloader, Search, Facts, Tools, Items) berbasis Rust + Axum dengan plugin registry.";

/// Method yang diterima filter `method` katalog, untuk pesan error.
const ALLOWED_METHODS: &str = "GET, POST, PUT, PATCH, DELETE, HEAD, OPTIONS, TRACE";

#[derive(Debug, Serialize)]
pub(crate) struct ApiInfo {
    name: &'static str,
    version: &'static str,
    mode: &'static str,
    description: &'static str,
    total_endpoints: usize,
    categories: Vec<String>,
    endpoints_url: &'static str,
    health_url: &'static str,
    frontend_url: &'static str,
}

/// `GET /api` — info API. Root `/` sekarang milik frontend, jadi info API
/// pindah ke sini dan menunjuk balik ke frontend lewat `frontend_url`.
pub(crate) async fn api_info(State(state): State<AppState>) -> Json<SuccessEnvelope<ApiInfo>> {
    let mut categories: Vec<String> = Vec::new();
    for ep in state.registry.endpoints() {
        if !categories.contains(&ep.category) {
            categories.push(ep.category.clone());
        }
    }
    ok(ApiInfo {
        name: API_NAME,
        version: API_VERSION,
        mode: "all-in-one",
        description: API_DESCRIPTION,
        total_endpoints: state.registry.len(),
        categories,
        endpoints_url: "/api/endpoints",
        health_url: "/api/health",
        frontend_url: "/",
    })
}

#[derive(Debug, Serialize)]
pub(crate) struct Health {
    status: &'static str,
    version: &'static str,
}

pub(crate) async fn health() -> Json<SuccessEnvelope<Health>> {
    ok(Health {
        status: "ok",
        version: API_VERSION,
    })
}

/// Query filter katalog endpoint; keempatnya opsional dan digabung AND.
///
/// Validasi lewat [`ValidateQuery`]: semua masalah field dikumpulkan
/// sekaligus ke [`ValidationErrors`] (extractor core mengubahnya jadi satu
/// respons 400 dengan `errors: [{field, code, message}]`), bukan berhenti
/// di error pertama. Nilai di-trim dulu; nilai kosong setelah trim
/// dianggap tidak ada filter. Batas panjang setelah trim: `method` 16,
/// `plugin`/`category`/`search` 100 karakter.
///
/// Parameter tak dikenal dan parameter duplikat juga ditolak di sini,
/// jadi handler tetap aman walau middleware query core tidak terpasang
/// (mis. di unit test plugin ini). `plugin`/`category` yang tidak dikenal
/// BUKAN error: itu filter yang tidak cocok dengan apa pun, hasilnya
/// daftar kosong (200, total 0). Hanya `method` tak dikenal yang 400.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EndpointsQuery {
    pub(crate) method: Option<HttpMethod>,
    pub(crate) plugin: Option<String>,
    pub(crate) category: Option<String>,
    pub(crate) search: Option<String>,
}

impl ValidateQuery for EndpointsQuery {
    fn from_pairs(pairs: &[(String, String)], errors: &mut ValidationErrors) -> Self {
        let mut query = Self::default();
        let mut seen: Vec<&str> = Vec::new();

        for (key, raw) in pairs {
            let field = key.as_str();
            if !matches!(field, "method" | "plugin" | "category" | "search") {
                errors.push(
                    field,
                    "UNKNOWN_FIELD",
                    format!(
                        "unknown query parameter {field:?}: expected one of \
                         method, plugin, category, search"
                    ),
                );
                continue;
            }
            if seen.contains(&field) {
                errors.push(
                    field,
                    "DUPLICATE_FIELD",
                    format!("query parameter {field} must appear at most once"),
                );
                continue;
            }
            seen.push(field);

            let value = raw.trim();
            if value.is_empty() {
                continue;
            }

            // Batasi panjang filter supaya input raksasa tidak jadi kerja
            // CPU gratis; nilai sah jauh lebih pendek dari batas ini.
            let max = if field == "method" { 16 } else { 100 };
            if value.chars().count() > max {
                errors.push(
                    field,
                    "TOO_LONG",
                    format!("query parameter {field} is too long (max {max} characters)"),
                );
                continue;
            }

            match field {
                // Parsing HttpMethod case-insensitive; nilai tak dikenal
                // jadi field error INVALID_VALUE yang menyebut method sah.
                "method" => match HttpMethod::from_str(value) {
                    Ok(method) => query.method = Some(method),
                    Err(_) => errors.push(
                        "method",
                        "INVALID_VALUE",
                        format!(
                            "invalid method filter {value:?}: expected one of \
                             {ALLOWED_METHODS}"
                        ),
                    ),
                },
                "plugin" => query.plugin = Some(value.to_owned()),
                "category" => query.category = Some(value.to_owned()),
                "search" => query.search = Some(value.to_owned()),
                _ => unreachable!("field already checked against the known set"),
            }
        }

        query
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct EndpointsData {
    total: usize,
    endpoints: Vec<EndpointMeta>,
}

/// `GET /api/endpoints` — katalog endpoint dari registry.
///
/// Filter disaring manual dari `registry.endpoints()` (bukan
/// `registry.filter(...)`) karena filter core belum mengenal `category`;
/// sekalian `search` ikut mencocokkan category. Semua filter digabung AND:
/// `method`/`plugin`/`category` persis, `search` substring
/// case-insensitive pada method, path, plugin, category, summary, dan
/// description. Plugin/category tak dikenal menghasilkan total 0, bukan
/// error. Metadata diserialisasi apa adanya: katalog tidak punya bentuk
/// salinan yang bisa drift dari metadata registry.
pub(crate) async fn list_endpoints(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<EndpointsQuery>,
) -> Json<SuccessEnvelope<EndpointsData>> {
    let needle = query.search.as_deref().map(str::to_lowercase);
    let endpoints: Vec<EndpointMeta> = state
        .registry
        .endpoints()
        .iter()
        .filter(|endpoint| {
            query.method.is_none_or(|method| endpoint.method == method)
                && query
                    .plugin
                    .as_deref()
                    .is_none_or(|plugin| endpoint.plugin == plugin)
                && query
                    .category
                    .as_deref()
                    .is_none_or(|category| endpoint.category == category)
                && needle.as_deref().is_none_or(|needle| {
                    format!(
                        "{} {} {} {} {} {}",
                        endpoint.method,
                        endpoint.path,
                        endpoint.plugin,
                        endpoint.category,
                        endpoint.summary,
                        endpoint.description
                    )
                    .to_lowercase()
                    .contains(needle)
                })
        })
        .cloned()
        .collect();

    ok(EndpointsData {
        total: endpoints.len(),
        endpoints,
    })
}

#[derive(Debug, Serialize)]
pub(crate) struct TraceInfo {
    method: &'static str,
    path: &'static str,
}

/// TRACE aman: tanpa extractor request/header/body, respons hanya berisi
/// method dan path tetap endpoint ini.
pub(crate) async fn system_trace() -> Json<SuccessEnvelope<TraceInfo>> {
    ok(TraceInfo {
        method: "TRACE",
        path: "/api/system/trace",
    })
}
