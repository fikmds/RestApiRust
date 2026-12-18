//! Core modules: konfigurasi, batas sumber daya, validasi, error/
//! response envelope, state, registry endpoint, loader plugin,
//! middleware, extractor tervalidasi, dan penyajian frontend static.
//!
//! Dideklarasikan sebagai `pub mod modules;` di `src/lib.rs`; binary
//! `src/main.rs` hanya memanggil `build_app_with_config()` dari library.

pub mod config;
pub mod error;
pub mod extractors;
pub mod frontend;
pub mod limit;
pub mod loader;
pub mod middleware;
pub mod registry;
pub mod response;
pub mod state;
pub mod upstream;
pub mod validation;

pub use config::{Config, ConfigError};
pub use error::{ApiError, ApiResult};
pub use extractors::{ValidatedBody, ValidatedJson, ValidatedPath, ValidatedQuery};
pub use frontend::Frontend;
pub use limit::{LimitConfig, LimitState, RateClass, RateLimiter};
pub use loader::{load_plugins, Plugin, PluginBuilder};
pub use registry::{Registry, RegistryError};
pub use state::AppState;
pub use upstream::{UpstreamClient, UpstreamConfig, UpstreamError};
pub use validation::{FieldError, ValidateBody, ValidateQuery, ValidationErrors};
