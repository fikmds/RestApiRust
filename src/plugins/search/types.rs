use crate::modules::validation::{
    check_query_keys, query_int, query_trimmed_string, query_value, ValidateQuery, ValidationErrors,
};

pub(crate) const ALLOWED_WIKI_LANGS: &[&str] = &["id", "en", "ms", "ja", "es", "fr", "de"];
pub(crate) const ALLOWED_GITHUB_SORTS: &[&str] = &["best-match", "stars", "forks", "updated"];
pub(crate) const ALLOWED_ITUNES_MEDIA: &[&str] = &["music", "podcast", "musicvideo", "audiobook"];

fn parse_limit(pairs: &[(String, String)], default: usize, errors: &mut ValidationErrors) -> usize {
    query_int(pairs, "limit", 1, 25, errors)
        .map(|n| n as usize)
        .unwrap_or(default)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WikipediaSearchQuery {
    pub q: String,
    pub lang: String,
    pub limit: usize,
}

impl Default for WikipediaSearchQuery {
    fn default() -> Self {
        Self {
            q: String::new(),
            lang: "id".to_string(),
            limit: 10,
        }
    }
}

impl ValidateQuery for WikipediaSearchQuery {
    fn from_pairs(pairs: &[(String, String)], errors: &mut ValidationErrors) -> Self {
        let mut out = Self::default();
        check_query_keys(pairs, &["q", "lang", "limit"], errors);
        if let Some(q) = query_trimmed_string(pairs, "q", 120, true, errors) {
            out.q = q;
        }
        if let Some(raw_lang) = query_value(pairs, "lang") {
            let lang = raw_lang.trim().to_ascii_lowercase();
            if ALLOWED_WIKI_LANGS.contains(&lang.as_str()) {
                out.lang = lang;
            } else {
                errors.push(
                    "lang",
                    "INVALID_VALUE",
                    format!("lang must be one of: {}", ALLOWED_WIKI_LANGS.join(", ")),
                );
            }
        }
        out.limit = parse_limit(pairs, 10, errors);
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubSearchQuery {
    pub q: String,
    pub sort: String,
    pub limit: usize,
}

impl Default for GitHubSearchQuery {
    fn default() -> Self {
        Self {
            q: String::new(),
            sort: "best-match".to_string(),
            limit: 10,
        }
    }
}

impl ValidateQuery for GitHubSearchQuery {
    fn from_pairs(pairs: &[(String, String)], errors: &mut ValidationErrors) -> Self {
        let mut out = Self::default();
        check_query_keys(pairs, &["q", "sort", "limit"], errors);
        if let Some(q) = query_trimmed_string(pairs, "q", 120, true, errors) {
            out.q = q;
        }
        if let Some(raw_sort) = query_value(pairs, "sort") {
            let sort = raw_sort.trim().to_ascii_lowercase();
            if ALLOWED_GITHUB_SORTS.contains(&sort.as_str()) {
                out.sort = sort;
            } else {
                errors.push(
                    "sort",
                    "INVALID_VALUE",
                    format!("sort must be one of: {}", ALLOWED_GITHUB_SORTS.join(", ")),
                );
            }
        }
        out.limit = parse_limit(pairs, 10, errors);
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BasicSearchQuery {
    pub q: String,
    pub limit: usize,
}

impl Default for BasicSearchQuery {
    fn default() -> Self {
        Self {
            q: String::new(),
            limit: 10,
        }
    }
}

impl ValidateQuery for BasicSearchQuery {
    fn from_pairs(pairs: &[(String, String)], errors: &mut ValidationErrors) -> Self {
        let mut out = Self::default();
        check_query_keys(pairs, &["q", "limit"], errors);
        if let Some(q) = query_trimmed_string(pairs, "q", 120, true, errors) {
            out.q = q;
        }
        out.limit = parse_limit(pairs, 10, errors);
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicSearchQuery {
    pub q: String,
    pub media: String,
    pub limit: usize,
}

impl Default for MusicSearchQuery {
    fn default() -> Self {
        Self {
            q: String::new(),
            media: "music".to_string(),
            limit: 10,
        }
    }
}

impl ValidateQuery for MusicSearchQuery {
    fn from_pairs(pairs: &[(String, String)], errors: &mut ValidationErrors) -> Self {
        let mut out = Self::default();
        check_query_keys(pairs, &["q", "media", "limit"], errors);
        if let Some(q) = query_trimmed_string(pairs, "q", 120, true, errors) {
            out.q = q;
        }
        if let Some(raw_media) = query_value(pairs, "media") {
            let media = raw_media.trim().to_ascii_lowercase();
            if ALLOWED_ITUNES_MEDIA.contains(&media.as_str()) {
                out.media = match media.as_str() {
                    "musicvideo" => "musicVideo".to_string(),
                    other => other.to_string(),
                };
            } else {
                errors.push(
                    "media",
                    "INVALID_VALUE",
                    "media must be one of: music, podcast, musicVideo, audiobook",
                );
            }
        }
        out.limit = parse_limit(pairs, 10, errors);
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DictionaryQuery {
    pub word: String,
}

impl ValidateQuery for DictionaryQuery {
    fn from_pairs(pairs: &[(String, String)], errors: &mut ValidationErrors) -> Self {
        let mut out = Self::default();
        check_query_keys(pairs, &["word"], errors);
        if let Some(word) = query_trimmed_string(pairs, "word", 64, true, errors) {
            let valid = word
                .chars()
                .all(|c| c.is_alphabetic() || matches!(c, ' ' | '-' | '\''));
            if valid {
                out.word = word;
            } else {
                errors.push(
                    "word",
                    "INVALID_CHARACTERS",
                    "word may only contain letters, spaces, hyphens, or apostrophes",
                );
            }
        }
        out
    }
}
