use rand::seq::SliceRandom;
use serde::Serialize;
use serde_json::Value;
use url::Url;

use crate::modules::error::ApiResult;
use crate::modules::state::AppState;
use crate::modules::upstream::{UpstreamDeadline, UpstreamError, MIN_FALLBACK_BUDGET};
use crate::plugins::search::service::strip_html_tags_and_entities;

use super::data::{CuratedFact, CURATED_FACTS, CURATED_QUOTES};
use super::types::{FactsSearchQuery, OnThisDayQuery, QuotesQuery, RandomFactQuery};

#[derive(Debug, Serialize)]
pub(crate) struct FactsSearchResult {
    pub query: String,
    pub lang: String,
    pub category: Option<String>,
    pub total_local: usize,
    pub total_wiki: usize,
    pub wiki_status: &'static str,
    pub total: usize,
    /// Gabungan kanonik local+wiki (objek apa adanya dari kedua array lama).
    pub items: Vec<Value>,
    pub local_facts: Vec<FactItem>,
    pub wiki_facts: Vec<WikiFactItem>,
    #[serde(skip)]
    pub degraded: bool,
    #[serde(skip)]
    pub upstream_status: Option<u16>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct FactItem {
    pub id: String,
    pub title: String,
    pub fact: String,
    pub category: String,
    pub lang: String,
    pub tags: Vec<String>,
    pub source: String,
    pub origin: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct WikiFactItem {
    pub title: String,
    pub extract: String,
    pub description: Option<String>,
    pub thumbnail: Option<String>,
    pub url: String,
    pub lang: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct RandomFactResult {
    pub id: String,
    pub title: String,
    pub fact: String,
    pub category: String,
    pub lang: String,
    pub source: String,
    pub source_url: Option<String>,
    pub origin: &'static str,
    #[serde(skip)]
    pub degraded: bool,
    #[serde(skip)]
    pub upstream_status: Option<u16>,
}

#[derive(Debug, Serialize)]
pub(crate) struct OnThisDayResult {
    pub month: u32,
    pub day: u32,
    pub kind: String,
    pub lang: String,
    pub total: usize,
    pub items: Vec<OnThisDayEntry>,
    pub entries: Vec<OnThisDayEntry>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct OnThisDayEntry {
    pub year: Option<i64>,
    pub text: String,
    pub pages: Vec<OnThisDayPage>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct OnThisDayPage {
    pub title: String,
    pub description: Option<String>,
    pub thumbnail: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct QuotesResult {
    pub query: Option<String>,
    pub lang: String,
    pub total: usize,
    pub items: Vec<QuoteItem>,
    pub quotes: Vec<QuoteItem>,
    #[serde(skip)]
    pub degraded: bool,
    #[serde(skip)]
    pub upstream_status: Option<u16>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct QuoteItem {
    pub text: String,
    pub author: String,
    pub lang: String,
    pub category: String,
    pub origin: &'static str,
}

fn to_fact_item(f: &CuratedFact) -> FactItem {
    FactItem {
        id: f.id.to_string(),
        title: f.title.to_string(),
        fact: f.fact.to_string(),
        category: f.category.to_string(),
        lang: f.lang.to_string(),
        tags: f.tags.iter().map(|t| (*t).to_string()).collect(),
        source: f.source.to_string(),
        origin: "curated",
    }
}

fn score_fact(f: &CuratedFact, tokens: &[String], full_needle: &str) -> u32 {
    let title = f.title.to_lowercase();
    let body = f.fact.to_lowercase();
    let cat = f.category.to_lowercase();

    let mut score = 0u32;
    if title.contains(full_needle) {
        score += 20;
    }
    if f.tags.iter().any(|t| t.eq_ignore_ascii_case(full_needle)) {
        score += 25;
    }
    if body.contains(full_needle) {
        score += 12;
    }
    if cat == full_needle {
        score += 10;
    }

    for tok in tokens {
        if f.tags.iter().any(|t| t.to_lowercase().contains(tok)) {
            score += 8;
        }
        if title.contains(tok) {
            score += 6;
        }
        if body.contains(tok) {
            score += 4;
        }
        if cat.contains(tok) {
            score += 3;
        }
    }
    score
}

pub(crate) async fn search(
    state: &AppState,
    query: &FactsSearchQuery,
) -> ApiResult<FactsSearchResult> {
    let needle = query.q.trim().to_lowercase();
    let tokens: Vec<String> = needle
        .split_whitespace()
        .filter(|s| s.len() >= 2)
        .map(str::to_string)
        .collect();

    let mut scored: Vec<(u32, &CuratedFact)> = CURATED_FACTS
        .iter()
        .filter(|f| query.lang == "all" || f.lang == query.lang)
        .filter(|f| {
            query
                .category
                .as_deref()
                .is_none_or(|c| f.category.eq_ignore_ascii_case(c))
        })
        .filter_map(|f| {
            let s = score_fact(f, &tokens, &needle);
            (s > 0).then_some((s, f))
        })
        .collect();

    scored.sort_by(|(sa, a), (sb, b)| sb.cmp(sa).then_with(|| a.id.cmp(b.id)));
    let local_facts: Vec<FactItem> = scored
        .into_iter()
        .take(query.limit)
        .map(|(_, f)| to_fact_item(f))
        .collect();

    let (wiki_facts, wiki_status, degraded, upstream_status) = if query.include_wiki {
        let wiki_lang = if query.lang == "en" { "en" } else { "id" };
        let deadline = state.upstream.deadline();
        match fetch_wiki_facts(state, &query.q, wiki_lang, query.limit.min(5), deadline).await {
            Ok((items, degraded, status)) => (items, "ok", degraded, status),
            Err(err) => (Vec::new(), "unavailable", true, err.upstream_status()),
        }
    } else {
        (Vec::new(), "skipped", false, None)
    };

    let total = local_facts.len() + wiki_facts.len();
    let mut items: Vec<Value> = local_facts
        .iter()
        .map(|f| serde_json::to_value(f).unwrap_or(Value::Null))
        .collect();
    items.extend(
        wiki_facts
            .iter()
            .map(|f| serde_json::to_value(f).unwrap_or(Value::Null)),
    );
    Ok(FactsSearchResult {
        query: query.q.clone(),
        lang: query.lang.clone(),
        category: query.category.clone(),
        total_local: local_facts.len(),
        total_wiki: wiki_facts.len(),
        wiki_status,
        total,
        items,
        local_facts,
        wiki_facts,
        degraded,
        upstream_status,
    })
}

async fn fetch_wiki_facts(
    state: &AppState,
    q: &str,
    lang: &str,
    max_items: usize,
    deadline: UpstreamDeadline,
) -> Result<(Vec<WikiFactItem>, bool, Option<u16>), UpstreamError> {
    let base = state.upstream.config().wikipedia_base(lang);
    let mut search_url = Url::parse(&format!("{base}/w/api.php"))
        .map_err(|e| UpstreamError::InvalidUrl(e.to_string()))?;
    search_url
        .query_pairs_mut()
        .append_pair("action", "query")
        .append_pair("list", "search")
        .append_pair("srsearch", q)
        .append_pair("srlimit", &max_items.to_string())
        .append_pair("format", "json")
        .append_pair("utf8", "1");

    let json = state
        .upstream
        .get_json_deadline(search_url.as_str(), deadline)
        .await?;
    let hits = json["query"]["search"]
        .as_array()
        .cloned()
        .unwrap_or_default();

    let mut out = Vec::new();
    let mut degraded = false;
    let mut upstream_status = None;
    for hit in hits.into_iter().take(3) {
        let Some(title) = hit.get("title").and_then(Value::as_str) else {
            continue;
        };
        let slug = title.replace(' ', "_");
        let encoded_slug: String = url::form_urlencoded::byte_serialize(slug.as_bytes()).collect();
        let summary_url = format!("{base}/api/rest_v1/page/summary/{encoded_slug}");

        // Summary hanya bila sisa budget cukup; selain itu snippet lokal.
        let summary = if deadline.has_at_least(MIN_FALLBACK_BUDGET) {
            state
                .upstream
                .get_json_deadline(&summary_url, deadline)
                .await
        } else {
            Err(UpstreamError::Timeout)
        };
        let summary_status = summary.as_ref().err().and_then(|e| e.upstream_status());
        if let Ok(sum) = summary {
            if let Some(extract) = sum.get("extract").and_then(Value::as_str) {
                let page_url = sum["content_urls"]["desktop"]["page"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("https://{lang}.wikipedia.org/wiki/{encoded_slug}"));
                out.push(WikiFactItem {
                    title: sum["title"].as_str().unwrap_or(title).to_string(),
                    extract: extract.to_string(),
                    description: sum["description"].as_str().map(str::to_string),
                    thumbnail: sum["thumbnail"]["source"].as_str().map(str::to_string),
                    url: page_url,
                    lang: lang.to_string(),
                });
                continue;
            }
        }

        degraded = true;
        if upstream_status.is_none() {
            upstream_status = summary_status;
        }
        let snippet = hit
            .get("snippet")
            .and_then(Value::as_str)
            .map(strip_html_tags_and_entities)
            .unwrap_or_default();
        if !snippet.is_empty() {
            out.push(WikiFactItem {
                title: title.to_string(),
                extract: snippet,
                description: None,
                thumbnail: None,
                url: format!("https://{lang}.wikipedia.org/wiki/{encoded_slug}"),
                lang: lang.to_string(),
            });
        }
    }

    Ok((out, degraded, upstream_status))
}

pub(crate) async fn random(
    state: &AppState,
    query: &RandomFactQuery,
) -> ApiResult<RandomFactResult> {
    let want_live = query.source == "live"
        || (query.source == "auto" && query.category.is_none() && query.lang == "en");

    let mut degraded = false;
    let mut upstream_status = None;
    if want_live {
        match fetch_live_random_fact(state, &query.lang).await {
            Ok(live) => return Ok(live),
            Err(err) => {
                if query.source == "live" {
                    return Err(err.into_api_error());
                }
                degraded = true;
                upstream_status = err.upstream_status();
            }
        }
    }

    let pool: Vec<&CuratedFact> = CURATED_FACTS
        .iter()
        .filter(|f| query.lang == "all" || f.lang == query.lang)
        .filter(|f| {
            query
                .category
                .as_deref()
                .is_none_or(|c| f.category.eq_ignore_ascii_case(c))
        })
        .collect();

    let picked = {
        let mut rng = rand::thread_rng();
        pool.choose(&mut rng)
            .copied()
            .or_else(|| CURATED_FACTS.choose(&mut rng))
            .expect("CURATED_FACTS is non-empty")
    };

    Ok(RandomFactResult {
        id: picked.id.to_string(),
        title: picked.title.to_string(),
        fact: picked.fact.to_string(),
        category: picked.category.to_string(),
        lang: picked.lang.to_string(),
        source: picked.source.to_string(),
        source_url: None,
        origin: "curated",
        degraded,
        upstream_status,
    })
}

async fn fetch_live_random_fact(
    state: &AppState,
    lang: &str,
) -> Result<RandomFactResult, UpstreamError> {
    if lang == "id" {
        let base = state.upstream.config().wikipedia_base("id");
        let url = format!("{base}/api/rest_v1/page/random/summary");
        let json = state.upstream.get_json(&url).await?;
        let title = json["title"]
            .as_str()
            .unwrap_or("Fakta Wikipedia")
            .to_string();
        let fact = json["extract"]
            .as_str()
            .ok_or_else(|| UpstreamError::Parse("missing extract".to_string()))?
            .to_string();
        let source_url = json["content_urls"]["desktop"]["page"]
            .as_str()
            .map(str::to_string);
        return Ok(RandomFactResult {
            id: format!("wiki-{}", json["pageid"].as_u64().unwrap_or(0)),
            title,
            fact,
            category: "ensiklopedia".to_string(),
            lang: "id".to_string(),
            source: "Wikipedia Indonesia".to_string(),
            source_url,
            origin: "live-wikipedia",
            degraded: false,
            upstream_status: None,
        });
    }

    let base = state
        .upstream
        .config()
        .uselessfacts_base
        .trim_end_matches('/');
    let url = format!("{base}/api/v2/facts/random?language=en");
    let json = state.upstream.get_json(&url).await?;
    let fact = json["text"]
        .as_str()
        .ok_or_else(|| UpstreamError::Parse("missing fact text".to_string()))?
        .to_string();
    Ok(RandomFactResult {
        id: json["id"].as_str().unwrap_or("live").to_string(),
        title: "Random Fun Fact".to_string(),
        fact,
        category: "unik".to_string(),
        lang: "en".to_string(),
        source: json["source"]
            .as_str()
            .unwrap_or("UselessFacts")
            .to_string(),
        source_url: json["source_url"].as_str().map(str::to_string),
        origin: "live-uselessfacts",
        degraded: false,
        upstream_status: None,
    })
}

pub(crate) async fn on_this_day(
    state: &AppState,
    query: &OnThisDayQuery,
) -> ApiResult<OnThisDayResult> {
    let base = state.upstream.config().wikipedia_base(&query.lang);
    let url = format!(
        "{base}/api/rest_v1/feed/onthisday/{}/{:02}/{:02}",
        query.kind, query.month, query.day
    );
    let json = state
        .upstream
        .get_json(&url)
        .await
        .map_err(UpstreamError::into_api_error)?;

    let list = json
        .get(&query.kind)
        .and_then(Value::as_array)
        .or_else(|| json.get("events").and_then(Value::as_array))
        .cloned()
        .unwrap_or_default();

    let entries: Vec<OnThisDayEntry> = list
        .into_iter()
        .take(query.limit)
        .filter_map(|item| {
            let text = item.get("text")?.as_str()?.to_string();
            let year = item.get("year").and_then(Value::as_i64);
            let pages = item
                .get("pages")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .take(3)
                        .filter_map(|p| {
                            Some(OnThisDayPage {
                                title: p
                                    .get("normalizedtitle")
                                    .or_else(|| p.get("title"))?
                                    .as_str()?
                                    .to_string(),
                                description: p
                                    .get("description")
                                    .and_then(Value::as_str)
                                    .map(str::to_string),
                                thumbnail: p["thumbnail"]["source"].as_str().map(str::to_string),
                                url: p["content_urls"]["desktop"]["page"]
                                    .as_str()
                                    .map(str::to_string),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(OnThisDayEntry { year, text, pages })
        })
        .collect();

    Ok(OnThisDayResult {
        month: query.month,
        day: query.day,
        kind: query.kind.clone(),
        lang: query.lang.clone(),
        total: entries.len(),
        items: entries.clone(),
        entries,
    })
}

pub(crate) async fn quotes(state: &AppState, query: &QuotesQuery) -> ApiResult<QuotesResult> {
    let needle = query.q.as_deref().map(str::to_lowercase);
    let mut results: Vec<QuoteItem> = CURATED_QUOTES
        .iter()
        .filter(|q| query.lang == "all" || q.lang == query.lang)
        .filter(|q| {
            needle.as_deref().is_none_or(|n| {
                q.text.to_lowercase().contains(n)
                    || q.author.to_lowercase().contains(n)
                    || q.category.to_lowercase().contains(n)
            })
        })
        .map(|q| QuoteItem {
            text: q.text.to_string(),
            author: q.author.to_string(),
            lang: q.lang.to_string(),
            category: q.category.to_string(),
            origin: "curated",
        })
        .collect();

    if needle.is_none() {
        let mut rng = rand::thread_rng();
        results.shuffle(&mut rng);
    }

    let mut degraded = false;
    let mut upstream_status = None;
    if needle.is_none() && query.lang != "id" && results.len() < query.limit {
        let url = format!(
            "{}/api/random",
            state.upstream.config().zenquotes_base.trim_end_matches('/')
        );
        match state.upstream.get_json(&url).await {
            Ok(json) => {
                if let Some(first) = json.as_array().and_then(|a| a.first()) {
                    if let (Some(text), Some(author)) = (first["q"].as_str(), first["a"].as_str()) {
                        results.insert(
                            0,
                            QuoteItem {
                                text: text.to_string(),
                                author: author.to_string(),
                                lang: "en".to_string(),
                                category: "inspirasi".to_string(),
                                origin: "live-zenquotes",
                            },
                        );
                    }
                }
            }
            Err(err) => {
                degraded = true;
                upstream_status = err.upstream_status();
            }
        }
    }

    results.truncate(query.limit);

    Ok(QuotesResult {
        query: query.q.clone(),
        lang: query.lang.clone(),
        total: results.len(),
        items: results.clone(),
        quotes: results,
        degraded,
        upstream_status,
    })
}
