//! Plugins: endpoint metadata ([`params`]) and the built-in plugins
//! themselves ([`system`], [`items`]).
//!
//! The loader that merges plugin routes into one router lives in core
//! ([`crate::modules::loader`]); [`Plugin`] and [`PluginBuilder`] are
//! re-exported here so plugins have one import path.

pub mod downloader;
pub mod facts;
pub mod items;
pub mod params;
pub mod search;
pub mod system;
pub mod tools;

pub use crate::modules::loader::{Plugin, PluginBuilder};
pub use params::{EndpointMeta, HttpMethod, ParamDef};
