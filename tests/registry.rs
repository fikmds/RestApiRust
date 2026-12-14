//! Integration tests for the endpoint registry / plugin loader contract:
//! a duplicate `method + path` registration must be rejected, while the
//! same path under different methods is fine.
//!
//! Public API used (from `src/plugins/params.rs`, `src/modules/loader.rs`,
//! `src/modules/registry.rs`):
//! - `EndpointMeta::new(HttpMethod, path, plugin, summary)`; the meta
//!   carries both `plugin` (owning plugin) and `category` (catalog
//!   group, defaults to the plugin name, overridable via
//!   `.category(...)`)
//! - `Registry::new(Vec<EndpointMeta>) -> Result<Registry, RegistryError>`
//! - `PluginBuilder::new()` + `.route(meta, handler)` + `.build()`

use rust_axum_rest_api::modules::loader::PluginBuilder;
use rust_axum_rest_api::modules::registry::{Registry, RegistryError};
use rust_axum_rest_api::plugins::params::{EndpointMeta, HttpMethod, ParamDef, ParamType};

fn meta(method: HttpMethod, path: &str, plugin: &str) -> EndpointMeta {
    // The third argument is the owning plugin; `category` defaults to
    // the same name unless overridden with `.category(...)`.
    let meta = EndpointMeta::new(method, path, plugin, "test endpoint");
    if path.contains("{id}") {
        meta.param(ParamDef::path("id", ParamType::Integer))
    } else {
        meta
    }
}

#[test]
fn registry_rejects_duplicate_method_and_path() {
    // Same method + path, even from two different plugins, is a duplicate.
    let result = Registry::new(vec![
        meta(HttpMethod::Get, "/things", "alpha"),
        meta(HttpMethod::Get, "/things", "beta"),
    ]);

    match result {
        Err(RegistryError::Duplicate { method, path }) => {
            assert_eq!(method, HttpMethod::Get);
            assert_eq!(path, "/things");
        }
        other => panic!("expected duplicate error, got {other:?}"),
    }
}

#[test]
fn registry_accepts_same_path_with_different_methods() {
    let registry = Registry::new(vec![
        meta(HttpMethod::Get, "/things", "things"),
        meta(HttpMethod::Post, "/things", "things"),
        meta(HttpMethod::Get, "/things/{id}", "things"),
    ])
    .expect("different methods on one path are not duplicates");

    assert_eq!(registry.len(), 3);
    assert!(!registry.is_empty());
    assert!(registry.get(HttpMethod::Post, "/things").is_some());
    assert!(registry.get(HttpMethod::Delete, "/things").is_none());
    assert_eq!(
        registry.methods_for_path("/things"),
        vec![HttpMethod::Get, HttpMethod::Post]
    );
    // A concrete request path resolves against the `{id}` template.
    assert_eq!(
        registry.methods_for_path("/things/42"),
        vec![HttpMethod::Get]
    );
    assert!(registry.methods_for_path("/tidak-ada").is_empty());
}

#[test]
fn registry_filters_by_method_plugin_and_search() {
    // `Registry::filter`'s second argument filters by owning plugin,
    // not by category. The health endpoint proves the distinction: its
    // category is overridden to "catalog" while its plugin stays
    // "system", so it matches the plugin filter "system" (and a
    // "catalog" search, which covers category) but not a plugin
    // filter of "catalog".
    let registry = Registry::new(vec![
        meta(HttpMethod::Get, "/api/items", "items"),
        meta(HttpMethod::Post, "/api/items", "items"),
        meta(HttpMethod::Get, "/api/health", "system").category("catalog"),
    ])
    .expect("registry must build");

    assert_eq!(registry.filter(None, None, None).len(), 3);
    assert_eq!(registry.filter(Some(HttpMethod::Get), None, None).len(), 2);
    assert_eq!(registry.filter(None, Some("items"), None).len(), 2);
    assert_eq!(registry.filter(None, Some("system"), None).len(), 1);
    assert_eq!(registry.filter(None, Some("catalog"), None).len(), 0);
    assert_eq!(registry.filter(None, None, Some("catalog")).len(), 1);
    assert_eq!(
        registry
            .filter(Some(HttpMethod::Get), Some("items"), None)
            .len(),
        1
    );
    // Search is a case-insensitive substring match.
    assert_eq!(registry.filter(None, None, Some("HEALTH")).len(), 1);
    assert_eq!(registry.filter(None, None, Some("tidak-ada")).len(), 0);
}

#[test]
fn plugin_builder_rejects_duplicate_registration() {
    let mut builder = PluginBuilder::new();
    builder.route(meta(HttpMethod::Get, "/things", "alpha"), || async { "a" });
    builder.route(meta(HttpMethod::Get, "/things", "beta"), || async { "b" });

    let err = builder
        .build()
        .expect_err("duplicate method+path must fail the build");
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
    // The error message names the conflicting route.
    let message = err.to_string();
    assert!(message.contains("GET"), "error: {message}");
    assert!(message.contains("/things"), "error: {message}");
}

#[test]
fn plugin_builder_accepts_distinct_routes() {
    let mut builder = PluginBuilder::new();
    builder.route(meta(HttpMethod::Get, "/things", "things"), || async {
        "list"
    });
    builder.route(meta(HttpMethod::Post, "/things", "things"), || async {
        "create"
    });

    let (_router, registry) = builder
        .build()
        .expect("distinct method+path pairs must build");
    assert_eq!(registry.len(), 2);
    assert_eq!(
        registry.methods_for_path("/things"),
        vec![HttpMethod::Get, HttpMethod::Post]
    );
}

#[test]
fn registry_rejects_conflicting_templates_and_param_mismatch() {
    // {id} vs {name} on the same method overlap semantically: rejected
    // with an error, not an axum panic at router build time.
    let by_name = EndpointMeta::new(HttpMethod::Get, "/things/{name}", "things", "by name")
        .param(ParamDef::path("name", ParamType::String));
    let result = Registry::new(vec![
        meta(HttpMethod::Get, "/things/{id}", "things"),
        by_name,
    ]);
    assert!(
        matches!(result, Err(RegistryError::ConflictingTemplate { .. })),
        "expected conflicting template, got {result:?}"
    );

    // Capture without matching path-parameter metadata.
    let missing = EndpointMeta::new(HttpMethod::Get, "/things/{id}", "things", "missing param");
    assert!(matches!(
        Registry::new(vec![missing]),
        Err(RegistryError::InvalidParams { .. })
    ));

    // Invalid path syntax is an error, not a panic.
    let bad = EndpointMeta::new(HttpMethod::Get, "/things/:id", "things", "old syntax");
    assert!(matches!(
        Registry::new(vec![bad]),
        Err(RegistryError::InvalidPath { .. })
    ));
}

#[test]
fn registry_rejects_cross_method_template_conflict() {
    // matchit rejects these at router build regardless of method, so the
    // registry must reject them first with an error.
    let by_name = EndpointMeta::new(HttpMethod::Post, "/things/{name}", "things", "by name")
        .param(ParamDef::path("name", ParamType::String));
    let result = Registry::new(vec![
        meta(HttpMethod::Get, "/things/{id}", "things"),
        by_name,
    ]);
    assert!(
        matches!(result, Err(RegistryError::ConflictingTemplate { .. })),
        "expected conflicting template, got {result:?}"
    );
}

#[test]
fn endpoint_meta_serializes_plugin_and_category() {
    // Both fields are serialized: `plugin` is the owning plugin and
    // `category` the catalog group, defaulting to the plugin name.
    let meta = meta(HttpMethod::Get, "/api/items", "items");
    assert_eq!(meta.plugin, "items");
    assert_eq!(meta.category, "items");
    let value = serde_json::to_value(&meta).expect("meta must serialize");
    assert_eq!(value["plugin"], serde_json::json!("items"));
    assert_eq!(value["category"], serde_json::json!("items"));

    // The category can be overridden independently of the plugin.
    let meta = meta.category("catalog");
    assert_eq!(meta.plugin, "items");
    assert_eq!(meta.category, "catalog");
    let value = serde_json::to_value(&meta).expect("meta must serialize");
    assert_eq!(value["plugin"], serde_json::json!("items"));
    assert_eq!(value["category"], serde_json::json!("catalog"));
}
