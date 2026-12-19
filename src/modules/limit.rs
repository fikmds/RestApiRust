//! Batas sumber daya per instance aplikasi: rate limit token bucket,
//! konkurensi, timeout, dan batas body.
//!
//! Semua state (bucket per IP, semaphore) hidup di [`LimitState`] yang
//! dibuat sekali per `build_app*` dan dipasang sebagai state middleware
//! (`from_fn_with_state`), bukan static global: dua instance aplikasi
//! dalam satu proses (mis. test paralel) tidak saling memengaruhi.
//!
//! Rate limit: token bucket per IP per kelas request plus bucket global
//! (dan bucket global khusus write). Kapasitas bucket = limit per menit
//! (burst awal sebesar limit), refill `limit/60` token per detik.
//! Kelas request:
//! - `List`: persis `GET /api/items` (paling mahal: scan + paginasi).
//! - `Read`: GET/HEAD/OPTIONS/TRACE API lain.
//! - `Write`: method API lain (POST/PUT/PATCH/DELETE/...).
//!
//! Health (`/api/health`) dan semua path non-API (frontend/static)
//! bebas rate limit.
//!
//! Kunci IP: peer dari `ConnectInfo` secara default. Header
//! `X-Forwarded-For` hanya dipercaya bila peer ada di
//! `trusted_proxy_ips`; entri yang diambil adalah entri ke-`hops` dari
//! kanan, parsing ketat (satu entri rusak = abaikan seluruh header,
//! fallback ke peer). IPv6 dikelompokkan per /64, IPv4-mapped IPv6
//! dinormalisasi ke IPv4. Tanpa `ConnectInfo` (mis. test `oneshot`)
//! semua request berbagi bucket `unknown`.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderName, HeaderValue, Method};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::modules::error::ApiError;

/// Konfigurasi semua batas. Diisi dari environment oleh
/// [`crate::modules::config::Config::try_from_env`]; nilai default di
/// sini adalah default produksi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitConfig {
    pub rate_limit_enabled: bool,
    pub read_per_minute: u32,
    pub list_per_minute: u32,
    pub write_per_minute: u32,
    pub global_per_minute: u32,
    pub global_write_per_minute: u32,
    /// Peer yang boleh dipercaya header `X-Forwarded-For`-nya (IP persis,
    /// tanpa CIDR). Kosong = XFF selalu diabaikan.
    pub trusted_proxy_ips: Vec<IpAddr>,
    /// Jumlah proxy tepercaya di rantai XFF; entri ke-`hops` dari kanan
    /// adalah IP client. `0` berarti XFF tidak dipakai sama sekali.
    pub trust_proxy_hops: usize,
    pub max_body_bytes: usize,
    pub request_timeout_secs: u64,
    pub max_concurrent: usize,
    pub max_concurrent_per_ip: usize,
    pub max_concurrent_list: usize,
    /// Batas jumlah item di store (dipakai plugin items).
    pub max_items: usize,
    /// Batas atas `per_page` pagination (dipakai plugin items).
    pub max_per_page: usize,
    /// Batas jumlah IP yang dilacak bucket-nya; IP baru di atas batas
    /// berbagi bucket overflow bersama.
    pub max_tracked_ips: usize,
}

impl Default for LimitConfig {
    fn default() -> Self {
        Self {
            rate_limit_enabled: true,
            read_per_minute: 1200,
            list_per_minute: 300,
            write_per_minute: 60,
            global_per_minute: 6000,
            global_write_per_minute: 300,
            trusted_proxy_ips: Vec::new(),
            trust_proxy_hops: 1,
            max_body_bytes: 16 * 1024,
            request_timeout_secs: 10,
            max_concurrent: 32,
            max_concurrent_per_ip: 16,
            max_concurrent_list: 8,
            max_items: 10_000,
            max_per_page: 100,
            max_tracked_ips: 10_000,
        }
    }
}

impl LimitConfig {
    pub fn limit_for(&self, class: RateClass) -> u32 {
        match class {
            RateClass::Read => self.read_per_minute,
            RateClass::List => self.list_per_minute,
            RateClass::Write => self.write_per_minute,
        }
    }

    pub fn timeout_duration(&self) -> Duration {
        Duration::from_secs(self.request_timeout_secs)
    }

    /// Periksa rentang wajar semua nilai. Parsing environment sudah
    /// memeriksa per variabel dengan nama env di pesan error; fungsi ini
    /// untuk config yang dibangun manual. Nilai `0` pada limit rate /
    /// konkurensi sah secara semantik (menolak semua) dan tidak
    /// ditolak di sini.
    pub fn validate(&self) -> Result<(), String> {
        fn check(name: &str, value: u64, max: u64) -> Result<(), String> {
            if value > max {
                Err(format!("{name}={value} is out of range (max {max})"))
            } else {
                Ok(())
            }
        }
        check("read_per_minute", self.read_per_minute as u64, 1_000_000)?;
        check("list_per_minute", self.list_per_minute as u64, 1_000_000)?;
        check("write_per_minute", self.write_per_minute as u64, 1_000_000)?;
        check(
            "global_per_minute",
            self.global_per_minute as u64,
            1_000_000,
        )?;
        check(
            "global_write_per_minute",
            self.global_write_per_minute as u64,
            1_000_000,
        )?;
        check("trust_proxy_hops", self.trust_proxy_hops as u64, 10)?;
        check(
            "max_body_bytes",
            self.max_body_bytes as u64,
            16 * 1024 * 1024,
        )?;
        check("request_timeout_secs", self.request_timeout_secs, 3600)?;
        check("max_concurrent", self.max_concurrent as u64, 100_000)?;
        check(
            "max_concurrent_per_ip",
            self.max_concurrent_per_ip as u64,
            100_000,
        )?;
        check(
            "max_concurrent_list",
            self.max_concurrent_list as u64,
            100_000,
        )?;
        check("max_items", self.max_items as u64, 1_000_000)?;
        if self.max_per_page == 0 || self.max_per_page > 10_000 {
            return Err(format!(
                "max_per_page={} is out of range (1..=10000)",
                self.max_per_page
            ));
        }
        check("max_tracked_ips", self.max_tracked_ips as u64, 1_000_000)?;
        Ok(())
    }
}

/// Kelas rate limit satu request API.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateClass {
    Read,
    List,
    Write,
}

/// Apakah path termasuk API (`/api` persis atau di bawah `/api/`)?
pub fn is_api_path(path: &str) -> bool {
    path == "/api" || path.starts_with("/api/")
}

/// Klasifikasikan request; `None` berarti bebas rate limit
/// (non-API atau health check).
pub fn classify(method: &Method, path: &str) -> Option<RateClass> {
    if !is_api_path(path) || path == "/api/health" {
        return None;
    }
    if *method == Method::GET && path == "/api/items" {
        return Some(RateClass::List);
    }
    match *method {
        Method::GET | Method::HEAD | Method::OPTIONS | Method::TRACE => Some(RateClass::Read),
        _ => Some(RateClass::Write),
    }
}

/// Kunci bucket per client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IpKey {
    Ip(IpAddr),
    /// Tidak ada `ConnectInfo` (test in-process, dsb.).
    Unknown,
}

/// Normalisasi IPv4-mapped IPv6 (`::ffff:1.2.3.4`) menjadi IPv4.
pub fn normalize_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(v6),
        },
        v4 => v4,
    }
}

/// Kelompokkan IPv6 per /64 (64 bit terakhir dinolkan) supaya satu
/// pelanggan dengan banyak alamat dalam satu prefix tidak mendapat
/// bucket terpisah per alamat. IPv4 tidak diubah.
pub fn bucket_ip(ip: IpAddr) -> IpAddr {
    match normalize_ip(ip) {
        IpAddr::V6(v6) => {
            let segments = v6.segments();
            IpAddr::V6(Ipv6Addr::new(
                segments[0],
                segments[1],
                segments[2],
                segments[3],
                0,
                0,
                0,
                0,
            ))
        }
        v4 => v4,
    }
}

/// Tentukan kunci IP client dari request (lihat dokumentasi modul).
pub fn client_ip_key(request: &Request, config: &LimitConfig) -> IpKey {
    let Some(ConnectInfo(peer)) = request.extensions().get::<ConnectInfo<SocketAddr>>() else {
        return IpKey::Unknown;
    };
    let peer_ip = normalize_ip(peer.ip());

    if config.trust_proxy_hops == 0
        || !config
            .trusted_proxy_ips
            .iter()
            .any(|trusted| normalize_ip(*trusted) == peer_ip)
    {
        return IpKey::Ip(bucket_ip(peer_ip));
    }

    match forwarded_for_client(request, config.trust_proxy_hops) {
        Some(client) => IpKey::Ip(bucket_ip(client)),
        None => IpKey::Ip(bucket_ip(peer_ip)),
    }
}

/// Ambil IP client dari `X-Forwarded-For` dengan parsing ketat.
/// Mengembalikan `None` (fallback ke peer) bila header absen, ada entri
/// yang bukan IP valid, jumlah entri tidak masuk akal, atau entri lebih
/// sedikit dari `hops`.
fn forwarded_for_client(request: &Request, hops: usize) -> Option<IpAddr> {
    let mut entries: Vec<IpAddr> = Vec::new();
    for value in request.headers().get_all("x-forwarded-for") {
        let text = value.to_str().ok()?;
        for part in text.split(',') {
            let part = part.trim();
            if part.is_empty() {
                return None;
            }
            entries.push(part.parse::<IpAddr>().ok()?);
            if entries.len() > 32 {
                return None;
            }
        }
    }
    if entries.is_empty() || entries.len() < hops {
        return None;
    }
    Some(normalize_ip(entries[entries.len() - hops]))
}

// ---------------------------------------------------------------------------
// Token bucket
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Bucket {
    tokens: f64,
    updated: Instant,
}

impl Bucket {
    fn full(limit: u32, now: Instant) -> Self {
        Self {
            tokens: limit as f64,
            updated: now,
        }
    }

    fn refill(&mut self, limit: u32, now: Instant) {
        let elapsed = now.duration_since(self.updated).as_secs_f64();
        if elapsed > 0.0 {
            let rate = limit as f64 / 60.0;
            self.tokens = (self.tokens + elapsed * rate).min(limit as f64);
            self.updated = now;
        }
    }

    /// Detik sampai minimal satu token tersedia; 0 bila sudah ada.
    fn wait_seconds(&self, limit: u32) -> f64 {
        if self.tokens >= 1.0 {
            0.0
        } else if limit == 0 {
            60.0
        } else {
            (1.0 - self.tokens) / (limit as f64 / 60.0)
        }
    }

    /// Detik sampai bucket penuh lagi (untuk `X-RateLimit-Reset`).
    fn seconds_to_full(&self, limit: u32) -> f64 {
        if limit == 0 {
            60.0
        } else {
            ((limit as f64 - self.tokens).max(0.0)) / (limit as f64 / 60.0)
        }
    }
}

#[derive(Debug, Clone)]
struct IpBuckets {
    read: Bucket,
    list: Bucket,
    write: Bucket,
    last_seen: Instant,
}

impl IpBuckets {
    fn new(config: &LimitConfig, now: Instant) -> Self {
        Self {
            read: Bucket::full(config.read_per_minute, now),
            list: Bucket::full(config.list_per_minute, now),
            write: Bucket::full(config.write_per_minute, now),
            last_seen: now,
        }
    }

    fn bucket_mut(&mut self, class: RateClass) -> &mut Bucket {
        match class {
            RateClass::Read => &mut self.read,
            RateClass::List => &mut self.list,
            RateClass::Write => &mut self.write,
        }
    }
}

#[derive(Debug)]
struct RateState {
    ips: HashMap<IpAddr, IpBuckets>,
    unknown: IpBuckets,
    overflow: IpBuckets,
    global: Bucket,
    global_write: Bucket,
    last_sweep: Instant,
}

/// Hasil satu pemeriksaan rate limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateDecision {
    pub allowed: bool,
    /// Limit yang dilaporkan ke client: limit kelas per IP bila
    /// diizinkan; limit bucket yang paling mengikat bila ditolak.
    pub limit: u32,
    pub remaining: u32,
    pub retry_after_seconds: u64,
    /// Epoch detik saat bucket terkait penuh lagi.
    pub reset_epoch_seconds: u64,
}

/// Rate limiter token bucket; aman dipakai bersama (`Sync`) dan semua
/// state-nya per instance.
#[derive(Debug)]
pub struct RateLimiter {
    config: Arc<LimitConfig>,
    state: Mutex<RateState>,
}

impl RateLimiter {
    pub fn new(config: Arc<LimitConfig>) -> Self {
        let now = Instant::now();
        Self {
            state: Mutex::new(RateState {
                ips: HashMap::new(),
                unknown: IpBuckets::new(&config, now),
                overflow: IpBuckets::new(&config, now),
                global: Bucket::full(config.global_per_minute, now),
                global_write: Bucket::full(config.global_write_per_minute, now),
                last_sweep: now,
            }),
            config,
        }
    }

    /// Periksa (dan bila diizinkan, konsumsi) satu token untuk `key`
    /// pada `class`. Token hanya dikonsumsi bila bucket per-IP, global,
    /// dan (untuk write) global-write semuanya mengizinkan.
    pub fn check(&self, key: &IpKey, class: RateClass) -> RateDecision {
        let config = &self.config;
        let now = Instant::now();
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());

        // Sapu IP yang sudah lama tidak aktif secara berkala supaya map
        // tidak tumbuh tanpa batas.
        if now.duration_since(state.last_sweep) >= Duration::from_secs(60) {
            sweep(&mut state, now);
        }

        let class_limit = config.limit_for(class);

        // Tentukan bucket set yang dipakai sebelum meminjam mutably.
        #[derive(Clone, Copy)]
        enum Target {
            Unknown,
            Tracked(IpAddr),
            Overflow,
        }
        let target = match key {
            IpKey::Unknown => Target::Unknown,
            IpKey::Ip(ip) => {
                if state.ips.contains_key(ip) {
                    Target::Tracked(*ip)
                } else if state.ips.len() < config.max_tracked_ips {
                    state.ips.insert(*ip, IpBuckets::new(config, now));
                    Target::Tracked(*ip)
                } else {
                    // Cap tercapai: coba sapu dulu (maks. tiap 5 detik
                    // supaya banjir IP baru tidak memicu sweep O(n)
                    // terus-menerus), lalu overflow bersama.
                    if now.duration_since(state.last_sweep) >= Duration::from_secs(5) {
                        sweep(&mut state, now);
                    }
                    if state.ips.len() < config.max_tracked_ips {
                        state.ips.insert(*ip, IpBuckets::new(config, now));
                        Target::Tracked(*ip)
                    } else {
                        Target::Overflow
                    }
                }
            }
        };

        state.global.refill(config.global_per_minute, now);
        if class == RateClass::Write {
            state
                .global_write
                .refill(config.global_write_per_minute, now);
        }
        // Nilai bucket global disalin ke lokal supaya borrow bucket
        // per-IP di bawah tidak tumpang tindih dengan akses state lain.
        let global_wait = state.global.wait_seconds(config.global_per_minute);
        let global_to_full = state.global.seconds_to_full(config.global_per_minute);
        let global_write_wait = state
            .global_write
            .wait_seconds(config.global_write_per_minute);
        let global_write_to_full = state
            .global_write
            .seconds_to_full(config.global_write_per_minute);

        // Refill bucket per-IP dan salin nilainya ke lokal.
        let (ip_tokens, ip_wait, ip_to_full) = {
            let buckets = match target {
                Target::Unknown => &mut state.unknown,
                Target::Overflow => &mut state.overflow,
                Target::Tracked(ip) => state
                    .ips
                    .get_mut(&ip)
                    .expect("tracked bucket was just ensured"),
            };
            buckets.last_seen = now;
            let bucket = buckets.bucket_mut(class);
            bucket.refill(class_limit, now);
            (
                bucket.tokens,
                bucket.wait_seconds(class_limit),
                bucket.seconds_to_full(class_limit),
            )
        };

        // Kumpulkan kandidat penolakan: (wait, limit, seconds_to_full).
        // Bucket dengan wait terbesar adalah yang paling mengikat.
        let mut denial: Option<(f64, u32, f64)> = None;
        let mut consider = |wait: f64, limit: u32, to_full: f64| {
            if wait > 0.0 && denial.is_none_or(|(current, _, _)| wait > current) {
                denial = Some((wait, limit, to_full));
            }
        };
        consider(ip_wait, class_limit, ip_to_full);
        consider(global_wait, config.global_per_minute, global_to_full);
        if class == RateClass::Write {
            consider(
                global_write_wait,
                config.global_write_per_minute,
                global_write_to_full,
            );
        }

        let epoch_now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        if let Some((wait, limit, to_full)) = denial {
            return RateDecision {
                allowed: false,
                limit,
                remaining: 0,
                retry_after_seconds: wait.ceil().max(1.0) as u64,
                reset_epoch_seconds: epoch_now + to_full.ceil() as u64,
            };
        }

        // Semua bucket mengizinkan: konsumsi satu token dari masing-masing.
        {
            let buckets = match target {
                Target::Unknown => &mut state.unknown,
                Target::Overflow => &mut state.overflow,
                Target::Tracked(ip) => state
                    .ips
                    .get_mut(&ip)
                    .expect("tracked bucket was just ensured"),
            };
            buckets.bucket_mut(class).tokens -= 1.0;
        }
        state.global.tokens -= 1.0;
        if class == RateClass::Write {
            state.global_write.tokens -= 1.0;
        }

        let tokens_after = ip_tokens - 1.0;
        let to_full_after = if class_limit == 0 {
            60.0
        } else {
            ((class_limit as f64 - tokens_after).max(0.0)) / (class_limit as f64 / 60.0)
        };
        RateDecision {
            allowed: true,
            limit: class_limit,
            remaining: tokens_after.floor().max(0.0) as u32,
            retry_after_seconds: 0,
            reset_epoch_seconds: epoch_now + to_full_after.ceil() as u64,
        }
    }
}

fn sweep(state: &mut RateState, now: Instant) {
    state.last_sweep = now;
    state
        .ips
        .retain(|_, buckets| now.duration_since(buckets.last_seen) < Duration::from_secs(180));
}

// ---------------------------------------------------------------------------
// State + middleware
// ---------------------------------------------------------------------------

/// State bersama middleware limit: config, rate limiter, dan semaphore
/// konkurensi. Satu per instance aplikasi.
#[derive(Debug)]
pub struct LimitState {
    config: Arc<LimitConfig>,
    limiter: RateLimiter,
    global_semaphore: Arc<Semaphore>,
    list_semaphore: Arc<Semaphore>,
    per_ip_in_flight: Mutex<HashMap<IpKey, usize>>,
}

impl LimitState {
    pub fn new(config: Arc<LimitConfig>) -> Self {
        Self {
            limiter: RateLimiter::new(config.clone()),
            global_semaphore: Arc::new(Semaphore::new(config.max_concurrent)),
            list_semaphore: Arc::new(Semaphore::new(config.max_concurrent_list)),
            per_ip_in_flight: Mutex::new(HashMap::new()),
            config,
        }
    }

    pub fn config(&self) -> &LimitConfig {
        &self.config
    }
}

fn rate_limit_headers(response: &mut Response, decision: &RateDecision) {
    let headers = response.headers_mut();
    let pairs = [
        ("x-ratelimit-limit", decision.limit.to_string()),
        ("x-ratelimit-remaining", decision.remaining.to_string()),
        (
            "x-ratelimit-reset",
            decision.reset_epoch_seconds.to_string(),
        ),
    ];
    for (name, value) in pairs {
        if let Ok(value) = HeaderValue::from_str(&value) {
            headers.insert(HeaderName::from_static(name), value);
        }
    }
}

/// Middleware rate limit. Respons yang terlimit (diizinkan maupun 429)
/// membawa `X-RateLimit-Limit/Remaining/Reset`; 429 juga `Retry-After`
/// dan details `{retry_after_seconds, limit, window_seconds: 60}`.
pub async fn rate_limit(
    State(state): State<Arc<LimitState>>,
    request: Request,
    next: Next,
) -> Response {
    if !state.config.rate_limit_enabled {
        return next.run(request).await;
    }
    let Some(class) = classify(request.method(), request.uri().path()) else {
        return next.run(request).await;
    };
    let key = client_ip_key(&request, &state.config);
    let decision = state.limiter.check(&key, class);
    if !decision.allowed {
        return ApiError::rate_limited(
            decision.retry_after_seconds,
            decision.limit,
            decision.remaining,
            decision.reset_epoch_seconds,
        )
        .into_response();
    }
    let mut response = next.run(request).await;
    rate_limit_headers(&mut response, &decision);
    response
}

/// Penjaga hitungan konkurensi per IP; `Drop` mengurangi hitungan,
/// termasuk saat future request dibatalkan di tengah jalan.
struct PerIpGuard {
    state: Arc<LimitState>,
    key: IpKey,
}

impl Drop for PerIpGuard {
    fn drop(&mut self) {
        let mut in_flight = self
            .state
            .per_ip_in_flight
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        if let Some(count) = in_flight.get_mut(&self.key) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                in_flight.remove(&self.key);
            }
        }
    }
}

/// Middleware konkurensi API: global, per IP, dan khusus list
/// (`GET /api/items`). Semua `try_acquire`: penuh langsung 503
/// `SERVICE_BUSY` + `Retry-After: 1`, tidak mengantre. Path non-API
/// (frontend/static) tidak dibatasi di sini.
pub async fn concurrency_limit(
    State(state): State<Arc<LimitState>>,
    request: Request,
    next: Next,
) -> Response {
    if !is_api_path(request.uri().path()) {
        return next.run(request).await;
    }

    let _global_permit: OwnedSemaphorePermit =
        match state.global_semaphore.clone().try_acquire_owned() {
            Ok(permit) => permit,
            Err(_) => return ApiError::service_busy().into_response(),
        };

    let key = client_ip_key(&request, &state.config);
    let _per_ip_guard = {
        let mut in_flight = state
            .per_ip_in_flight
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let count = in_flight.get(&key).copied().unwrap_or(0);
        if count >= state.config.max_concurrent_per_ip {
            return ApiError::service_busy().into_response();
        }
        in_flight.insert(key, count + 1);
        PerIpGuard {
            state: state.clone(),
            key,
        }
    };

    let is_list = classify(request.method(), request.uri().path()) == Some(RateClass::List);
    let _list_permit: Option<OwnedSemaphorePermit> = if is_list {
        match state.list_semaphore.clone().try_acquire_owned() {
            Ok(permit) => Some(permit),
            Err(_) => return ApiError::service_busy().into_response(),
        }
    } else {
        None
    };

    next.run(request).await
}

/// Middleware timeout per request (semua path). Melewati batas ->
/// 504 `GATEWAY_TIMEOUT` envelope (server/gateway gagal menyelesaikan
/// request tepat waktu; 408 berarti client terlalu lama mengirim).
pub async fn request_timeout(
    State(state): State<Arc<LimitState>>,
    request: Request,
    next: Next,
) -> Response {
    match tokio::time::timeout(state.config.timeout_duration(), next.run(request)).await {
        Ok(response) => response,
        Err(_elapsed) => ApiError::gateway_timeout().into_response(),
    }
}

/// Tolak dini body write yang `Content-Length`-nya sudah melebihi batas
/// (413 sebelum body dibaca / handler jalan). Body chunked tanpa
/// Content-Length tetap dibatasi `DefaultBodyLimit` di extractor.
pub async fn body_limit_guard(
    State(state): State<Arc<LimitState>>,
    request: Request,
    next: Next,
) -> Response {
    let is_write = matches!(
        *request.method(),
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    );
    if is_write && is_api_path(request.uri().path()) {
        if let Some(length) = request
            .headers()
            .get(header::CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok())
        {
            if length > state.config.max_body_bytes as u64 {
                return ApiError::validation_fields_with(
                    axum::http::StatusCode::PAYLOAD_TOO_LARGE,
                    "PAYLOAD_TOO_LARGE",
                    "request body is too large",
                    vec![crate::modules::validation::FieldError::new(
                        "body",
                        "TOO_LONG",
                        format!(
                            "request body must be at most {} bytes",
                            state.config.max_body_bytes
                        ),
                    )],
                )
                .into_response();
            }
        }
    }
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;

    fn config_with(write: u32) -> Arc<LimitConfig> {
        Arc::new(LimitConfig {
            write_per_minute: write,
            ..LimitConfig::default()
        })
    }

    #[test]
    fn classify_classes_and_exemptions() {
        assert_eq!(classify(&Method::GET, "/api/items"), Some(RateClass::List));
        assert_eq!(
            classify(&Method::GET, "/api/items/1"),
            Some(RateClass::Read)
        );
        assert_eq!(classify(&Method::HEAD, "/api/items"), Some(RateClass::Read));
        assert_eq!(
            classify(&Method::POST, "/api/items"),
            Some(RateClass::Write)
        );
        assert_eq!(
            classify(&Method::DELETE, "/api/items/1"),
            Some(RateClass::Write)
        );
        assert_eq!(classify(&Method::GET, "/api/health"), None);
        assert_eq!(classify(&Method::GET, "/"), None);
        assert_eq!(classify(&Method::GET, "/assets/app.js"), None);
        assert_eq!(classify(&Method::GET, "/apix"), None);
    }

    #[test]
    fn bucket_allows_burst_then_denies_with_retry_after() {
        let limiter = RateLimiter::new(config_with(2));
        let key = IpKey::Ip("203.0.113.7".parse().unwrap());
        assert!(limiter.check(&key, RateClass::Write).allowed);
        let second = limiter.check(&key, RateClass::Write);
        assert!(second.allowed);
        assert_eq!(second.remaining, 0);
        let denied = limiter.check(&key, RateClass::Write);
        assert!(!denied.allowed);
        assert_eq!(denied.limit, 2);
        // Refill 2/60 token per detik: satu token butuh 30 detik.
        assert_eq!(denied.retry_after_seconds, 30);
        // IP lain tidak ikut terlimit.
        let other = IpKey::Ip("203.0.113.8".parse().unwrap());
        assert!(limiter.check(&other, RateClass::Write).allowed);
        // Kelas lain bucket-nya terpisah.
        assert!(limiter.check(&key, RateClass::Read).allowed);
    }

    #[test]
    fn global_bucket_binds_across_ips() {
        let config = Arc::new(LimitConfig {
            global_per_minute: 1,
            ..LimitConfig::default()
        });
        let limiter = RateLimiter::new(config);
        let a = IpKey::Ip("203.0.113.1".parse().unwrap());
        let b = IpKey::Ip("203.0.113.2".parse().unwrap());
        assert!(limiter.check(&a, RateClass::Read).allowed);
        let denied = limiter.check(&b, RateClass::Read);
        assert!(!denied.allowed);
        assert_eq!(denied.limit, 1);
    }

    #[test]
    fn tracked_ip_cap_uses_overflow_bucket() {
        let config = Arc::new(LimitConfig {
            write_per_minute: 1,
            max_tracked_ips: 1,
            ..LimitConfig::default()
        });
        let limiter = RateLimiter::new(config);
        let a = IpKey::Ip("203.0.113.1".parse().unwrap());
        let b = IpKey::Ip("203.0.113.2".parse().unwrap());
        let c = IpKey::Ip("203.0.113.3".parse().unwrap());
        assert!(limiter.check(&a, RateClass::Write).allowed);
        // b dan c berbagi overflow: token write overflow hanya 1.
        assert!(limiter.check(&b, RateClass::Write).allowed);
        assert!(!limiter.check(&c, RateClass::Write).allowed);
    }

    fn request_with_peer(peer: &str, xff: Option<&str>) -> Request {
        let mut builder = Request::builder().uri("/api/items");
        if let Some(xff) = xff {
            builder = builder.header("x-forwarded-for", xff);
        }
        let mut request = builder.body(Body::empty()).unwrap();
        request
            .extensions_mut()
            .insert(ConnectInfo(peer.parse::<SocketAddr>().unwrap()));
        request
    }

    #[test]
    fn xff_only_trusted_from_trusted_peer() {
        let config = LimitConfig {
            trusted_proxy_ips: vec!["10.0.0.1".parse().unwrap()],
            trust_proxy_hops: 1,
            ..LimitConfig::default()
        };
        // Peer tidak tepercaya: XFF diabaikan.
        let request = request_with_peer("203.0.113.9:1234", Some("198.51.100.1"));
        assert_eq!(
            client_ip_key(&request, &config),
            IpKey::Ip("203.0.113.9".parse().unwrap())
        );
        // Peer tepercaya, hops=1: entri kanan adalah client.
        let request = request_with_peer("10.0.0.1:1234", Some("198.51.100.1, 10.0.0.2"));
        assert_eq!(
            client_ip_key(&request, &config),
            IpKey::Ip("10.0.0.2".parse().unwrap())
        );
        // Entri rusak: fallback ke peer.
        let request = request_with_peer("10.0.0.1:1234", Some("bukan-ip"));
        assert_eq!(
            client_ip_key(&request, &config),
            IpKey::Ip("10.0.0.1".parse().unwrap())
        );
        // Tanpa ConnectInfo: unknown.
        let request = Request::builder()
            .uri("/api/items")
            .header("x-forwarded-for", "198.51.100.1")
            .body(Body::empty())
            .unwrap();
        assert_eq!(client_ip_key(&request, &config), IpKey::Unknown);
    }

    #[tokio::test]
    async fn request_timeout_answers_504_gateway_timeout() {
        use axum::body::to_bytes;
        use axum::middleware::from_fn_with_state;
        use axum::routing::get;
        use axum::Router;
        use tower::ServiceExt;

        // Handler sengaja lebih lambat dari timeout 0 detik supaya
        // hasilnya deterministik, bukan balapan scheduler.
        let state = Arc::new(LimitState::new(Arc::new(LimitConfig {
            request_timeout_secs: 0,
            ..LimitConfig::default()
        })));
        let app = Router::new()
            .route(
                "/slow",
                get(|| async {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    "selesai"
                }),
            )
            .layer(from_fn_with_state(state, request_timeout));
        let response = app
            .oneshot(Request::builder().uri("/slow").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::GATEWAY_TIMEOUT);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["error"]["code"], serde_json::json!("GATEWAY_TIMEOUT"));
    }

    #[test]
    fn ipv6_bucketed_per_64_and_v4_mapped_normalized() {
        assert_eq!(
            bucket_ip("2001:db8:1:2:3:4:5:6".parse().unwrap()),
            "2001:db8:1:2::".parse::<IpAddr>().unwrap()
        );
        assert_eq!(
            bucket_ip("::ffff:203.0.113.7".parse().unwrap()),
            "203.0.113.7".parse::<IpAddr>().unwrap()
        );
    }
}
