//! State aplikasi bersama untuk semua handler (`Router::with_state`).
//!
//! Keputusan sadar tahap ini: state masih terpusat di core, termasuk
//! store milik plugin contoh `items`. Plugin route+metadata baru tidak
//! perlu menyentuh file ini, tapi plugin yang butuh store sendiri saat
//! ini menambah field di [`AppState`] (belum ada state per-plugin yang
//! terisolasi). Lihat README bagian keputusan desain.
//!
//! `items` memakai `tokio::sync::RwLock` (bukan `std::sync::RwLock`)
//! supaya guard-nya `Send` dan aman dipegang melintasi `.await`:
//! `state.items.read().await`, `state.items.write().await`.
//!
//! `limits` adalah konfigurasi batas instance ini (mis.
//! `state.limits.max_items`, `state.limits.max_per_page` untuk plugin
//! items); state rate limiter/konkurensi yang mutable hidup terpisah di
//! middleware, bukan di sini.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use tokio::sync::RwLock;

use crate::modules::limit::LimitConfig;
use crate::modules::registry::Registry;
use crate::modules::upstream::{UpstreamClient, UpstreamConfig};
use crate::plugins::items::Item;

#[derive(Clone)]
pub struct AppState {
    pub items: Arc<RwLock<BTreeMap<u64, Item>>>,
    pub next_id: Arc<AtomicU64>,
    pub registry: Arc<Registry>,
    pub limits: Arc<LimitConfig>,
    pub upstream: UpstreamClient,
}

impl AppState {
    /// State baru dengan store item kosong dan limits default; id
    /// pertama yang dialokasikan adalah 1.
    pub fn new(registry: Arc<Registry>) -> Self {
        Self::with_limits(registry, Arc::new(LimitConfig::default()))
    }

    /// State baru dengan limits eksplisit dari konfigurasi aplikasi.
    pub fn with_limits(registry: Arc<Registry>, limits: Arc<LimitConfig>) -> Self {
        Self::with_config(registry, limits, Arc::new(UpstreamConfig::default()))
    }

    /// State baru dengan limits dan konfigurasi upstream eksplisit.
    pub fn with_config(
        registry: Arc<Registry>,
        limits: Arc<LimitConfig>,
        upstream: Arc<UpstreamConfig>,
    ) -> Self {
        Self {
            items: Arc::new(RwLock::new(BTreeMap::new())),
            next_id: Arc::new(AtomicU64::new(1)),
            registry,
            limits,
            upstream: UpstreamClient::new(upstream),
        }
    }

    /// Alokasikan id item berikutnya (monoton naik, tidak pernah dipakai
    /// ulang selama proses hidup).
    pub fn allocate_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }
}

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState")
            .field("next_id", &self.next_id.load(Ordering::Relaxed))
            .field("registered_endpoints", &self.registry.len())
            .finish_non_exhaustive()
    }
}
