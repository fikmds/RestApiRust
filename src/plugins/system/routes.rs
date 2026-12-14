//! Registrasi route plugin system: hanya pasangan metadata + handler lewat
//! [`PluginBuilder::route`], tanpa membangun `Router` sendiri. Path dan
//! method diambil loader dari [`EndpointMeta`], jadi katalog dan routing
//! tidak bisa drift. Logika handler ada di [`super::handlers`].
//!
//! Empat endpoint, semuanya kategori `system`:
//! `GET /api`, `GET /api/health`, `GET /api/endpoints`,
//! `TRACE /api/system/trace`.

use serde_json::json;

use crate::modules::loader::PluginBuilder;
use crate::plugins::params::{EndpointMeta, HttpMethod, ParamDef, ParamType};

use super::handlers;
use super::PLUGIN_NAME;

pub(crate) fn register(builder: &mut PluginBuilder) {
    builder.route(
        EndpointMeta::new(HttpMethod::Get, "/api", PLUGIN_NAME, "API info")
            .category(PLUGIN_NAME)
            .description(
                "Informasi dasar API: nama, versi, deskripsi, serta URL daftar \
                 endpoint, health check, dan frontend.",
            ),
        handlers::api_info,
    );

    builder.route(
        EndpointMeta::new(HttpMethod::Get, "/api/health", PLUGIN_NAME, "Health check")
            .category(PLUGIN_NAME)
            .description("Memastikan server hidup; mengembalikan status \"ok\" dan versi API."),
        handlers::health,
    );

    builder.route(
        EndpointMeta::new(
            HttpMethod::Get,
            "/api/endpoints",
            PLUGIN_NAME,
            "List endpoints",
        )
        .category(PLUGIN_NAME)
        .description(
            "Daftar semua endpoint yang terdaftar di registry beserta metadata \
             parameternya. Filter method, plugin, category, dan search digabung \
             dengan AND; tanpa filter, semua endpoint dikembalikan. Plugin atau \
             category yang tidak dikenal menghasilkan daftar kosong, bukan error.",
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
            ParamDef::query("category", ParamType::String)
                .required(false)
                .description(
                    "Filter berdasarkan kategori katalog endpoint persis, misalnya \
                     \"system\". Kategori default-nya nama plugin pemilik endpoint.",
                )
                .example(json!("system")),
        )
        .param(
            ParamDef::query("search", ParamType::String)
                .required(false)
                .description(
                    "Kata kunci pencarian case-insensitive pada method, path, \
                     plugin, category, summary, dan description endpoint.",
                )
                .example(json!("item")),
        ),
        handlers::list_endpoints,
    );

    builder.route(
        EndpointMeta::new(
            HttpMethod::Trace,
            "/api/system/trace",
            PLUGIN_NAME,
            "Safe TRACE",
        )
        .category(PLUGIN_NAME)
        .description(
            "Mengembalikan hanya method dan path request. Header dan body \
             request tidak pernah di-echo, jadi cookie/token tidak bocor.",
        ),
        handlers::system_trace,
    );
}
