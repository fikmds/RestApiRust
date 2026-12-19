//! Library root: wires the plugin registry, frontend fallback, and
//! limit/security middleware into a ready-to-serve router.
//!
//! The binary in `main.rs` is a thin entrypoint; everything testable
//! lives here and in [`modules`] / [`plugins`].

pub mod modules;
pub mod plugins;

use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, Request};
use axum::middleware::{from_fn, from_fn_with_state};
use axum::response::IntoResponse;
use axum::{Extension, Router};
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::trace::{DefaultOnResponse, TraceLayer};
use tracing::Level;

use modules::frontend::{frontend_fallback, Frontend};
use modules::limit::LimitState;
use modules::loader::load_plugins;
use modules::middleware::RequestId;
use modules::state::AppState;
use plugins::{
    downloader::DownloaderPlugin, facts::FactsPlugin, items::ItemsPlugin, search::SearchPlugin,
    system::SystemPlugin, tools::ToolsPlugin,
};

pub use modules::config::Config;
pub use modules::limit::LimitConfig;

/// Default maximum accepted request body (16 KiB). The effective limit
/// comes from [`Config::limits`]; this constant mirrors its default.
pub const MAX_BODY_BYTES: usize = 16 * 1024;

/// Build the full application router with default configuration.
pub fn build_app() -> Router {
    build_app_with_config(Config::default())
}

/// Build the full application router from an explicit configuration.
///
/// Plugins are loaded through the registry loader, which returns the
/// merged plugin router plus the populated [`modules::registry::Registry`].
/// A registry error here means a programming mistake (e.g. two plugins
/// claiming the same route), so it is fatal at startup rather than
/// recoverable at request time.
///
/// Everything stateful (item store, rate limiter buckets, concurrency
/// semaphores, frontend directory) is created fresh per call, so two
/// instances in one process never share limits or data.
pub fn build_app_with_config(config: Config) -> Router {
    let (router, registry) = load_plugins(vec![
        Box::new(SystemPlugin),
        Box::new(DownloaderPlugin),
        Box::new(SearchPlugin),
        Box::new(FactsPlugin),
        Box::new(ToolsPlugin),
        Box::new(ItemsPlugin),
    ])
    .expect("failed to load plugins: registry error");

    let registry = Arc::new(registry);
    // Origin CORS tidak valid adalah kesalahan startup (sama seperti
    // env yang rusak di `Config::try_from_env`), bukan alasan diam-diam
    // membuka wildcard.
    let cors_origins = config
        .normalized_cors_allowed_origins()
        .expect("invalid CORS_ALLOWED_ORIGINS configuration");
    let limits = Arc::new(config.limits.clone());
    let upstream = Arc::new(config.upstream.clone());
    let state = AppState::with_config(registry.clone(), limits.clone(), upstream);
    let limit_state = Arc::new(LimitState::new(limits.clone()));
    let frontend = Arc::new(Frontend::discover(config.static_dir.as_deref()));

    // Order matters in axum 0.8:
    // - `with_state` first, so the fallback and layers below operate on a
    //   fully-stated `Router<()>`.
    // - `fallback` before `layer`, because `layer` only wraps routes that
    //   already exist in the router; adding the frontend/API-404 fallback
    //   first means middleware also covers unmatched paths.
    // - Layers run outside-in in reverse order of addition. The request
    //   flow is: request_id -> security_headers/cache -> cors ->
    //   head_strip -> rate_limit ->
    //   body_limit_guard -> concurrency_limit -> request_timeout ->
    //   trace -> query_guard -> catch_panic -> handler. That way
    //   413/429/503/504/panic responses still carry the request id
    //   (header and `meta.request_id`), security/cache headers, and CORS
    //   headers; CORS preflight is answered before routing and rate
    //   limiting (no quota consumed) but still gets an `Allow` header
    //   from the registry; the body-limit guard sits inside the rate
    //   limit so its 413 carries `x-ratelimit-*`; HEAD bodies are
    //   stripped for every response kind; and the query guard runs
    //   inside the rate limit right before the handler.
    // - `Extension(frontend)` and `DefaultBodyLimit` are innermost:
    //   they only feed the fallback handler / body extractors.
    router
        .with_state(state)
        .fallback(frontend_fallback)
        .layer(Extension(frontend))
        .layer(DefaultBodyLimit::max(limits.max_body_bytes))
        .layer(CatchPanicLayer::custom(|_panic| {
            modules::error::ApiError::internal("handler panicked").into_response()
        }))
        .layer(from_fn_with_state(
            registry.clone(),
            modules::middleware::query_guard,
        ))
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(|request: &Request| {
                    // Path only, never the query string: query values must
                    // not end up in logs.
                    let request_id = request
                        .extensions()
                        .get::<RequestId>()
                        .map(|id| id.0.as_str())
                        .unwrap_or("-");
                    tracing::info_span!(
                        "http",
                        method = %request.method(),
                        path = request.uri().path(),
                        request_id = %request_id,
                    )
                })
                .on_response(DefaultOnResponse::new().level(Level::INFO)),
        )
        .layer(from_fn_with_state(
            limit_state.clone(),
            modules::limit::request_timeout,
        ))
        .layer(from_fn_with_state(
            limit_state.clone(),
            modules::limit::concurrency_limit,
        ))
        .layer(from_fn_with_state(
            limit_state.clone(),
            modules::limit::body_limit_guard,
        ))
        .layer(from_fn_with_state(limit_state, modules::limit::rate_limit))
        .layer(from_fn(modules::middleware::head_strip))
        .layer(from_fn_with_state(
            Arc::new(modules::middleware::CorsState::new(&cors_origins, registry)),
            modules::middleware::cors,
        ))
        .layer(from_fn(modules::middleware::security_headers))
        .layer(from_fn(modules::middleware::request_id))
}
