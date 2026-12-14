//! Plugins: endpoint metadata ([`params`]), the loader that merges plugin
//! routes into one router ([`loader`]), and the built-in plugins themselves
//! ([`system`], [`items`]).

pub mod items;
pub mod loader;
pub mod params;
pub mod system;

pub use loader::{Plugin, PluginBuilder};
pub use params::{EndpointMeta, HttpMethod, ParamDef};
