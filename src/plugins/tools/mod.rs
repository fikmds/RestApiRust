//! Plugin `tools`: utilitas pengembang & produktivitas murni Rust
//! (QR code SVG/ASCII, hash & HMAC, encoder/decoder + JWT, generator
//! password/UUID, analisis teks, dan konverter waktu).

pub(crate) mod handlers;
pub(crate) mod routes;
pub(crate) mod service;
pub mod types;

use crate::modules::loader::{Plugin, PluginBuilder};

pub(crate) const PLUGIN_NAME: &str = "tools";

pub struct ToolsPlugin;

impl Plugin for ToolsPlugin {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn register(&self, builder: &mut PluginBuilder) {
        routes::register(builder);
    }
}
