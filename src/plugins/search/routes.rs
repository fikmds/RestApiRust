use serde_json::json;

use crate::modules::loader::PluginBuilder;
use crate::plugins::params::{EndpointMeta, HttpMethod, ParamDef, ParamType};

use super::handlers;
use super::PLUGIN_NAME;

pub(crate) fn register(builder: &mut PluginBuilder) {
    builder.route(
        EndpointMeta::new(
            HttpMethod::Get,
            "/api/search/wikipedia",
            PLUGIN_NAME,
            "Wikipedia multi-language search",
        )
        .category(PLUGIN_NAME)
        .description("Cari artikel Wikipedia multibahasa beserta cuplikan ringkasan bersih.")
        .param(
            ParamDef::query("q", ParamType::String)
                .required(true)
                .description("Kata kunci pencarian artikel Wikipedia.")
                .example(json!("kopi")),
        )
        .param(
            ParamDef::query("lang", ParamType::String)
                .required(false)
                .description("Kode bahasa Wikipedia: id, en, ms, ja, es, fr, atau de.")
                .default(json!("id"))
                .example(json!("id")),
        )
        .param(
            ParamDef::query("limit", ParamType::Integer)
                .required(false)
                .description("Jumlah hasil maksimum (1..=25).")
                .default(json!(10))
                .example(json!(10)),
        ),
        handlers::wikipedia,
    );

    builder.route(
        EndpointMeta::new(
            HttpMethod::Get,
            "/api/search/github",
            PLUGIN_NAME,
            "GitHub repository search",
        )
        .category(PLUGIN_NAME)
        .description(
            "Cari repositori publik di GitHub lengkap dengan stars, forks, bahasa, dan topik.",
        )
        .param(
            ParamDef::query("q", ParamType::String)
                .required(true)
                .description("Kata kunci pencarian repositori.")
                .example(json!("axum rust")),
        )
        .param(
            ParamDef::query("sort", ParamType::String)
                .required(false)
                .description("Urutan hasil: best-match, stars, forks, atau updated.")
                .default(json!("best-match"))
                .example(json!("stars")),
        )
        .param(
            ParamDef::query("limit", ParamType::Integer)
                .required(false)
                .description("Jumlah hasil maksimum (1..=25).")
                .default(json!(10))
                .example(json!(10)),
        ),
        handlers::github,
    );

    builder.route(
        EndpointMeta::new(
            HttpMethod::Get,
            "/api/search/crates",
            PLUGIN_NAME,
            "Rust crates.io package search",
        )
        .category(PLUGIN_NAME)
        .description(
            "Cari crate/library Rust di crates.io beserta versi terbaru dan jumlah unduhan.",
        )
        .param(
            ParamDef::query("q", ParamType::String)
                .required(true)
                .description("Nama atau kata kunci crate Rust.")
                .example(json!("axum")),
        )
        .param(
            ParamDef::query("limit", ParamType::Integer)
                .required(false)
                .description("Jumlah hasil maksimum (1..=25).")
                .default(json!(10))
                .example(json!(10)),
        ),
        handlers::crates,
    );

    builder.route(
        EndpointMeta::new(
            HttpMethod::Get,
            "/api/search/music",
            PLUGIN_NAME,
            "Music & podcast search (iTunes)",
        )
        .category(PLUGIN_NAME)
        .description(
            "Cari lagu, album, podcast, atau audiobook beserta artwork dan audio preview 30 detik.",
        )
        .param(
            ParamDef::query("q", ParamType::String)
                .required(true)
                .description("Judul lagu, artis, atau podcast.")
                .example(json!("coldplay")),
        )
        .param(
            ParamDef::query("media", ParamType::String)
                .required(false)
                .description("Jenis media: music, podcast, musicVideo, atau audiobook.")
                .default(json!("music"))
                .example(json!("music")),
        )
        .param(
            ParamDef::query("limit", ParamType::Integer)
                .required(false)
                .description("Jumlah hasil maksimum (1..=25).")
                .default(json!(10))
                .example(json!(10)),
        ),
        handlers::music,
    );

    builder.route(
        EndpointMeta::new(
            HttpMethod::Get,
            "/api/search/books",
            PLUGIN_NAME,
            "OpenLibrary book search",
        )
        .category(PLUGIN_NAME)
        .description(
            "Cari katalog buku OpenLibrary lengkap dengan penulis, tahun terbit, ISBN, dan cover.",
        )
        .param(
            ParamDef::query("q", ParamType::String)
                .required(true)
                .description("Judul buku, penulis, atau topik.")
                .example(json!("rust programming")),
        )
        .param(
            ParamDef::query("limit", ParamType::Integer)
                .required(false)
                .description("Jumlah hasil maksimum (1..=25).")
                .default(json!(10))
                .example(json!(10)),
        ),
        handlers::books,
    );

    builder.route(
        EndpointMeta::new(
            HttpMethod::Get,
            "/api/search/dictionary",
            PLUGIN_NAME,
            "English dictionary & pronunciation",
        )
        .category(PLUGIN_NAME)
        .description("Cari definisi kata bahasa Inggris, fonetik, contoh kalimat, sinonim, dan audio pelafalan.")
        .param(
            ParamDef::query("word", ParamType::String)
                .required(true)
                .description("Kata bahasa Inggris yang ingin dicari artinya.")
                .example(json!("serendipity")),
        ),
        handlers::dictionary,
    );
}
