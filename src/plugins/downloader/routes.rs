use serde_json::json;

use crate::modules::loader::PluginBuilder;
use crate::plugins::params::{EndpointMeta, HttpMethod, ParamDef, ParamType};

use super::handlers;
use super::PLUGIN_NAME;

pub(crate) fn register(builder: &mut PluginBuilder) {
    builder.route(
        EndpointMeta::new(
            HttpMethod::Get,
            "/api/downloader/tiktok",
            PLUGIN_NAME,
            "TikTok video & audio downloader",
        )
        .category(PLUGIN_NAME)
        .description(
            "Ekstrak metadata, video tanpa watermark (SD/HD), cover, statistik, dan audio MP3 \
             dari URL TikTok. Fallback otomatis ke metadata oEmbed bila stream utama sibuk.",
        )
        .param(
            ParamDef::query("url", ParamType::String)
                .required(true)
                .description("URL video TikTok (tiktok.com, vt.tiktok.com, vm.tiktok.com).")
                .example(json!(
                    "https://www.tiktok.com/@scout2015/video/6718335390845095173"
                )),
        )
        .param(
            ParamDef::query("hd", ParamType::Boolean)
                .required(false)
                .description("Prioritaskan link video kualitas HD jika tersedia.")
                .default(json!(true))
                .example(json!(true)),
        ),
        handlers::tiktok,
    );

    builder.route(
        EndpointMeta::new(
            HttpMethod::Get,
            "/api/downloader/youtube",
            PLUGIN_NAME,
            "YouTube video metadata & thumbnails",
        )
        .category(PLUGIN_NAME)
        .description(
            "Ambil informasi video YouTube (judul, channel, durasi, views, deskripsi, \
             thumbnail resolusi default sampai maxres, URL embed, dan format langsung bila \
             tersedia tanpa signature cipher).",
        )
        .param(
            ParamDef::query("url", ParamType::String)
                .required(true)
                .description("URL video YouTube (watch?v=, youtu.be/, atau shorts/).")
                .example(json!("https://www.youtube.com/watch?v=dQw4w9WgXcQ")),
        ),
        handlers::youtube,
    );

    builder.route(
        EndpointMeta::new(
            HttpMethod::Get,
            "/api/downloader/extract",
            PLUGIN_NAME,
            "Universal URL media & asset extractor",
        )
        .category(PLUGIN_NAME)
        .description(
            "Ekstrak tag OpenGraph, video, audio, gambar, dan tautan file yang dapat diunduh \
             (.mp4, .mp3, .pdf, .zip, dsb.) dari halaman web atau URL file langsung. Dilindungi \
             proteksi SSRF (IP privat/lokal ditolak).",
        )
        .param(
            ParamDef::query("url", ParamType::String)
                .required(true)
                .description("URL http/https publik yang ingin diekstrak.")
                .example(json!("https://id.wikipedia.org/wiki/Kopi")),
        )
        .param(
            ParamDef::query("max_links", ParamType::Integer)
                .required(false)
                .description("Maksimum jumlah item per kategori media yang dikembalikan (1..=100).")
                .default(json!(25))
                .example(json!(25)),
        ),
        handlers::extract,
    );

    builder.route(
        EndpointMeta::new(
            HttpMethod::Get,
            "/api/downloader/probe",
            PLUGIN_NAME,
            "Inspect direct download headers & size",
        )
        .category(PLUGIN_NAME)
        .description(
            "Periksa header HTTP sebuah URL (final URL setelah redirect, MIME type, ukuran \
             Content-Length, nama file dari Content-Disposition, dan dukungan Range) tanpa \
             mengunduh seluruh file. Dilindungi proteksi SSRF.",
        )
        .param(
            ParamDef::query("url", ParamType::String)
                .required(true)
                .description("URL http/https publik untuk diperiksa headernya.")
                .example(json!(
                    "https://www.rust-lang.org/static/images/rust-logo-blk.svg"
                )),
        ),
        handlers::probe,
    );
}
