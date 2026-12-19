//! Klien HTTP eksternal yang aman (anti-SSRF) untuk plugin multi-fungsi
//! (`downloader`, `search`, `facts`).
//!
//! Fitur keamanan:
//! - Hanya mengizinkan skema `http` dan `https`, tanpa kredensial di URL.
//! - Memblokir hostname lokal/internal (`localhost`, `*.local`, `*.internal`,
//!   metadata cloud) dan memverifikasi IP hasil DNS lewat [`reqwest::dns::Resolve`]
//!   kustom sehingga IP privat/loopback/link-local/CGNAT/multicast ditolak
//!   dan DNS pinning mencegah TOCTOU / DNS rebinding.
//! - Redirect ditangani manual (maks 5 hop) dengan validasi ulang URL & IP
//!   di setiap hop.
//! - Ukuran respons dibatasi streaming (`max_response_bytes`) agar respons
//!   raksasa dari upstream tidak menghabiskan memori.
//! - Mendukung `UpstreamConfig` agar integration test dapat mengarahkan base URL
//!   ke mock server lokal tanpa koneksi internet.

use std::error::Error as StdError;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::{HeaderMap, HeaderValue, LOCATION, RANGE, RETRY_AFTER, USER_AGENT};
use reqwest::redirect::Policy;
use reqwest::Client;
use serde_json::{json, Value};
use thiserror::Error;
use url::Url;

use crate::modules::error::ApiError;
use crate::modules::validation::FieldError;

pub const DEFAULT_UPSTREAM_TIMEOUT_MS: u64 = 7_500;
/// Budget total satu operasi upstream (redirect + fallback sekuensial),
/// di bawah timeout request global 10 detik.
pub const UPSTREAM_BUDGET_MS: u64 = 8_500;
/// Sisa budget minimum agar fallback sekuensial layak dimulai.
pub const MIN_FALLBACK_BUDGET: Duration = Duration::from_millis(750);

/// Deadline bersama untuk rangkaian panggilan upstream satu operasi.
#[derive(Debug, Clone, Copy)]
pub struct UpstreamDeadline {
    deadline: Instant,
}

impl UpstreamDeadline {
    pub fn remaining(&self) -> Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }
    pub fn has_at_least(&self, need: Duration) -> bool {
        self.remaining() >= need
    }
}

async fn within<T>(
    deadline: UpstreamDeadline,
    fut: impl Future<Output = Result<T, UpstreamError>>,
) -> Result<T, UpstreamError> {
    let remaining = deadline.remaining();
    if remaining.is_zero() {
        return Err(UpstreamError::Timeout);
    }
    tokio::time::timeout(remaining, fut)
        .await
        .map_err(|_| UpstreamError::Timeout)?
}

/// Nilai `Retry-After` upstream (detik atau HTTP-date), diteruskan apa adanya.
pub fn retry_after_header(headers: &HeaderMap) -> Option<String> {
    headers
        .get(RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty() && v.len() <= 128)
        .map(str::to_string)
}
pub const DEFAULT_MAX_FETCH_BYTES: usize = 2 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;
const DEFAULT_USER_AGENT: &str = "RestApiRust-AllInOne/0.1 (+https://github.com/restapirust)";

/// Konfigurasi endpoint upstream eksternal dan guard klien HTTP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpstreamConfig {
    pub timeout_ms: u64,
    pub max_response_bytes: usize,
    pub allow_private_urls: bool,
    pub tikwm_base: String,
    pub tiktok_oembed_base: String,
    pub youtube_base: String,
    /// Override untuk test offline; `None` = `https://{lang}.wikipedia.org`.
    pub wikipedia_base_override: Option<String>,
    pub github_api_base: String,
    pub crates_io_base: String,
    pub itunes_base: String,
    pub openlibrary_base: String,
    pub dictionary_base: String,
    pub uselessfacts_base: String,
    pub zenquotes_base: String,
}

impl Default for UpstreamConfig {
    fn default() -> Self {
        Self {
            timeout_ms: DEFAULT_UPSTREAM_TIMEOUT_MS,
            max_response_bytes: DEFAULT_MAX_FETCH_BYTES,
            allow_private_urls: false,
            tikwm_base: "https://www.tikwm.com".to_string(),
            tiktok_oembed_base: "https://www.tiktok.com".to_string(),
            youtube_base: "https://www.youtube.com".to_string(),
            wikipedia_base_override: None,
            github_api_base: "https://api.github.com".to_string(),
            crates_io_base: "https://crates.io".to_string(),
            itunes_base: "https://itunes.apple.com".to_string(),
            openlibrary_base: "https://openlibrary.org".to_string(),
            dictionary_base: "https://api.dictionaryapi.dev".to_string(),
            uselessfacts_base: "https://uselessfacts.jsph.pl".to_string(),
            zenquotes_base: "https://zenquotes.io".to_string(),
        }
    }
}

impl UpstreamConfig {
    pub fn wikipedia_base(&self, lang: &str) -> String {
        match &self.wikipedia_base_override {
            Some(base) => base.trim_end_matches('/').to_string(),
            None => format!("https://{lang}.wikipedia.org"),
        }
    }
}

#[derive(Debug, Error)]
pub enum UpstreamError {
    #[error("invalid url: {0}")]
    InvalidUrl(String),
    #[error("url blocked by security policy: {0}")]
    BlockedUrl(String),
    #[error("upstream request timed out")]
    Timeout,
    #[error("upstream returned status {status}")]
    HttpStatus {
        status: u16,
        body_preview: String,
        retry_after: Option<String>,
    },
    #[error("upstream response exceeds maximum size of {max_bytes} bytes")]
    TooLarge { max_bytes: usize },
    #[error("upstream request failed: {0}")]
    Network(String),
    #[error("failed to parse upstream response: {0}")]
    Parse(String),
}

impl UpstreamError {
    pub fn upstream_status(&self) -> Option<u16> {
        match self {
            UpstreamError::HttpStatus { status, .. } => Some(*status),
            _ => None,
        }
    }

    pub fn into_api_error(self) -> ApiError {
        match self {
            UpstreamError::InvalidUrl(msg) => ApiError::validation_fields_with(
                StatusCode::BAD_REQUEST,
                "INVALID_URL",
                "invalid url parameter",
                vec![FieldError::new("url", "INVALID_VALUE", msg)],
            ),
            UpstreamError::BlockedUrl(msg) => ApiError::validation_fields_with(
                StatusCode::UNPROCESSABLE_ENTITY,
                "URL_BLOCKED",
                "target url is not allowed",
                vec![FieldError::new("url", "FORBIDDEN_URL", msg)],
            ),
            UpstreamError::Timeout => ApiError::new(
                StatusCode::GATEWAY_TIMEOUT,
                "UPSTREAM_TIMEOUT",
                "upstream service timed out",
            ),
            UpstreamError::HttpStatus {
                status,
                body_preview,
                retry_after,
            } => {
                // Preview body hanya untuk log server, tidak ke client.
                tracing::warn!(upstream_status = status, preview = %body_preview, "upstream HTTP error");
                let (client_status, message) = if status == 429 {
                    (
                        StatusCode::TOO_MANY_REQUESTS,
                        "upstream service rate limit exceeded, retry later".to_string(),
                    )
                } else {
                    (
                        StatusCode::BAD_GATEWAY,
                        format!("upstream service returned HTTP {status}"),
                    )
                };
                let mut err = ApiError::new(client_status, "UPSTREAM_ERROR", message)
                    .with_details(json!({ "upstream_status": status }));
                if status == 429 {
                    if let Some(value) = retry_after {
                        err = err.with_header(axum::http::header::RETRY_AFTER, value);
                    }
                }
                err
            }
            UpstreamError::TooLarge { max_bytes } => ApiError::new(
                StatusCode::BAD_GATEWAY,
                "UPSTREAM_TOO_LARGE",
                format!("upstream response exceeded {max_bytes} bytes"),
            ),
            UpstreamError::Network(msg) => {
                tracing::warn!(error = %msg, "upstream network failure");
                ApiError::new(
                    StatusCode::BAD_GATEWAY,
                    "UPSTREAM_UNAVAILABLE",
                    "failed to reach upstream service",
                )
            }
            UpstreamError::Parse(msg) => {
                tracing::warn!(error = %msg, "upstream parse failure");
                ApiError::new(
                    StatusCode::BAD_GATEWAY,
                    "UPSTREAM_INVALID_RESPONSE",
                    "upstream service returned an unexpected response format",
                )
            }
        }
    }
}

/// Hasil fetch upstream yang sudah dibatasi ukuran dan redirect-nya.
#[derive(Debug, Clone)]
pub struct FetchedResponse {
    pub final_url: Url,
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
    pub redirects: Vec<String>,
}

/// Hasil probe header/redirect tanpa mengunduh seluruh isi file.
#[derive(Debug, Clone)]
pub struct ProbedResponse {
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
    /// `true` bila HEAD ditolak (405/501) dan GET Range dipakai.
    pub used_fallback: bool,
    /// Status HEAD yang memicu fallback, bila ada.
    pub fallback_status: Option<u16>,
}

/// Klien HTTP bersama dengan proteksi SSRF dan DNS pinning.
#[derive(Clone, Debug)]
pub struct UpstreamClient {
    config: Arc<UpstreamConfig>,
    client: Client,
}

impl UpstreamClient {
    pub fn new(config: Arc<UpstreamConfig>) -> Self {
        let resolver = Arc::new(SsrfSafeResolver {
            allow_private_urls: config.allow_private_urls,
        });
        let mut builder = Client::builder()
            .timeout(Duration::from_millis(config.timeout_ms))
            .connect_timeout(Duration::from_secs(4))
            .redirect(Policy::none())
            .dns_resolver(resolver);

        if let Some(pem_path) = std::env::var_os("SSL_CERT_FILE") {
            if let Ok(pem_bytes) = std::fs::read(&pem_path) {
                if let Ok(certs) = reqwest::Certificate::from_pem_bundle(&pem_bytes) {
                    for cert in certs {
                        builder = builder.add_root_certificate(cert);
                    }
                }
            }
        }

        let client = builder
            .build()
            .expect("upstream reqwest client must build with valid defaults");

        Self { config, client }
    }

    pub fn config(&self) -> &UpstreamConfig {
        &self.config
    }

    /// Deadline operasi baru: min(8,5 dtk, timeout per-request + 1 dtk).
    pub fn deadline(&self) -> UpstreamDeadline {
        let budget_ms = UPSTREAM_BUDGET_MS.min(self.config.timeout_ms.saturating_add(1_000));
        UpstreamDeadline {
            deadline: Instant::now() + Duration::from_millis(budget_ms.max(1)),
        }
    }

    /// Validasi dan parse URL publik sebelum mengirim request.
    pub fn validate_url(&self, raw: &str) -> Result<Url, UpstreamError> {
        validate_target_url(raw, self.config.allow_private_urls)
    }

    /// Ambil JSON dari endpoint upstream terpercaya (juga dicek SSRF oleh resolver).
    pub async fn get_json(&self, url: &str) -> Result<Value, UpstreamError> {
        self.get_json_deadline(url, self.deadline()).await
    }

    pub async fn get_json_deadline(
        &self,
        url: &str,
        deadline: UpstreamDeadline,
    ) -> Result<Value, UpstreamError> {
        let fetched = self.fetch_bytes_deadline(url, None, deadline).await?;
        if !(200..300).contains(&fetched.status) {
            let preview = String::from_utf8_lossy(&fetched.body)
                .chars()
                .take(200)
                .collect();
            return Err(UpstreamError::HttpStatus {
                status: fetched.status,
                body_preview: preview,
                retry_after: retry_after_header(&fetched.headers),
            });
        }
        serde_json::from_slice(&fetched.body)
            .map_err(|err| UpstreamError::Parse(format!("invalid JSON from upstream: {err}")))
    }

    /// Ambil HTML/bytes dengan mengikuti redirect secara manual dan batas ukuran.
    pub async fn fetch_bytes(
        &self,
        raw_url: &str,
        extra_accept: Option<&str>,
    ) -> Result<FetchedResponse, UpstreamError> {
        self.fetch_bytes_deadline(raw_url, extra_accept, self.deadline())
            .await
    }

    pub async fn fetch_bytes_deadline(
        &self,
        raw_url: &str,
        extra_accept: Option<&str>,
        deadline: UpstreamDeadline,
    ) -> Result<FetchedResponse, UpstreamError> {
        let mut current = self.validate_url(raw_url)?;
        let mut redirects = Vec::new();

        for _hop in 0..=MAX_REDIRECTS {
            let mut req = self
                .client
                .get(current.clone())
                .header(USER_AGENT, DEFAULT_USER_AGENT);
            if let Some(accept) = extra_accept {
                if let Ok(val) = HeaderValue::from_str(accept) {
                    req = req.header(reqwest::header::ACCEPT, val);
                }
            }

            let mut resp = within(deadline, async {
                req.send().await.map_err(map_reqwest_error)
            })
            .await?;
            let status = resp.status();

            if status.is_redirection() {
                let Some(loc) = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok()) else {
                    return Err(UpstreamError::HttpStatus {
                        status: status.as_u16(),
                        body_preview: "redirect without location header".to_string(),
                        retry_after: retry_after_header(resp.headers()),
                    });
                };
                if redirects.len() >= MAX_REDIRECTS {
                    return Err(UpstreamError::Network("too many redirects".to_string()));
                }
                let next = current
                    .join(loc)
                    .map_err(|e| UpstreamError::InvalidUrl(format!("invalid redirect url: {e}")))?;
                validate_parsed_url(&next, self.config.allow_private_urls)?;
                redirects.push(next.to_string());
                current = next;
                continue;
            }

            let headers = resp.headers().clone();
            if let Some(len) = resp.content_length() {
                if len as usize > self.config.max_response_bytes {
                    return Err(UpstreamError::TooLarge {
                        max_bytes: self.config.max_response_bytes,
                    });
                }
            }

            let mut buf = Vec::new();
            while let Some(chunk) = within(deadline, async {
                resp.chunk().await.map_err(map_reqwest_error)
            })
            .await?
            {
                if buf.len() + chunk.len() > self.config.max_response_bytes {
                    return Err(UpstreamError::TooLarge {
                        max_bytes: self.config.max_response_bytes,
                    });
                }
                buf.extend_from_slice(&chunk);
            }

            return Ok(FetchedResponse {
                final_url: current,
                status: status.as_u16(),
                headers,
                body: buf,
                redirects,
            });
        }

        Err(UpstreamError::Network("too many redirects".to_string()))
    }

    /// Inspeksi header/ukuran/filename URL via HEAD (fallback GET Range 0-0 bila 405/501).
    pub async fn probe_url(&self, raw_url: &str) -> Result<ProbedResponse, UpstreamError> {
        self.probe_url_deadline(raw_url, self.deadline()).await
    }

    pub async fn probe_url_deadline(
        &self,
        raw_url: &str,
        deadline: UpstreamDeadline,
    ) -> Result<ProbedResponse, UpstreamError> {
        let initial = self.validate_url(raw_url)?;
        let initial_str = initial.to_string();
        let mut current = initial;
        let mut redirects = Vec::new();
        let mut fallback_status: Option<u16> = None;

        for _hop in 0..=MAX_REDIRECTS {
            let head_req = self
                .client
                .head(current.clone())
                .header(USER_AGENT, DEFAULT_USER_AGENT);
            let mut resp = within(deadline, async {
                head_req.send().await.map_err(map_reqwest_error)
            })
            .await?;

            if resp.status() == reqwest::StatusCode::METHOD_NOT_ALLOWED
                || resp.status() == reqwest::StatusCode::NOT_IMPLEMENTED
            {
                fallback_status = Some(resp.status().as_u16());
                if !deadline.has_at_least(MIN_FALLBACK_BUDGET) {
                    return Err(UpstreamError::Timeout);
                }
                let range_req = self
                    .client
                    .get(current.clone())
                    .header(USER_AGENT, DEFAULT_USER_AGENT)
                    .header(RANGE, "bytes=0-0");
                resp = within(deadline, async {
                    range_req.send().await.map_err(map_reqwest_error)
                })
                .await?;
            }

            let status = resp.status();
            if status.is_redirection() {
                let Some(loc) = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok()) else {
                    break;
                };
                if redirects.len() >= MAX_REDIRECTS {
                    return Err(UpstreamError::Network("too many redirects".to_string()));
                }
                let next = current
                    .join(loc)
                    .map_err(|e| UpstreamError::InvalidUrl(format!("invalid redirect url: {e}")))?;
                validate_parsed_url(&next, self.config.allow_private_urls)?;
                redirects.push(next.to_string());
                current = next;
                continue;
            }

            let headers = resp.headers();
            let content_type = header_str(headers, reqwest::header::CONTENT_TYPE);
            let content_length = parse_probe_length(headers);
            let filename = parse_filename(headers, &current);
            let accept_ranges = header_str(headers, reqwest::header::ACCEPT_RANGES);
            let etag = header_str(headers, reqwest::header::ETAG);
            let last_modified = header_str(headers, reqwest::header::LAST_MODIFIED);

            return Ok(ProbedResponse {
                initial_url: initial_str,
                final_url: current.to_string(),
                status: status.as_u16(),
                content_type,
                content_length,
                filename,
                accept_ranges,
                etag,
                last_modified,
                redirects,
                used_fallback: fallback_status.is_some(),
                fallback_status,
            });
        }

        Err(UpstreamError::Network("too many redirects".to_string()))
    }
}

fn header_str(headers: &HeaderMap, name: reqwest::header::HeaderName) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn parse_probe_length(headers: &HeaderMap) -> Option<u64> {
    if let Some(range) = header_str(headers, reqwest::header::CONTENT_RANGE) {
        if let Some((_, total)) = range.rsplit_once('/') {
            if let Ok(len) = total.trim().parse::<u64>() {
                return Some(len);
            }
        }
    }
    header_str(headers, reqwest::header::CONTENT_LENGTH).and_then(|v| v.parse::<u64>().ok())
}

fn parse_filename(headers: &HeaderMap, url: &Url) -> Option<String> {
    if let Some(disp) = header_str(headers, reqwest::header::CONTENT_DISPOSITION) {
        for part in disp.split(';') {
            let trimmed = part.trim();
            if let Some(val) = trimmed
                .strip_prefix("filename*=")
                .or_else(|| trimmed.strip_prefix("FILENAME*="))
            {
                let clean = val
                    .split("''")
                    .nth(1)
                    .unwrap_or(val)
                    .trim_matches('"')
                    .trim();
                if !clean.is_empty() {
                    return Some(clean.to_string());
                }
            }
            if let Some(val) = trimmed
                .strip_prefix("filename=")
                .or_else(|| trimmed.strip_prefix("FILENAME="))
            {
                let clean = val.trim_matches('"').trim();
                if !clean.is_empty() {
                    return Some(clean.to_string());
                }
            }
        }
    }

    url.path_segments()
        .and_then(|mut segments| segments.next_back())
        .map(str::trim)
        .filter(|seg| !seg.is_empty() && seg.contains('.'))
        .map(str::to_string)
}

fn map_reqwest_error(err: reqwest::Error) -> UpstreamError {
    if err.is_timeout() {
        return UpstreamError::Timeout;
    }
    let text = err.to_string();
    if text.contains("blocked by SSRF policy") {
        return UpstreamError::BlockedUrl("target resolved to a non-public IP address".to_string());
    }
    UpstreamError::Network(text)
}

// ---------------------------------------------------------------------------
// Validasi URL & IP publik (SSRF protection)
// ---------------------------------------------------------------------------

pub fn validate_target_url(raw: &str, allow_private: bool) -> Result<Url, UpstreamError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(UpstreamError::InvalidUrl(
            "url must not be empty".to_string(),
        ));
    }
    if trimmed.len() > 2048 {
        return Err(UpstreamError::InvalidUrl(
            "url must be at most 2048 characters".to_string(),
        ));
    }
    let url = Url::parse(trimmed)
        .map_err(|err| UpstreamError::InvalidUrl(format!("invalid URL: {err}")))?;
    validate_parsed_url(&url, allow_private)?;
    Ok(url)
}

fn validate_parsed_url(url: &Url, allow_private: bool) -> Result<(), UpstreamError> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(UpstreamError::BlockedUrl(
            "only http and https schemes are allowed".to_string(),
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(UpstreamError::BlockedUrl(
            "credentials inside URL are not allowed".to_string(),
        ));
    }
    let Some(host) = url.host_str() else {
        return Err(UpstreamError::InvalidUrl(
            "url must include a host".to_string(),
        ));
    };
    if allow_private {
        return Ok(());
    }

    let lower = host.trim_end_matches('.').to_ascii_lowercase();
    if lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower.ends_with(".internal")
        || lower.ends_with(".arpa")
        || lower == "metadata.google.internal"
    {
        return Err(UpstreamError::BlockedUrl(format!(
            "host {host:?} is not allowed"
        )));
    }

    let unbracketed = lower
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(&lower);
    if let Ok(ip) = unbracketed.parse::<IpAddr>() {
        if !is_globally_routable_ip(ip) {
            return Err(UpstreamError::BlockedUrl(format!(
                "IP address {ip} is private or non-routable"
            )));
        }
    }

    Ok(())
}

/// Pastikan IP adalah alamat publik yang boleh diakses keluar (menolak
/// loopback, privat RFC1918, link-local, CGNAT, ULA IPv6, multicast, dst.).
pub fn is_globally_routable_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_public_v4(mapped);
            }
            if v6.is_unspecified() || v6.is_loopback() || v6.is_multicast() {
                return false;
            }
            let segs = v6.segments();
            // Unique local fc00::/7
            if (segs[0] & 0xfe00) == 0xfc00 {
                return false;
            }
            // Link-local fe80::/10
            if (segs[0] & 0xffc0) == 0xfe80 {
                return false;
            }
            // Documentation 2001:db8::/32
            if segs[0] == 0x2001 && segs[1] == 0x0db8 {
                return false;
            }
            true
        }
    }
}

fn is_public_v4(v4: Ipv4Addr) -> bool {
    if v4.is_unspecified()
        || v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_multicast()
        || v4.is_broadcast()
        || v4.is_documentation()
    {
        return false;
    }
    let octets = v4.octets();
    // 100.64.0.0/10 (Carrier-grade NAT / shared address space)
    if octets[0] == 100 && (64..=127).contains(&octets[1]) {
        return false;
    }
    // 192.0.0.0/24 (IETF protocol assignments)
    if octets[0] == 192 && octets[1] == 0 && octets[2] == 0 {
        return false;
    }
    // 198.18.0.0/15 (Benchmarking)
    if octets[0] == 198 && (18..=19).contains(&octets[1]) {
        return false;
    }
    // 240.0.0.0/4 (Reserved / future use)
    if octets[0] >= 240 {
        return false;
    }
    true
}

#[derive(Debug)]
struct SsrfSafeResolver {
    allow_private_urls: bool,
}

#[derive(Debug, Error)]
#[error("connection blocked by SSRF policy: {0}")]
struct SsrfResolverError(String);

impl Resolve for SsrfSafeResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let allow_private = self.allow_private_urls;
        let host = name.as_str().to_string();
        Box::pin(async move {
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|err| Box::new(err) as Box<dyn StdError + Send + Sync>)?
                .collect();

            if addrs.is_empty() {
                return Err(Box::new(SsrfResolverError(format!(
                    "no addresses resolved for {host}"
                ))) as Box<dyn StdError + Send + Sync>);
            }

            if !allow_private {
                for addr in &addrs {
                    if !is_globally_routable_ip(addr.ip()) {
                        return Err(Box::new(SsrfResolverError(format!(
                            "host {host} resolved to non-public IP {}",
                            addr.ip()
                        )))
                            as Box<dyn StdError + Send + Sync>);
                    }
                }
            }

            let iter: Addrs = Box::new(addrs.into_iter());
            Ok(iter)
        })
            as Pin<Box<dyn Future<Output = Result<Addrs, Box<dyn StdError + Send + Sync>>> + Send>>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_private_and_non_http_urls() {
        for bad in [
            "file:///etc/passwd",
            "ftp://example.com/file.zip",
            "http://user:pass@example.com/",
            "http://localhost:3000/api",
            "http://127.0.0.1/admin",
            "http://10.0.0.1/",
            "http://192.168.1.1/",
            "http://169.254.169.254/latest/meta-data/",
            "http://[::1]:8080/",
            "http://[::ffff:127.0.0.1]/",
            "http://100.64.0.1/",
            "https://metadata.google.internal/",
        ] {
            assert!(
                matches!(
                    validate_target_url(bad, false),
                    Err(UpstreamError::BlockedUrl(_))
                ),
                "expected BlockedUrl for {bad}"
            );
        }
    }

    #[test]
    fn accepts_public_http_and_https_urls() {
        for good in [
            "https://www.tiktok.com/@user/video/123",
            "https://example.com/path?a=1",
            "http://93.184.216.34/test",
        ] {
            assert!(
                validate_target_url(good, false).is_ok(),
                "expected Ok for {good}"
            );
        }
    }

    #[test]
    fn allow_private_urls_permits_localhost_for_tests() {
        assert!(validate_target_url("http://127.0.0.1:8080/test", true).is_ok());
        // Tetap blokir skema non-http(s) dan kredensial di URL.
        assert!(validate_target_url("file:///etc/passwd", true).is_err());
        assert!(validate_target_url("http://u:p@127.0.0.1:8080/", true).is_err());
    }
}
