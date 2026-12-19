//! Konfigurasi server dari environment variable.
//!
//! `HOST` (default `127.0.0.1`) harus alamat IP atau literal
//! `localhost`; `PORT` (default `3000`) bilangan 0..=65535 (0 = OS
//! memilih port bebas). `STATIC_DIR` menunjuk direktori hasil build
//! frontend; kosong berarti cari otomatis (lihat
//! [`crate::modules::frontend`]).
//!
//! Batas-batas di [`LimitConfig`] dibaca dari env berikut (default =
//! default [`LimitConfig`]):
//! `RATE_LIMIT_ENABLED`, `RATE_LIMIT_READ_PER_MINUTE`,
//! `RATE_LIMIT_LIST_PER_MINUTE`, `RATE_LIMIT_WRITE_PER_MINUTE`,
//! `RATE_LIMIT_GLOBAL_PER_MINUTE`, `RATE_LIMIT_GLOBAL_WRITE_PER_MINUTE`,
//! `TRUSTED_PROXY_IPS` (daftar IP dipisah koma, kosong = tidak ada),
//! `TRUST_PROXY_HOPS`, `LIMIT_MAX_BODY_BYTES`,
//! `LIMIT_REQUEST_TIMEOUT_SECS`, `LIMIT_MAX_CONCURRENT`,
//! `LIMIT_MAX_CONCURRENT_PER_IP`, `LIMIT_MAX_CONCURRENT_LIST`,
//! `LIMIT_MAX_ITEMS`, `LIMIT_MAX_PER_PAGE`, `LIMIT_MAX_TRACKED_IPS`.
//!
//! `CORS_ALLOWED_ORIGINS` adalah daftar origin dipisah koma, default
//! `*` (semua origin, tanpa credentials). Origin spesifik berbentuk
//! `http://host[:port]` / `https://host[:port]` tanpa path dan dicocokkan
//! persis; `*` tidak boleh dicampur origin spesifik.
//!
//! Pola fail-fast: variabel yang diset tapi tidak valid (bukan angka,
//! di luar rentang wajar, IP rusak, boolean tidak dikenal, origin CORS
//! rusak) adalah error startup, tidak diam-diam diganti default.
//! Variabel yang tidak diset atau kosong memakai default.

use std::env;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use thiserror::Error;

pub use crate::modules::limit::LimitConfig;
pub use crate::modules::upstream::UpstreamConfig;

pub const DEFAULT_HOST: &str = "127.0.0.1";
pub const DEFAULT_PORT: u16 = 3000;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("invalid HOST {0:?}: expected an IP address or \"localhost\"")]
    InvalidHost(String),
    #[error("invalid PORT {0:?}: expected an integer in 0..=65535")]
    InvalidPort(String),
    #[error("invalid {name} {value:?}: {reason}")]
    InvalidEnv {
        name: String,
        value: String,
        reason: String,
    },
}

fn invalid_env(name: &str, value: &str, reason: impl Into<String>) -> ConfigError {
    ConfigError::InvalidEnv {
        name: name.to_string(),
        value: value.to_string(),
        reason: reason.into(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub host: String,
    pub port: u16,
    /// Direktori static frontend dari `STATIC_DIR`; `None` = cari
    /// otomatis `frontend/dist` relatif CWD lalu ancestor exe.
    pub static_dir: Option<String>,
    /// Origin yang diizinkan CORS; default `["*"]` (tanpa credentials).
    /// Nilai dinormalisasi/didupikasi saat router dibangun; nilai tidak
    /// valid menggagalkan startup.
    pub cors_allowed_origins: Vec<String>,
    pub limits: LimitConfig,
    pub upstream: UpstreamConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            host: DEFAULT_HOST.to_string(),
            port: DEFAULT_PORT,
            static_dir: None,
            cors_allowed_origins: vec!["*".to_string()],
            limits: LimitConfig::default(),
            upstream: UpstreamConfig::default(),
        }
    }
}

impl Config {
    /// Buat config tervalidasi dari host/port eksplisit; field lain
    /// default.
    pub fn new(host: impl Into<String>, port: u16) -> Result<Self, ConfigError> {
        let host = host.into();
        let host = host.trim().to_string();
        parse_host(&host)?;
        Ok(Self {
            host,
            port,
            ..Self::default()
        })
    }

    /// Baca konfigurasi dari environment, fallback ke default bila
    /// variabel tidak diset.
    ///
    /// Panik dengan pesan jelas bila nilai yang diset tidak valid:
    /// config salah adalah kesalahan startup, lebih baik gagal cepat
    /// daripada diam-diam jalan dengan batas yang tidak dimaksud. Untuk
    /// versi yang mengembalikan error, pakai [`Config::try_from_env`].
    pub fn from_env() -> Self {
        Self::try_from_env().unwrap_or_else(|err| panic!("invalid configuration: {err}"))
    }

    /// Seperti [`Config::from_env`], tapi mengembalikan
    /// `Err(ConfigError)` alih-alih panik.
    pub fn try_from_env() -> Result<Self, ConfigError> {
        let host = match env::var("HOST") {
            Ok(value) if !value.trim().is_empty() => value.trim().to_string(),
            _ => DEFAULT_HOST.to_string(),
        };
        parse_host(&host)?;

        let port = match env::var("PORT") {
            Ok(value) if !value.trim().is_empty() => value
                .trim()
                .parse::<u16>()
                .map_err(|_| ConfigError::InvalidPort(value.trim().to_string()))?,
            _ => DEFAULT_PORT,
        };

        let static_dir = match env::var("STATIC_DIR") {
            Ok(value) if !value.trim().is_empty() => Some(value.trim().to_string()),
            _ => None,
        };

        let defaults = LimitConfig::default();
        let limits = LimitConfig {
            rate_limit_enabled: env_bool("RATE_LIMIT_ENABLED", defaults.rate_limit_enabled)?,
            read_per_minute: env_u32(
                "RATE_LIMIT_READ_PER_MINUTE",
                defaults.read_per_minute,
                1_000_000,
            )?,
            list_per_minute: env_u32(
                "RATE_LIMIT_LIST_PER_MINUTE",
                defaults.list_per_minute,
                1_000_000,
            )?,
            write_per_minute: env_u32(
                "RATE_LIMIT_WRITE_PER_MINUTE",
                defaults.write_per_minute,
                1_000_000,
            )?,
            global_per_minute: env_u32(
                "RATE_LIMIT_GLOBAL_PER_MINUTE",
                defaults.global_per_minute,
                1_000_000,
            )?,
            global_write_per_minute: env_u32(
                "RATE_LIMIT_GLOBAL_WRITE_PER_MINUTE",
                defaults.global_write_per_minute,
                1_000_000,
            )?,
            trusted_proxy_ips: env_ip_list("TRUSTED_PROXY_IPS")?,
            trust_proxy_hops: env_usize("TRUST_PROXY_HOPS", defaults.trust_proxy_hops, 10)?,
            max_body_bytes: env_usize(
                "LIMIT_MAX_BODY_BYTES",
                defaults.max_body_bytes,
                16 * 1024 * 1024,
            )?,
            request_timeout_secs: env_u64(
                "LIMIT_REQUEST_TIMEOUT_SECS",
                defaults.request_timeout_secs,
                3600,
            )?,
            max_concurrent: env_usize("LIMIT_MAX_CONCURRENT", defaults.max_concurrent, 100_000)?,
            max_concurrent_per_ip: env_usize(
                "LIMIT_MAX_CONCURRENT_PER_IP",
                defaults.max_concurrent_per_ip,
                100_000,
            )?,
            max_concurrent_list: env_usize(
                "LIMIT_MAX_CONCURRENT_LIST",
                defaults.max_concurrent_list,
                100_000,
            )?,
            max_items: env_usize("LIMIT_MAX_ITEMS", defaults.max_items, 1_000_000)?,
            max_per_page: env_usize_range("LIMIT_MAX_PER_PAGE", defaults.max_per_page, 1, 10_000)?,
            max_tracked_ips: env_usize(
                "LIMIT_MAX_TRACKED_IPS",
                defaults.max_tracked_ips,
                1_000_000,
            )?,
        };

        Ok(Self {
            host,
            port,
            static_dir,
            cors_allowed_origins: env_cors_origins("CORS_ALLOWED_ORIGINS")?,
            limits,
            upstream: UpstreamConfig::default(),
        })
    }

    /// Periksa host dan rentang limits config yang dibangun manual.
    pub fn validate(&self) -> Result<(), ConfigError> {
        parse_host(&self.host)?;
        self.normalized_cors_allowed_origins().map_err(|reason| {
            invalid_env(
                "CORS_ALLOWED_ORIGINS",
                &self.cors_allowed_origins.join(","),
                reason,
            )
        })?;
        self.limits
            .validate()
            .map_err(|reason| invalid_env("limits", "", reason))?;
        Ok(())
    }

    /// Alamat bind siap pakai untuk `tokio::net::TcpListener::bind`.
    /// Selalu berhasil karena host sudah divalidasi saat konstruksi;
    /// bila `host` diubah manual setelahnya ke nilai tidak valid,
    /// fallback ke `127.0.0.1` pada port yang sama.
    pub fn socket_addr(&self) -> SocketAddr {
        let ip = parse_host(&self.host).unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
        SocketAddr::new(ip, self.port)
    }
}

impl Config {
    /// Origin CORS ternormalisasi (scheme/host huruf kecil, port default
    /// dibuang, duplikat dibuang, urutan dipertahankan) atau alasan
    /// kenapa daftarnya tidak valid. Dipakai `validate` dan pembangunan
    /// router supaya config manual yang rusak juga gagal saat startup,
    /// bukan diam-diam jadi wildcard.
    pub fn normalized_cors_allowed_origins(&self) -> Result<Vec<String>, String> {
        normalize_cors_origins(&self.cors_allowed_origins)
    }
}

/// Normalisasi daftar origin CORS. `*` hanya sah sendirian; origin
/// spesifik harus `http(s)://host[:port]` persis tanpa userinfo, path,
/// query, atau fragment (bentuk yang dikirim browser di header
/// `Origin`), supaya pencocokan exact-match di layer CORS tidak pernah
/// gagal diam-diam karena ejaan yang tidak akan pernah dikirim browser.
pub fn normalize_cors_origins(origins: &[String]) -> Result<Vec<String>, String> {
    if origins.is_empty() {
        return Err("expected \"*\" or a comma-separated list of origins".to_string());
    }
    let trimmed: Vec<&str> = origins.iter().map(|origin| origin.trim()).collect();
    if trimmed.contains(&"*") {
        if trimmed.len() == 1 {
            return Ok(vec!["*".to_string()]);
        }
        return Err("\"*\" must be the only CORS origin".to_string());
    }
    let mut normalized: Vec<String> = Vec::new();
    for origin in trimmed {
        let origin = normalize_cors_origin(origin)?;
        if !normalized.contains(&origin) {
            normalized.push(origin);
        }
    }
    Ok(normalized)
}

fn normalize_cors_origin(raw: &str) -> Result<String, String> {
    let invalid = |reason: &str| -> String { format!("{raw:?} is not a valid origin: {reason}") };
    if raw.is_empty() || raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(invalid(
            "expected http://host[:port] or https://host[:port]",
        ));
    }
    if raw.contains('*') {
        return Err(invalid("wildcard subdomains are not supported"));
    }
    let (scheme, authority) = raw
        .split_once("://")
        .ok_or_else(|| invalid("missing http:// or https:// scheme"))?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(invalid("scheme must be http or https"));
    }
    if authority.is_empty()
        || authority
            .chars()
            .any(|c| matches!(c, '/' | '?' | '#' | '@' | '\\' | '%'))
    {
        return Err(invalid(
            "expected host[:port] without userinfo, path, query, or fragment",
        ));
    }
    let url = url::Url::parse(raw).map_err(|_| invalid("cannot be parsed as a URL"))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid("userinfo is not allowed"));
    }
    let host = url
        .host_str()
        .filter(|host| !host.is_empty())
        .ok_or_else(|| invalid("host is required"))?;
    // Browser menghilangkan port default dari header Origin; normalisasi
    // yang sama di sini supaya config `https://example.com:443` tetap
    // cocok dengan origin yang benar-benar dikirim.
    let port = match url.port() {
        Some(0) => return Err(invalid("port must be in 1..=65535")),
        Some(80) if scheme == "http" => None,
        Some(443) if scheme == "https" => None,
        other => other,
    };
    Ok(match port {
        Some(port) => format!("{scheme}://{host}:{port}"),
        None => format!("{scheme}://{host}"),
    })
}

/// `CORS_ALLOWED_ORIGINS`: tidak diset/kosong = `["*"]`; selain itu
/// daftar dipisah koma yang harus lolos [`normalize_cors_origins`].
fn env_cors_origins(name: &str) -> Result<Vec<String>, ConfigError> {
    match env_value(name) {
        None => Ok(vec!["*".to_string()]),
        Some(value) => {
            let parts: Vec<String> = value.split(',').map(str::to_string).collect();
            if parts.iter().any(|part| part.trim().is_empty()) {
                return Err(invalid_env(
                    name,
                    &value,
                    "expected a comma-separated list of origins",
                ));
            }
            normalize_cors_origins(&parts).map_err(|reason| invalid_env(name, &value, reason))
        }
    }
}

fn parse_host(host: &str) -> Result<IpAddr, ConfigError> {
    if host.eq_ignore_ascii_case("localhost") {
        return Ok(IpAddr::V4(Ipv4Addr::LOCALHOST));
    }
    // Terima juga bentuk bracket IPv6 seperti "[::1]".
    let unbracketed = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    unbracketed
        .parse::<IpAddr>()
        .map_err(|_| ConfigError::InvalidHost(host.to_string()))
}

/// Nilai env ter-trim; `None` bila tidak diset atau kosong.
fn env_value(name: &str) -> Option<String> {
    match env::var(name) {
        Ok(value) if !value.trim().is_empty() => Some(value.trim().to_string()),
        _ => None,
    }
}

fn env_bool(name: &str, default: bool) -> Result<bool, ConfigError> {
    match env_value(name) {
        None => Ok(default),
        Some(value) => match value.to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Ok(true),
            "false" | "0" | "no" | "off" => Ok(false),
            _ => Err(invalid_env(
                name,
                &value,
                "expected a boolean (true/false/1/0/yes/no/on/off)",
            )),
        },
    }
}

fn env_u64(name: &str, default: u64, max: u64) -> Result<u64, ConfigError> {
    match env_value(name) {
        None => Ok(default),
        Some(value) => {
            let parsed: u64 = value.parse().map_err(|_| {
                invalid_env(name, &value, format!("expected an integer in 0..={max}"))
            })?;
            if parsed > max {
                return Err(invalid_env(
                    name,
                    &value,
                    format!("expected an integer in 0..={max}"),
                ));
            }
            Ok(parsed)
        }
    }
}

fn env_u32(name: &str, default: u32, max: u32) -> Result<u32, ConfigError> {
    Ok(env_u64(name, default as u64, max as u64)? as u32)
}

fn env_usize(name: &str, default: usize, max: usize) -> Result<usize, ConfigError> {
    Ok(env_u64(name, default as u64, max as u64)? as usize)
}

fn env_usize_range(
    name: &str,
    default: usize,
    min: usize,
    max: usize,
) -> Result<usize, ConfigError> {
    match env_value(name) {
        None => Ok(default),
        Some(value) => {
            let parsed: usize = value.parse().map_err(|_| {
                invalid_env(
                    name,
                    &value,
                    format!("expected an integer in {min}..={max}"),
                )
            })?;
            if parsed < min || parsed > max {
                return Err(invalid_env(
                    name,
                    &value,
                    format!("expected an integer in {min}..={max}"),
                ));
            }
            Ok(parsed)
        }
    }
}

/// Daftar IP dipisah koma. Kosong/tidak diset = daftar kosong; satu
/// entri rusak menggagalkan seluruh config (fail-fast).
fn env_ip_list(name: &str) -> Result<Vec<IpAddr>, ConfigError> {
    match env_value(name) {
        None => Ok(Vec::new()),
        Some(value) => {
            let mut ips = Vec::new();
            for part in value.split(',') {
                let part = part.trim();
                if part.is_empty() {
                    return Err(invalid_env(
                        name,
                        &value,
                        "expected a comma-separated list of IP addresses",
                    ));
                }
                let ip: IpAddr = part.parse().map_err(|_| {
                    invalid_env(name, &value, format!("{part:?} is not a valid IP address"))
                })?;
                ips.push(ip);
            }
            Ok(ips)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_localhost_3000_with_default_limits() {
        let cfg = Config::default();
        assert_eq!(cfg.host, "127.0.0.1");
        assert_eq!(cfg.port, 3000);
        assert_eq!(cfg.static_dir, None);
        assert_eq!(cfg.cors_allowed_origins, vec!["*".to_string()]);
        assert_eq!(cfg.limits, LimitConfig::default());
        assert_eq!(cfg.limits.read_per_minute, 1200);
        assert_eq!(cfg.limits.list_per_minute, 300);
        assert_eq!(cfg.limits.write_per_minute, 60);
        assert_eq!(cfg.limits.global_per_minute, 6000);
        assert_eq!(cfg.limits.global_write_per_minute, 300);
        assert_eq!(cfg.socket_addr().to_string(), "127.0.0.1:3000");
    }

    #[test]
    fn localhost_and_ipv6_hosts() {
        assert_eq!(
            Config::new("localhost", 8080)
                .unwrap()
                .socket_addr()
                .to_string(),
            "127.0.0.1:8080"
        );
        assert_eq!(
            Config::new("[::1]", 8080)
                .unwrap()
                .socket_addr()
                .to_string(),
            "[::1]:8080"
        );
        assert!(Config::new("bukan-host!", 8080).is_err());
    }

    // Env parsing diuji lewat helper dengan variabel unik per test supaya
    // tidak bentrok dengan test lain yang jalan paralel. Nama variabel
    // produksi tidak disentuh di sini; jalur try_from_env memakai helper
    // yang sama persis.
    #[test]
    fn env_helpers_parse_and_fail_fast() {
        std::env::set_var("TEST_CFG_BOOL", "off");
        assert!(!env_bool("TEST_CFG_BOOL", true).unwrap());
        std::env::set_var("TEST_CFG_BOOL", "mungkin");
        assert!(env_bool("TEST_CFG_BOOL", true).is_err());
        std::env::remove_var("TEST_CFG_BOOL");
        assert!(env_bool("TEST_CFG_BOOL", true).unwrap());

        std::env::set_var("TEST_CFG_NUM", "42");
        assert_eq!(env_usize("TEST_CFG_NUM", 1, 100).unwrap(), 42);
        std::env::set_var("TEST_CFG_NUM", "101");
        assert!(env_usize("TEST_CFG_NUM", 1, 100).is_err());
        std::env::set_var("TEST_CFG_NUM", "-1");
        assert!(env_usize("TEST_CFG_NUM", 1, 100).is_err());
        std::env::set_var("TEST_CFG_NUM", "1.5");
        assert!(env_usize("TEST_CFG_NUM", 1, 100).is_err());
        std::env::remove_var("TEST_CFG_NUM");

        std::env::set_var("TEST_CFG_IPS", "10.0.0.1, ::1");
        assert_eq!(env_ip_list("TEST_CFG_IPS").unwrap().len(), 2);
        std::env::set_var("TEST_CFG_IPS", "10.0.0.1,bukan-ip");
        assert!(env_ip_list("TEST_CFG_IPS").is_err());
        std::env::remove_var("TEST_CFG_IPS");
        assert!(env_ip_list("TEST_CFG_IPS").unwrap().is_empty());
    }

    #[test]
    fn cors_origins_normalize_and_fail_fast() {
        assert_eq!(
            normalize_cors_origins(&["*".to_string()]).unwrap(),
            vec!["*".to_string()]
        );
        assert_eq!(
            normalize_cors_origins(&[
                "HTTPS://Example.COM:443".to_string(),
                "http://localhost:5173".to_string(),
                "https://example.com".to_string(),
                "http://[::1]:8080".to_string(),
            ])
            .unwrap(),
            vec![
                "https://example.com".to_string(),
                "http://localhost:5173".to_string(),
                "http://[::1]:8080".to_string(),
            ]
        );
        for bad in [
            vec![],
            vec!["".to_string()],
            vec!["*".to_string(), "https://example.com".to_string()],
            vec!["example.com".to_string()],
            vec!["ftp://example.com".to_string()],
            vec!["https://example.com/path".to_string()],
            vec!["https://example.com/".to_string()],
            vec!["https://user@example.com".to_string()],
            vec!["https://*.example.com".to_string()],
            vec!["https://example.com:0".to_string()],
            vec!["https://example.com:99999".to_string()],
            vec!["null".to_string()],
        ] {
            assert!(normalize_cors_origins(&bad).is_err(), "must reject {bad:?}");
        }

        std::env::set_var(
            "TEST_CFG_CORS",
            "https://app.example.com, http://localhost:5173",
        );
        assert_eq!(env_cors_origins("TEST_CFG_CORS").unwrap().len(), 2);
        std::env::set_var("TEST_CFG_CORS", "https://example.com/path");
        assert!(env_cors_origins("TEST_CFG_CORS").is_err());
        std::env::set_var(
            "TEST_CFG_CORS",
            "https://example.com,,https://b.example.com",
        );
        assert!(env_cors_origins("TEST_CFG_CORS").is_err());
        std::env::remove_var("TEST_CFG_CORS");
        assert_eq!(
            env_cors_origins("TEST_CFG_CORS").unwrap(),
            vec!["*".to_string()]
        );
    }
}
