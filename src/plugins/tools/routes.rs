use serde_json::json;

use crate::modules::loader::PluginBuilder;
use crate::plugins::params::{EndpointMeta, HttpMethod, ParamDef, ParamType};

use super::handlers;
use super::PLUGIN_NAME;

pub(crate) fn register(builder: &mut PluginBuilder) {
    builder.route(
        EndpointMeta::new(
            HttpMethod::Get,
            "/api/tools/qr",
            PLUGIN_NAME,
            "QR Code generator (JSON / SVG)",
        )
        .category(PLUGIN_NAME)
        .description("Buat QR Code dari teks atau URL; dukung format JSON (SVG + Data URI + ASCII) atau gambar SVG langsung.")
        .param(
            ParamDef::query("text", ParamType::String)
                .required(true)
                .description("Teks atau URL yang akan dikodekan ke QR Code (maks 1000 karakter).")
                .example(json!("https://rust-lang.org")),
        )
        .param(
            ParamDef::query("format", ParamType::String)
                .required(false)
                .description("Format respons: json atau svg.")
                .default(json!("json"))
                .example(json!("json")),
        )
        .param(
            ParamDef::query("size", ParamType::Integer)
                .required(false)
                .description("Dimensi minimum gambar SVG dalam pixel (128..=1024).")
                .default(json!(256))
                .example(json!(256)),
        ),
        handlers::qr,
    );

    builder.route(
        EndpointMeta::new(
            HttpMethod::Post,
            "/api/tools/hash",
            PLUGIN_NAME,
            "SHA-256 / SHA-384 / SHA-512 / HMAC",
        )
        .category(PLUGIN_NAME)
        .description("Hitung digest kriptografis SHA-256, SHA-384, SHA-512, atau HMAC-SHA256 dalam hex & base64.")
        .param(
            ParamDef::body("text", ParamType::String)
                .required(true)
                .description("Teks masukan untuk di-hash.")
                .example(json!("RestApiRust All-in-One")),
        )
        .param(
            ParamDef::body("algorithm", ParamType::String)
                .required(false)
                .description("Algoritma: all, sha256, sha384, sha512, atau hmac-sha256.")
                .default(json!("all"))
                .example(json!("all")),
        )
        .param(
            ParamDef::body("secret", ParamType::String)
                .required(false)
                .description("Kunci rahasia (wajib bila algorithm=hmac-sha256).")
                .example(json!("kunci-demo")),
        ),
        handlers::hash,
    );

    builder.route(
        EndpointMeta::new(
            HttpMethod::Post,
            "/api/tools/encode",
            PLUGIN_NAME,
            "Base64 / Hex / URL / JWT decoder",
        )
        .category(PLUGIN_NAME)
        .description("Encode/decode Base64, Base64URL, Hex, URL, serta inspeksi header/payload JWT tanpa verifikasi tanda tangan.")
        .param(
            ParamDef::body("input", ParamType::String)
                .required(true)
                .description("String atau token yang akan di-encode/decode.")
                .example(json!("RestApiRust")),
        )
        .param(
            ParamDef::body("mode", ParamType::String)
                .required(true)
                .description(
                    "Mode: base64-encode, base64-decode, base64url-encode, base64url-decode, \
                     hex-encode, hex-decode, url-encode, url-decode, jwt-decode.",
                )
                .example(json!("base64-encode")),
        ),
        handlers::encode,
    );

    builder.route(
        EndpointMeta::new(
            HttpMethod::Get,
            "/api/tools/password",
            PLUGIN_NAME,
            "Password, UUID v4, Hex & Passphrase generator",
        )
        .category(PLUGIN_NAME)
        .description("Hasilkan password acak aman (CSPRNG), UUID v4, token hex, atau passphrase beserta estimasi entropi (bit).")
        .param(
            ParamDef::query("format", ParamType::String)
                .required(false)
                .description("Jenis output: password, uuid, hex, atau passphrase.")
                .default(json!("password"))
                .example(json!("password")),
        )
        .param(
            ParamDef::query("length", ParamType::Integer)
                .required(false)
                .description("Panjang karakter (6..=128) untuk password/hex.")
                .default(json!(16))
                .example(json!(16)),
        )
        .param(
            ParamDef::query("count", ParamType::Integer)
                .required(false)
                .description("Jumlah item yang dibuat (1..=20).")
                .default(json!(1))
                .example(json!(3)),
        )
        .param(
            ParamDef::query("symbols", ParamType::Boolean)
                .required(false)
                .description("Sertakan simbol pada mode password.")
                .default(json!(true)),
        )
        .param(
            ParamDef::query("numbers", ParamType::Boolean)
                .required(false)
                .description("Sertakan angka pada mode password.")
                .default(json!(true)),
        )
        .param(
            ParamDef::query("uppercase", ParamType::Boolean)
                .required(false)
                .description("Sertakan huruf kapital pada mode password.")
                .default(json!(true)),
        ),
        handlers::password,
    );

    builder.route(
        EndpointMeta::new(
            HttpMethod::Post,
            "/api/tools/text",
            PLUGIN_NAME,
            "Text analyzer, slug & case converter",
        )
        .category(PLUGIN_NAME)
        .description("Hitung statistik teks (kata, karakter, estimasi baca), buat slug URL, konversi berbagai gaya huruf, dan rapikan baris.")
        .param(
            ParamDef::body("text", ParamType::String)
                .required(true)
                .description("Teks yang ingin dianalisis atau diubah formatnya.")
                .example(json!("RestApiRust All In One API")),
        )
        .param(
            ParamDef::body("operation", ParamType::String)
                .required(false)
                .description("Fokus operasi: analyze, slug, cases, atau clean.")
                .default(json!("analyze"))
                .example(json!("analyze")),
        )
        .param(
            ParamDef::body("deduplicate_lines", ParamType::Boolean)
                .required(false)
                .description("Hapus baris duplikat pada hasil cleaned.")
                .default(json!(false)),
        ),
        handlers::text_tool,
    );

    builder.route(
        EndpointMeta::new(
            HttpMethod::Get,
            "/api/tools/time",
            PLUGIN_NAME,
            "Timestamp & timezone converter",
        )
        .category(PLUGIN_NAME)
        .description("Konversi Unix timestamp (detik/milidetik), RFC3339, atau tanggal YYYY-MM-DD ke UTC, WIB, WITA, dan WIT.")
        .param(
            ParamDef::query("input", ParamType::String)
                .required(false)
                .description("Kosong/'now', angka unix (detik/ms), RFC3339, atau YYYY-MM-DD.")
                .default(json!("now"))
                .example(json!("now")),
        ),
        handlers::time_tool,
    );
}
