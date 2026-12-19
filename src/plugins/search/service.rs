use serde::Serialize;
use serde_json::Value;
use url::Url;

use crate::modules::error::{ApiError, ApiResult};
use crate::modules::state::AppState;
use crate::modules::upstream::{retry_after_header, UpstreamError};

use super::types::{
    BasicSearchQuery, DictionaryQuery, GitHubSearchQuery, MusicSearchQuery, WikipediaSearchQuery,
};

#[derive(Debug, Serialize)]
pub(crate) struct WikipediaSearchResult {
    pub query: String,
    pub lang: String,
    pub total_hits: u64,
    pub total: u64,
    pub items: Vec<WikipediaItem>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct WikipediaItem {
    pub title: String,
    pub page_id: u64,
    pub snippet: String,
    pub word_count: u64,
    pub timestamp: Option<String>,
    pub url: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct GitHubSearchResult {
    pub query: String,
    pub sort: String,
    pub total_count: u64,
    pub total: u64,
    pub items: Vec<GitHubRepoItem>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct GitHubRepoItem {
    pub full_name: String,
    pub description: Option<String>,
    pub html_url: String,
    pub homepage: Option<String>,
    pub language: Option<String>,
    pub stars: u64,
    pub forks: u64,
    pub open_issues: u64,
    pub license: Option<String>,
    pub topics: Vec<String>,
    pub updated_at: Option<String>,
    pub owner_login: Option<String>,
    pub owner_avatar: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct CratesSearchResult {
    pub query: String,
    pub total: u64,
    pub items: Vec<CrateItem>,
    pub crates: Vec<CrateItem>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct CrateItem {
    pub name: String,
    pub max_version: String,
    pub description: Option<String>,
    pub downloads: u64,
    pub recent_downloads: Option<u64>,
    pub repository: Option<String>,
    pub documentation: Option<String>,
    pub homepage: Option<String>,
    pub updated_at: Option<String>,
    pub crates_io_url: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct MusicSearchResult {
    pub query: String,
    pub media: String,
    pub total: usize,
    pub items: Vec<MusicTrack>,
    pub results: Vec<MusicTrack>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct MusicTrack {
    pub kind: Option<String>,
    pub track_name: String,
    pub artist_name: String,
    pub collection_name: Option<String>,
    pub genre: Option<String>,
    pub release_date: Option<String>,
    pub duration_ms: Option<u64>,
    pub preview_url: Option<String>,
    pub artwork_url: Option<String>,
    pub track_view_url: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct BookSearchResult {
    pub query: String,
    pub num_found: u64,
    pub total: u64,
    pub items: Vec<BookItem>,
    pub books: Vec<BookItem>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct BookItem {
    pub title: String,
    pub authors: Vec<String>,
    pub first_publish_year: Option<i64>,
    pub edition_count: Option<u64>,
    pub isbn: Option<String>,
    pub cover_url: Option<String>,
    pub url: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct DictionaryResult {
    pub word: String,
    pub phonetic: Option<String>,
    pub audio_url: Option<String>,
    pub source_urls: Vec<String>,
    pub meanings: Vec<DictionaryMeaning>,
}

#[derive(Debug, Serialize)]
pub(crate) struct DictionaryMeaning {
    pub part_of_speech: String,
    pub synonyms: Vec<String>,
    pub definitions: Vec<DictionaryDefinition>,
}

#[derive(Debug, Serialize)]
pub(crate) struct DictionaryDefinition {
    pub definition: String,
    pub example: Option<String>,
}

pub(crate) fn strip_html_tags_and_entities(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&quot;", "\"")
        .replace("&amp;", "&")
        .replace("&#039;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .trim()
        .to_string()
}

pub(crate) async fn wikipedia(
    state: &AppState,
    query: &WikipediaSearchQuery,
) -> ApiResult<WikipediaSearchResult> {
    let base = state.upstream.config().wikipedia_base(&query.lang);
    let mut url = Url::parse(&format!("{base}/w/api.php"))
        .map_err(|e| ApiError::internal(format!("invalid wikipedia base: {e}")))?;
    url.query_pairs_mut()
        .append_pair("action", "query")
        .append_pair("list", "search")
        .append_pair("srsearch", &query.q)
        .append_pair("srlimit", &query.limit.to_string())
        .append_pair("format", "json")
        .append_pair("utf8", "1");

    let json = state
        .upstream
        .get_json(url.as_str())
        .await
        .map_err(UpstreamError::into_api_error)?;

    let total_hits = json["query"]["searchinfo"]["totalhits"]
        .as_u64()
        .unwrap_or(0);
    let items = json["query"]["search"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|entry| {
                    let title = entry.get("title")?.as_str()?.to_string();
                    let page_id = entry.get("pageid")?.as_u64()?;
                    let snippet = entry
                        .get("snippet")
                        .and_then(Value::as_str)
                        .map(strip_html_tags_and_entities)
                        .unwrap_or_default();
                    let word_count = entry.get("wordcount").and_then(Value::as_u64).unwrap_or(0);
                    let timestamp = entry
                        .get("timestamp")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let article_slug = title.replace(' ', "_");
                    let article_url = format!(
                        "https://{}.wikipedia.org/wiki/{}",
                        query.lang,
                        url::form_urlencoded::byte_serialize(article_slug.as_bytes())
                            .collect::<String>()
                    );
                    Some(WikipediaItem {
                        title,
                        page_id,
                        snippet,
                        word_count,
                        timestamp,
                        url: article_url,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    Ok(WikipediaSearchResult {
        query: query.q.clone(),
        lang: query.lang.clone(),
        total_hits,
        total: total_hits,
        items,
    })
}

pub(crate) async fn github(
    state: &AppState,
    query: &GitHubSearchQuery,
) -> ApiResult<GitHubSearchResult> {
    let base = state
        .upstream
        .config()
        .github_api_base
        .trim_end_matches('/');
    let mut url = Url::parse(&format!("{base}/search/repositories"))
        .map_err(|e| ApiError::internal(format!("invalid github base: {e}")))?;
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("q", &query.q);
        pairs.append_pair("per_page", &query.limit.to_string());
        if query.sort != "best-match" {
            pairs.append_pair("sort", &query.sort);
        }
    }

    let json = state
        .upstream
        .get_json(url.as_str())
        .await
        .map_err(UpstreamError::into_api_error)?;

    let total_count = json["total_count"].as_u64().unwrap_or(0);
    let items = json["items"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|repo| {
                    let full_name = str_opt(repo, "full_name")?;
                    let html_url = str_opt(repo, "html_url")?;
                    let topics = repo
                        .get("topics")
                        .and_then(Value::as_array)
                        .map(|t| {
                            t.iter()
                                .filter_map(|v| v.as_str().map(str::to_string))
                                .take(8)
                                .collect()
                        })
                        .unwrap_or_default();
                    Some(GitHubRepoItem {
                        full_name,
                        description: str_opt(repo, "description"),
                        html_url,
                        homepage: str_opt(repo, "homepage"),
                        language: str_opt(repo, "language"),
                        stars: repo
                            .get("stargazers_count")
                            .and_then(Value::as_u64)
                            .unwrap_or(0),
                        forks: repo.get("forks_count").and_then(Value::as_u64).unwrap_or(0),
                        open_issues: repo
                            .get("open_issues_count")
                            .and_then(Value::as_u64)
                            .unwrap_or(0),
                        license: repo.get("license").and_then(|l| str_opt(l, "spdx_id")),
                        topics,
                        updated_at: str_opt(repo, "updated_at"),
                        owner_login: repo.get("owner").and_then(|o| str_opt(o, "login")),
                        owner_avatar: repo.get("owner").and_then(|o| str_opt(o, "avatar_url")),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    Ok(GitHubSearchResult {
        query: query.q.clone(),
        sort: query.sort.clone(),
        total_count,
        total: total_count,
        items,
    })
}

pub(crate) async fn crates(
    state: &AppState,
    query: &BasicSearchQuery,
) -> ApiResult<CratesSearchResult> {
    let base = state.upstream.config().crates_io_base.trim_end_matches('/');
    let mut url = Url::parse(&format!("{base}/api/v1/crates"))
        .map_err(|e| ApiError::internal(format!("invalid crates.io base: {e}")))?;
    url.query_pairs_mut()
        .append_pair("q", &query.q)
        .append_pair("per_page", &query.limit.to_string());

    let json = state
        .upstream
        .get_json(url.as_str())
        .await
        .map_err(UpstreamError::into_api_error)?;

    let total = json["meta"]["total"].as_u64().unwrap_or(0);
    let crates: Vec<CrateItem> = json["crates"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|c| {
                    let name = str_opt(c, "name")?;
                    let max_version = str_opt(c, "max_version").unwrap_or_default();
                    let crates_io_url = format!("https://crates.io/crates/{name}");
                    Some(CrateItem {
                        name,
                        max_version,
                        description: str_opt(c, "description"),
                        downloads: c.get("downloads").and_then(Value::as_u64).unwrap_or(0),
                        recent_downloads: c.get("recent_downloads").and_then(Value::as_u64),
                        repository: str_opt(c, "repository"),
                        documentation: str_opt(c, "documentation"),
                        homepage: str_opt(c, "homepage"),
                        updated_at: str_opt(c, "updated_at"),
                        crates_io_url,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    Ok(CratesSearchResult {
        query: query.q.clone(),
        total,
        items: crates.clone(),
        crates,
    })
}

pub(crate) async fn music(
    state: &AppState,
    query: &MusicSearchQuery,
) -> ApiResult<MusicSearchResult> {
    let base = state.upstream.config().itunes_base.trim_end_matches('/');
    let mut url = Url::parse(&format!("{base}/search"))
        .map_err(|e| ApiError::internal(format!("invalid itunes base: {e}")))?;
    url.query_pairs_mut()
        .append_pair("term", &query.q)
        .append_pair("media", &query.media)
        .append_pair("limit", &query.limit.to_string());

    let json = state
        .upstream
        .get_json(url.as_str())
        .await
        .map_err(UpstreamError::into_api_error)?;

    let results: Vec<MusicTrack> = json["results"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|entry| {
                    let track_name =
                        str_opt(entry, "trackName").or_else(|| str_opt(entry, "collectionName"))?;
                    let artist_name = str_opt(entry, "artistName").unwrap_or_default();
                    let artwork_url = str_opt(entry, "artworkUrl100")
                        .map(|u| u.replace("100x100bb", "300x300bb"));
                    Some(MusicTrack {
                        kind: str_opt(entry, "kind").or_else(|| str_opt(entry, "wrapperType")),
                        track_name,
                        artist_name,
                        collection_name: str_opt(entry, "collectionName"),
                        genre: str_opt(entry, "primaryGenreName"),
                        release_date: str_opt(entry, "releaseDate"),
                        duration_ms: entry.get("trackTimeMillis").and_then(Value::as_u64),
                        preview_url: str_opt(entry, "previewUrl"),
                        artwork_url,
                        track_view_url: str_opt(entry, "trackViewUrl")
                            .or_else(|| str_opt(entry, "collectionViewUrl")),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    Ok(MusicSearchResult {
        query: query.q.clone(),
        media: query.media.clone(),
        total: results.len(),
        items: results.clone(),
        results,
    })
}

pub(crate) async fn books(
    state: &AppState,
    query: &BasicSearchQuery,
) -> ApiResult<BookSearchResult> {
    let base = state
        .upstream
        .config()
        .openlibrary_base
        .trim_end_matches('/');
    let mut url = Url::parse(&format!("{base}/search.json"))
        .map_err(|e| ApiError::internal(format!("invalid openlibrary base: {e}")))?;
    url.query_pairs_mut()
        .append_pair("q", &query.q)
        .append_pair("limit", &query.limit.to_string());

    let json = state
        .upstream
        .get_json(url.as_str())
        .await
        .map_err(UpstreamError::into_api_error)?;

    let num_found = json["numFound"].as_u64().unwrap_or(0);
    let books: Vec<BookItem> = json["docs"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|doc| {
                    let title = str_opt(doc, "title")?;
                    let key = str_opt(doc, "key").unwrap_or_default();
                    let authors = doc
                        .get("author_name")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(|v| v.as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default();
                    let isbn = doc
                        .get("isbn")
                        .and_then(Value::as_array)
                        .and_then(|a| a.first())
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let cover_url = doc
                        .get("cover_i")
                        .and_then(Value::as_u64)
                        .map(|id| format!("https://covers.openlibrary.org/b/id/{id}-M.jpg"));
                    let book_url = if key.starts_with('/') {
                        format!("https://openlibrary.org{key}")
                    } else {
                        "https://openlibrary.org".to_string()
                    };
                    Some(BookItem {
                        title,
                        authors,
                        first_publish_year: doc.get("first_publish_year").and_then(Value::as_i64),
                        edition_count: doc.get("edition_count").and_then(Value::as_u64),
                        isbn,
                        cover_url,
                        url: book_url,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    Ok(BookSearchResult {
        query: query.q.clone(),
        num_found,
        total: num_found,
        items: books.clone(),
        books,
    })
}

pub(crate) async fn dictionary(
    state: &AppState,
    query: &DictionaryQuery,
) -> ApiResult<DictionaryResult> {
    let base = state
        .upstream
        .config()
        .dictionary_base
        .trim_end_matches('/');
    let encoded: String = url::form_urlencoded::byte_serialize(query.word.as_bytes()).collect();
    let url = format!("{base}/api/v2/entries/en/{encoded}");

    let fetched = state
        .upstream
        .fetch_bytes(&url, Some("application/json"))
        .await
        .map_err(UpstreamError::into_api_error)?;

    if fetched.status == 404 {
        return Err(ApiError::not_found(format!(
            "word {:?} not found in dictionary",
            query.word
        )));
    }
    if !(200..300).contains(&fetched.status) {
        return Err(UpstreamError::HttpStatus {
            status: fetched.status,
            body_preview: String::from_utf8_lossy(&fetched.body)
                .chars()
                .take(200)
                .collect(),
            retry_after: retry_after_header(&fetched.headers),
        }
        .into_api_error());
    }

    let json: Value = serde_json::from_slice(&fetched.body)
        .map_err(|e| UpstreamError::Parse(e.to_string()).into_api_error())?;

    let entry = json.as_array().and_then(|arr| arr.first()).ok_or_else(|| {
        UpstreamError::Parse("empty dictionary array".to_string()).into_api_error()
    })?;

    let word = str_opt(entry, "word").unwrap_or_else(|| query.word.clone());
    let mut phonetic = str_opt(entry, "phonetic");
    let mut audio_url = None;
    if let Some(phonetics) = entry.get("phonetics").and_then(Value::as_array) {
        for ph in phonetics {
            if phonetic.is_none() {
                phonetic = str_opt(ph, "text");
            }
            if audio_url.is_none() {
                audio_url = str_opt(ph, "audio");
            }
        }
    }

    let source_urls = entry
        .get("sourceUrls")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let meanings = entry
        .get("meanings")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|m| {
                    let pos = str_opt(m, "partOfSpeech")?;
                    let synonyms = m
                        .get("synonyms")
                        .and_then(Value::as_array)
                        .map(|s| {
                            s.iter()
                                .filter_map(|v| v.as_str().map(str::to_string))
                                .take(8)
                                .collect()
                        })
                        .unwrap_or_default();
                    let definitions = m
                        .get("definitions")
                        .and_then(Value::as_array)
                        .map(|defs| {
                            defs.iter()
                                .filter_map(|d| {
                                    Some(DictionaryDefinition {
                                        definition: str_opt(d, "definition")?,
                                        example: str_opt(d, "example"),
                                    })
                                })
                                .take(6)
                                .collect()
                        })
                        .unwrap_or_default();
                    Some(DictionaryMeaning {
                        part_of_speech: pos,
                        synonyms,
                        definitions,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    Ok(DictionaryResult {
        word,
        phonetic,
        audio_url,
        source_urls,
        meanings,
    })
}

fn str_opt(val: &Value, key: &str) -> Option<String> {
    val.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}
