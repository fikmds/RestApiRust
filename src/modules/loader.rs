//! Plugin loading: collects routes + endpoint metadata from every plugin,
//! validates them through the registry, and builds the merged router.
//!
//! [`EndpointMeta`] is the single source of truth: [`PluginBuilder::route`]
//! takes the path *and* the method from the metadata and builds the
//! `MethodRouter` itself from `meta.method`, so a handler can never be
//! served under a different method than the catalog claims. Axum would
//! serve `HEAD` implicitly from `GET`; the loader blocks that with an
//! explicit 405 `HEAD` handler on paths that do not register `HEAD`, so
//! `HEAD` exists only where a plugin registers it.
//!
//! The loader lives in core (`modules`), not in `plugins`: plugins only
//! describe endpoints, core owns routing/registry policy. `plugins`
//! re-exports [`Plugin`] and [`PluginBuilder`] for convenience.

use std::collections::BTreeMap;

use axum::handler::Handler;
use axum::routing::{on, MethodRouter};
use axum::Router;

use crate::modules::error::method_not_allowed_handler;
use crate::modules::registry::{Registry, RegistryError};
use crate::modules::state::AppState;
use crate::plugins::params::{EndpointMeta, HttpMethod};

/// A plugin: a named bundle of endpoints registered into a [`PluginBuilder`].
///
/// The loader records [`Plugin::name`] as the active plugin while
/// [`Plugin::register`] runs and rejects any endpoint whose
/// `meta.plugin` differs, so catalog attribution cannot be spoofed by a
/// typo in the metadata.
pub trait Plugin {
    fn name(&self) -> &'static str;
    fn register(&self, builder: &mut PluginBuilder);
}

/// Accumulates `(meta, handler)` pairs from all plugins before building.
///
/// Routes are grouped per path so several methods on the same path merge into
/// one [`MethodRouter`] with a single 405 fallback; `metas` keeps every
/// [`EndpointMeta`] in registration order for the registry.
#[derive(Default)]
pub struct PluginBuilder {
    routes: BTreeMap<String, Vec<(HttpMethod, MethodRouter<AppState>)>>,
    metas: Vec<EndpointMeta>,
    active_plugin: Option<&'static str>,
    first_error: Option<RegistryError>,
}

impl PluginBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register one endpoint. Path and method both come from `meta`; the
    /// handler is wrapped with exactly `meta.method`, so metadata and
    /// routing cannot drift. Example:
    ///
    /// ```ignore
    /// builder.route(
    ///     EndpointMeta::new(HttpMethod::Get, "/things", "things", "List things"),
    ///     list_things,
    /// );
    /// ```
    pub fn route<H, T>(&mut self, meta: EndpointMeta, handler: H) -> &mut Self
    where
        H: Handler<T, AppState>,
        T: 'static,
    {
        if let Some(active) = self.active_plugin {
            if meta.plugin != active && self.first_error.is_none() {
                self.first_error = Some(RegistryError::PluginMismatch {
                    expected: active.to_string(),
                    found: meta.plugin.clone(),
                    method: meta.method,
                    path: meta.path.clone(),
                });
            }
        }
        let method_router = on(meta.method.method_filter(), handler);
        self.routes
            .entry(meta.path.clone())
            .or_default()
            .push((meta.method, method_router));
        self.metas.push(meta);
        self
    }

    /// Validate all metadata through [`Registry::new`] first — duplicates,
    /// conflicting templates, invalid paths, and parameter mismatches fail
    /// hard before any router is built — then merge the per-path method
    /// routers.
    ///
    /// Each path gets a 405 fallback returning the standard error envelope
    /// with an `Allow` header listing exactly the methods registered on that
    /// path. (In axum 0.8 the per-path hook is `MethodRouter::fallback`;
    /// `Router::method_not_allowed_fallback` is the global one. The fallback
    /// is set once, after merging, because two method routers that both have
    /// fallbacks cannot be merged.)
    pub fn build(self) -> Result<(Router<AppState>, Registry), RegistryError> {
        if let Some(error) = self.first_error {
            return Err(error);
        }
        let registry = Registry::new(self.metas)?;

        let mut router = Router::new();
        for (path, entries) in self.routes {
            let allow: Vec<HttpMethod> = entries.iter().map(|(method, _)| *method).collect();
            let mut merged: Option<MethodRouter<AppState>> = None;
            for (_, method_router) in entries {
                merged = Some(match merged {
                    None => method_router,
                    Some(acc) => acc.merge(method_router),
                });
            }
            // A path only exists in the map if at least one route was added.
            let mut merged = merged.expect("route group is never empty");
            // Axum serves HEAD implicitly from a GET handler (even via
            // MethodFilter::GET). The catalog is the contract, so a path
            // that registers GET without HEAD gets an explicit HEAD
            // handler answering 405 with the exact Allow list.
            if allow.contains(&HttpMethod::Get) && !allow.contains(&HttpMethod::Head) {
                merged = merged.head(method_not_allowed_handler(allow.clone()));
            }
            let merged = merged.fallback(method_not_allowed_handler(allow));
            router = router.route(&path, merged);
        }

        Ok((router, registry))
    }
}

/// Load all plugins into one router plus the validated registry.
///
/// Duplicate plugin names are rejected, and each plugin's endpoints must
/// carry that plugin's name in their metadata.
pub fn load_plugins(
    plugins: Vec<Box<dyn Plugin>>,
) -> Result<(Router<AppState>, Registry), RegistryError> {
    let mut builder = PluginBuilder::new();
    let mut seen: Vec<&'static str> = Vec::new();
    for plugin in &plugins {
        let name = plugin.name();
        if seen.contains(&name) {
            return Err(RegistryError::DuplicatePlugin {
                plugin: name.to_string(),
            });
        }
        seen.push(name);
        builder.active_plugin = Some(name);
        plugin.register(&mut builder);
        builder.active_plugin = None;
    }
    builder.build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{header, Request, StatusCode};
    use std::sync::Arc;
    use tower::ServiceExt;

    fn meta(method: HttpMethod, path: &str) -> EndpointMeta {
        EndpointMeta::new(method, path, "test", "test endpoint")
    }

    #[test]
    fn duplicate_method_and_path_is_rejected() {
        let mut builder = PluginBuilder::new();
        builder.route(meta(HttpMethod::Get, "/things"), || async { "a" });
        builder.route(meta(HttpMethod::Get, "/things"), || async { "b" });

        let err = builder.build().unwrap_err();
        assert!(
            matches!(
                err,
                RegistryError::Duplicate {
                    method: HttpMethod::Get,
                    ref path
                } if path == "/things"
            ),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn different_methods_on_same_path_are_accepted() {
        let mut builder = PluginBuilder::new();
        builder.route(meta(HttpMethod::Get, "/things"), || async { "list" });
        builder.route(meta(HttpMethod::Post, "/things"), || async { "create" });

        let (_router, registry) = builder.build().expect("build should succeed");
        assert_eq!(registry.len(), 2);
        assert_eq!(
            registry.methods_for_path("/things"),
            vec![HttpMethod::Get, HttpMethod::Post]
        );
    }

    #[tokio::test]
    async fn handler_is_served_only_under_meta_method() {
        // Regression: meta says GET, so HEAD must not leak in (axum's
        // `routing::get` would serve it) and POST must 405.
        let mut builder = PluginBuilder::new();
        builder.route(meta(HttpMethod::Get, "/things"), || async { "list" });
        let (router, registry) = builder.build().expect("build should succeed");
        let app = router.with_state(AppState::new(Arc::new(registry)));

        for method in ["HEAD", "POST"] {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri("/things")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                StatusCode::METHOD_NOT_ALLOWED,
                "{method} must not be served by a GET registration"
            );
            assert_eq!(
                response.headers().get(header::ALLOW).unwrap(),
                "GET",
                "Allow must list exactly the registered methods"
            );
        }
    }

    #[tokio::test]
    async fn unregistered_method_returns_405_envelope_with_allow_header() {
        let mut builder = PluginBuilder::new();
        builder.route(meta(HttpMethod::Get, "/things"), || async { "list" });
        builder.route(meta(HttpMethod::Post, "/things"), || async { "create" });
        let (router, registry) = builder.build().expect("build should succeed");
        let app = router.with_state(AppState::new(Arc::new(registry)));

        let response = app
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri("/things")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
        let allow = response
            .headers()
            .get(header::ALLOW)
            .expect("405 response must carry an Allow header")
            .to_str()
            .unwrap()
            .to_owned();
        assert!(allow.contains("GET"), "Allow: {allow}");
        assert!(allow.contains("POST"), "Allow: {allow}");
        assert!(!allow.contains("DELETE"), "Allow: {allow}");
    }

    struct WrongNamePlugin;

    impl Plugin for WrongNamePlugin {
        fn name(&self) -> &'static str {
            "alpha"
        }

        fn register(&self, builder: &mut PluginBuilder) {
            builder.route(
                EndpointMeta::new(HttpMethod::Get, "/things", "beta", "spoofed"),
                || async { "x" },
            );
        }
    }

    #[test]
    fn plugin_name_mismatch_is_rejected() {
        let err = load_plugins(vec![Box::new(WrongNamePlugin)]).unwrap_err();
        assert!(
            matches!(err, RegistryError::PluginMismatch { .. }),
            "unexpected error: {err}"
        );
    }
}
