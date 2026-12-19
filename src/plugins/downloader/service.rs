use std::collections::HashSet;

use axum::http::StatusCode;
use scraper::{Html, Selector};
use serde::Serialize;
use serde_json::Value;
use url::Url;

use crate::modules::error::{ApiError, ApiResult};
use crate::modules::state::AppState;
use crate::modules::upstream::{UpstreamError, MIN_FALLBACK_BUDGET};
use crate::modules::validation::FieldError;

use super::types::{ExtractQuery, TikTokQuery, UrlOnlyQuery};

#[derive(Debug, Serialize)]
pub(crate) struct TikTokResult {
    pub platform: &'static str,
    pub id: Option<String>,
    pub title: String,
    pub region: Option<String>,
    pub duration_secs: Option<u64>,
    pub cover: Option<String>,
    pub author: TikTokAuthor,
    pub media: TikTokMedia,
    pub stats: Option<TikTokStats>,
    pub source: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip)]
    pub degraded: bool,
    #[serde(skip)]
    pub upstream_status: Option<u16>,
}

#[derive(Debug, Serialize)]
pub(crate) struct TikTokAuthor {
    pub nickname: Option<String>,
    pub unique_id: Option<String>,
    pub avatar: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct TikTokMedia {
    pub video_no_watermark: Option<String>,
    pub video_hd: Option<String>,
    pub video_watermark: Option<String>,
    pub audio_mp3: Option<String>,
    pub images: Vec<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct TikTokStats {
    pub plays: u64,
    pub likes: u64,
    pub comments: u64,
    pub shares: u64,
}

#[derive(Debug, Serialize)]
pub(crate) struct YouTubeResult {
    pub platform: &'static str,
    pub video_id: String,
    pub title: String,
    pub channel: String,
    pub channel_url: Option<String>,
    pub watch_url: String,
    pub embed_url: String,
    pub duration_secs: Option<u64>,
    pub view_count: Option<u64>,
    pub is_live: Option<bool>,
    pub short_description: Option<String>,
    pub keywords: Vec<String>,
    pub thumbnails: YouTubeThumbnails,
    pub direct_formats: Vec<YouTubeFormat>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip)]
    pub degraded: bool,
    #[serde(skip)]
    pub upstream_status: Option<u16>,
}

#[derive(Debug, Serialize)]
pub(crate) struct YouTubeThumbnails {
    pub default: String,
    pub mq: String,
    pub hq: String,
    pub sd: String,
    pub maxres: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct YouTubeFormat {
    pub itag: u64,
    pub mime_type: String,
    pub quality_label: Option<String>,
    pub bitrate: Option<u64>,
    pub content_length: Option<String>,
    pub url: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct ExtractResult {
    pub kind: &'static str,
    pub initial_url: String,
    pub final_url: String,
    pub status: u16,
    pub content_type: Option<String>,
    pub content_length: Option<u64>,
    pub filename: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub site_name: Option<String>,
    pub canonical_url: Option<String>,
    pub og_image: Option<String>,
    pub og_video: Option<String>,
    pub media: ExtractedMedia,
    pub redirects: Vec<String>,
    #[serde(skip)]
    pub degraded: bool,
    #[serde(skip)]
    pub upstream_status: Option<u16>,
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct ExtractedMedia {
    pub videos: Vec<String>,
    pub audios: Vec<String>,
    pub images: Vec<String>,
    pub files: Vec<ExtractedFileLink>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ExtractedFileLink {
    pub url: String,
    pub extension: String,
    pub label: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ProbeResult {
    pub initial_url: String,
    pub final_url: String,
    pub status: u16,
    pub content_type: Option<String>,
    pub content_length: Option<u64>,
    pub filename: Option<String>,
    pub accept_ranges: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub redirects: Vec<String>,
    #[serde(skip)]
    pub degraded: bool,
    #[serde(skip)]
    pub upstream_status: Option<u16>,
}

fn bad_url_field(message: impl Into<String>) -> ApiError {
    ApiError::validation_fields_with(
        StatusCode::BAD_REQUEST,
        "INVALID_URL",
        "invalid url parameter",
        vec![FieldError::new("url", "INVALID_VALUE", message)],
    )
}

fn is_allowed_host(host: &str, suffixes: &[&str]) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    suffixes
        .iter()
        .any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")))
}

pub(crate) async fn tiktok(state: &AppState, query: &TikTokQuery) -> ApiResult<TikTokResult> {
    let parsed = state
        .upstream
        .validate_url(&query.url)
        .map_err(UpstreamError::into_api_error)?;
    let host = parsed.host_str().unwrap_or("");
    if !is_allowed_host(host, &["tiktok.com"]) {
        return Err(bad_url_field("url must be a tiktok.com link"));
    }

    let mut tikwm_url = Url::parse(&format!(
        "{}/api/",
        state.upstream.config().tikwm_base.trim_end_matches('/')
    ))
    .map_err(|e| ApiError::internal(format!("invalid tikwm base url: {e}")))?;
    tikwm_url
        .query_pairs_mut()
        .append_pair("url", parsed.as_str())
        .append_pair("hd", if query.hd { "1" } else { "0" });

    let deadline = state.upstream.deadline();
    let mut upstream_status = None;
    match state
        .upstream
        .get_json_deadline(tikwm_url.as_str(), deadline)
        .await
    {
        Ok(json) => {
            if json.get("code").and_then(Value::as_i64) == Some(0) {
                if let Some(data) = json.get("data") {
                    return Ok(parse_tikwm_data(data));
                }
            }
        }
        Err(err) => upstream_status = err.upstream_status(),
    }
    if !deadline.has_at_least(MIN_FALLBACK_BUDGET) {
        return Err(UpstreamError::Timeout.into_api_error());
    }

    // Fallback ke TikTok official oEmbed jika TikWM gagal/rate-limited.
    let mut oembed_url = Url::parse(&format!(
        "{}/oembed",
        state
            .upstream
            .config()
            .tiktok_oembed_base
            .trim_end_matches('/')
    ))
    .map_err(|e| ApiError::internal(format!("invalid tiktok oembed url: {e}")))?;
    oembed_url
        .query_pairs_mut()
        .append_pair("url", parsed.as_str());

    let oembed = state
        .upstream
        .get_json_deadline(oembed_url.as_str(), deadline)
        .await
        .map_err(UpstreamError::into_api_error)?;

    Ok(TikTokResult {
        platform: "tiktok",
        id: str_opt(&oembed, "embed_product_id"),
        title: str_opt(&oembed, "title").unwrap_or_else(|| "TikTok Video".to_string()),
        region: None,
        duration_secs: None,
        cover: str_opt(&oembed, "thumbnail_url"),
        author: TikTokAuthor {
            nickname: str_opt(&oembed, "author_name"),
            unique_id: str_opt(&oembed, "author_unique_id"),
            avatar: None,
        },
        media: TikTokMedia {
            video_no_watermark: None,
            video_hd: None,
            video_watermark: None,
            audio_mp3: None,
            images: Vec::new(),
        },
        stats: None,
        source: "tiktok-oembed-fallback",
        note: Some(
            "Upstream media stream tidak tersedia saat ini; menampilkan metadata resmi TikTok oEmbed."
                .to_string(),
        ),
        degraded: true,
        upstream_status,
    })
}

fn parse_tikwm_data(data: &Value) -> TikTokResult {
    let base_prefix = |path: Option<String>| -> Option<String> {
        let p = path?;
        if p.starts_with("http://") || p.starts_with("https://") {
            Some(p)
        } else if p.starts_with('/') {
            Some(format!("https://www.tikwm.com{p}"))
        } else {
            Some(p)
        }
    };

    let images = data
        .get("images")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let author_obj = data.get("author");
    let stats = Some(TikTokStats {
        plays: u64_or(data, "play_count"),
        likes: u64_or(data, "digg_count"),
        comments: u64_or(data, "comment_count"),
        shares: u64_or(data, "share_count"),
    });

    TikTokResult {
        platform: "tiktok",
        id: str_opt(data, "id"),
        title: str_opt(data, "title").unwrap_or_default(),
        region: str_opt(data, "region"),
        duration_secs: data.get("duration").and_then(Value::as_u64),
        cover: base_prefix(str_opt(data, "origin_cover").or_else(|| str_opt(data, "cover"))),
        author: TikTokAuthor {
            nickname: author_obj.and_then(|a| str_opt(a, "nickname")),
            unique_id: author_obj.and_then(|a| str_opt(a, "unique_id")),
            avatar: base_prefix(author_obj.and_then(|a| str_opt(a, "avatar"))),
        },
        media: TikTokMedia {
            video_no_watermark: base_prefix(str_opt(data, "play")),
            video_hd: base_prefix(str_opt(data, "hdplay")),
            video_watermark: base_prefix(str_opt(data, "wmplay")),
            audio_mp3: base_prefix(str_opt(data, "music")),
            images,
        },
        stats,
        source: "tikwm",
        note: None,
        degraded: false,
        upstream_status: None,
    }
}

pub(crate) fn extract_youtube_video_id(url: &Url) -> Option<String> {
    let host = url.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    let candidate = if host == "youtu.be" {
        url.path_segments()?.next()?.to_string()
    } else if is_allowed_host(&host, &["youtube.com", "youtube-nocookie.com"]) {
        if url.path() == "/watch" {
            url.query_pairs()
                .find(|(k, _)| k == "v")
                .map(|(_, v)| v.into_owned())?
        } else {
            let mut segs = url.path_segments()?;
            let first = segs.next()?;
            if matches!(first, "shorts" | "embed" | "live" | "v") {
                segs.next()?.to_string()
            } else {
                return None;
            }
        }
    } else {
        return None;
    };

    let clean = candidate.trim();
    if clean.len() == 11
        && clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        Some(clean.to_string())
    } else {
        None
    }
}

pub(crate) async fn youtube(state: &AppState, query: &UrlOnlyQuery) -> ApiResult<YouTubeResult> {
    let parsed = state
        .upstream
        .validate_url(&query.url)
        .map_err(UpstreamError::into_api_error)?;
    let video_id = extract_youtube_video_id(&parsed)
        .ok_or_else(|| bad_url_field("url must be a valid YouTube video/shorts/youtu.be link"))?;

    let canonical_watch = format!("https://www.youtube.com/watch?v={video_id}");
    let base = state.upstream.config().youtube_base.trim_end_matches('/');

    let mut oembed_url = Url::parse(&format!("{base}/oembed"))
        .map_err(|e| ApiError::internal(format!("invalid youtube base url: {e}")))?;
    oembed_url
        .query_pairs_mut()
        .append_pair("url", &canonical_watch)
        .append_pair("format", "json");

    let watch_fetch_url = format!("{base}/watch?v={video_id}&hl=en");

    let deadline = state.upstream.deadline();
    let (oembed_res, watch_res) = tokio::join!(
        state
            .upstream
            .get_json_deadline(oembed_url.as_str(), deadline),
        state
            .upstream
            .fetch_bytes_deadline(&watch_fetch_url, Some("text/html"), deadline)
    );

    let oembed = oembed_res.map_err(UpstreamError::into_api_error)?;
    let title = str_opt(&oembed, "title").unwrap_or_else(|| format!("YouTube {video_id}"));
    let channel = str_opt(&oembed, "author_name").unwrap_or_default();
    let channel_url = str_opt(&oembed, "author_url");

    let mut duration_secs = None;
    let mut view_count = None;
    let mut is_live = None;
    let mut short_description = None;
    let mut keywords = Vec::new();
    let mut direct_formats = Vec::new();
    let mut degraded = false;
    let mut upstream_status = None;
    match &watch_res {
        Ok(fetched) if !(200..300).contains(&fetched.status) => {
            degraded = true;
            upstream_status = Some(fetched.status);
        }
        Err(err) => {
            degraded = true;
            upstream_status = err.upstream_status();
        }
        _ => {}
    }

    if let Ok(fetched) = watch_res {
        let html_text = String::from_utf8_lossy(&fetched.body);
        if let Some(player) = extract_yt_player_response(&html_text) {
            if let Some(details) = player.get("videoDetails") {
                duration_secs = details
                    .get("lengthSeconds")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse::<u64>().ok());
                view_count = details
                    .get("viewCount")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse::<u64>().ok());
                is_live = details.get("isLiveContent").and_then(Value::as_bool);
                short_description = str_opt(details, "shortDescription");
                if let Some(arr) = details.get("keywords").and_then(Value::as_array) {
                    keywords = arr
                        .iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .take(15)
                        .collect();
                }
            }
            if let Some(streaming) = player.get("streamingData") {
                for key in ["formats", "adaptiveFormats"] {
                    if let Some(arr) = streaming.get(key).and_then(Value::as_array) {
                        for fmt in arr {
                            let Some(direct_url) = str_opt(fmt, "url") else {
                                continue;
                            };
                            let Some(itag) = fmt.get("itag").and_then(Value::as_u64) else {
                                continue;
                            };
                            direct_formats.push(YouTubeFormat {
                                itag,
                                mime_type: str_opt(fmt, "mimeType").unwrap_or_default(),
                                quality_label: str_opt(fmt, "qualityLabel"),
                                bitrate: fmt.get("bitrate").and_then(Value::as_u64),
                                content_length: str_opt(fmt, "contentLength"),
                                url: direct_url,
                            });
                        }
                    }
                }
            }
        }
    }

    if direct_formats.is_empty() {
        degraded = true;
    }
    let note = if direct_formats.is_empty() {
        Some(
            "YouTube saat ini hanya mengekspor metadata & thumbnail tanpa URL stream langsung (memerlukan dekripsi signature JS/yt-dlp)."
                .to_string(),
        )
    } else {
        None
    };

    Ok(YouTubeResult {
        platform: "youtube",
        video_id: video_id.clone(),
        title,
        channel,
        channel_url,
        watch_url: canonical_watch,
        embed_url: format!("https://www.youtube.com/embed/{video_id}"),
        duration_secs,
        view_count,
        is_live,
        short_description,
        keywords,
        thumbnails: YouTubeThumbnails {
            default: format!("https://i.ytimg.com/vi/{video_id}/default.jpg"),
            mq: format!("https://i.ytimg.com/vi/{video_id}/mqdefault.jpg"),
            hq: format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"),
            sd: format!("https://i.ytimg.com/vi/{video_id}/sddefault.jpg"),
            maxres: format!("https://i.ytimg.com/vi/{video_id}/maxresdefault.jpg"),
        },
        direct_formats,
        note,
        degraded,
        upstream_status,
    })
}

fn extract_yt_player_response(html: &str) -> Option<Value> {
    let marker = "ytInitialPlayerResponse = ";
    let idx = html.find(marker)?;
    let rest = &html[idx + marker.len()..];
    let start = rest.find('{')?;
    let slice = &rest[start..];
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (pos, ch) in slice.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    let json_str = &slice[..=pos];
                    return serde_json::from_str(json_str).ok();
                }
            }
            _ => {}
        }
    }
    None
}

pub(crate) async fn extract(state: &AppState, query: &ExtractQuery) -> ApiResult<ExtractResult> {
    let fetched = state
        .upstream
        .fetch_bytes(
            &query.url,
            Some("text/html,application/xhtml+xml,application/json;q=0.9,*/*;q=0.8"),
        )
        .await
        .map_err(UpstreamError::into_api_error)?;

    let content_type = fetched
        .headers
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string());
    let content_length = fetched
        .headers
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .or(Some(fetched.body.len() as u64));

    let filename = fetched
        .final_url
        .path_segments()
        .and_then(|mut segs| segs.next_back())
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.contains('.'))
        .map(str::to_string);

    let is_html = content_type.as_deref().is_some_and(|ct| {
        let lower = ct.to_ascii_lowercase();
        lower.contains("text/html") || lower.contains("application/xhtml")
    });

    if !is_html {
        let file_url = fetched.final_url.to_string();
        let mut media = ExtractedMedia::default();
        if let Some(ct) = content_type.as_deref() {
            let lower = ct.to_ascii_lowercase();
            if lower.starts_with("video/") {
                media.videos.push(file_url.clone());
            } else if lower.starts_with("audio/") {
                media.audios.push(file_url.clone());
            } else if lower.starts_with("image/") {
                media.images.push(file_url.clone());
            }
        }
        return Ok(ExtractResult {
            kind: "direct_file",
            initial_url: query.url.clone(),
            final_url: file_url,
            status: fetched.status,
            content_type,
            content_length,
            filename,
            title: None,
            description: None,
            site_name: None,
            canonical_url: None,
            og_image: None,
            og_video: None,
            media,
            redirects: fetched.redirects,
            degraded: !(200..300).contains(&fetched.status),
            upstream_status: (!(200..300).contains(&fetched.status)).then_some(fetched.status),
        });
    }

    let html = String::from_utf8_lossy(&fetched.body);
    let parsed = parse_html_media(&html, &fetched.final_url, query.max_links);

    Ok(ExtractResult {
        kind: "html_page",
        initial_url: query.url.clone(),
        final_url: fetched.final_url.to_string(),
        status: fetched.status,
        content_type,
        content_length,
        filename,
        title: parsed.title,
        description: parsed.description,
        site_name: parsed.site_name,
        canonical_url: parsed.canonical_url,
        og_image: parsed.og_image,
        og_video: parsed.og_video,
        media: parsed.media,
        redirects: fetched.redirects,
        degraded: !(200..300).contains(&fetched.status),
        upstream_status: (!(200..300).contains(&fetched.status)).then_some(fetched.status),
    })
}

struct ParsedHtml {
    title: Option<String>,
    description: Option<String>,
    site_name: Option<String>,
    canonical_url: Option<String>,
    og_image: Option<String>,
    og_video: Option<String>,
    media: ExtractedMedia,
}

fn parse_html_media(html: &str, base: &Url, max_links: usize) -> ParsedHtml {
    let doc = Html::parse_document(html);

    let title_sel = Selector::parse("title").expect("valid selector");
    let meta_sel = Selector::parse("meta").expect("valid selector");
    let link_sel = Selector::parse("link[rel]").expect("valid selector");
    let video_sel = Selector::parse("video[src], video source[src]").expect("valid selector");
    let audio_sel = Selector::parse("audio[src], audio source[src]").expect("valid selector");
    let img_sel = Selector::parse("img[src]").expect("valid selector");
    let a_sel = Selector::parse("a[href]").expect("valid selector");

    let mut title = doc
        .select(&title_sel)
        .next()
        .map(|el| el.text().collect::<String>().trim().to_string())
        .filter(|s| !s.is_empty());

    let mut description = None;
    let mut site_name = None;
    let mut og_image = None;
    let mut og_video = None;
    let mut og_audio = None;

    for el in doc.select(&meta_sel) {
        let key = el
            .value()
            .attr("property")
            .or_else(|| el.value().attr("name"))
            .map(str::to_ascii_lowercase);
        let content = el
            .value()
            .attr("content")
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let (Some(key), Some(content)) = (key, content) else {
            continue;
        };
        match key.as_str() {
            "og:title" | "twitter:title" if title.is_none() => title = Some(content.to_string()),
            "description" | "og:description" | "twitter:description" if description.is_none() => {
                description = Some(content.to_string())
            }
            "og:site_name" if site_name.is_none() => site_name = Some(content.to_string()),
            "og:image" | "twitter:image" if og_image.is_none() => {
                og_image = resolve_http_url(base, content)
            }
            "og:video" | "og:video:url" | "og:video:secure_url" if og_video.is_none() => {
                og_video = resolve_http_url(base, content)
            }
            "og:audio" | "og:audio:url" if og_audio.is_none() => {
                og_audio = resolve_http_url(base, content)
            }
            _ => {}
        }
    }

    let canonical_url = doc
        .select(&link_sel)
        .find(|el| {
            el.value()
                .attr("rel")
                .is_some_and(|r| r.eq_ignore_ascii_case("canonical"))
        })
        .and_then(|el| el.value().attr("href"))
        .and_then(|href| resolve_http_url(base, href));

    let mut media = ExtractedMedia::default();
    let mut seen_videos = HashSet::new();
    let mut seen_audios = HashSet::new();
    let mut seen_images = HashSet::new();
    let mut seen_files = HashSet::new();

    if let Some(v) = &og_video {
        if seen_videos.insert(v.clone()) {
            media.videos.push(v.clone());
        }
    }
    if let Some(a) = &og_audio {
        if seen_audios.insert(a.clone()) {
            media.audios.push(a.clone());
        }
    }
    if let Some(i) = &og_image {
        if seen_images.insert(i.clone()) {
            media.images.push(i.clone());
        }
    }

    for el in doc.select(&video_sel) {
        if media.videos.len() >= max_links {
            break;
        }
        if let Some(url) = el
            .value()
            .attr("src")
            .and_then(|s| resolve_http_url(base, s))
        {
            if seen_videos.insert(url.clone()) {
                media.videos.push(url);
            }
        }
    }

    for el in doc.select(&audio_sel) {
        if media.audios.len() >= max_links {
            break;
        }
        if let Some(url) = el
            .value()
            .attr("src")
            .and_then(|s| resolve_http_url(base, s))
        {
            if seen_audios.insert(url.clone()) {
                media.audios.push(url);
            }
        }
    }

    for el in doc.select(&img_sel) {
        if media.images.len() >= max_links {
            break;
        }
        if let Some(url) = el
            .value()
            .attr("src")
            .and_then(|s| resolve_http_url(base, s))
        {
            if seen_images.insert(url.clone()) {
                media.images.push(url);
            }
        }
    }

    const DOWNLOADABLE_EXTS: &[&str] = &[
        "mp4", "webm", "mkv", "mov", "m3u8", "mp3", "m4a", "ogg", "wav", "flac", "pdf", "zip",
        "tar", "gz", "7z", "rar", "apk", "png", "jpg", "jpeg", "webp", "gif", "svg", "csv", "json",
    ];

    for el in doc.select(&a_sel) {
        if media.files.len() >= max_links {
            break;
        }
        let Some(href) = el.value().attr("href") else {
            continue;
        };
        let Some(resolved) = resolve_http_url(base, href) else {
            continue;
        };
        let Ok(parsed) = Url::parse(&resolved) else {
            continue;
        };
        let ext = parsed
            .path_segments()
            .and_then(|mut s| s.next_back())
            .and_then(|seg| seg.rsplit_once('.'))
            .map(|(_, e)| e.to_ascii_lowercase());
        let Some(ext) = ext else {
            continue;
        };
        if !DOWNLOADABLE_EXTS.contains(&ext.as_str()) {
            continue;
        }
        if seen_files.insert(resolved.clone()) {
            let label = el
                .text()
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            media.files.push(ExtractedFileLink {
                url: resolved,
                extension: ext,
                label: if label.is_empty() { None } else { Some(label) },
            });
        }
    }

    ParsedHtml {
        title,
        description,
        site_name,
        canonical_url,
        og_image,
        og_video,
        media,
    }
}

fn resolve_http_url(base: &Url, raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("data:") || trimmed.starts_with("javascript:") {
        return None;
    }
    let joined = base.join(trimmed).ok()?;
    matches!(joined.scheme(), "http" | "https").then(|| joined.to_string())
}

pub(crate) async fn probe(state: &AppState, query: &UrlOnlyQuery) -> ApiResult<ProbeResult> {
    let probed = state
        .upstream
        .probe_url(&query.url)
        .await
        .map_err(UpstreamError::into_api_error)?;
    Ok(ProbeResult {
        initial_url: probed.initial_url,
        final_url: probed.final_url,
        status: probed.status,
        content_type: probed.content_type,
        content_length: probed.content_length,
        filename: probed.filename,
        accept_ranges: probed.accept_ranges,
        etag: probed.etag,
        last_modified: probed.last_modified,
        redirects: probed.redirects,
        degraded: probed.used_fallback || !(200..300).contains(&probed.status),
        upstream_status: probed
            .fallback_status
            .or_else(|| (!(200..300).contains(&probed.status)).then_some(probed.status)),
    })
}

fn str_opt(val: &Value, key: &str) -> Option<String> {
    val.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn u64_or(val: &Value, key: &str) -> u64 {
    val.get(key).and_then(Value::as_u64).unwrap_or(0)
}
