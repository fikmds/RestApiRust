//! Core modules: konfigurasi, error/response envelope, state, registry
//! endpoint, middleware, dan extractor tervalidasi.
//!
//! Dideklarasikan sebagai `pub mod modules;` di `src/lib.rs`; binary
//! `src/main.rs` hanya memanggil `build_app()` dari library.

pub mod config;
pub mod error;
pub mod extractors;
pub mod middleware;
pub mod registry;
pub mod response;
pub mod state;

pub use config::Config;
pub use error::{ApiError, ApiResult};
pub use extractors::{ValidatedJson, ValidatedPath, ValidatedQuery};
pub use registry::{Registry, RegistryError};
pub use state::AppState;
