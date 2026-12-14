//! Plugin `items`: contoh resource CRUD in-memory (tanpa database).
//!
//! Endpoint:
//! - `GET    /api/items`        list + search/sort/pagination
//! - `POST   /api/items`        create -> 201 + `Location: /api/items/{id}`
//! - `GET    /api/items/{id}`   ambil satu item
//! - `PUT    /api/items/{id}`   full replace (field opsional hilang = default/null)
//! - `PATCH  /api/items/{id}`   partial update
//! - `DELETE /api/items/{id}`   hapus -> 204 tanpa body
//! - `HEAD   /api/items/{id}`   header saja, tanpa body
//! - `OPTIONS /api/items` dan `OPTIONS /api/items/{id}` -> 204 + `Allow`
//!
//! Keputusan API yang disengaja (didokumentasikan, bukan kebetulan):
//! - DELETE yang berhasil = 204 tanpa body; DELETE item yang tidak ada
//!   (termasuk DELETE kedua atas id yang sama) = 404 envelope. Jadi DELETE
//!   di sini tidak idempoten secara status: panggilan pertama 204,
//!   berikutnya 404, supaya client tahu resource-nya memang sudah tidak ada.
//! - PATCH `description: null` menghapus deskripsi (double-option:
//!   field hilang = tidak diubah, `null` = clear, string = set). Field
//!   PATCH lain yang bernilai `null` (`name`/`quantity`/`tags`) diperlakukan
//!   sebagai tidak dikirim; body PATCH tanpa satu pun field efektif -> 422.
//! - `name` dan tiap `tags` disimpan setelah di-trim; `description`
//!   disimpan apa adanya. Tag duplikat dipertahankan apa adanya.
//! - Field tak dikenal di body maupun query ditolak
//!   (`deny_unknown_fields`) supaya typo ketahuan, bukan diam-diam diabaikan.
//! - `search` mencocokkan substring case-insensitive pada name,
//!   description, dan tags. `sort`/`order` case-insensitive.
//! - OPTIONS pada `/api/items/{id}` menjawab untuk template path-nya dan
//!   tidak memeriksa keberadaan item (204 + Allow walau id belum ada);
//!   HEAD sebaliknya memeriksa keberadaan (404 tanpa body bila tidak ada).
//! - Timestamp `created_at`/`updated_at` adalah unix seconds (u64), jadi
//!   update dalam detik yang sama bisa menghasilkan `updated_at` yang sama.
//!
//! Lock: `AppState.items` memakai `tokio::sync::RwLock`, yang tidak punya
//! konsep poisoning (panic pemegang guard tidak meracuni lock), jadi tidak
//! ada jalur lock-poisoning yang perlu dipetakan ke 500 di sini dan tidak
//! ada `unwrap()` atas hasil lock. Kegagalan internal lain (jam sistem
//! sebelum epoch, id bentrok) dipetakan ke `ApiError::internal`, yang
//! responsnya generik dan tidak membocorkan detail internal.

use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};

use crate::modules::error::{ApiError, ApiResult};
use crate::modules::extractors::{ValidatedJson, ValidatedPath, ValidatedQuery};
use crate::modules::response::{
    created, no_content, ok, options_response, paginated, SuccessEnvelope,
};
use crate::modules::state::AppState;

use super::loader::{Plugin, PluginBuilder};
use super::params::{EndpointMeta, HttpMethod, ParamDef, ParamType};

const PLUGIN_NAME: &str = "items";
const COLLECTION_PATH: &str = "/api/items";
const ITEM_PATH: &str = "/api/items/{id}";

const MAX_NAME_LEN: usize = 100;
const MAX_DESCRIPTION_LEN: usize = 500;
const MAX_QUANTITY: u32 = 1_000_000;
const MAX_TAGS: usize = 10;
const MAX_TAG_LEN: usize = 50;
const DEFAULT_PAGE: u64 = 1;
const DEFAULT_PER_PAGE: u64 = 20;
const MAX_PER_PAGE: u64 = 100;
const MAX_SEARCH_LEN: usize = 100;
/// Batas jumlah item in-memory. Store ini contoh/demo tanpa database;
/// cap mencegah POST tanpa batas menghabiskan memori proses.
const MAX_ITEMS: usize = 10_000;

/// Satu item. `created_at`/`updated_at` = unix seconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub id: u64,
    pub name: String,
    pub description: Option<String>,
    pub quantity: u32,
    pub tags: Vec<String>,
    pub created_at: u64,
    pub updated_at: u64,
}

/// Payload POST. `name` wajib; sisanya opsional dengan default.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateItem {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub quantity: u32,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// Payload PUT: bentuknya sama dengan POST, tapi semantiknya full
/// replace — field opsional yang hilang menjadi default/null, bukan
/// mempertahankan nilai lama.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplaceItem {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub quantity: u32,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// Payload PATCH: semua field opsional.
///
/// `description` memakai double-option supaya tiga keadaan bisa dibedakan:
/// field hilang (`None`) = jangan ubah, `null` (`Some(None)`) = hapus
/// deskripsi, string (`Some(Some(s))`) = set ke `s`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchItem {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub description: Option<Option<String>>,
    #[serde(default)]
    pub quantity: Option<u32>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
}

/// `deserialize_with` hanya dipanggil bila field-nya hadir, jadi membungkus
/// hasil `Option<T>` dengan `Some(..)` membedakan "hadir bernilai null"
/// dari "tidak hadir" (yang diisi `default` = `None` luar).
fn deserialize_double_option<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// Query `GET /api/items`. Semua opsional; nilai semantik (page >= 1,
/// per_page 1..=100, sort/order dikenal) divalidasi handler -> 422,
/// sedangkan nilai yang tidak bisa diparsing sama sekali (mis.
/// `page=abc`) ditolak extractor -> 400 envelope.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListItemsQuery {
    #[serde(default)]
    pub page: Option<u64>,
    #[serde(default)]
    pub per_page: Option<u64>,
    #[serde(default)]
    pub search: Option<String>,
    #[serde(default)]
    pub sort: Option<String>,
    #[serde(default)]
    pub order: Option<String>,
}

pub struct ItemsPlugin;

impl Plugin for ItemsPlugin {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn register(&self, builder: &mut PluginBuilder) {
        // Loader membangun MethodRouter dari meta.method, jadi method
        // yang dilayani persis sama dengan metadata. HEAD item handler
        // sendiri (x-item-id); HEAD koleksi diblokir loader jadi 405.
        builder.route(list_meta(), list_items);
        builder.route(create_meta(), create_item);
        builder.route(options_collection_meta(), options_collection);
        builder.route(get_meta(), get_item);
        builder.route(replace_meta(), replace_item);
        builder.route(patch_meta(), patch_item);
        builder.route(delete_meta(), delete_item);
        builder.route(head_meta(), head_item);
        builder.route(options_item_meta(), options_item);
    }
}

// ---------------------------------------------------------------------------
// Metadata endpoint (params lengkap: path, query, dan body)
// ---------------------------------------------------------------------------

fn id_param() -> ParamDef {
    ParamDef::path("id", ParamType::Integer)
        .required(true)
        .description("Id item (integer positif, dialokasikan server).")
        .example(json!(1))
}

fn name_body_param(required: bool) -> ParamDef {
    ParamDef::body("name", ParamType::String)
        .required(required)
        .description(
            "Nama item; setelah trim tidak boleh kosong, maks 100 karakter. Disimpan setelah trim.",
        )
        .example(json!("Kopi tubruk"))
}

fn description_body_param() -> ParamDef {
    ParamDef::body("description", ParamType::String)
        .required(false)
        .description("Deskripsi item, maks 500 karakter; boleh null/kosong.")
        .example(json!("Biji kopi sangrai medium"))
}

fn quantity_body_param() -> ParamDef {
    ParamDef::body("quantity", ParamType::Integer)
        .required(false)
        .description("Jumlah stok, 0..=1000000. Default 0 bila tidak dikirim.")
        .example(json!(12))
        .default(json!(0))
}

fn tags_body_param() -> ParamDef {
    ParamDef::body("tags", ParamType::Array)
        .required(false)
        .description("Daftar tag string, maks 10 tag; tiap tag setelah trim tidak boleh kosong dan maks 50 karakter. Default [].")
        .example(json!(["minuman", "kopi"]))
        .default(json!([]))
}

fn list_meta() -> EndpointMeta {
    EndpointMeta::new(HttpMethod::Get, COLLECTION_PATH, PLUGIN_NAME, "List items")
        .description(
            "Daftar item terpaginasi dengan meta pagination. Search mencocokkan \
             substring case-insensitive pada name, description, dan tags.",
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
                .description("Item per halaman, 1..=100.")
                .example(json!(20))
                .default(json!(DEFAULT_PER_PAGE)),
        )
        .param(
            ParamDef::query("search", ParamType::String)
                .required(false)
                .description("Kata kunci substring case-insensitive pada name/description/tags; kosong = tanpa filter.")
                .example(json!("kopi")),
        )
        .param(
            ParamDef::query("sort", ParamType::String)
                .required(false)
                .description("Field urutan: \"id\" atau \"name\" (case-insensitive).")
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
}

fn create_meta() -> EndpointMeta {
    EndpointMeta::new(
        HttpMethod::Post,
        COLLECTION_PATH,
        PLUGIN_NAME,
        "Create item",
    )
    .description(
        "Buat item baru. Sukses 201 dengan header Location /api/items/{id} \
             dan data item; validasi gagal 422 envelope; field tak dikenal ditolak.",
    )
    .param(name_body_param(true))
    .param(description_body_param())
    .param(quantity_body_param())
    .param(tags_body_param())
}

fn options_collection_meta() -> EndpointMeta {
    EndpointMeta::new(
        HttpMethod::Options,
        COLLECTION_PATH,
        PLUGIN_NAME,
        "Item collection options",
    )
    .description("204 tanpa body dengan header Allow: GET, POST, OPTIONS.")
}

fn get_meta() -> EndpointMeta {
    EndpointMeta::new(HttpMethod::Get, ITEM_PATH, PLUGIN_NAME, "Get item")
        .description("Ambil satu item berdasarkan id; 404 envelope bila tidak ada.")
        .param(id_param())
}

fn replace_meta() -> EndpointMeta {
    EndpointMeta::new(HttpMethod::Put, ITEM_PATH, PLUGIN_NAME, "Replace item")
        .description(
            "Full replace item: field opsional yang hilang menjadi default/null. \
             id dan created_at dipertahankan, updated_at diperbarui. 404 bila tidak ada.",
        )
        .param(id_param())
        .param(name_body_param(true))
        .param(description_body_param())
        .param(quantity_body_param())
        .param(tags_body_param())
}

fn patch_meta() -> EndpointMeta {
    EndpointMeta::new(HttpMethod::Patch, ITEM_PATH, PLUGIN_NAME, "Update item partially")
        .description(
            "Partial update: hanya field yang dikirim yang diubah. \
             description:null menghapus deskripsi. Body tanpa field efektif -> 422; \
             404 bila item tidak ada.",
        )
        .param(id_param())
        .param(name_body_param(false))
        .param(
            ParamDef::body("description", ParamType::String)
                .required(false)
                .description("Deskripsi baru maks 500 karakter; kirim null untuk menghapus deskripsi, hilangkan field untuk tidak mengubahnya.")
                .example(json!("Deskripsi baru")),
        )
        .param(
            ParamDef::body("quantity", ParamType::Integer)
                .required(false)
                .description("Jumlah stok baru, 0..=1000000.")
                .example(json!(5)),
        )
        .param(
            ParamDef::body("tags", ParamType::Array)
                .required(false)
                .description("Daftar tag pengganti, maks 10 tag; tiap tag setelah trim tidak boleh kosong dan maks 50 karakter.")
                .example(json!(["promo"])),
        )
}

fn delete_meta() -> EndpointMeta {
    EndpointMeta::new(HttpMethod::Delete, ITEM_PATH, PLUGIN_NAME, "Delete item")
        .description(
            "Hapus item. Sukses 204 tanpa body; item tidak ada (termasuk penghapusan \
             kedua atas id yang sama) 404 envelope.",
        )
        .param(id_param())
}

fn head_meta() -> EndpointMeta {
    EndpointMeta::new(HttpMethod::Head, ITEM_PATH, PLUGIN_NAME, "Item headers")
        .description(
            "Seperti GET tapi header saja tanpa body: content-type application/json, \
             content-length sebesar body GET, dan x-item-id. 404 tanpa body bila tidak ada.",
        )
        .param(id_param())
}

fn options_item_meta() -> EndpointMeta {
    EndpointMeta::new(HttpMethod::Options, ITEM_PATH, PLUGIN_NAME, "Item options")
        .description(
            "204 tanpa body dengan header Allow: GET, PUT, PATCH, DELETE, HEAD, OPTIONS. \
             Tidak memeriksa keberadaan item.",
        )
        .param(id_param())
}

// ---------------------------------------------------------------------------
// Validasi boundary
// ---------------------------------------------------------------------------

/// Field item yang sudah lolos validasi dan siap disimpan.
struct ValidatedFields {
    name: String,
    description: Option<String>,
    quantity: u32,
    tags: Vec<String>,
}

fn validate_name(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("name must not be empty".to_string());
    }
    if name.chars().count() > MAX_NAME_LEN {
        return Err(format!("name must be at most {MAX_NAME_LEN} characters"));
    }
    if name.chars().any(char::is_control) {
        return Err("name must not contain control characters".to_string());
    }
    Ok(name.to_string())
}

fn validate_description(raw: &Option<String>) -> Result<Option<String>, String> {
    match raw {
        Some(text) if text.chars().count() > MAX_DESCRIPTION_LEN => Err(format!(
            "description must be at most {MAX_DESCRIPTION_LEN} characters"
        )),
        Some(text)
            if text
                .chars()
                .any(|c| c.is_control() && c != '\n' && c != '\t') =>
        {
            Err("description must not contain control characters".to_string())
        }
        other => Ok(other.clone()),
    }
}

fn validate_quantity(quantity: u32) -> Result<u32, String> {
    if quantity > MAX_QUANTITY {
        return Err(format!("quantity must be at most {MAX_QUANTITY}"));
    }
    Ok(quantity)
}

fn validate_tags(raw: &[String]) -> Result<Vec<String>, String> {
    if raw.len() > MAX_TAGS {
        return Err(format!("tags must contain at most {MAX_TAGS} entries"));
    }
    let mut tags = Vec::with_capacity(raw.len());
    for tag in raw {
        let tag = tag.trim();
        if tag.is_empty() {
            return Err("each tag must not be empty".to_string());
        }
        if tag.chars().count() > MAX_TAG_LEN {
            return Err(format!("each tag must be at most {MAX_TAG_LEN} characters"));
        }
        if tag.chars().any(char::is_control) {
            return Err("each tag must not contain control characters".to_string());
        }
        tags.push(tag.to_string());
    }
    Ok(tags)
}

/// Kumpulkan semua error field sekaligus jadi satu 422 envelope dengan
/// `details.errors: [{field, message}, ...]`, supaya client bisa
/// memperbaiki semuanya dalam sekali jalan.
fn validation_error(errors: Vec<(&str, String)>) -> ApiError {
    let message = format!(
        "validation failed: {}",
        errors
            .iter()
            .map(|(_, message)| message.as_str())
            .collect::<Vec<_>>()
            .join("; ")
    );
    let details = json!({
        "errors": errors
            .iter()
            .map(|(field, message)| json!({ "field": field, "message": message }))
            .collect::<Vec<Value>>(),
    });
    ApiError::validation(message).with_details(details)
}

fn validate_full_fields(
    name: &str,
    description: &Option<String>,
    quantity: u32,
    tags: &[String],
) -> ApiResult<ValidatedFields> {
    let mut errors: Vec<(&str, String)> = Vec::new();
    let name = validate_name(name).unwrap_or_else(|e| {
        errors.push(("name", e));
        String::new()
    });
    let description = validate_description(description).unwrap_or_else(|e| {
        errors.push(("description", e));
        None
    });
    let quantity = validate_quantity(quantity).unwrap_or_else(|e| {
        errors.push(("quantity", e));
        0
    });
    let tags = validate_tags(tags).unwrap_or_else(|e| {
        errors.push(("tags", e));
        Vec::new()
    });
    if errors.is_empty() {
        Ok(ValidatedFields {
            name,
            description,
            quantity,
            tags,
        })
    } else {
        Err(validation_error(errors))
    }
}

fn now_unix_secs() -> ApiResult<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .map_err(|_| ApiError::internal("system clock is before the unix epoch"))
}

/// Id dialokasikan server mulai dari 1; `id=0` tidak pernah valid dan
/// ditolak 400, sesuai metadata "integer positif".
fn validate_id(id: u64) -> ApiResult<u64> {
    if id == 0 {
        Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "INVALID_PATH",
            "id must be a positive integer",
        ))
    } else {
        Ok(id)
    }
}

fn item_not_found(id: u64) -> ApiError {
    ApiError::not_found(format!("item {id} not found")).with_details(json!({ "id": id }))
}

// ---------------------------------------------------------------------------
// Handler
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SortField {
    Id,
    Name,
}

async fn list_items(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<ListItemsQuery>,
) -> ApiResult<Json<SuccessEnvelope<Vec<Item>>>> {
    let page = query.page.unwrap_or(DEFAULT_PAGE);
    let per_page = query.per_page.unwrap_or(DEFAULT_PER_PAGE);

    let mut errors: Vec<(&str, String)> = Vec::new();
    if page == 0 {
        errors.push(("page", "page must be at least 1".to_string()));
    }
    if per_page == 0 || per_page > MAX_PER_PAGE {
        errors.push((
            "per_page",
            format!("per_page must be between 1 and {MAX_PER_PAGE}"),
        ));
    }
    let sort = match query.sort.as_deref().map(str::trim) {
        None => SortField::Id,
        Some(raw) if raw.eq_ignore_ascii_case("id") => SortField::Id,
        Some(raw) if raw.eq_ignore_ascii_case("name") => SortField::Name,
        Some(_) => {
            errors.push(("sort", "sort must be one of: id, name".to_string()));
            SortField::Id
        }
    };
    let descending = match query.order.as_deref().map(str::trim) {
        None => false,
        Some(raw) if raw.eq_ignore_ascii_case("asc") => false,
        Some(raw) if raw.eq_ignore_ascii_case("desc") => true,
        Some(_) => {
            errors.push(("order", "order must be one of: asc, desc".to_string()));
            false
        }
    };
    if query
        .search
        .as_deref()
        .is_some_and(|text| text.chars().count() > MAX_SEARCH_LEN)
    {
        errors.push((
            "search",
            format!("search must be at most {MAX_SEARCH_LEN} characters"),
        ));
    }
    if !errors.is_empty() {
        return Err(validation_error(errors));
    }

    let needle = query
        .search
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_lowercase);

    // Salin keluar di bawah read lock, lalu lepas lock sebelum
    // sort/paginate supaya penulis tidak tertahan kerja CPU ini.
    let items: Vec<Item> = {
        let store = state.items.read().await;
        store
            .values()
            .filter(|item| match &needle {
                None => true,
                Some(needle) => {
                    item.name.to_lowercase().contains(needle.as_str())
                        || item
                            .description
                            .as_deref()
                            .is_some_and(|text| text.to_lowercase().contains(needle.as_str()))
                        || item
                            .tags
                            .iter()
                            .any(|tag| tag.to_lowercase().contains(needle.as_str()))
                }
            })
            .cloned()
            .collect()
    };

    // Decorate-sort-undecorate: lowercase nama dihitung sekali per item,
    // bukan dua alokasi per perbandingan.
    let mut decorated: Vec<(String, Item)> = items
        .into_iter()
        .map(|item| {
            let key = match sort {
                SortField::Id => String::new(),
                SortField::Name => item.name.to_lowercase(),
            };
            (key, item)
        })
        .collect();
    decorated.sort_by(|(key_a, a), (key_b, b)| {
        let primary = match sort {
            SortField::Id => a.id.cmp(&b.id),
            SortField::Name => key_a.cmp(key_b).then_with(|| a.id.cmp(&b.id)),
        };
        if descending {
            primary.reverse()
        } else {
            primary
        }
    });
    let items: Vec<Item> = decorated.into_iter().map(|(_, item)| item).collect();

    let total = items.len() as u64;
    // page/per_page sudah tervalidasi >= 1; saturating/checked supaya page
    // raksasa menghasilkan halaman kosong, bukan overflow/panic.
    let start = page.saturating_sub(1).saturating_mul(per_page).min(total);
    let page_items: Vec<Item> = items
        .into_iter()
        .skip(start as usize)
        .take(per_page as usize)
        .collect();

    Ok(paginated(page_items, page, per_page, total))
}

async fn create_item(
    State(state): State<AppState>,
    ValidatedJson(payload): ValidatedJson<CreateItem>,
) -> ApiResult<(StatusCode, HeaderMap, Json<SuccessEnvelope<Item>>)> {
    let fields = validate_full_fields(
        &payload.name,
        &payload.description,
        payload.quantity,
        &payload.tags,
    )?;
    let now = now_unix_secs()?;
    let id = state.allocate_id();
    let item = Item {
        id,
        name: fields.name,
        description: fields.description,
        quantity: fields.quantity,
        tags: fields.tags,
        created_at: now,
        updated_at: now,
    };

    {
        let mut store = state.items.write().await;
        if store.len() >= MAX_ITEMS {
            return Err(ApiError::new(
                StatusCode::INSUFFICIENT_STORAGE,
                "STORE_FULL",
                format!("item store is full (max {MAX_ITEMS} items)"),
            ));
        }
        // entry(): id bentrok (invariant AtomicU64 rusak) error tanpa
        // menimpa item lama.
        match store.entry(id) {
            std::collections::btree_map::Entry::Vacant(slot) => {
                slot.insert(item.clone());
            }
            std::collections::btree_map::Entry::Occupied(_) => {
                return Err(ApiError::internal(format!(
                    "allocated item id {id} already existed"
                )));
            }
        }
    }

    Ok(created(item, format!("{COLLECTION_PATH}/{id}")))
}

async fn get_item(
    State(state): State<AppState>,
    ValidatedPath(id): ValidatedPath<u64>,
) -> ApiResult<Json<SuccessEnvelope<Item>>> {
    let id = validate_id(id)?;
    let store = state.items.read().await;
    let item = store.get(&id).cloned().ok_or_else(|| item_not_found(id))?;
    Ok(ok(item))
}

async fn replace_item(
    State(state): State<AppState>,
    ValidatedPath(id): ValidatedPath<u64>,
    ValidatedJson(payload): ValidatedJson<ReplaceItem>,
) -> ApiResult<Json<SuccessEnvelope<Item>>> {
    let id = validate_id(id)?;
    // Validasi boundary dulu, baru keberadaan: payload rusak selalu 422
    // walau id-nya juga tidak ada.
    let fields = validate_full_fields(
        &payload.name,
        &payload.description,
        payload.quantity,
        &payload.tags,
    )?;
    let now = now_unix_secs()?;

    let mut store = state.items.write().await;
    let existing = store.get_mut(&id).ok_or_else(|| item_not_found(id))?;
    existing.name = fields.name;
    existing.description = fields.description;
    existing.quantity = fields.quantity;
    existing.tags = fields.tags;
    // id + created_at dipertahankan; updated_at tidak pernah mundur.
    existing.updated_at = now.max(existing.updated_at);
    Ok(ok(existing.clone()))
}

async fn patch_item(
    State(state): State<AppState>,
    ValidatedPath(id): ValidatedPath<u64>,
    ValidatedJson(payload): ValidatedJson<PatchItem>,
) -> ApiResult<Json<SuccessEnvelope<Item>>> {
    let id = validate_id(id)?;
    if payload.name.is_none()
        && payload.description.is_none()
        && payload.quantity.is_none()
        && payload.tags.is_none()
    {
        return Err(validation_error(vec![(
            "body",
            "patch body must contain at least one field to update".to_string(),
        )]));
    }

    // Validasi semua field yang hadir sebelum menyentuh store, supaya
    // patch yang sebagian rusak tidak mengubah apa pun (atomik).
    let mut errors: Vec<(&str, String)> = Vec::new();
    let name = payload.name.as_deref().map(|raw| {
        validate_name(raw).unwrap_or_else(|e| {
            errors.push(("name", e));
            String::new()
        })
    });
    let description = payload.description.as_ref().map(|raw| {
        validate_description(raw).unwrap_or_else(|e| {
            errors.push(("description", e));
            None
        })
    });
    let quantity = payload.quantity.map(|raw| {
        validate_quantity(raw).unwrap_or_else(|e| {
            errors.push(("quantity", e));
            0
        })
    });
    let tags = payload.tags.as_deref().map(|raw| {
        validate_tags(raw).unwrap_or_else(|e| {
            errors.push(("tags", e));
            Vec::new()
        })
    });
    if !errors.is_empty() {
        return Err(validation_error(errors));
    }
    let now = now_unix_secs()?;

    let mut store = state.items.write().await;
    let existing = store.get_mut(&id).ok_or_else(|| item_not_found(id))?;
    if let Some(name) = name {
        existing.name = name;
    }
    if let Some(description) = description {
        // Some(None) di sini = client mengirim null = clear deskripsi.
        existing.description = description;
    }
    if let Some(quantity) = quantity {
        existing.quantity = quantity;
    }
    if let Some(tags) = tags {
        existing.tags = tags;
    }
    existing.updated_at = now.max(existing.updated_at);
    Ok(ok(existing.clone()))
}

async fn delete_item(
    State(state): State<AppState>,
    ValidatedPath(id): ValidatedPath<u64>,
) -> ApiResult<StatusCode> {
    let id = validate_id(id)?;
    let mut store = state.items.write().await;
    match store.remove(&id) {
        Some(_) => Ok(no_content()),
        None => Err(item_not_found(id)),
    }
}

/// HEAD: header saja, tanpa body — termasuk untuk 404 (bukan envelope,
/// karena HEAD memang tidak boleh membawa body).
async fn head_item(
    State(state): State<AppState>,
    ValidatedPath(id): ValidatedPath<u64>,
) -> Response {
    if id == 0 {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let item = {
        let store = state.items.read().await;
        store.get(&id).cloned()
    };

    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    if let Ok(value) = HeaderValue::from_str(&id.to_string()) {
        headers.insert("x-item-id", value);
    }

    match item {
        Some(item) => {
            // content-length sebesar body yang akan dikirim GET, sesuai
            // semantik HEAD; body-nya sendiri tidak dikirim.
            let body_len = serde_json::to_vec(&SuccessEnvelope::new(&item))
                .map(|bytes| bytes.len())
                .unwrap_or(0);
            if let Ok(value) = HeaderValue::from_str(&body_len.to_string()) {
                headers.insert(header::CONTENT_LENGTH, value);
            }
            (StatusCode::OK, headers).into_response()
        }
        None => (StatusCode::NOT_FOUND, headers).into_response(),
    }
}

async fn options_collection(State(state): State<AppState>) -> Response {
    // Allow diturunkan dari registry, bukan konstanta manual, supaya
    // tidak bisa drift dari method yang benar-benar terdaftar.
    options_response(&state.registry.methods_for_path(COLLECTION_PATH))
}

async fn options_item(
    State(state): State<AppState>,
    ValidatedPath(id): ValidatedPath<u64>,
) -> ApiResult<Response> {
    validate_id(id)?;
    // Sengaja tanpa cek keberadaan item: OPTIONS mendeskripsikan method
    // pada template path, bukan state resource saat ini.
    let mut response = options_response(&state.registry.methods_for_path(ITEM_PATH));
    // PATCH di sini menerima application/json sebagai patch parsial.
    response
        .headers_mut()
        .insert("accept-patch", HeaderValue::from_static("application/json"));
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Arc;

    use axum::body::Body;
    use axum::http::Request;
    use axum::Router;
    use tower::ServiceExt;

    fn app() -> Router {
        let mut builder = PluginBuilder::new();
        ItemsPlugin.register(&mut builder);
        let (router, registry) = builder.build().expect("items plugin must register");
        router.with_state(AppState::new(Arc::new(registry)))
    }

    struct TestResponse {
        status: StatusCode,
        headers: HeaderMap,
        body: Vec<u8>,
    }

    impl TestResponse {
        fn json(&self) -> Value {
            serde_json::from_slice(&self.body).expect("response body must be JSON")
        }
        fn header(&self, name: &str) -> Option<String> {
            self.headers
                .get(name)
                .map(|value| value.to_str().unwrap().to_string())
        }
    }

    async fn request(
        app: &Router,
        method: &str,
        uri: &str,
        json_body: Option<&str>,
    ) -> TestResponse {
        let mut builder = Request::builder().method(method).uri(uri);
        let body = match json_body {
            Some(text) => {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
                Body::from(text.to_string())
            }
            None => Body::empty(),
        };
        let response = app
            .clone()
            .oneshot(builder.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec();
        TestResponse {
            status,
            headers,
            body,
        }
    }

    async fn create(app: &Router, body: &str) -> TestResponse {
        request(app, "POST", "/api/items", Some(body)).await
    }

    #[test]
    fn plugin_name_is_items_and_metadata_is_complete() {
        assert_eq!(ItemsPlugin.name(), "items");
        let mut builder = PluginBuilder::new();
        ItemsPlugin.register(&mut builder);
        let (_router, registry) = builder.build().expect("items plugin must register");
        assert_eq!(registry.len(), 9);
        assert_eq!(
            registry.methods_for_path("/api/items"),
            vec![HttpMethod::Get, HttpMethod::Post, HttpMethod::Options]
        );
        assert_eq!(
            registry.methods_for_path("/api/items/42"),
            vec![
                HttpMethod::Get,
                HttpMethod::Put,
                HttpMethod::Patch,
                HttpMethod::Delete,
                HttpMethod::Head,
                HttpMethod::Options,
            ]
        );
    }

    #[tokio::test]
    async fn create_get_and_location_header() {
        let app = app();
        let created = create(
            &app,
            r#"{"name":"  Kopi  ","description":"tubruk","quantity":3,"tags":[" minuman "]}"#,
        )
        .await;
        assert_eq!(created.status, StatusCode::CREATED);
        assert_eq!(created.header("location").as_deref(), Some("/api/items/1"));
        let body = created.json();
        assert_eq!(body["success"], json!(true));
        assert_eq!(body["data"]["id"], json!(1));
        assert_eq!(body["data"]["name"], json!("Kopi"));
        assert_eq!(body["data"]["tags"], json!(["minuman"]));
        assert!(body["data"]["created_at"].as_u64().unwrap() > 0);
        assert_eq!(body["data"]["created_at"], body["data"]["updated_at"]);

        let fetched = request(&app, "GET", "/api/items/1", None).await;
        assert_eq!(fetched.status, StatusCode::OK);
        assert_eq!(fetched.json()["data"], body["data"]);

        // Default quantity/tags/description.
        let minimal = create(&app, r#"{"name":"Teh"}"#).await;
        assert_eq!(minimal.status, StatusCode::CREATED);
        let data = &minimal.json()["data"];
        assert_eq!(data["description"], Value::Null);
        assert_eq!(data["quantity"], json!(0));
        assert_eq!(data["tags"], json!([]));
    }

    #[tokio::test]
    async fn validation_rejects_bad_payloads_with_422_envelope() {
        let app = app();
        for body in [
            r#"{"name":"   "}"#,
            r#"{"name":"x","quantity":1000001}"#,
            r#"{"name":"x","tags":["a","b","c","d","e","f","g","h","i","j","k"]}"#,
            r#"{"name":"x","tags":["  "]}"#,
            r#"{"name":"x","unknown_field":1}"#,
            r#"{"quantity":1}"#,
        ] {
            let response = create(&app, body).await;
            assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
            let json = response.json();
            assert_eq!(json["success"], json!(false), "{body}");
            assert_eq!(json["error"]["code"], json!("VALIDATION_ERROR"), "{body}");
        }
        let long_name = format!(r#"{{"name":"{}"}}"#, "a".repeat(101));
        assert_eq!(
            create(&app, &long_name).await.status,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        // Tidak ada yang tersimpan dari payload rusak di atas.
        let list = request(&app, "GET", "/api/items", None).await;
        assert_eq!(list.json()["meta"]["pagination"]["total"], json!(0));
    }

    #[tokio::test]
    async fn list_search_sort_and_pagination() {
        let app = app();
        create(&app, r#"{"name":"banana","tags":["buah"]}"#).await;
        create(&app, r#"{"name":"Apple","description":"buah segar"}"#).await;
        create(&app, r#"{"name":"cherry"}"#).await;

        let page = request(
            &app,
            "GET",
            "/api/items?sort=name&order=asc&per_page=2&page=1",
            None,
        )
        .await;
        assert_eq!(page.status, StatusCode::OK);
        let json = page.json();
        assert_eq!(json["meta"]["pagination"]["total"], json!(3));
        assert_eq!(json["meta"]["pagination"]["total_pages"], json!(2));
        assert_eq!(json["data"][0]["name"], json!("Apple"));
        assert_eq!(json["data"][1]["name"], json!("banana"));

        let desc = request(&app, "GET", "/api/items?sort=id&order=DESC", None).await;
        assert_eq!(desc.json()["data"][0]["id"], json!(3));

        let search = request(&app, "GET", "/api/items?search=BUAH", None).await;
        assert_eq!(search.json()["meta"]["pagination"]["total"], json!(2));

        let beyond = request(&app, "GET", "/api/items?page=99", None).await;
        assert_eq!(beyond.status, StatusCode::OK);
        assert_eq!(beyond.json()["data"], json!([]));

        for uri in [
            "/api/items?page=0",
            "/api/items?per_page=0",
            "/api/items?per_page=101",
            "/api/items?sort=quantity",
            "/api/items?order=sideways",
        ] {
            let response = request(&app, "GET", uri, None).await;
            assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY, "{uri}");
            assert_eq!(response.json()["success"], json!(false), "{uri}");
        }
        // Nilai yang tidak bisa diparsing sama sekali -> 400 dari extractor.
        let unparsable = request(&app, "GET", "/api/items?page=abc", None).await;
        assert_eq!(unparsable.status, StatusCode::BAD_REQUEST);
        assert_eq!(unparsable.json()["success"], json!(false));
    }

    #[tokio::test]
    async fn put_replaces_patch_updates_and_clears_description() {
        let app = app();
        create(
            &app,
            r#"{"name":"A","description":"lama","quantity":9,"tags":["x"]}"#,
        )
        .await;

        let replaced = request(&app, "PUT", "/api/items/1", Some(r#"{"name":"B"}"#)).await;
        assert_eq!(replaced.status, StatusCode::OK);
        let data = &replaced.json()["data"];
        assert_eq!(data["name"], json!("B"));
        assert_eq!(data["description"], Value::Null);
        assert_eq!(data["quantity"], json!(0));
        assert_eq!(data["tags"], json!([]));

        let patched = request(
            &app,
            "PATCH",
            "/api/items/1",
            Some(r#"{"description":"baru","quantity":2}"#),
        )
        .await;
        assert_eq!(patched.json()["data"]["description"], json!("baru"));
        assert_eq!(patched.json()["data"]["name"], json!("B"));

        // null membersihkan deskripsi, field lain tidak berubah.
        let cleared = request(
            &app,
            "PATCH",
            "/api/items/1",
            Some(r#"{"description":null}"#),
        )
        .await;
        assert_eq!(cleared.status, StatusCode::OK);
        assert_eq!(cleared.json()["data"]["description"], Value::Null);
        assert_eq!(cleared.json()["data"]["quantity"], json!(2));

        for body in [r#"{}"#, r#"{"name":null}"#] {
            let empty = request(&app, "PATCH", "/api/items/1", Some(body)).await;
            assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        }

        for (method, body) in [("PUT", r#"{"name":"X"}"#), ("PATCH", r#"{"name":"X"}"#)] {
            let missing = request(&app, method, "/api/items/999", Some(body)).await;
            assert_eq!(missing.status, StatusCode::NOT_FOUND, "{method}");
            assert_eq!(missing.json()["error"]["code"], json!("NOT_FOUND"));
        }
    }

    #[tokio::test]
    async fn delete_head_options_and_not_found() {
        let app = app();
        create(&app, r#"{"name":"A"}"#).await;

        let head = request(&app, "HEAD", "/api/items/1", None).await;
        assert_eq!(head.status, StatusCode::OK);
        assert!(head.body.is_empty());
        assert_eq!(head.header("x-item-id").as_deref(), Some("1"));
        assert_eq!(
            head.header("content-type").as_deref(),
            Some("application/json")
        );
        assert!(
            head.header("content-length")
                .unwrap()
                .parse::<usize>()
                .unwrap()
                > 0
        );

        let head_missing = request(&app, "HEAD", "/api/items/999", None).await;
        assert_eq!(head_missing.status, StatusCode::NOT_FOUND);
        assert!(head_missing.body.is_empty());

        let options_collection = request(&app, "OPTIONS", "/api/items", None).await;
        assert_eq!(options_collection.status, StatusCode::NO_CONTENT);
        assert!(options_collection.body.is_empty());
        assert_eq!(
            options_collection.header("allow").as_deref(),
            Some("GET, POST, OPTIONS")
        );

        let options_item = request(&app, "OPTIONS", "/api/items/999", None).await;
        assert_eq!(options_item.status, StatusCode::NO_CONTENT);
        assert_eq!(
            options_item.header("allow").as_deref(),
            Some("GET, PUT, PATCH, DELETE, HEAD, OPTIONS")
        );

        let deleted = request(&app, "DELETE", "/api/items/1", None).await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT);
        assert!(deleted.body.is_empty());

        // DELETE kedua = 404 envelope (keputusan yang didokumentasikan).
        let deleted_again = request(&app, "DELETE", "/api/items/1", None).await;
        assert_eq!(deleted_again.status, StatusCode::NOT_FOUND);
        assert_eq!(deleted_again.json()["success"], json!(false));

        let missing = request(&app, "GET", "/api/items/1", None).await;
        assert_eq!(missing.status, StatusCode::NOT_FOUND);
        assert_eq!(missing.json()["error"]["code"], json!("NOT_FOUND"));

        // Id non-integer ditolak extractor path -> 400 envelope.
        let bad_id = request(&app, "GET", "/api/items/abc", None).await;
        assert_eq!(bad_id.status, StatusCode::BAD_REQUEST);
        assert_eq!(bad_id.json()["success"], json!(false));
    }
}
