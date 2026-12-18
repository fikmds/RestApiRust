use std::collections::HashSet;

use axum::http::StatusCode;
use base64::engine::general_purpose::{STANDARD as B64_STD, URL_SAFE_NO_PAD as B64_URL};
use base64::Engine;
use chrono::{DateTime, FixedOffset, NaiveDate, TimeZone, Utc};
use hmac::{Hmac, Mac};
use qrcode::render::svg;
use qrcode::QrCode;
use rand::Rng;
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256, Sha384, Sha512};

use crate::modules::error::{ApiError, ApiResult};
use crate::modules::validation::FieldError;

use super::types::{
    EncodeRequest, HashRequest, PasswordQuery, QrQuery, TextToolRequest, TimeQuery,
};

#[derive(Debug, Serialize)]
pub(crate) struct QrJsonResult {
    pub text: String,
    pub size: u32,
    pub modules: usize,
    pub svg: String,
    pub svg_data_uri: String,
    pub ascii: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct DigestOutput {
    pub hex: String,
    pub base64: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct HashResult {
    pub algorithm: String,
    pub byte_length: usize,
    pub digests: Value,
}

#[derive(Debug, Serialize)]
pub(crate) struct EncodeResult {
    pub mode: String,
    pub input_length: usize,
    pub output: Value,
}

#[derive(Debug, Serialize)]
pub(crate) struct PasswordResult {
    pub format: String,
    pub count: usize,
    pub entropy_bits: f64,
    pub items: Vec<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct TextResult {
    pub operation: String,
    pub stats: TextStats,
    pub slug: String,
    pub cases: TextCases,
    pub cleaned: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct TextStats {
    pub chars: usize,
    pub chars_no_spaces: usize,
    pub bytes: usize,
    pub words: usize,
    pub lines: usize,
    pub sentences: usize,
    pub reading_time_seconds: usize,
}

#[derive(Debug, Serialize)]
pub(crate) struct TextCases {
    pub lowercase: String,
    pub uppercase: String,
    pub title_case: String,
    pub snake_case: String,
    pub kebab_case: String,
    pub camel_case: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct TimeResult {
    pub input: String,
    pub unix_seconds: i64,
    pub unix_millis: i128,
    pub iso_utc: String,
    pub wib: String,
    pub wita: String,
    pub wit: String,
    pub weekday: String,
    pub is_leap_year: bool,
}

pub(crate) fn generate_qr_svg(query: &QrQuery) -> ApiResult<(String, usize, String)> {
    let code = QrCode::new(query.text.as_bytes()).map_err(|err| {
        ApiError::validation_fields_with(
            StatusCode::UNPROCESSABLE_ENTITY,
            "VALIDATION_ERROR",
            "validation failed",
            vec![FieldError::new(
                "text",
                "TOO_LONG",
                format!("text cannot fit in QR code: {err}"),
            )],
        )
    })?;
    let modules = code.width();
    let svg_str = code
        .render::<svg::Color<'_>>()
        .min_dimensions(query.size, query.size)
        .dark_color(svg::Color("#111815"))
        .light_color(svg::Color("#ffffff"))
        .build();
    let ascii = code
        .render::<char>()
        .quiet_zone(false)
        .module_dimensions(2, 1)
        .build();
    Ok((svg_str, modules, ascii))
}

pub(crate) fn qr_json(query: &QrQuery) -> ApiResult<QrJsonResult> {
    let (svg_str, modules, ascii) = generate_qr_svg(query)?;
    let encoded_svg = B64_STD.encode(svg_str.as_bytes());
    let svg_data_uri = format!("data:image/svg+xml;base64,{encoded_svg}");
    Ok(QrJsonResult {
        text: query.text.clone(),
        size: query.size,
        modules,
        svg: svg_str,
        svg_data_uri,
        ascii,
    })
}

fn digest_pair(bytes: &[u8]) -> DigestOutput {
    DigestOutput {
        hex: hex::encode(bytes),
        base64: B64_STD.encode(bytes),
    }
}

pub(crate) fn hash(payload: &HashRequest) -> ApiResult<HashResult> {
    let bytes = payload.text.as_bytes();
    let digests = match payload.algorithm.as_str() {
        "sha256" => {
            let d = Sha256::digest(bytes);
            json!({ "sha256": digest_pair(&d) })
        }
        "sha384" => {
            let d = Sha384::digest(bytes);
            json!({ "sha384": digest_pair(&d) })
        }
        "sha512" => {
            let d = Sha512::digest(bytes);
            json!({ "sha512": digest_pair(&d) })
        }
        "hmac-sha256" => {
            let secret = payload.secret.as_deref().unwrap_or("");
            let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes())
                .map_err(|e| ApiError::internal(format!("hmac init error: {e}")))?;
            mac.update(bytes);
            let tag = mac.finalize().into_bytes();
            json!({ "hmac_sha256": digest_pair(&tag) })
        }
        _ => {
            let d256 = Sha256::digest(bytes);
            let d384 = Sha384::digest(bytes);
            let d512 = Sha512::digest(bytes);
            json!({
                "sha256": digest_pair(&d256),
                "sha384": digest_pair(&d384),
                "sha512": digest_pair(&d512),
            })
        }
    };

    Ok(HashResult {
        algorithm: payload.algorithm.clone(),
        byte_length: bytes.len(),
        digests,
    })
}

fn bad_input(msg: impl Into<String>) -> ApiError {
    ApiError::validation_fields(vec![FieldError::new("input", "INVALID_VALUE", msg)])
}

pub(crate) fn encode_decode(payload: &EncodeRequest) -> ApiResult<EncodeResult> {
    let input = &payload.input;
    let output = match payload.mode.as_str() {
        "base64-encode" => Value::String(B64_STD.encode(input.as_bytes())),
        "base64-decode" => {
            let decoded = B64_STD
                .decode(input.trim().as_bytes())
                .map_err(|_| bad_input("input is not valid standard base64"))?;
            let text = String::from_utf8(decoded)
                .map_err(|_| bad_input("decoded base64 bytes are not valid UTF-8"))?;
            Value::String(text)
        }
        "base64url-encode" => Value::String(B64_URL.encode(input.as_bytes())),
        "base64url-decode" => {
            let trimmed = input.trim().trim_end_matches('=');
            let decoded = B64_URL
                .decode(trimmed.as_bytes())
                .map_err(|_| bad_input("input is not valid base64url"))?;
            let text = String::from_utf8(decoded)
                .map_err(|_| bad_input("decoded base64url bytes are not valid UTF-8"))?;
            Value::String(text)
        }
        "hex-encode" => Value::String(hex::encode(input.as_bytes())),
        "hex-decode" => {
            let clean = input.trim().strip_prefix("0x").unwrap_or(input.trim());
            let decoded =
                hex::decode(clean).map_err(|_| bad_input("input is not valid hexadecimal"))?;
            let text = String::from_utf8(decoded)
                .map_err(|_| bad_input("decoded hex bytes are not valid UTF-8"))?;
            Value::String(text)
        }
        "url-encode" => {
            let encoded: String = url::form_urlencoded::byte_serialize(input.as_bytes()).collect();
            Value::String(encoded)
        }
        "url-decode" => {
            let decoded = url::form_urlencoded::parse(input.as_bytes())
                .map(|(k, v)| {
                    if v.is_empty() {
                        k.into_owned()
                    } else {
                        format!("{k}={v}")
                    }
                })
                .collect::<Vec<_>>()
                .join("&");
            Value::String(decoded)
        }
        "jwt-decode" => {
            let parts: Vec<&str> = input.trim().split('.').collect();
            if parts.len() != 3 {
                return Err(bad_input(
                    "JWT must contain exactly 3 dot-separated segments",
                ));
            }
            let header_bytes = B64_URL
                .decode(parts[0].trim_end_matches('='))
                .map_err(|_| bad_input("JWT header is not valid base64url"))?;
            let payload_bytes = B64_URL
                .decode(parts[1].trim_end_matches('='))
                .map_err(|_| bad_input("JWT payload is not valid base64url"))?;
            let header_json: Value = serde_json::from_slice(&header_bytes)
                .map_err(|_| bad_input("JWT header is not valid JSON"))?;
            let payload_json: Value = serde_json::from_slice(&payload_bytes)
                .map_err(|_| bad_input("JWT payload is not valid JSON"))?;
            json!({
                "header": header_json,
                "payload": payload_json,
                "signature_present": !parts[2].is_empty(),
                "verified": false,
                "note": "Hanya decode base64url header & payload tanpa verifikasi tanda tangan kriptografis."
            })
        }
        _ => return Err(bad_input("unsupported mode")),
    };

    Ok(EncodeResult {
        mode: payload.mode.clone(),
        input_length: input.chars().count(),
        output,
    })
}

const PASSPHRASE_WORDS: &[&str] = &[
    "kopi",
    "senja",
    "angin",
    "samudra",
    "bintang",
    "pelangi",
    "hutan",
    "garuda",
    "kilat",
    "embun",
    "cakrawala",
    "aurora",
    "kompas",
    "puncak",
    "lentera",
    "karang",
    "ombak",
    "mega",
    "bumi",
    "mentari",
    "langit",
    "hujan",
    "sungai",
    "gunung",
    "daun",
    "akar",
    "batu",
    "cahaya",
    "nadia",
    "karya",
    "rust",
    "axum",
    "api",
    "awan",
    "delta",
    "fajar",
    "gema",
    "harmoni",
    "intan",
    "jejak",
    "karsa",
    "lestari",
    "mutiara",
    "nirwana",
    "optimis",
    "pesona",
    "rindu",
    "sinar",
    "tunas",
    "ufuk",
];

pub(crate) fn password(query: &PasswordQuery) -> PasswordResult {
    let mut rng = rand::thread_rng();
    let mut items = Vec::with_capacity(query.count);

    let entropy_bits = match query.format.as_str() {
        "uuid" => {
            for _ in 0..query.count {
                let mut bytes = [0u8; 16];
                rng.fill(&mut bytes);
                bytes[6] = (bytes[6] & 0x0f) | 0x40;
                bytes[8] = (bytes[8] & 0x3f) | 0x80;
                items.push(format!(
                    "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
                    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
                    u16::from_be_bytes([bytes[4], bytes[5]]),
                    u16::from_be_bytes([bytes[6], bytes[7]]),
                    u16::from_be_bytes([bytes[8], bytes[9]]),
                    u64::from_be_bytes([
                        0, 0, bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
                    ]),
                ));
            }
            122.0
        }
        "hex" => {
            for _ in 0..query.count {
                let mut out = String::with_capacity(query.length);
                for _ in 0..query.length {
                    let nibble: u8 = rng.gen_range(0..16);
                    out.push(char::from_digit(u32::from(nibble), 16).unwrap());
                }
                items.push(out);
            }
            (query.length as f64) * 4.0
        }
        "passphrase" => {
            let word_count = (query.length / 4).clamp(4, 12);
            for _ in 0..query.count {
                let words: Vec<&str> = (0..word_count)
                    .map(|_| PASSPHRASE_WORDS[rng.gen_range(0..PASSPHRASE_WORDS.len())])
                    .collect();
                let num: u16 = rng.gen_range(10..100);
                items.push(format!("{}-{num}", words.join("-")));
            }
            (word_count as f64) * (PASSPHRASE_WORDS.len() as f64).log2() + 6.5
        }
        _ => {
            let mut charset: Vec<char> = ('a'..='z').collect();
            if query.uppercase {
                charset.extend('A'..='Z');
            }
            if query.numbers {
                charset.extend('0'..='9');
            }
            if query.symbols {
                charset.extend("!@#$%^&*()-_=+[]{}".chars());
            }
            for _ in 0..query.count {
                let pw: String = (0..query.length)
                    .map(|_| charset[rng.gen_range(0..charset.len())])
                    .collect();
                items.push(pw);
            }
            (query.length as f64) * (charset.len() as f64).log2()
        }
    };

    PasswordResult {
        format: query.format.clone(),
        count: items.len(),
        entropy_bits: (entropy_bits * 10.0).round() / 10.0,
        items,
    }
}

pub(crate) fn text_tool(payload: &TextToolRequest) -> TextResult {
    let text = &payload.text;
    let chars = text.chars().count();
    let chars_no_spaces = text.chars().filter(|c| !c.is_whitespace()).count();
    let bytes = text.len();
    let words_vec: Vec<&str> = text.split_whitespace().collect();
    let words = words_vec.len();
    let lines = text.lines().count().max(1);
    let sentences = text
        .split(['.', '!', '?'])
        .filter(|s| !s.trim().is_empty())
        .count();
    let reading_time_seconds = ((words as f64 / 200.0) * 60.0).ceil() as usize;

    let slug_tokens = tokenize_slug(text);
    let slug = slug_tokens.join("-");
    let snake_case = slug_tokens.join("_");
    let kebab_case = slug.clone();
    let camel_case = slug_tokens
        .iter()
        .enumerate()
        .map(|(i, w)| if i == 0 { w.clone() } else { capitalize(w) })
        .collect::<Vec<_>>()
        .join("");
    let title_case = words_vec
        .iter()
        .map(|w| capitalize(&w.to_lowercase()))
        .collect::<Vec<_>>()
        .join(" ");

    let mut cleaned_lines: Vec<String> = text
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect();
    if payload.deduplicate_lines {
        let mut seen = HashSet::new();
        cleaned_lines.retain(|line| seen.insert(line.clone()));
    }

    TextResult {
        operation: payload.operation.clone(),
        stats: TextStats {
            chars,
            chars_no_spaces,
            bytes,
            words,
            lines,
            sentences,
            reading_time_seconds,
        },
        slug,
        cases: TextCases {
            lowercase: text.to_lowercase(),
            uppercase: text.to_uppercase(),
            title_case,
            snake_case,
            kebab_case,
            camel_case,
        },
        cleaned: cleaned_lines.join("\n"),
    }
}

fn tokenize_slug(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                current.push(lc);
            }
        } else if !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

pub(crate) fn time_tool(query: &TimeQuery) -> ApiResult<TimeResult> {
    let raw = query.input.as_deref().unwrap_or("now").trim();
    let dt: DateTime<Utc> = if raw.is_empty() || raw.eq_ignore_ascii_case("now") {
        Utc::now()
    } else if let Ok(num) = raw.parse::<i64>() {
        // Deteksi otomatis detik vs milidetik berdasarkan magnitudo.
        if num.abs() >= 1_000_000_000_000 {
            DateTime::from_timestamp_millis(num).ok_or_else(|| {
                ApiError::validation_fields_with(
                    StatusCode::BAD_REQUEST,
                    "INVALID_QUERY",
                    "validation failed",
                    vec![FieldError::new(
                        "input",
                        "OUT_OF_RANGE",
                        "unix millisecond timestamp is out of range",
                    )],
                )
            })?
        } else {
            DateTime::from_timestamp(num, 0).ok_or_else(|| {
                ApiError::validation_fields_with(
                    StatusCode::BAD_REQUEST,
                    "INVALID_QUERY",
                    "validation failed",
                    vec![FieldError::new(
                        "input",
                        "OUT_OF_RANGE",
                        "unix second timestamp is out of range",
                    )],
                )
            })?
        }
    } else {
        DateTime::parse_from_rfc3339(raw)
            .map(|d| d.with_timezone(&Utc))
            .or_else(|_| {
                NaiveDate::parse_from_str(raw, "%Y-%m-%d")
                    .map(|d| Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0).unwrap()))
            })
            .map_err(|_| {
                ApiError::validation_fields_with(
                    StatusCode::BAD_REQUEST,
                    "INVALID_QUERY",
                    "validation failed",
                    vec![FieldError::new(
                        "input",
                        "INVALID_VALUE",
                        "input must be 'now', unix seconds/millis, RFC3339, or YYYY-MM-DD",
                    )],
                )
            })?
    };

    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let wita = FixedOffset::east_opt(8 * 3600).unwrap();
    let wit = FixedOffset::east_opt(9 * 3600).unwrap();

    Ok(TimeResult {
        input: if raw.is_empty() {
            "now".to_string()
        } else {
            raw.to_string()
        },
        unix_seconds: dt.timestamp(),
        unix_millis: i128::from(dt.timestamp_millis()),
        iso_utc: dt.to_rfc3339(),
        wib: dt.with_timezone(&wib).to_rfc3339(),
        wita: dt.with_timezone(&wita).to_rfc3339(),
        wit: dt.with_timezone(&wit).to_rfc3339(),
        weekday: dt.format("%A").to_string(),
        is_leap_year: dt.date_naive().leap_year(),
    })
}
