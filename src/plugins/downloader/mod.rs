//! Plugin `downloader`: ekstraksi media & probe URL lintas platform
//! dengan proteksi SSRF penuh.
//!
//! Endpoint (kategori `downloader`):
//! - `GET /api/downloader/tiktok`   ekstrak video no-watermark + MP3 TikTok
//! - `GET /api/downloader/youtube`  info video, thumbnail & format YouTube
//! - `GET /api/downloader/extract`  ekstrak OpenGraph, media & link file dari URL
//! - `GET /api/downloader/probe`    inspeksi header, MIME, ukuran & redirect URL

pub(crate) mod handlers;
pub(crate) mod routes;
pub(crate) mod service;
pub mod types;

use crate::modules::loader::{Plugin, PluginBuilder};

pub(crate) const PLUGIN_NAME: &str = "downloader";

pub struct DownloaderPlugin;

impl Plugin for DownloaderPlugin {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn register(&self, builder: &mut PluginBuilder) {
        routes::register(builder);
    }
}
