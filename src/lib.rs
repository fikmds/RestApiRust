//! Library root: wires the plugin registry into a ready-to-serve router.
//!
//! The binary in `main.rs` is a thin entrypoint; everything testable lives
//! here and in [`modules`] / [`plugins`].

pub mod modules;
pub mod plugins;

use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, Request};
use axum::middleware::from_fn;
use axum::response::IntoResponse;
use axum::Router;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::trace::{DefaultOnResponse, TraceLayer};
use tracing::Level;

use modules::middleware::RequestId;
use modules::state::AppState;
use plugins::{items::ItemsPlugin, loader::load_plugins, system::SystemPlugin};

/// Maximum accepted request body. The largest valid payload (an item with
/// max-length name, description, and tags) is about 2 KiB; 16 KiB leaves
/// generous headroom while refusing oversized bodies early with 413.
pub const MAX_BODY_BYTES: usize = 16 * 1024;

/// Build the full application router with state attached.
///
/// Plugins are loaded through the registry loader, which returns the merged
/// plugin router plus the populated [`modules::registry::Registry`]. A
/// registry error here means a programming mistake (e.g. two plugins
/// claiming the same route), so it is fatal at startup rather than
/// recoverable at request time.
pub fn build_app() -> Router {
    let (router, registry) = load_plugins(vec![Box::new(SystemPlugin), Box::new(ItemsPlugin)])
        .expect("failed to load plugins: registry error");

    let state = AppState::new(Arc::new(registry));

    // Order matters in axum 0.8:
    // - `with_state` first, so the fallback and layers below operate on a
    //   fully-stated `Router<()>`.
    // - `fallback` before `layer`, because `layer` only wraps routes that
    //   already exist in the router; adding the 404 fallback first means
    //   middleware also covers unmatched paths.
    // - Layers run outside-in in reverse order of addition:
    //   `request_id` (added last) runs first so its extension is visible
    //   to the trace span, and `security_headers` sits just inside it so
    //   it stamps every response, including panic/timeout responses
    //   produced by the inner layers.
    router
        .with_state(state)
        .fallback(modules::error::not_found)
        .layer(CatchPanicLayer::custom(|_panic| {
            modules::error::ApiError::internal("handler panicked").into_response()
        }))
        .layer(from_fn(modules::middleware::concurrency_limit))
        .layer(from_fn(modules::middleware::timeout))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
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
        .layer(from_fn(modules::middleware::security_headers))
        .layer(from_fn(modules::middleware::request_id))
}
