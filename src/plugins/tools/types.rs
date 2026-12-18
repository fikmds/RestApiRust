use serde_json::Value;

use crate::modules::validation::{
    bool_field, check_query_keys, expect_object, query_bool, query_int, query_trimmed_string,
    query_value, required, string_field, unknown_fields, ValidateBody, ValidateQuery,
    ValidationErrors,
};

pub(crate) const MAX_TOOL_INPUT_LEN: usize = 16_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrQuery {
    pub text: String,
    pub format: String,
    pub size: u32,
}

impl Default for QrQuery {
    fn default() -> Self {
        Self {
            text: String::new(),
            format: "json".to_string(),
            size: 256,
        }
    }
}

impl ValidateQuery for QrQuery {
    fn from_pairs(pairs: &[(String, String)], errors: &mut ValidationErrors) -> Self {
        let mut out = Self::default();
        check_query_keys(pairs, &["text", "format", "size"], errors);
        if let Some(text) = query_trimmed_string(pairs, "text", 1000, true, errors) {
            out.text = text;
        }
        if let Some(raw_fmt) = query_value(pairs, "format") {
            let fmt = raw_fmt.trim().to_ascii_lowercase();
            if matches!(fmt.as_str(), "json" | "svg") {
                out.format = fmt;
            } else {
                errors.push(
                    "format",
                    "INVALID_VALUE",
                    "format must be one of: json, svg",
                );
            }
        }
        if let Some(size) = query_int(pairs, "size", 128, 1024, errors) {
            out.size = size as u32;
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswordQuery {
    pub format: String,
    pub length: usize,
    pub count: usize,
    pub symbols: bool,
    pub numbers: bool,
    pub uppercase: bool,
}

impl Default for PasswordQuery {
    fn default() -> Self {
        Self {
            format: "password".to_string(),
            length: 16,
            count: 1,
            symbols: true,
            numbers: true,
            uppercase: true,
        }
    }
}

impl ValidateQuery for PasswordQuery {
    fn from_pairs(pairs: &[(String, String)], errors: &mut ValidationErrors) -> Self {
        let mut out = Self::default();
        check_query_keys(
            pairs,
            &[
                "format",
                "length",
                "count",
                "symbols",
                "numbers",
                "uppercase",
            ],
            errors,
        );
        if let Some(raw_fmt) = query_value(pairs, "format") {
            let fmt = raw_fmt.trim().to_ascii_lowercase();
            if matches!(fmt.as_str(), "password" | "uuid" | "hex" | "passphrase") {
                out.format = fmt;
            } else {
                errors.push(
                    "format",
                    "INVALID_VALUE",
                    "format must be one of: password, uuid, hex, passphrase",
                );
            }
        }
        if let Some(length) = query_int(pairs, "length", 6, 128, errors) {
            out.length = length as usize;
        }
        if let Some(count) = query_int(pairs, "count", 1, 20, errors) {
            out.count = count as usize;
        }
        if let Some(v) = query_bool(pairs, "symbols", errors) {
            out.symbols = v;
        }
        if let Some(v) = query_bool(pairs, "numbers", errors) {
            out.numbers = v;
        }
        if let Some(v) = query_bool(pairs, "uppercase", errors) {
            out.uppercase = v;
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TimeQuery {
    pub input: Option<String>,
}

impl ValidateQuery for TimeQuery {
    fn from_pairs(pairs: &[(String, String)], errors: &mut ValidationErrors) -> Self {
        let mut out = Self::default();
        check_query_keys(pairs, &["input"], errors);
        out.input = query_trimmed_string(pairs, "input", 64, false, errors);
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HashRequest {
    pub text: String,
    pub algorithm: String,
    pub secret: Option<String>,
}

impl Default for HashRequest {
    fn default() -> Self {
        Self {
            text: String::new(),
            algorithm: "all".to_string(),
            secret: None,
        }
    }
}

impl ValidateBody for HashRequest {
    fn from_value(value: Value, errors: &mut ValidationErrors) -> Self {
        let mut out = Self::default();
        let Some(map) = expect_object(&value, errors) else {
            return out;
        };
        unknown_fields(map, &["text", "algorithm", "secret"], errors);

        if required(map, "text", errors).is_some() {
            if let Some(text) = string_field(map, "text", errors) {
                if text.is_empty() {
                    errors.push("text", "EMPTY", "text must not be empty");
                } else if text.chars().count() > MAX_TOOL_INPUT_LEN {
                    errors.push(
                        "text",
                        "TOO_LONG",
                        format!("text must be at most {MAX_TOOL_INPUT_LEN} characters"),
                    );
                } else {
                    out.text = text;
                }
            }
        }

        if map.contains_key("algorithm") {
            if let Some(raw_alg) = string_field(map, "algorithm", errors) {
                let alg = raw_alg.trim().to_ascii_lowercase();
                if matches!(
                    alg.as_str(),
                    "all" | "sha256" | "sha384" | "sha512" | "hmac-sha256"
                ) {
                    out.algorithm = alg;
                } else {
                    errors.push(
                        "algorithm",
                        "INVALID_VALUE",
                        "algorithm must be one of: all, sha256, sha384, sha512, hmac-sha256",
                    );
                }
            }
        }

        if let Some(val) = map.get("secret") {
            if !val.is_null() {
                if let Some(sec) = string_field(map, "secret", errors) {
                    if sec.is_empty() {
                        errors.push("secret", "EMPTY", "secret must not be empty");
                    } else if sec.chars().count() > 4096 {
                        errors.push(
                            "secret",
                            "TOO_LONG",
                            "secret must be at most 4096 characters",
                        );
                    } else {
                        out.secret = Some(sec);
                    }
                }
            }
        }

        if out.algorithm == "hmac-sha256" && out.secret.is_none() {
            errors.push(
                "secret",
                "REQUIRED",
                "secret is required when algorithm is hmac-sha256",
            );
        }

        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EncodeRequest {
    pub input: String,
    pub mode: String,
}

pub(crate) const ALLOWED_ENCODE_MODES: &[&str] = &[
    "base64-encode",
    "base64-decode",
    "base64url-encode",
    "base64url-decode",
    "hex-encode",
    "hex-decode",
    "url-encode",
    "url-decode",
    "jwt-decode",
];

impl ValidateBody for EncodeRequest {
    fn from_value(value: Value, errors: &mut ValidationErrors) -> Self {
        let mut out = Self::default();
        let Some(map) = expect_object(&value, errors) else {
            return out;
        };
        unknown_fields(map, &["input", "mode"], errors);

        if required(map, "input", errors).is_some() {
            if let Some(input) = string_field(map, "input", errors) {
                if input.is_empty() {
                    errors.push("input", "EMPTY", "input must not be empty");
                } else if input.chars().count() > MAX_TOOL_INPUT_LEN {
                    errors.push(
                        "input",
                        "TOO_LONG",
                        format!("input must be at most {MAX_TOOL_INPUT_LEN} characters"),
                    );
                } else {
                    out.input = input;
                }
            }
        }

        if required(map, "mode", errors).is_some() {
            if let Some(raw_mode) = string_field(map, "mode", errors) {
                let mode = raw_mode.trim().to_ascii_lowercase();
                if ALLOWED_ENCODE_MODES.contains(&mode.as_str()) {
                    out.mode = mode;
                } else {
                    errors.push(
                        "mode",
                        "INVALID_VALUE",
                        format!("mode must be one of: {}", ALLOWED_ENCODE_MODES.join(", ")),
                    );
                }
            }
        }

        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextToolRequest {
    pub text: String,
    pub operation: String,
    pub deduplicate_lines: bool,
}

impl Default for TextToolRequest {
    fn default() -> Self {
        Self {
            text: String::new(),
            operation: "analyze".to_string(),
            deduplicate_lines: false,
        }
    }
}

impl ValidateBody for TextToolRequest {
    fn from_value(value: Value, errors: &mut ValidationErrors) -> Self {
        let mut out = Self::default();
        let Some(map) = expect_object(&value, errors) else {
            return out;
        };
        unknown_fields(map, &["text", "operation", "deduplicate_lines"], errors);

        if required(map, "text", errors).is_some() {
            if let Some(text) = string_field(map, "text", errors) {
                if text.trim().is_empty() {
                    errors.push("text", "EMPTY", "text must not be empty");
                } else if text.chars().count() > MAX_TOOL_INPUT_LEN {
                    errors.push(
                        "text",
                        "TOO_LONG",
                        format!("text must be at most {MAX_TOOL_INPUT_LEN} characters"),
                    );
                } else {
                    out.text = text;
                }
            }
        }

        if map.contains_key("operation") {
            if let Some(raw_op) = string_field(map, "operation", errors) {
                let op = raw_op.trim().to_ascii_lowercase();
                if matches!(op.as_str(), "analyze" | "slug" | "cases" | "clean") {
                    out.operation = op;
                } else {
                    errors.push(
                        "operation",
                        "INVALID_VALUE",
                        "operation must be one of: analyze, slug, cases, clean",
                    );
                }
            }
        }

        if let Some(flag) = bool_field(map, "deduplicate_lines", errors) {
            out.deduplicate_lines = flag;
        }

        out
    }
}
