use chrono::{Datelike, Utc};

use crate::modules::validation::{
    check_query_keys, query_bool, query_int, query_trimmed_string, query_value, ValidateQuery,
    ValidationErrors,
};

pub(crate) const ALLOWED_LANGS: &[&str] = &["all", "id", "en"];
pub(crate) const ALLOWED_CATEGORIES: &[&str] =
    &["sains", "sejarah", "teknologi", "alam", "budaya", "unik"];
pub(crate) const ALLOWED_SOURCES: &[&str] = &["auto", "curated", "live"];
pub(crate) const ALLOWED_ONTHISDAY_KINDS: &[&str] = &["events", "births", "deaths", "holidays"];

fn parse_lang(
    pairs: &[(String, String)],
    allowed: &[&str],
    default: &str,
    errors: &mut ValidationErrors,
) -> String {
    match query_value(pairs, "lang") {
        Some(raw) => {
            let lang = raw.trim().to_ascii_lowercase();
            if allowed.contains(&lang.as_str()) {
                lang
            } else {
                errors.push(
                    "lang",
                    "INVALID_VALUE",
                    format!("lang must be one of: {}", allowed.join(", ")),
                );
                default.to_string()
            }
        }
        None => default.to_string(),
    }
}

fn parse_category(pairs: &[(String, String)], errors: &mut ValidationErrors) -> Option<String> {
    let raw = query_value(pairs, "category")?;
    let cat = raw.trim().to_ascii_lowercase();
    if cat.is_empty() {
        return None;
    }
    if ALLOWED_CATEGORIES.contains(&cat.as_str()) {
        Some(cat)
    } else {
        errors.push(
            "category",
            "INVALID_VALUE",
            format!("category must be one of: {}", ALLOWED_CATEGORIES.join(", ")),
        );
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactsSearchQuery {
    pub q: String,
    pub lang: String,
    pub category: Option<String>,
    pub include_wiki: bool,
    pub limit: usize,
}

impl Default for FactsSearchQuery {
    fn default() -> Self {
        Self {
            q: String::new(),
            lang: "all".to_string(),
            category: None,
            include_wiki: true,
            limit: 10,
        }
    }
}

impl ValidateQuery for FactsSearchQuery {
    fn from_pairs(pairs: &[(String, String)], errors: &mut ValidationErrors) -> Self {
        let mut out = Self::default();
        check_query_keys(
            pairs,
            &["q", "lang", "category", "include_wiki", "limit"],
            errors,
        );
        if let Some(q) = query_trimmed_string(pairs, "q", 120, true, errors) {
            out.q = q;
        }
        out.lang = parse_lang(pairs, ALLOWED_LANGS, "all", errors);
        out.category = parse_category(pairs, errors);
        if let Some(include_wiki) = query_bool(pairs, "include_wiki", errors) {
            out.include_wiki = include_wiki;
        }
        if let Some(limit) = query_int(pairs, "limit", 1, 30, errors) {
            out.limit = limit as usize;
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RandomFactQuery {
    pub lang: String,
    pub category: Option<String>,
    pub source: String,
}

impl Default for RandomFactQuery {
    fn default() -> Self {
        Self {
            lang: "id".to_string(),
            category: None,
            source: "auto".to_string(),
        }
    }
}

impl ValidateQuery for RandomFactQuery {
    fn from_pairs(pairs: &[(String, String)], errors: &mut ValidationErrors) -> Self {
        let mut out = Self::default();
        check_query_keys(pairs, &["lang", "category", "source"], errors);
        out.lang = parse_lang(pairs, ALLOWED_LANGS, "id", errors);
        out.category = parse_category(pairs, errors);
        if let Some(raw_src) = query_value(pairs, "source") {
            let src = raw_src.trim().to_ascii_lowercase();
            if ALLOWED_SOURCES.contains(&src.as_str()) {
                out.source = src;
            } else {
                errors.push(
                    "source",
                    "INVALID_VALUE",
                    "source must be one of: auto, curated, live",
                );
            }
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnThisDayQuery {
    pub month: u32,
    pub day: u32,
    pub kind: String,
    pub lang: String,
    pub limit: usize,
}

impl Default for OnThisDayQuery {
    fn default() -> Self {
        let today = Utc::now().date_naive();
        Self {
            month: today.month(),
            day: today.day(),
            kind: "events".to_string(),
            lang: "en".to_string(),
            limit: 10,
        }
    }
}

impl ValidateQuery for OnThisDayQuery {
    fn from_pairs(pairs: &[(String, String)], errors: &mut ValidationErrors) -> Self {
        let mut out = Self::default();
        check_query_keys(pairs, &["month", "day", "kind", "lang", "limit"], errors);

        let month_opt = query_int(pairs, "month", 1, 12, errors).map(|m| m as u32);
        let day_opt = query_int(pairs, "day", 1, 31, errors).map(|d| d as u32);
        if let Some(m) = month_opt {
            out.month = m;
        }
        if let Some(d) = day_opt {
            out.day = d;
        }

        let max_day = match out.month {
            2 => 29,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        if out.day > max_day {
            errors.push(
                "day",
                "OUT_OF_RANGE",
                format!("day {} is invalid for month {}", out.day, out.month),
            );
        }

        if let Some(raw_kind) = query_value(pairs, "kind") {
            let kind = raw_kind.trim().to_ascii_lowercase();
            if ALLOWED_ONTHISDAY_KINDS.contains(&kind.as_str()) {
                out.kind = kind;
            } else {
                errors.push(
                    "kind",
                    "INVALID_VALUE",
                    format!(
                        "kind must be one of: {}",
                        ALLOWED_ONTHISDAY_KINDS.join(", ")
                    ),
                );
            }
        }
        out.lang = parse_lang(pairs, &["en", "id"], "en", errors);
        if let Some(limit) = query_int(pairs, "limit", 1, 25, errors) {
            out.limit = limit as usize;
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuotesQuery {
    pub q: Option<String>,
    pub lang: String,
    pub limit: usize,
}

impl Default for QuotesQuery {
    fn default() -> Self {
        Self {
            q: None,
            lang: "all".to_string(),
            limit: 5,
        }
    }
}

impl ValidateQuery for QuotesQuery {
    fn from_pairs(pairs: &[(String, String)], errors: &mut ValidationErrors) -> Self {
        let mut out = Self::default();
        check_query_keys(pairs, &["q", "lang", "limit"], errors);
        out.q = query_trimmed_string(pairs, "q", 100, false, errors);
        out.lang = parse_lang(pairs, ALLOWED_LANGS, "all", errors);
        if let Some(limit) = query_int(pairs, "limit", 1, 20, errors) {
            out.limit = limit as usize;
        }
        out
    }
}
