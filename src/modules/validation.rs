//! Validasi field teragregasi untuk body JSON dan query string.
//!
//! Modelnya: extractor ([`crate::modules::extractors`]) mem-parse request
//! menjadi bentuk mentah (`serde_json::Value` untuk body, pasangan
//! key/value untuk query), lalu tipe payload mengimplementasikan
//! [`ValidateBody`] / [`ValidateQuery`] dan mengumpulkan *semua* masalah
//! field ke [`ValidationErrors`] sekaligus, bukan berhenti di error
//! pertama. Bila agregator tidak kosong, extractor mengubahnya menjadi
//! satu [`ApiError`] dengan `details.errors = [{field, code, message}]`.
//!
//! Kode error stabil (jangan diganti; client dan test bergantung padanya):
//! `REQUIRED`, `UNKNOWN_FIELD`, `DUPLICATE_FIELD`, `INVALID_TYPE`,
//! `EMPTY`, `TOO_LONG`, `TOO_MANY_ITEMS`, `OUT_OF_RANGE`,
//! `INVALID_CHARACTERS`, `INVALID_VALUE`, `NO_FIELDS`, `INVALID_JSON`,
//! `INVALID_QUERY`, `INVALID_PATH`.
//!
//! Helper di modul ini mengikuti pola yang sama: mengembalikan
//! `Option<T>` (`None` bila field absen atau tidak valid) dan mendorong
//! [`FieldError`] ke agregator bila tidak valid. Field absen yang memang
//! opsional bukan error; pakai [`required`] untuk field wajib.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::modules::error::ApiError;

/// Satu masalah validasi pada satu field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FieldError {
    pub field: String,
    pub code: String,
    pub message: String,
}

impl FieldError {
    pub fn new(
        field: impl Into<String>,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            field: field.into(),
            code: code.into(),
            message: message.into(),
        }
    }
}

/// Agregator [`FieldError`]: kumpulkan dulu, putuskan di akhir.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ValidationErrors {
    errors: Vec<FieldError>,
}

impl ValidationErrors {
    pub fn new() -> Self {
        Self::default()
    }

    /// Tambah satu error. `field` adalah nama field (untuk elemen array
    /// pakai bentuk `tags[0]`), `code` salah satu kode stabil di
    /// dokumentasi modul, `message` penjelasan untuk manusia.
    pub fn push(
        &mut self,
        field: impl Into<String>,
        code: impl Into<String>,
        message: impl Into<String>,
    ) {
        self.errors.push(FieldError::new(field, code, message));
    }

    pub fn push_error(&mut self, error: FieldError) {
        self.errors.push(error);
    }

    /// Gabungkan agregator lain (atau iterator [`FieldError`]) ke sini.
    pub fn extend(&mut self, other: impl IntoIterator<Item = FieldError>) {
        self.errors.extend(other);
    }

    /// Gabungkan error dari query guard, melewati yang `(field, code)`-nya
    /// sudah dilaporkan extractor sendiri. Guard dan implementasi
    /// `ValidateQuery` sama-sama menolak key tak dikenal/duplikat (dengan
    /// teks message yang bisa berbeda), jadi tanpa dedupe ini satu
    /// masalah yang sama muncul dua kali; error nilai dari extractor
    /// (kode berbeda) tetap ikut teragregasi.
    pub fn extend_guard_errors(&mut self, guard_errors: Vec<FieldError>) {
        for error in guard_errors {
            let already_reported = self
                .errors
                .iter()
                .any(|existing| existing.field == error.field && existing.code == error.code);
            if !already_reported {
                self.errors.push(error);
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.errors.is_empty()
    }

    pub fn len(&self) -> usize {
        self.errors.len()
    }

    pub fn errors(&self) -> &[FieldError] {
        &self.errors
    }

    pub fn into_errors(self) -> Vec<FieldError> {
        self.errors
    }

    /// `Ok(())` bila tidak ada error; selain itu `Err` 422
    /// `VALIDATION_ERROR` dengan `details.errors`.
    pub fn finish(self) -> Result<(), ApiError> {
        if self.is_empty() {
            Ok(())
        } else {
            Err(self.into_api_error(StatusCode::UNPROCESSABLE_ENTITY, "VALIDATION_ERROR"))
        }
    }

    /// Seperti [`ValidationErrors::finish`], tapi mengembalikan `value`
    /// bila valid. Berguna di akhir konstruktor payload.
    pub fn finish_with<T>(self, value: T) -> Result<T, ApiError> {
        self.finish().map(|()| value)
    }

    /// Ubah menjadi [`ApiError`] dengan status/code pilihan pemanggil
    /// (mis. 400 `INVALID_QUERY` untuk query). Message atas selalu
    /// `"validation failed"`; rincian per field ada di `details.errors`.
    /// Memanggil ini pada agregator kosong tetap menghasilkan error
    /// dengan `errors: []`; periksa [`ValidationErrors::is_empty`] dulu
    /// bila itu bukan yang diinginkan.
    pub fn into_api_error(self, status: StatusCode, code: &str) -> ApiError {
        ApiError::validation_fields_with(status, code, "validation failed", self.errors)
    }
}

impl From<ValidationErrors> for ApiError {
    fn from(errors: ValidationErrors) -> Self {
        errors.into_api_error(StatusCode::UNPROCESSABLE_ENTITY, "VALIDATION_ERROR")
    }
}

impl IntoIterator for ValidationErrors {
    type Item = FieldError;
    type IntoIter = std::vec::IntoIter<FieldError>;

    fn into_iter(self) -> Self::IntoIter {
        self.errors.into_iter()
    }
}

/// Error key query (tak dikenal/duplikat) yang ditemukan middleware
/// query guard pada request `GET`, dititipkan lewat request extensions
/// alih-alih langsung ditolak. Extractor [`crate::modules::extractors::ValidatedQuery`]
/// mengambilnya (`take`) dan menggabungkannya dengan error nilai dari
/// `ValidateQuery` dalam satu respons 400; bila handler tidak memakai
/// extractor query, guard melihat titipan ini masih ada setelah handler
/// jalan dan mengganti responsnya dengan 400 berisi error guard saja.
/// `Arc<Mutex<..>>` karena guard dan extractor memegang salinan yang
/// sama: `take` oleh extractor adalah sinyal "sudah teragregasi".
#[derive(Debug, Clone, Default)]
pub struct QueryGuardErrors(Arc<Mutex<Option<Vec<FieldError>>>>);

impl QueryGuardErrors {
    pub fn new(errors: Vec<FieldError>) -> Self {
        Self(Arc::new(Mutex::new(Some(errors))))
    }

    /// Ambil error titipan; panggilan berikutnya mengembalikan `None`.
    pub fn take(&self) -> Option<Vec<FieldError>> {
        self.0.lock().unwrap_or_else(|err| err.into_inner()).take()
    }
}

/// Payload body JSON yang memvalidasi dirinya dari [`Value`] mentah.
///
/// Implementasi harus selalu mengembalikan nilai (pakai default untuk
/// field yang gagal) dan melaporkan masalah lewat `errors`; extractor
/// yang memutuskan respons akhir berdasarkan agregator.
pub trait ValidateBody: Sized {
    fn from_value(value: Value, errors: &mut ValidationErrors) -> Self;
}

/// Parameter query yang memvalidasi dirinya dari pasangan key/value
/// yang sudah di-percent-decode, dalam urutan kemunculan (duplikat
/// dipertahankan supaya bisa ditolak sebagai `DUPLICATE_FIELD`).
pub trait ValidateQuery: Sized {
    fn from_pairs(pairs: &[(String, String)], errors: &mut ValidationErrors) -> Self;

    /// Cek tambahan yang bergantung konfigurasi instance (mis. batas
    /// atas `per_page` dari `LIMIT_MAX_PER_PAGE`). Dipanggil extractor
    /// setelah [`ValidateQuery::from_pairs`] dengan agregator yang sama,
    /// jadi error-nya teragregasi bersama error field lain dalam satu
    /// respons, bukan baru muncul di service setelah extractor lolos.
    fn check_limits(&self, _max_per_page: usize, _errors: &mut ValidationErrors) {}
}

// ---------------------------------------------------------------------------
// Helper body (object JSON)
// ---------------------------------------------------------------------------

/// Pastikan `value` adalah object JSON. Bila bukan, dorong error
/// `INVALID_TYPE` pada field `body` dan kembalikan `None`.
pub fn expect_object<'a>(
    value: &'a Value,
    errors: &mut ValidationErrors,
) -> Option<&'a Map<String, Value>> {
    match value.as_object() {
        Some(map) => Some(map),
        None => {
            errors.push("body", "INVALID_TYPE", "request body must be a JSON object");
            None
        }
    }
}

/// Tolak setiap key object yang tidak ada di `allowed`
/// (`UNKNOWN_FIELD`, satu error per key asing).
pub fn unknown_fields(map: &Map<String, Value>, allowed: &[&str], errors: &mut ValidationErrors) {
    for key in map.keys() {
        if !allowed.contains(&key.as_str()) {
            errors.push(
                key.clone(),
                "UNKNOWN_FIELD",
                format!("unknown field {key:?}"),
            );
        }
    }
}

/// Ambil field wajib. Absen -> `REQUIRED`. Nilai `null` yang eksplisit
/// dikembalikan apa adanya; helper tipe di bawah akan menolaknya sebagai
/// `INVALID_TYPE` (kecuali helper opsional yang memperlakukan `null`
/// sebagai "tidak ada nilai").
pub fn required<'a>(
    map: &'a Map<String, Value>,
    field: &str,
    errors: &mut ValidationErrors,
) -> Option<&'a Value> {
    match map.get(field) {
        Some(value) => Some(value),
        None => {
            errors.push(field, "REQUIRED", format!("{field} is required"));
            None
        }
    }
}

/// Apakah field hadir di object (termasuk bernilai `null`)? Berguna
/// untuk semantik PATCH: bedakan "absen" dari "diset null/kosong".
pub fn has_field(map: &Map<String, Value>, field: &str) -> bool {
    map.contains_key(field)
}

/// Apakah field hadir dan bernilai `null` eksplisit?
pub fn field_is_null(map: &Map<String, Value>, field: &str) -> bool {
    matches!(map.get(field), Some(Value::Null))
}

/// Untuk PATCH: object tanpa satu pun field yang dikenal adalah error
/// `NO_FIELDS` (field `body`). Panggil setelah [`unknown_fields`].
pub fn require_any_field(
    map: &Map<String, Value>,
    allowed: &[&str],
    errors: &mut ValidationErrors,
) {
    if !allowed.iter().any(|field| map.contains_key(*field)) {
        errors.push(
            "body",
            "NO_FIELDS",
            format!("at least one of {} must be provided", allowed.join(", ")),
        );
    }
}

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn invalid_type(errors: &mut ValidationErrors, field: &str, expected: &str, value: &Value) {
    errors.push(
        field,
        "INVALID_TYPE",
        format!("{field} must be {expected}, got {}", type_name(value)),
    );
}

/// String mentah (tanpa trim). Absen -> `None` tanpa error.
pub fn string_field(
    map: &Map<String, Value>,
    field: &str,
    errors: &mut ValidationErrors,
) -> Option<String> {
    let value = map.get(field)?;
    match value.as_str() {
        Some(text) => Some(text.to_string()),
        None => {
            invalid_type(errors, field, "a string", value);
            None
        }
    }
}

/// Periksa panjang string (dalam karakter Unicode, bukan byte) terhadap
/// batas min/max. Mengembalikan `false` dan mendorong `EMPTY` /
/// `TOO_LONG` bila melanggar. `min_len == 0` menonaktifkan cek kosong.
pub fn check_string_len(
    field: &str,
    text: &str,
    min_len: usize,
    max_len: usize,
    errors: &mut ValidationErrors,
) -> bool {
    let len = text.chars().count();
    if len < min_len {
        if len == 0 {
            errors.push(field, "EMPTY", format!("{field} must not be empty"));
        } else {
            errors.push(
                field,
                "OUT_OF_RANGE",
                format!("{field} must be at least {min_len} characters"),
            );
        }
        return false;
    }
    if len > max_len {
        errors.push(
            field,
            "TOO_LONG",
            format!("{field} must be at most {max_len} characters"),
        );
        return false;
    }
    true
}

/// Tolak karakter kontrol (selain yang diizinkan pemanggil lewat
/// `allow_newline_tab`) dengan `INVALID_CHARACTERS`.
pub fn check_no_control_chars(
    field: &str,
    text: &str,
    allow_newline_tab: bool,
    errors: &mut ValidationErrors,
) -> bool {
    let bad = text
        .chars()
        .any(|c| c.is_control() && !(allow_newline_tab && matches!(c, '\n' | '\r' | '\t')));
    if bad {
        errors.push(
            field,
            "INVALID_CHARACTERS",
            format!("{field} must not contain control characters"),
        );
        return false;
    }
    true
}

/// String yang di-trim lalu dicek panjangnya. Absen -> `None` tanpa
/// error (gabungkan dengan [`required`] bila wajib); tipe salah ->
/// `INVALID_TYPE`; kosong setelah trim -> `EMPTY` (bila `min_len >= 1`).
pub fn trimmed_string(
    map: &Map<String, Value>,
    field: &str,
    min_len: usize,
    max_len: usize,
    errors: &mut ValidationErrors,
) -> Option<String> {
    let raw = string_field(map, field, errors)?;
    let text = raw.trim().to_string();
    if check_string_len(field, &text, min_len, max_len, errors) {
        Some(text)
    } else {
        None
    }
}

/// Teks opsional: absen, `null`, atau kosong setelah trim semuanya
/// menjadi `None` tanpa error. Tipe salah / terlalu panjang tetap error.
pub fn optional_text(
    map: &Map<String, Value>,
    field: &str,
    max_len: usize,
    errors: &mut ValidationErrors,
) -> Option<String> {
    match map.get(field) {
        None | Some(Value::Null) => None,
        Some(_) => {
            let text = trimmed_string(map, field, 0, max_len, errors)?;
            if text.is_empty() {
                None
            } else {
                Some(text)
            }
        }
    }
}

/// Integer JSON dalam rentang `min..=max`. Angka pecahan dan tipe lain
/// -> `INVALID_TYPE`; integer di luar rentang -> `OUT_OF_RANGE`.
/// Absen -> `None` tanpa error.
pub fn int_field(
    map: &Map<String, Value>,
    field: &str,
    min: i64,
    max: i64,
    errors: &mut ValidationErrors,
) -> Option<i64> {
    let value = map.get(field)?;
    let number = match value.as_i64() {
        Some(number) => number,
        None => {
            // u64 yang tidak muat di i64 adalah integer sah tapi di luar
            // rentang mana pun yang wajar.
            if value.as_u64().is_some() {
                errors.push(
                    field,
                    "OUT_OF_RANGE",
                    format!("{field} must be between {min} and {max}"),
                );
            } else {
                invalid_type(errors, field, "an integer", value);
            }
            return None;
        }
    };
    if number < min || number > max {
        errors.push(
            field,
            "OUT_OF_RANGE",
            format!("{field} must be between {min} and {max}"),
        );
        return None;
    }
    Some(number)
}

/// Boolean JSON. Absen -> `None` tanpa error.
pub fn bool_field(
    map: &Map<String, Value>,
    field: &str,
    errors: &mut ValidationErrors,
) -> Option<bool> {
    let value = map.get(field)?;
    match value.as_bool() {
        Some(flag) => Some(flag),
        None => {
            invalid_type(errors, field, "a boolean", value);
            None
        }
    }
}

/// Array JSON dengan batas jumlah elemen (`TOO_MANY_ITEMS`).
/// Absen -> `None` tanpa error.
pub fn array_field<'a>(
    map: &'a Map<String, Value>,
    field: &str,
    max_items: usize,
    errors: &mut ValidationErrors,
) -> Option<&'a Vec<Value>> {
    let value = map.get(field)?;
    match value.as_array() {
        Some(items) => {
            if items.len() > max_items {
                errors.push(
                    field,
                    "TOO_MANY_ITEMS",
                    format!("{field} must contain at most {max_items} items"),
                );
                None
            } else {
                Some(items)
            }
        }
        None => {
            invalid_type(errors, field, "an array", value);
            None
        }
    }
}

/// Object JSON bersarang. Absen -> `None` tanpa error.
pub fn object_field<'a>(
    map: &'a Map<String, Value>,
    field: &str,
    errors: &mut ValidationErrors,
) -> Option<&'a Map<String, Value>> {
    let value = map.get(field)?;
    match value.as_object() {
        Some(inner) => Some(inner),
        None => {
            invalid_type(errors, field, "an object", value);
            None
        }
    }
}

/// String enum: harus salah satu dari `allowed` (persis, case-sensitive;
/// nilai di-trim dulu). Di luar daftar -> `INVALID_VALUE`.
pub fn enum_field(
    map: &Map<String, Value>,
    field: &str,
    allowed: &[&str],
    errors: &mut ValidationErrors,
) -> Option<String> {
    let raw = string_field(map, field, errors)?;
    let text = raw.trim();
    if allowed.contains(&text) {
        Some(text.to_string())
    } else {
        errors.push(
            field,
            "INVALID_VALUE",
            format!("{field} must be one of {}", allowed.join(", ")),
        );
        None
    }
}

/// Array string: setiap elemen di-trim, tidak boleh kosong, dibatasi
/// panjangnya; error elemen memakai field `nama[indeks]`. Absen ->
/// `None` tanpa error. Bila ada elemen tidak valid, seluruh field
/// dianggap gagal (`None`) tapi semua error elemen tetap terkumpul.
pub fn string_array_field(
    map: &Map<String, Value>,
    field: &str,
    max_items: usize,
    max_len: usize,
    errors: &mut ValidationErrors,
) -> Option<Vec<String>> {
    let items = array_field(map, field, max_items, errors)?;
    let mut out = Vec::with_capacity(items.len());
    let mut valid = true;
    for (index, item) in items.iter().enumerate() {
        let element_field = format!("{field}[{index}]");
        match item.as_str() {
            Some(raw) => {
                let text = raw.trim().to_string();
                if check_string_len(&element_field, &text, 1, max_len, errors) {
                    out.push(text);
                } else {
                    valid = false;
                }
            }
            None => {
                invalid_type(errors, &element_field, "a string", item);
                valid = false;
            }
        }
    }
    if valid {
        Some(out)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Helper query string
// ---------------------------------------------------------------------------

/// Parse query string mentah menjadi pasangan key/value ter-decode,
/// urutan dan duplikat dipertahankan.
///
/// Aturan ketat: segmen kosong (`a=1&&b=2`, `&` di akhir) dan key kosong
/// (`=x`) adalah `INVALID_QUERY`; percent-encoding rusak atau hasil
/// decode bukan UTF-8 valid juga `INVALID_QUERY`. Segmen tanpa `=`
/// diperlakukan sebagai key dengan nilai kosong. `+` berarti spasi
/// (konvensi `application/x-www-form-urlencoded`).
pub fn parse_query_pairs(query: Option<&str>) -> Result<Vec<(String, String)>, ValidationErrors> {
    let mut errors = ValidationErrors::new();
    let mut pairs = Vec::new();
    let Some(query) = query.filter(|q| !q.is_empty()) else {
        return Ok(pairs);
    };
    for segment in query.split('&') {
        if segment.is_empty() {
            errors.push(
                "query",
                "INVALID_QUERY",
                "query string contains an empty segment",
            );
            continue;
        }
        let (raw_key, raw_value) = match segment.split_once('=') {
            Some((key, value)) => (key, value),
            None => (segment, ""),
        };
        let key = percent_decode(raw_key);
        let value = percent_decode(raw_value);
        match (key, value) {
            (Some(key), Some(value)) if !key.is_empty() => pairs.push((key, value)),
            (Some(_), Some(_)) => {
                errors.push(
                    "query",
                    "INVALID_QUERY",
                    "query parameter name must not be empty",
                );
            }
            _ => {
                errors.push(
                    "query",
                    "INVALID_QUERY",
                    "query string is not valid percent-encoding",
                );
            }
        }
    }
    if errors.is_empty() {
        Ok(pairs)
    } else {
        Err(errors)
    }
}

fn percent_decode(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' => {
                let hi = hex_value(*bytes.get(i + 1)?)?;
                let lo = hex_value(*bytes.get(i + 2)?)?;
                out.push(hi * 16 + lo);
                i += 3;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Tolak key query tak dikenal (`UNKNOWN_FIELD`) dan kemunculan kedua
/// dan seterusnya dari key yang dikenal (`DUPLICATE_FIELD`), dalam
/// urutan kemunculan. Dipakai middleware query guard dan bisa dipakai
/// ulang implementasi [`ValidateQuery`].
pub fn check_query_keys(
    pairs: &[(String, String)],
    allowed: &[&str],
    errors: &mut ValidationErrors,
) {
    let mut seen: HashSet<&str> = HashSet::new();
    for (key, _) in pairs {
        if !allowed.contains(&key.as_str()) {
            errors.push(
                key.clone(),
                "UNKNOWN_FIELD",
                format!("unknown query parameter {key:?}"),
            );
        } else if !seen.insert(key.as_str()) {
            errors.push(
                key.clone(),
                "DUPLICATE_FIELD",
                format!("query parameter {key} must appear at most once"),
            );
        }
    }
}

/// Nilai pertama untuk `field`, bila ada.
pub fn query_value<'a>(pairs: &'a [(String, String)], field: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(key, _)| key == field)
        .map(|(_, value)| value.as_str())
}

/// String query yang di-trim dan dibatasi panjang. Absen -> `None`
/// tanpa error; kosong setelah trim -> `None` tanpa error (filter
/// kosong dianggap tidak ada), kecuali `required` benar maka `EMPTY`.
pub fn query_trimmed_string(
    pairs: &[(String, String)],
    field: &str,
    max_len: usize,
    required: bool,
    errors: &mut ValidationErrors,
) -> Option<String> {
    let raw = match query_value(pairs, field) {
        Some(raw) => raw,
        None => {
            if required {
                errors.push(field, "REQUIRED", format!("{field} is required"));
            }
            return None;
        }
    };
    let text = raw.trim();
    if text.is_empty() {
        if required {
            errors.push(field, "EMPTY", format!("{field} must not be empty"));
        }
        return None;
    }
    if text.chars().count() > max_len {
        errors.push(
            field,
            "TOO_LONG",
            format!("{field} must be at most {max_len} characters"),
        );
        return None;
    }
    Some(text.to_string())
}

/// Parse integer query secara ketat: hanya digit ASCII dengan tanda `-`
/// opsional di depan, tanpa spasi/`+`/desimal. Bukan integer ->
/// `INVALID_TYPE`; di luar `min..=max` (termasuk overflow) ->
/// `OUT_OF_RANGE`. Absen -> `None` tanpa error.
pub fn query_int(
    pairs: &[(String, String)],
    field: &str,
    min: i64,
    max: i64,
    errors: &mut ValidationErrors,
) -> Option<i64> {
    let raw = query_value(pairs, field)?;
    let text = raw.trim();
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        errors.push(field, "INVALID_TYPE", format!("{field} must be an integer"));
        return None;
    }
    match text.parse::<i64>() {
        Ok(number) if (min..=max).contains(&number) => Some(number),
        _ => {
            errors.push(
                field,
                "OUT_OF_RANGE",
                format!("{field} must be between {min} and {max}"),
            );
            None
        }
    }
}

/// Boolean query: hanya `true`/`false` (case-insensitive). Lainnya ->
/// `INVALID_VALUE`. Absen -> `None` tanpa error.
pub fn query_bool(
    pairs: &[(String, String)],
    field: &str,
    errors: &mut ValidationErrors,
) -> Option<bool> {
    let raw = query_value(pairs, field)?;
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => {
            errors.push(
                field,
                "INVALID_VALUE",
                format!("{field} must be true or false"),
            );
            None
        }
    }
}

/// Enum query: nilai (di-trim) harus salah satu dari `allowed`.
/// Absen -> `None` tanpa error.
pub fn query_enum(
    pairs: &[(String, String)],
    field: &str,
    allowed: &[&str],
    errors: &mut ValidationErrors,
) -> Option<String> {
    let raw = query_value(pairs, field)?;
    let text = raw.trim();
    if allowed.contains(&text) {
        Some(text.to_string())
    } else {
        errors.push(
            field,
            "INVALID_VALUE",
            format!("{field} must be one of {}", allowed.join(", ")),
        );
        None
    }
}

/// Hasil parse pagination query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pagination {
    pub page: u64,
    pub per_page: u64,
}

/// Parse `page`/`per_page` dengan default dan batas atas `per_page`.
/// `page` valid 1..=1_000_000, `per_page` valid 1..=`max_per_page`.
/// Nilai tidak valid mendorong error dan memakai default untuk field
/// itu (extractor tetap menolak request karena agregator tidak kosong).
pub fn pagination(
    pairs: &[(String, String)],
    default_per_page: u64,
    max_per_page: u64,
    errors: &mut ValidationErrors,
) -> Pagination {
    let page = query_int(pairs, "page", 1, 1_000_000, errors)
        .map(|n| n as u64)
        .unwrap_or(1);
    let per_page = query_int(pairs, "per_page", 1, max_per_page.max(1) as i64, errors)
        .map(|n| n as u64)
        .unwrap_or(default_per_page.clamp(1, max_per_page.max(1)));
    Pagination { page, per_page }
}

// ---------------------------------------------------------------------------
// Helper path
// ---------------------------------------------------------------------------

/// Parse id path numerik secara ketat (digit ASCII saja, tanpa tanda;
/// "0" ditolak sebagai `OUT_OF_RANGE` karena id mulai dari 1).
/// Kegagalan menghasilkan
/// [`ApiError`] 400 `INVALID_PATH` dengan `details.errors`.
pub fn parse_path_id(raw: &str, field: &str) -> Result<u64, ApiError> {
    let mut errors = ValidationErrors::new();
    let parsed = if !raw.is_empty() && raw.bytes().all(|b| b.is_ascii_digit()) {
        match raw.parse::<u64>() {
            Ok(0) => {
                errors.push(field, "OUT_OF_RANGE", format!("{field} must be at least 1"));
                None
            }
            Ok(id) => Some(id),
            Err(_) => {
                errors.push(field, "OUT_OF_RANGE", format!("{field} is too large"));
                None
            }
        }
    } else {
        errors.push(
            field,
            "INVALID_PATH",
            format!("{field} must be a positive integer"),
        );
        None
    };
    match parsed {
        Some(id) => Ok(id),
        None => Err(errors.into_api_error(StatusCode::BAD_REQUEST, "INVALID_PATH")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn aggregator_collects_and_finishes() {
        let mut errors = ValidationErrors::new();
        assert!(errors.is_empty());
        errors.push("name", "REQUIRED", "name is required");
        errors.extend([FieldError::new("page", "OUT_OF_RANGE", "page too big")]);
        assert_eq!(errors.len(), 2);
        let err = errors.finish().unwrap_err();
        assert_eq!(err.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(err.code, "VALIDATION_ERROR");
        assert_eq!(err.message, "validation failed");
        let details = err.details.expect("details");
        assert_eq!(details["errors"][0]["field"], json!("name"));
        assert_eq!(details["errors"][1]["code"], json!("OUT_OF_RANGE"));
    }

    #[test]
    fn guard_errors_merge_without_duplicating_field_and_code() {
        let mut errors = ValidationErrors::new();
        errors.push("page", "INVALID_VALUE", "page must be a positive integer");
        errors.push(
            "foo",
            "UNKNOWN_FIELD",
            "unknown query parameter \"foo\": expected one of page",
        );
        errors.extend_guard_errors(vec![
            // Sama field+code dengan laporan extractor (message beda):
            // tidak boleh dobel.
            FieldError::new("foo", "UNKNOWN_FIELD", "unknown query parameter \"foo\""),
            FieldError::new(
                "page",
                "DUPLICATE_FIELD",
                "query parameter page must appear at most once",
            ),
        ]);
        let fields: Vec<(&str, &str)> = errors
            .errors()
            .iter()
            .map(|e| (e.field.as_str(), e.code.as_str()))
            .collect();
        assert_eq!(
            fields,
            vec![
                ("page", "INVALID_VALUE"),
                ("foo", "UNKNOWN_FIELD"),
                ("page", "DUPLICATE_FIELD"),
            ]
        );
    }

    #[test]
    fn body_helpers_aggregate_type_and_unknown_errors() {
        let value = json!({"name": "  kopi  ", "price": 1.5, "extra": true});
        let mut errors = ValidationErrors::new();
        let map = expect_object(&value, &mut errors).unwrap();
        unknown_fields(map, &["name", "price"], &mut errors);
        assert_eq!(
            trimmed_string(map, "name", 1, 10, &mut errors).as_deref(),
            Some("kopi")
        );
        assert_eq!(int_field(map, "price", 0, 100, &mut errors), None);
        let codes: Vec<&str> = errors.errors().iter().map(|e| e.code.as_str()).collect();
        assert_eq!(codes, vec!["UNKNOWN_FIELD", "INVALID_TYPE"]);
    }

    #[test]
    fn optional_text_and_string_array() {
        let value = json!({"desc": "   ", "tags": [" a ", "", 3]});
        let mut errors = ValidationErrors::new();
        let map = value.as_object().unwrap();
        assert_eq!(optional_text(map, "desc", 100, &mut errors), None);
        assert!(errors.is_empty());
        assert_eq!(string_array_field(map, "tags", 5, 10, &mut errors), None);
        let fields: Vec<&str> = errors.errors().iter().map(|e| e.field.as_str()).collect();
        assert_eq!(fields, vec!["tags[1]", "tags[2]"]);
    }

    #[test]
    fn query_pairs_decode_and_reject_garbage() {
        let pairs = parse_query_pairs(Some("q=a+b%26c&page=2&flag")).unwrap();
        assert_eq!(
            pairs,
            vec![
                ("q".to_string(), "a b&c".to_string()),
                ("page".to_string(), "2".to_string()),
                ("flag".to_string(), "".to_string()),
            ]
        );
        assert!(parse_query_pairs(Some("a=%zz")).is_err());
        assert!(parse_query_pairs(Some("a=1&&b=2")).is_err());
        assert!(parse_query_pairs(Some("=x")).is_err());
        assert_eq!(parse_query_pairs(None).unwrap().len(), 0);
    }

    #[test]
    fn query_keys_unknown_and_duplicate() {
        let pairs = vec![
            ("page".to_string(), "1".to_string()),
            ("page".to_string(), "2".to_string()),
            ("nope".to_string(), "x".to_string()),
        ];
        let mut errors = ValidationErrors::new();
        check_query_keys(&pairs, &["page", "per_page"], &mut errors);
        let codes: Vec<&str> = errors.errors().iter().map(|e| e.code.as_str()).collect();
        assert_eq!(codes, vec!["DUPLICATE_FIELD", "UNKNOWN_FIELD"]);
    }

    #[test]
    fn pagination_defaults_and_bounds() {
        let mut errors = ValidationErrors::new();
        let page = pagination(&[], 20, 100, &mut errors);
        assert_eq!(
            page,
            Pagination {
                page: 1,
                per_page: 20
            }
        );
        assert!(errors.is_empty());

        let pairs = vec![
            ("page".to_string(), "0".to_string()),
            ("per_page".to_string(), "101".to_string()),
        ];
        let mut errors = ValidationErrors::new();
        let page = pagination(&pairs, 20, 100, &mut errors);
        assert_eq!(
            page,
            Pagination {
                page: 1,
                per_page: 20
            }
        );
        assert_eq!(errors.len(), 2);
    }

    #[test]
    fn path_id_parsing() {
        assert_eq!(parse_path_id("42", "id").unwrap(), 42);
        assert_eq!(parse_path_id("abc", "id").unwrap_err().code, "INVALID_PATH");
        assert_eq!(
            parse_path_id("0", "id").unwrap_err().status,
            StatusCode::BAD_REQUEST
        );
        assert!(parse_path_id("-1", "id").is_err());
        assert!(parse_path_id("99999999999999999999", "id").is_err());
    }
}
