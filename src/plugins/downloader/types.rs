use crate::modules::validation::{
    check_query_keys, query_bool, query_int, query_trimmed_string, ValidateQuery, ValidationErrors,
};

pub(crate) const MAX_URL_LEN: usize = 2048;
pub(crate) const DEFAULT_MAX_LINKS: usize = 25;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TikTokQuery {
    pub url: String,
    pub hd: bool,
}

impl Default for TikTokQuery {
    fn default() -> Self {
        Self {
            url: String::new(),
            hd: true,
        }
    }
}

impl ValidateQuery for TikTokQuery {
    fn from_pairs(pairs: &[(String, String)], errors: &mut ValidationErrors) -> Self {
        let mut out = Self::default();
        check_query_keys(pairs, &["url", "hd"], errors);
        if let Some(url) = query_trimmed_string(pairs, "url", MAX_URL_LEN, true, errors) {
            out.url = url;
        }
        if let Some(hd) = query_bool(pairs, "hd", errors) {
            out.hd = hd;
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UrlOnlyQuery {
    pub url: String,
}

impl ValidateQuery for UrlOnlyQuery {
    fn from_pairs(pairs: &[(String, String)], errors: &mut ValidationErrors) -> Self {
        let mut out = Self::default();
        check_query_keys(pairs, &["url"], errors);
        if let Some(url) = query_trimmed_string(pairs, "url", MAX_URL_LEN, true, errors) {
            out.url = url;
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractQuery {
    pub url: String,
    pub max_links: usize,
}

impl Default for ExtractQuery {
    fn default() -> Self {
        Self {
            url: String::new(),
            max_links: DEFAULT_MAX_LINKS,
        }
    }
}

impl ValidateQuery for ExtractQuery {
    fn from_pairs(pairs: &[(String, String)], errors: &mut ValidationErrors) -> Self {
        let mut out = Self::default();
        check_query_keys(pairs, &["url", "max_links"], errors);
        if let Some(url) = query_trimmed_string(pairs, "url", MAX_URL_LEN, true, errors) {
            out.url = url;
        }
        if let Some(max_links) = query_int(pairs, "max_links", 1, 100, errors) {
            out.max_links = max_links as usize;
        }
        out
    }
}
