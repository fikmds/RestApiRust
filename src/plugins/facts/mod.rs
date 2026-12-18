//! Plugin `facts`: pencarian fakta & pengetahuan (hibrid database fakta
//! terkurasi ID/EN + Wikipedia live), fakta acak, sejarah hari ini, dan
//! pencarian kutipan/quotes.

pub(crate) mod data;
pub(crate) mod handlers;
pub(crate) mod routes;
pub(crate) mod service;
pub mod types;

use crate::modules::loader::{Plugin, PluginBuilder};

pub(crate) const PLUGIN_NAME: &str = "facts";

pub struct FactsPlugin;

impl Plugin for FactsPlugin {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn register(&self, builder: &mut PluginBuilder) {
        routes::register(builder);
    }
}
