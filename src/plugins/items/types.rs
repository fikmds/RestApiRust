//! Tipe item + payload input plugin `items`, beserta parsing manual
//! agregasi lewat trait validasi core ([`ValidateBody`] / [`ValidateQuery`]).
//!
//! Parsing sengaja manual dari [`Value`] / pasangan query, bukan derive
//! serde: semua masalah field (field tak dikenal, field wajib hilang,
//! tipe salah termasuk `null` pada field non-nullable, dan pelanggaran
//! semantik) dikumpulkan sekaligus ke [`ValidationErrors`], bukan berhenti
//! di error pertama. Extractor core mengubah kumpulan itu jadi satu
//! respons error envelope dengan `details.errors: [{field, code, message}]`
//! (400 untuk query, 422 untuk body). Nilai yang dikembalikan saat ada
//! error hanyalah placeholder aman; extractor membuangnya.
//!
//! Aturan `null`:
//! - `name`/`quantity`/`tags` bernilai `null` = `INVALID_TYPE` pada field
//!   tersebut (di POST, PUT, maupun PATCH).
//! - `description: null` di POST/PUT = tidak ada deskripsi (`None`).
//! - `description: null` di PATCH = hapus deskripsi (`Some(None)`),
//!   dibedakan dari field hilang (`None` = jangan ubah).
//! - Body PATCH tanpa satu pun field yang dikenal (termasuk `{}`) =
//!   `NO_FIELDS` pada field `body`. Field dikenal yang nilainya rusak
//!   hanya menghasilkan error field itu sendiri, tanpa `NO_FIELDS`
//!   tambahan.
//!
//! Normalisasi: `name` dan tiap tag disimpan setelah di-trim;
//! `description` disimpan apa adanya. Tag duplikat dipertahankan.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::modules::validation::{ValidateBody, ValidateQuery, ValidationErrors};

pub(crate) const MAX_NAME_LEN: usize = 100;
pub(crate) const MAX_DESCRIPTION_LEN: usize = 500;
pub(crate) const MAX_QUANTITY: u32 = 1_000_000;
pub(crate) const MAX_TAGS: usize = 10;
pub(crate) const MAX_TAG_LEN: usize = 50;
pub(crate) const MAX_SEARCH_LEN: usize = 100;
pub(crate) const DEFAULT_PAGE: u64 = 1;
pub(crate) const DEFAULT_PER_PAGE: u64 = 20;

/// Satu item. `created_at`/`updated_at` = unix seconds.
/// Bentuk serialisasi tidak berubah dari versi sebelumnya.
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

/// Payload POST yang sudah tervalidasi + ternormalisasi.
/// `name` wajib; sisanya opsional dengan default
/// (`description: None`, `quantity: 0`, `tags: []`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateItem {
    pub name: String,
    pub description: Option<String>,
    pub quantity: u32,
    pub tags: Vec<String>,
}

/// Payload PUT: bentuknya sama dengan POST, tapi semantiknya full
/// replace — field opsional yang hilang menjadi default/null, bukan
/// mempertahankan nilai lama.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplaceItem {
    pub name: String,
    pub description: Option<String>,
    pub quantity: u32,
    pub tags: Vec<String>,
}

/// Payload PATCH yang sudah tervalidasi: semua field opsional.
///
/// `description` memakai double-option supaya tiga keadaan bisa
/// dibedakan: field hilang (`None`) = jangan ubah, `null`
/// (`Some(None)`) = hapus deskripsi, string (`Some(Some(s))`) = set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PatchItem {
    pub name: Option<String>,
    pub description: Option<Option<String>>,
    pub quantity: Option<u32>,
    pub tags: Option<Vec<String>>,
}

/// Field urutan list item.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SortField {
    #[default]
    Id,
    Name,
    Quantity,
    CreatedAt,
}

/// Arah urutan list item.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SortOrder {
    #[default]
    Asc,
    Desc,
}

/// Query `GET /api/items` yang sudah tervalidasi, dengan default terisi
/// (`page: 1`, `per_page: 20`, `sort: id`, `order: asc`).
///
/// Batas atas `per_page` berasal dari konfigurasi server
/// (`state.limits.max_per_page`) dan dicek lewat
/// [`ValidateQuery::check_limits`] supaya teragregasi dengan error
/// field lain; service tetap memeriksanya ulang sebagai guard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListItemsQuery {
    pub page: u64,
    pub per_page: u64,
    /// Kata kunci substring case-insensitive (sudah di-trim);
    /// `None` = tanpa filter search.
    pub search: Option<String>,
    pub sort: SortField,
    pub order: SortOrder,
    /// Filter tag eksak case-insensitive (sudah di-trim).
    pub tag: Option<String>,
    /// `Some(true)` hanya item berdeskripsi, `Some(false)` hanya yang
    /// tanpa deskripsi, `None` tanpa filter.
    pub has_description: Option<bool>,
}

impl Default for ListItemsQuery {
    fn default() -> Self {
        Self {
            page: DEFAULT_PAGE,
            per_page: DEFAULT_PER_PAGE,
            search: None,
            sort: SortField::Id,
            order: SortOrder::Asc,
            tag: None,
            has_description: None,
        }
    }
}

// ---------------------------------------------------------------------------
// Validasi semantik per field (dipakai bersama POST/PUT/PATCH)
// ---------------------------------------------------------------------------

/// Karakter format tak terlihat (kategori Unicode Cf dan kawan-kawannya:
/// zero-width, bidi control, BOM, soft hyphen, tag chars, dst.) yang
/// tidak boleh ada di `name`/tag karena bisa menyamarkan teks.
/// Ditulis sebagai rentang eksplisit karena tidak ada crate Unicode
/// category di dependensi.
fn is_invisible_format(c: char) -> bool {
    matches!(
        c,
        '\u{00ad}'
            | '\u{061c}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206f}'
            | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{110bd}'
            | '\u{110cd}'
            | '\u{13430}'..='\u{13438}'
            | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0001}'
            | '\u{e0020}'..='\u{e007f}'
    )
}

fn has_forbidden_name_chars(text: &str) -> bool {
    text.chars()
        .any(|c| c.is_control() || is_invisible_format(c))
}

/// Validasi `name`: setelah trim 1..=100 karakter, tanpa karakter
/// kontrol/format tak terlihat. Mengembalikan nama ter-trim bila sah.
fn validate_name(raw: &str, errors: &mut ValidationErrors) -> Option<String> {
    let name = raw.trim();
    if name.is_empty() {
        errors.push("name", "EMPTY", "name must not be empty");
        return None;
    }
    let mut valid = true;
    if name.chars().count() > MAX_NAME_LEN {
        errors.push(
            "name",
            "TOO_LONG",
            format!("name must be at most {MAX_NAME_LEN} characters"),
        );
        valid = false;
    }
    if has_forbidden_name_chars(name) {
        errors.push(
            "name",
            "INVALID_CHARACTERS",
            "name must not contain control or invisible format characters",
        );
        valid = false;
    }
    valid.then(|| name.to_string())
}

/// Validasi isi `description`: maks 500 karakter, tanpa karakter kontrol
/// selain `\n` dan `\t`. Disimpan apa adanya (tidak di-trim).
fn validate_description(raw: &str, errors: &mut ValidationErrors) -> Option<String> {
    let mut valid = true;
    if raw.chars().count() > MAX_DESCRIPTION_LEN {
        errors.push(
            "description",
            "TOO_LONG",
            format!("description must be at most {MAX_DESCRIPTION_LEN} characters"),
        );
        valid = false;
    }
    if raw
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        errors.push(
            "description",
            "INVALID_CHARACTERS",
            "description must not contain control characters other than newline and tab",
        );
        valid = false;
    }
    valid.then(|| raw.to_string())
}

/// Validasi nilai JSON `quantity` (sudah dipastikan berupa number oleh
/// pemanggil): integer 0..=1_000_000. Pecahan (termasuk `2.0`) adalah
/// `INVALID_TYPE`; integer di luar rentang adalah `OUT_OF_RANGE`.
fn validate_quantity(value: &Value, errors: &mut ValidationErrors) -> Option<u32> {
    if let Some(n) = value.as_u64() {
        if n > u64::from(MAX_QUANTITY) {
            errors.push(
                "quantity",
                "OUT_OF_RANGE",
                format!("quantity must be between 0 and {MAX_QUANTITY}"),
            );
            None
        } else {
            Some(n as u32)
        }
    } else if value.as_i64().is_some() {
        // Integer negatif (yang positif selalu tertangkap as_u64 di atas).
        errors.push(
            "quantity",
            "OUT_OF_RANGE",
            format!("quantity must be between 0 and {MAX_QUANTITY}"),
        );
        None
    } else {
        errors.push("quantity", "INVALID_TYPE", "quantity must be an integer");
        None
    }
}

/// Validasi array `tags`: maks 10 entri, tiap entri string yang setelah
/// trim 1..=50 karakter tanpa karakter kontrol/format tak terlihat.
/// Error per entri memakai field `tags[i]` supaya client tahu persis
/// entri mana yang rusak; semua entri tetap diperiksa walau jumlahnya
/// sudah melebihi batas (agregasi).
fn validate_tags(items: &[Value], errors: &mut ValidationErrors) -> Vec<String> {
    if items.len() > MAX_TAGS {
        errors.push(
            "tags",
            "TOO_MANY_ITEMS",
            format!("tags must contain at most {MAX_TAGS} entries"),
        );
    }
    let mut tags = Vec::with_capacity(items.len().min(MAX_TAGS));
    for (index, entry) in items.iter().enumerate() {
        let field = format!("tags[{index}]");
        let Some(raw) = entry.as_str() else {
            errors.push(
                field,
                "INVALID_TYPE",
                format!("tags[{index}] must be a string"),
            );
            continue;
        };
        let tag = raw.trim();
        if tag.is_empty() {
            errors.push(field, "EMPTY", format!("tags[{index}] must not be empty"));
            continue;
        }
        let mut valid = true;
        if tag.chars().count() > MAX_TAG_LEN {
            errors.push(
                field.clone(),
                "TOO_LONG",
                format!("tags[{index}] must be at most {MAX_TAG_LEN} characters"),
            );
            valid = false;
        }
        if has_forbidden_name_chars(tag) {
            errors.push(
                field,
                "INVALID_CHARACTERS",
                format!("tags[{index}] must not contain control or invisible format characters"),
            );
            valid = false;
        }
        if valid {
            tags.push(tag.to_string());
        }
    }
    tags
}

const BODY_FIELDS: [&str; 4] = ["name", "description", "quantity", "tags"];

fn reject_unknown_body_fields(map: &serde_json::Map<String, Value>, errors: &mut ValidationErrors) {
    for key in map.keys() {
        if !BODY_FIELDS.contains(&key.as_str()) {
            errors.push(
                key.clone(),
                "UNKNOWN_FIELD",
                format!("unknown field {key:?}: expected one of name, description, quantity, tags"),
            );
        }
    }
}

fn invalid_type(errors: &mut ValidationErrors, field: &str, expected: &str) {
    errors.push(field, "INVALID_TYPE", format!("{field} must be {expected}"));
}

/// Parsing bersama POST/PUT. Placeholder aman dikembalikan untuk field
/// yang rusak; extractor membuang seluruh payload bila ada error.
fn parse_full_body(
    value: Value,
    errors: &mut ValidationErrors,
) -> (String, Option<String>, u32, Vec<String>) {
    let Value::Object(map) = value else {
        errors.push("body", "INVALID_TYPE", "body must be a JSON object");
        return (String::new(), None, 0, Vec::new());
    };

    let name = match map.get("name") {
        None => {
            errors.push("name", "REQUIRED", "name is required");
            String::new()
        }
        Some(Value::String(raw)) => validate_name(raw, errors).unwrap_or_default(),
        Some(_) => {
            invalid_type(errors, "name", "a string");
            String::new()
        }
    };

    let description = match map.get("description") {
        // Hilang atau null di POST/PUT sama-sama berarti tanpa deskripsi.
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => validate_description(raw, errors),
        Some(_) => {
            invalid_type(errors, "description", "a string or null");
            None
        }
    };

    let quantity = match map.get("quantity") {
        None => 0,
        Some(value @ Value::Number(_)) => validate_quantity(value, errors).unwrap_or(0),
        Some(_) => {
            invalid_type(errors, "quantity", "an integer");
            0
        }
    };

    let tags = match map.get("tags") {
        None => Vec::new(),
        Some(Value::Array(items)) => validate_tags(items, errors),
        Some(_) => {
            invalid_type(errors, "tags", "an array of strings");
            Vec::new()
        }
    };

    reject_unknown_body_fields(&map, errors);
    (name, description, quantity, tags)
}

impl ValidateBody for CreateItem {
    fn from_value(value: Value, errors: &mut ValidationErrors) -> Self {
        let (name, description, quantity, tags) = parse_full_body(value, errors);
        Self {
            name,
            description,
            quantity,
            tags,
        }
    }
}

impl ValidateBody for ReplaceItem {
    fn from_value(value: Value, errors: &mut ValidationErrors) -> Self {
        let (name, description, quantity, tags) = parse_full_body(value, errors);
        Self {
            name,
            description,
            quantity,
            tags,
        }
    }
}

impl ValidateBody for PatchItem {
    fn from_value(value: Value, errors: &mut ValidationErrors) -> Self {
        let Value::Object(map) = value else {
            errors.push("body", "INVALID_TYPE", "body must be a JSON object");
            return Self::default();
        };

        let mut patch = Self::default();
        // NO_FIELDS hanya bila tidak ada satu pun field dikenal yang
        // dikirim; field dikenal bernilai rusak cukup error field-nya.
        let mut any_known_field = false;

        if let Some(value) = map.get("name") {
            any_known_field = true;
            match value {
                Value::String(raw) => patch.name = validate_name(raw, errors),
                _ => invalid_type(errors, "name", "a string"),
            }
        }
        if let Some(value) = map.get("description") {
            any_known_field = true;
            match value {
                // null di PATCH = hapus deskripsi.
                Value::Null => patch.description = Some(None),
                Value::String(raw) => {
                    patch.description = validate_description(raw, errors).map(Some);
                }
                _ => invalid_type(errors, "description", "a string or null"),
            }
        }
        if let Some(value) = map.get("quantity") {
            any_known_field = true;
            match value {
                Value::Number(_) => patch.quantity = validate_quantity(value, errors),
                _ => invalid_type(errors, "quantity", "an integer"),
            }
        }
        if let Some(value) = map.get("tags") {
            any_known_field = true;
            match value {
                Value::Array(items) => patch.tags = Some(validate_tags(items, errors)),
                _ => invalid_type(errors, "tags", "an array of strings"),
            }
        }

        reject_unknown_body_fields(&map, errors);
        if !any_known_field {
            errors.push(
                "body",
                "NO_FIELDS",
                "patch body must contain at least one field to update",
            );
        }
        patch
    }
}

// ---------------------------------------------------------------------------
// Query list
// ---------------------------------------------------------------------------

const QUERY_FIELDS: [&str; 7] = [
    "page",
    "per_page",
    "search",
    "sort",
    "order",
    "tag",
    "has_description",
];

/// Parse integer query positif (`page`/`per_page`). Nilai query selalu
/// string, jadi kegagalan parse maupun nilai 0 sama-sama
/// `INVALID_VALUE` pada field tersebut.
fn parse_positive_query_int(field: &str, raw: &str, errors: &mut ValidationErrors) -> Option<u64> {
    match raw.trim().parse::<u64>() {
        Ok(0) | Err(_) => {
            errors.push(
                field,
                "INVALID_VALUE",
                format!("{field} must be a positive integer"),
            );
            None
        }
        Ok(value) => Some(value),
    }
}

impl ValidateQuery for ListItemsQuery {
    fn from_pairs(pairs: &[(String, String)], errors: &mut ValidationErrors) -> Self {
        let mut query = Self::default();
        let mut seen: Vec<&str> = Vec::new();

        for (key, raw) in pairs {
            let field = key.as_str();
            if !QUERY_FIELDS.contains(&field) {
                errors.push(
                    field,
                    "UNKNOWN_FIELD",
                    format!(
                        "unknown query parameter {field:?}: expected one of \
                         page, per_page, search, sort, order, tag, has_description"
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

            // Nilai kosong: search/tag kosong = tanpa filter (perilaku
            // lama), parameter lain kosong adalah nilai tidak valid.
            let value = raw.trim();
            match field {
                "page" => {
                    if let Some(page) = parse_positive_query_int(field, value, errors) {
                        query.page = page;
                    }
                }
                "per_page" => {
                    // Batas atas dari konfigurasi dicek service.
                    if let Some(per_page) = parse_positive_query_int(field, value, errors) {
                        query.per_page = per_page;
                    }
                }
                "search" => {
                    if value.is_empty() {
                        query.search = None;
                    } else if value.chars().count() > MAX_SEARCH_LEN {
                        errors.push(
                            "search",
                            "TOO_LONG",
                            format!("search must be at most {MAX_SEARCH_LEN} characters"),
                        );
                    } else {
                        query.search = Some(value.to_string());
                    }
                }
                "sort" => match value.to_ascii_lowercase().as_str() {
                    "id" => query.sort = SortField::Id,
                    "name" => query.sort = SortField::Name,
                    "quantity" => query.sort = SortField::Quantity,
                    "created_at" => query.sort = SortField::CreatedAt,
                    _ => errors.push(
                        "sort",
                        "INVALID_VALUE",
                        "sort must be one of: id, name, quantity, created_at",
                    ),
                },
                "order" => match value.to_ascii_lowercase().as_str() {
                    "asc" => query.order = SortOrder::Asc,
                    "desc" => query.order = SortOrder::Desc,
                    _ => errors.push("order", "INVALID_VALUE", "order must be one of: asc, desc"),
                },
                "tag" => {
                    // Tag tersimpan maks MAX_TAG_LEN; filter lebih panjang
                    // tidak mungkin cocok dan ditolak seperti search.
                    if value.is_empty() {
                        query.tag = None;
                    } else if value.chars().count() > MAX_TAG_LEN {
                        errors.push(
                            "tag",
                            "TOO_LONG",
                            format!("tag must be at most {MAX_TAG_LEN} characters"),
                        );
                    } else {
                        query.tag = Some(value.to_string());
                    }
                }
                "has_description" => match value.to_ascii_lowercase().as_str() {
                    "true" => query.has_description = Some(true),
                    "false" => query.has_description = Some(false),
                    _ => errors.push(
                        "has_description",
                        "INVALID_VALUE",
                        "has_description must be true or false",
                    ),
                },
                _ => unreachable!("field already checked against the known set"),
            }
        }

        query
    }

    fn check_limits(&self, max_per_page: usize, errors: &mut ValidationErrors) {
        // per_page=0 sudah dilaporkan from_pairs; di sini hanya batas
        // atas konfigurasi supaya tidak dobel.
        if self.per_page > max_per_page as u64 {
            errors.push(
                "per_page",
                "INVALID_VALUE",
                format!("per_page must be between 1 and {max_per_page}"),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn field_codes(errors: &ValidationErrors) -> Vec<(&str, &str)> {
        errors
            .errors()
            .iter()
            .map(|error| (error.field.as_str(), error.code.as_str()))
            .collect()
    }

    #[test]
    fn create_aggregates_all_field_errors_at_once() {
        let mut errors = ValidationErrors::default();
        let _ = CreateItem::from_value(
            json!({
                "name": null,
                "description": 42,
                "quantity": -1,
                "tags": ["ok", "  ", 7],
                "bogus": true,
            }),
            &mut errors,
        );
        let codes = field_codes(&errors);
        assert!(codes.contains(&("name", "INVALID_TYPE")), "{codes:?}");
        assert!(
            codes.contains(&("description", "INVALID_TYPE")),
            "{codes:?}"
        );
        assert!(codes.contains(&("quantity", "OUT_OF_RANGE")), "{codes:?}");
        assert!(codes.contains(&("tags[1]", "EMPTY")), "{codes:?}");
        assert!(codes.contains(&("tags[2]", "INVALID_TYPE")), "{codes:?}");
        assert!(codes.contains(&("bogus", "UNKNOWN_FIELD")), "{codes:?}");
        assert_eq!(codes.len(), 6, "{codes:?}");
    }

    #[test]
    fn create_missing_name_and_semantic_errors_aggregate() {
        let mut errors = ValidationErrors::default();
        let _ = CreateItem::from_value(
            json!({ "quantity": 1_000_001, "tags": ["a".repeat(51)] }),
            &mut errors,
        );
        let codes = field_codes(&errors);
        assert!(codes.contains(&("name", "REQUIRED")), "{codes:?}");
        assert!(codes.contains(&("quantity", "OUT_OF_RANGE")), "{codes:?}");
        assert!(codes.contains(&("tags[0]", "TOO_LONG")), "{codes:?}");
    }

    #[test]
    fn create_normalizes_and_description_null_means_none() {
        let mut errors = ValidationErrors::default();
        let item = CreateItem::from_value(
            json!({
                "name": "  Kopi  ",
                "description": null,
                "quantity": 3,
                "tags": [" minuman ", "kopi"],
            }),
            &mut errors,
        );
        assert!(errors.is_empty(), "{:?}", field_codes(&errors));
        assert_eq!(item.name, "Kopi");
        assert_eq!(item.description, None);
        assert_eq!(item.quantity, 3);
        assert_eq!(item.tags, vec!["minuman", "kopi"]);

        // Default field opsional yang hilang.
        let mut errors = ValidationErrors::default();
        let minimal = CreateItem::from_value(json!({ "name": "Teh" }), &mut errors);
        assert!(errors.is_empty());
        assert_eq!(minimal.description, None);
        assert_eq!(minimal.quantity, 0);
        assert!(minimal.tags.is_empty());
    }

    #[test]
    fn name_rejects_control_and_invisible_format_chars() {
        for bad in ["a\u{0007}b", "a\u{200b}b", "a\u{202e}b", "a\u{feff}b"] {
            let mut errors = ValidationErrors::default();
            let _ = CreateItem::from_value(json!({ "name": bad }), &mut errors);
            assert_eq!(
                field_codes(&errors),
                vec![("name", "INVALID_CHARACTERS")],
                "{bad:?}"
            );
        }
        // Description boleh \n dan \t, tapi tidak karakter kontrol lain.
        let mut errors = ValidationErrors::default();
        let ok = CreateItem::from_value(
            json!({ "name": "x", "description": "baris\nsatu\tdua" }),
            &mut errors,
        );
        assert!(errors.is_empty(), "{:?}", field_codes(&errors));
        assert_eq!(ok.description.as_deref(), Some("baris\nsatu\tdua"));

        let mut errors = ValidationErrors::default();
        let _ = CreateItem::from_value(
            json!({ "name": "x", "description": "a\u{0007}b" }),
            &mut errors,
        );
        assert_eq!(
            field_codes(&errors),
            vec![("description", "INVALID_CHARACTERS")]
        );
    }

    #[test]
    fn tags_over_limit_still_reports_each_bad_entry() {
        let mut errors = ValidationErrors::default();
        let tags: Vec<Value> = (0..11)
            .map(|i| {
                if i == 10 {
                    json!("")
                } else {
                    json!(format!("t{i}"))
                }
            })
            .collect();
        let _ = CreateItem::from_value(json!({ "name": "x", "tags": tags }), &mut errors);
        let codes = field_codes(&errors);
        assert!(codes.contains(&("tags", "TOO_MANY_ITEMS")), "{codes:?}");
        assert!(codes.contains(&("tags[10]", "EMPTY")), "{codes:?}");
    }

    #[test]
    fn non_object_body_is_single_invalid_type() {
        for body in [json!([1, 2]), json!("x"), json!(null), json!(3)] {
            let mut errors = ValidationErrors::default();
            let _ = CreateItem::from_value(body.clone(), &mut errors);
            assert_eq!(
                field_codes(&errors),
                vec![("body", "INVALID_TYPE")],
                "{body}"
            );
            let mut errors = ValidationErrors::default();
            let _ = PatchItem::from_value(body.clone(), &mut errors);
            assert_eq!(
                field_codes(&errors),
                vec![("body", "INVALID_TYPE")],
                "{body}"
            );
        }
    }

    #[test]
    fn patch_null_semantics_per_field() {
        // description:null = clear, field lain tidak disentuh.
        let mut errors = ValidationErrors::default();
        let patch = PatchItem::from_value(json!({ "description": null }), &mut errors);
        assert!(errors.is_empty(), "{:?}", field_codes(&errors));
        assert_eq!(patch.description, Some(None));
        assert_eq!(patch.name, None);

        // name/quantity/tags null = INVALID_TYPE, tanpa NO_FIELDS tambahan.
        for field in ["name", "quantity", "tags"] {
            let mut errors = ValidationErrors::default();
            let body = Value::Object([(field.to_string(), Value::Null)].into_iter().collect());
            let _ = PatchItem::from_value(body, &mut errors);
            assert_eq!(
                field_codes(&errors),
                vec![(field, "INVALID_TYPE")],
                "{field}"
            );
        }
    }

    #[test]
    fn patch_empty_or_only_unknown_is_no_fields() {
        let mut errors = ValidationErrors::default();
        let _ = PatchItem::from_value(json!({}), &mut errors);
        assert_eq!(field_codes(&errors), vec![("body", "NO_FIELDS")]);

        let mut errors = ValidationErrors::default();
        let _ = PatchItem::from_value(json!({ "bogus": 1 }), &mut errors);
        let codes = field_codes(&errors);
        assert!(codes.contains(&("bogus", "UNKNOWN_FIELD")), "{codes:?}");
        assert!(codes.contains(&("body", "NO_FIELDS")), "{codes:?}");
    }

    #[test]
    fn query_defaults_and_new_filters_parse() {
        let mut errors = ValidationErrors::default();
        let query = ListItemsQuery::from_pairs(&[], &mut errors);
        assert!(errors.is_empty());
        assert_eq!(query, ListItemsQuery::default());

        let pairs = vec![
            ("page".to_string(), "2".to_string()),
            ("per_page".to_string(), "5".to_string()),
            ("search".to_string(), "  kopi ".to_string()),
            ("sort".to_string(), "Created_At".to_string()),
            ("order".to_string(), "DESC".to_string()),
            ("tag".to_string(), " Minuman ".to_string()),
            ("has_description".to_string(), "TRUE".to_string()),
        ];
        let mut errors = ValidationErrors::default();
        let query = ListItemsQuery::from_pairs(&pairs, &mut errors);
        assert!(errors.is_empty(), "{:?}", field_codes(&errors));
        assert_eq!(query.page, 2);
        assert_eq!(query.per_page, 5);
        assert_eq!(query.search.as_deref(), Some("kopi"));
        assert_eq!(query.sort, SortField::CreatedAt);
        assert_eq!(query.order, SortOrder::Desc);
        assert_eq!(query.tag.as_deref(), Some("Minuman"));
        assert_eq!(query.has_description, Some(true));

        // search/tag kosong = tanpa filter.
        let pairs = vec![
            ("search".to_string(), "  ".to_string()),
            ("tag".to_string(), "".to_string()),
            ("has_description".to_string(), "false".to_string()),
        ];
        let mut errors = ValidationErrors::default();
        let query = ListItemsQuery::from_pairs(&pairs, &mut errors);
        assert!(errors.is_empty(), "{:?}", field_codes(&errors));
        assert_eq!(query.search, None);
        assert_eq!(query.tag, None);
        assert_eq!(query.has_description, Some(false));
    }

    #[test]
    fn query_errors_aggregate() {
        let pairs = vec![
            ("page".to_string(), "0".to_string()),
            ("per_page".to_string(), "abc".to_string()),
            ("search".to_string(), "a".repeat(101)),
            ("sort".to_string(), "price".to_string()),
            ("order".to_string(), "sideways".to_string()),
            ("has_description".to_string(), "yes".to_string()),
            ("bogus".to_string(), "1".to_string()),
            ("page".to_string(), "3".to_string()),
        ];
        let mut errors = ValidationErrors::default();
        let _ = ListItemsQuery::from_pairs(&pairs, &mut errors);
        let codes = field_codes(&errors);
        assert!(codes.contains(&("page", "INVALID_VALUE")), "{codes:?}");
        assert!(codes.contains(&("per_page", "INVALID_VALUE")), "{codes:?}");
        assert!(codes.contains(&("search", "TOO_LONG")), "{codes:?}");
        assert!(codes.contains(&("sort", "INVALID_VALUE")), "{codes:?}");
        assert!(codes.contains(&("order", "INVALID_VALUE")), "{codes:?}");
        assert!(
            codes.contains(&("has_description", "INVALID_VALUE")),
            "{codes:?}"
        );
        assert!(codes.contains(&("bogus", "UNKNOWN_FIELD")), "{codes:?}");
        assert!(codes.contains(&("page", "DUPLICATE_FIELD")), "{codes:?}");
    }
}
