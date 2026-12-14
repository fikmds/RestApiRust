//! Konfigurasi server dari environment variable `HOST` dan `PORT`.
//!
//! Default: `127.0.0.1:3000`.
//!
//! `HOST` harus berupa alamat IP (IPv4/IPv6) atau literal `localhost`
//! (dipetakan ke `127.0.0.1`), supaya [`Config::socket_addr`] selalu
//! berhasil tanpa DNS lookup. `PORT` harus bilangan bulat 0..=65535;
//! port `0` diizinkan (OS memilih port bebas, berguna untuk test).

use std::env;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use thiserror::Error;

pub const DEFAULT_HOST: &str = "127.0.0.1";
pub const DEFAULT_PORT: u16 = 3000;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("invalid HOST {0:?}: expected an IP address or \"localhost\"")]
    InvalidHost(String),
    #[error("invalid PORT {0:?}: expected an integer in 0..=65535")]
    InvalidPort(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub host: String,
    pub port: u16,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            host: DEFAULT_HOST.to_string(),
            port: DEFAULT_PORT,
        }
    }
}

impl Config {
    /// Buat config tervalidasi dari host/port eksplisit.
    pub fn new(host: impl Into<String>, port: u16) -> Result<Self, ConfigError> {
        let host = host.into();
        let host = host.trim().to_string();
        parse_host(&host)?;
        Ok(Self { host, port })
    }

    /// Baca `HOST`/`PORT` dari environment, fallback ke default bila
    /// variabel tidak diset.
    ///
    /// Panik dengan pesan jelas bila nilai yang diset tidak valid:
    /// config salah adalah kesalahan startup, lebih baik gagal cepat
    /// daripada diam-diam bind ke alamat yang tidak dimaksud. Untuk
    /// versi yang mengembalikan error, pakai [`Config::try_from_env`].
    pub fn from_env() -> Self {
        Self::try_from_env().unwrap_or_else(|err| panic!("invalid configuration: {err}"))
    }

    /// Seperti [`Config::from_env`], tapi mengembalikan
    /// `Err(ConfigError)` alih-alih panik. Nilai yang diset tapi tidak
    /// valid adalah error (tidak diam-diam diganti default).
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

        Ok(Self { host, port })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_localhost_3000() {
        let cfg = Config::default();
        assert_eq!(cfg.host, "127.0.0.1");
        assert_eq!(cfg.port, 3000);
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
}
