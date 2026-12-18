use serde_json::json;

use crate::modules::loader::PluginBuilder;
use crate::plugins::params::{EndpointMeta, HttpMethod, ParamDef, ParamType};

use super::handlers;
use super::PLUGIN_NAME;

pub(crate) fn register(builder: &mut PluginBuilder) {
    builder.route(
        EndpointMeta::new(
            HttpMethod::Get,
            "/api/facts/search",
            PLUGIN_NAME,
            "Search facts & encyclopedia summaries",
        )
        .category(PLUGIN_NAME)
        .description(
            "Cari fakta unik, sains, sejarah, teknologi, alam, dan budaya. Menggabungkan \
             database fakta terkurasi ID/EN dengan ringkasan fakta langsung dari Wikipedia.",
        )
        .param(
            ParamDef::query("q", ParamType::String)
                .required(true)
                .description("Topik atau kata kunci fakta yang dicari.")
                .example(json!("kopi")),
        )
        .param(
            ParamDef::query("lang", ParamType::String)
                .required(false)
                .description("Bahasa fakta: all, id, atau en.")
                .default(json!("all"))
                .example(json!("all")),
        )
        .param(
            ParamDef::query("category", ParamType::String)
                .required(false)
                .description(
                    "Filter kategori fakta: sains, sejarah, teknologi, alam, budaya, atau unik.",
                )
                .example(json!("sains")),
        )
        .param(
            ParamDef::query("include_wiki", ParamType::Boolean)
                .required(false)
                .description("Sertakan ringkasan fakta langsung dari Wikipedia.")
                .default(json!(true))
                .example(json!(true)),
        )
        .param(
            ParamDef::query("limit", ParamType::Integer)
                .required(false)
                .description("Jumlah maksimum fakta lokal yang dikembalikan (1..=30).")
                .default(json!(10))
                .example(json!(10)),
        ),
        handlers::search,
    );

    builder.route(
        EndpointMeta::new(
            HttpMethod::Get,
            "/api/facts/random",
            PLUGIN_NAME,
            "Get a random fun fact",
        )
        .category(PLUGIN_NAME)
        .description("Ambil satu fakta unik acak dari koleksi terkurasi atau sumber live.")
        .param(
            ParamDef::query("lang", ParamType::String)
                .required(false)
                .description("Bahasa fakta: all, id, atau en.")
                .default(json!("id"))
                .example(json!("id")),
        )
        .param(
            ParamDef::query("category", ParamType::String)
                .required(false)
                .description(
                    "Kategori opsional: sains, sejarah, teknologi, alam, budaya, atau unik.",
                )
                .example(json!("sains")),
        )
        .param(
            ParamDef::query("source", ParamType::String)
                .required(false)
                .description("Sumber fakta: auto, curated, atau live.")
                .default(json!("auto"))
                .example(json!("auto")),
        ),
        handlers::random,
    );

    builder.route(
        EndpointMeta::new(
            HttpMethod::Get,
            "/api/facts/onthisday",
            PLUGIN_NAME,
            "Historical facts on this day",
        )
        .category(PLUGIN_NAME)
        .description("Fakta peristiwa sejarah, kelahiran tokoh, atau hari penting pada tanggal tertentu dari Wikipedia.")
        .param(
            ParamDef::query("month", ParamType::Integer)
                .required(false)
                .description("Bulan (1..=12). Default bulan UTC hari ini.")
                .example(json!(8)),
        )
        .param(
            ParamDef::query("day", ParamType::Integer)
                .required(false)
                .description("Tanggal (1..=31). Default tanggal UTC hari ini.")
                .example(json!(17)),
        )
        .param(
            ParamDef::query("kind", ParamType::String)
                .required(false)
                .description("Jenis catatan sejarah: events, births, deaths, atau holidays.")
                .default(json!("events"))
                .example(json!("events")),
        )
        .param(
            ParamDef::query("lang", ParamType::String)
                .required(false)
                .description("Bahasa feed Wikipedia: en atau id.")
                .default(json!("en"))
                .example(json!("en")),
        )
        .param(
            ParamDef::query("limit", ParamType::Integer)
                .required(false)
                .description("Jumlah entri maksimum (1..=25).")
                .default(json!(10))
                .example(json!(10)),
        ),
        handlers::on_this_day,
    );

    builder.route(
        EndpointMeta::new(
            HttpMethod::Get,
            "/api/facts/quotes",
            PLUGIN_NAME,
            "Search or get random quotes",
        )
        .category(PLUGIN_NAME)
        .description(
            "Cari atau ambil kutipan inspiratif, teknologi, sains, dan kebijaksanaan (ID/EN).",
        )
        .param(
            ParamDef::query("q", ParamType::String)
                .required(false)
                .description("Kata kunci teks kutipan, nama tokoh, atau kategori.")
                .example(json!("code")),
        )
        .param(
            ParamDef::query("lang", ParamType::String)
                .required(false)
                .description("Bahasa kutipan: all, id, atau en.")
                .default(json!("all"))
                .example(json!("all")),
        )
        .param(
            ParamDef::query("limit", ParamType::Integer)
                .required(false)
                .description("Jumlah kutipan maksimum (1..=20).")
                .default(json!(5))
                .example(json!(5)),
        ),
        handlers::quotes,
    );
}
