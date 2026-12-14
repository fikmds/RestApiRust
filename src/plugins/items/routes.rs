//! Registrasi route plugin `items`: hanya pasangan metadata + handler
//! lewat [`PluginBuilder::route`], tanpa membangun `Router` sendiri.
//! Path dan method diambil loader dari [`EndpointMeta`], jadi katalog
//! dan routing tidak bisa drift. Sembilan endpoint, kategori `items`,
//! urutan registrasi sama seperti sebelumnya:
//! `GET`/`POST`/`OPTIONS /api/items`, lalu
//! `GET`/`PUT`/`PATCH`/`DELETE`/`HEAD`/`OPTIONS /api/items/{id}`.

use serde_json::json;

use crate::modules::loader::PluginBuilder;
use crate::plugins::params::{EndpointMeta, HttpMethod, ParamDef, ParamType};

use super::handlers;
use super::types::{DEFAULT_PAGE, DEFAULT_PER_PAGE};
use super::{COLLECTION_PATH, ITEM_PATH, PLUGIN_NAME};

pub(crate) fn register(builder: &mut PluginBuilder) {
    builder.route(list_meta(), handlers::list_items);
    builder.route(create_meta(), handlers::create_item);
    builder.route(options_collection_meta(), handlers::options_collection);
    builder.route(get_meta(), handlers::get_item);
    builder.route(replace_meta(), handlers::replace_item);
    builder.route(patch_meta(), handlers::patch_item);
    builder.route(delete_meta(), handlers::delete_item);
    builder.route(head_meta(), handlers::head_item);
    builder.route(options_item_meta(), handlers::options_item);
}

fn meta(method: HttpMethod, path: &str, summary: &str) -> EndpointMeta {
    EndpointMeta::new(method, path, PLUGIN_NAME, summary).category(PLUGIN_NAME)
}

fn id_param() -> ParamDef {
    ParamDef::path("id", ParamType::Integer)
        .required(true)
        .description(
            "Id item (integer positif, dialokasikan server). Id tidak valid \
             (bukan integer, 0, negatif, melebihi u64) ditolak 400 INVALID_PATH.",
        )
        .example(json!(1))
}

fn name_body_param(required: bool) -> ParamDef {
    ParamDef::body("name", ParamType::String)
        .required(required)
        .description(
            "Nama item; setelah trim 1..=100 karakter, tanpa karakter kontrol \
             atau format tak terlihat, tidak boleh null. Disimpan setelah trim.",
        )
        .example(json!("Kopi tubruk"))
}

fn description_body_param() -> ParamDef {
    ParamDef::body("description", ParamType::String)
        .required(false)
        .description(
            "Deskripsi item, maks 500 karakter, tanpa karakter kontrol selain \
             newline/tab. Boleh null atau hilang (= tanpa deskripsi).",
        )
        .example(json!("Biji kopi sangrai medium"))
}

fn quantity_body_param(with_default: bool) -> ParamDef {
    let param = ParamDef::body("quantity", ParamType::Integer)
        .required(false)
        .description("Jumlah stok, integer 0..=1000000, tidak boleh null.")
        .example(json!(12));
    if with_default {
        param.default(json!(0))
    } else {
        param
    }
}

fn tags_body_param(with_default: bool) -> ParamDef {
    let param = ParamDef::body("tags", ParamType::Array)
        .required(false)
        .description(
            "Daftar tag string, maks 10 tag, tidak boleh null; tiap tag setelah \
             trim 1..=50 karakter tanpa karakter kontrol/format tak terlihat. \
             Error per entri dilaporkan sebagai tags[i].",
        )
        .example(json!(["minuman", "kopi"]));
    if with_default {
        param.default(json!([]))
    } else {
        param
    }
}

fn list_meta() -> EndpointMeta {
    meta(HttpMethod::Get, COLLECTION_PATH, "List items")
        .description(
            "Daftar item terpaginasi dengan meta pagination. Search mencocokkan \
             substring case-insensitive pada name, description, dan tags; tag \
             menyaring tag eksak case-insensitive; has_description menyaring \
             ada/tidaknya deskripsi. Query tidak valid ditolak 400 dengan \
             details.errors [{field, code, message}].",
        )
        .param(
            ParamDef::query("page", ParamType::Integer)
                .required(false)
                .description("Nomor halaman, mulai dari 1.")
                .example(json!(1))
                .default(json!(DEFAULT_PAGE)),
        )
        .param(
            ParamDef::query("per_page", ParamType::Integer)
                .required(false)
                .description(
                    "Item per halaman, mulai dari 1 sampai batas maksimum dari \
                     konfigurasi server (limits.max_per_page).",
                )
                .example(json!(20))
                .default(json!(DEFAULT_PER_PAGE)),
        )
        .param(
            ParamDef::query("search", ParamType::String)
                .required(false)
                .description(
                    "Kata kunci substring case-insensitive pada name/description/tags, \
                     maks 100 karakter setelah trim; kosong = tanpa filter.",
                )
                .example(json!("kopi")),
        )
        .param(
            ParamDef::query("sort", ParamType::String)
                .required(false)
                .description(
                    "Field urutan (case-insensitive): \"id\", \"name\", \"quantity\", \
                     atau \"created_at\". Seri dipecahkan id menaik, termasuk saat \
                     order=desc.",
                )
                .example(json!("name"))
                .default(json!("id")),
        )
        .param(
            ParamDef::query("order", ParamType::String)
                .required(false)
                .description("Arah urutan: \"asc\" atau \"desc\" (case-insensitive).")
                .example(json!("asc"))
                .default(json!("asc")),
        )
        .param(
            ParamDef::query("tag", ParamType::String)
                .required(false)
                .description(
                    "Filter tag eksak case-insensitive (bukan substring), \
                     maks 50 karakter setelah trim; kosong = tanpa filter.",
                )
                .example(json!("minuman")),
        )
        .param(
            ParamDef::query("has_description", ParamType::Boolean)
                .required(false)
                .description(
                    "\"true\" hanya item berdeskripsi, \"false\" hanya item tanpa \
                     deskripsi (case-insensitive).",
                )
                .example(json!(true)),
        )
}

fn create_meta() -> EndpointMeta {
    meta(HttpMethod::Post, COLLECTION_PATH, "Create item")
        .description(
            "Buat item baru. Sukses 201 dengan header Location /api/items/{id} \
             dan data item; validasi body gagal 422 dengan details.errors \
             [{field, code, message}] yang mengagregasi semua field rusak; \
             field tak dikenal ditolak; store penuh 507 STORE_FULL.",
        )
        .param(name_body_param(true))
        .param(description_body_param())
        .param(quantity_body_param(true))
        .param(tags_body_param(true))
}

fn options_collection_meta() -> EndpointMeta {
    meta(
        HttpMethod::Options,
        COLLECTION_PATH,
        "Item collection options",
    )
    .description(
        "204 tanpa body dengan header Allow: GET, POST, OPTIONS dan \
         Accept-Patch: application/json.",
    )
}

fn get_meta() -> EndpointMeta {
    meta(HttpMethod::Get, ITEM_PATH, "Get item")
        .description("Ambil satu item berdasarkan id; 404 envelope bila tidak ada.")
        .param(id_param())
}

fn replace_meta() -> EndpointMeta {
    meta(HttpMethod::Put, ITEM_PATH, "Replace item")
        .description(
            "Full replace item: field opsional yang hilang menjadi default/null. \
             id dan created_at dipertahankan, updated_at diperbarui. \
             404 bila tidak ada, validasi body gagal 422.",
        )
        .param(id_param())
        .param(name_body_param(true))
        .param(description_body_param())
        .param(quantity_body_param(true))
        .param(tags_body_param(true))
}

fn patch_meta() -> EndpointMeta {
    meta(HttpMethod::Patch, ITEM_PATH, "Update item partially")
        .description(
            "Partial update: hanya field yang dikirim yang diubah. \
             description:null menghapus deskripsi; name/quantity/tags null \
             ditolak INVALID_TYPE. Body tanpa field yang dikenal -> 422 \
             NO_FIELDS; 404 bila item tidak ada.",
        )
        .param(id_param())
        .param(name_body_param(false))
        .param(
            ParamDef::body("description", ParamType::String)
                .required(false)
                .description(
                    "Deskripsi baru maks 500 karakter; kirim null untuk menghapus \
                     deskripsi, hilangkan field untuk tidak mengubahnya.",
                )
                .example(json!("Deskripsi baru")),
        )
        .param(quantity_body_param(false))
        .param(tags_body_param(false))
}

fn delete_meta() -> EndpointMeta {
    meta(HttpMethod::Delete, ITEM_PATH, "Delete item")
        .description(
            "Hapus item. Sukses 204 tanpa body; item tidak ada (termasuk \
             penghapusan kedua atas id yang sama) 404 envelope.",
        )
        .param(id_param())
}

fn head_meta() -> EndpointMeta {
    meta(HttpMethod::Head, ITEM_PATH, "Item headers")
        .description(
            "Seperti GET tapi header saja tanpa body: content-type \
             application/json, content-length sebesar body GET, dan x-item-id. \
             Error (400 id tidak valid, 404 tidak ada) juga tanpa body, hanya \
             status + header content-type/x-item-id.",
        )
        .param(id_param())
}

fn options_item_meta() -> EndpointMeta {
    meta(HttpMethod::Options, ITEM_PATH, "Item options")
        .description(
            "204 tanpa body dengan header Allow: GET, PUT, PATCH, DELETE, HEAD, \
             OPTIONS dan Accept-Patch: application/json. Tidak memeriksa \
             keberadaan item; id tidak valid tetap 400.",
        )
        .param(id_param())
}
