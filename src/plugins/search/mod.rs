//! Plugin `search`: pencarian multi-sumber (Wikipedia, GitHub, Crates.io,
//! musik iTunes, buku OpenLibrary, dan kamus bahasa Inggris).

pub(crate) mod handlers;
pub(crate) mod routes;
pub(crate) mod service;
pub mod types;

use crate::modules::loader::{Plugin, PluginBuilder};

pub(crate) const PLUGIN_NAME: &str = "search";

pub struct SearchPlugin;

impl Plugin for SearchPlugin {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn register(&self, builder: &mut PluginBuilder) {
        routes::register(builder);
    }
}
