//! Registry metadata endpoint dari semua plugin.
//!
//! Registry adalah sumber kebenaran untuk daftar endpoint yang terdaftar:
//! dipakai endpoint katalog (list/filter) dan handler OPTIONS/405 untuk
//! menyusun header `Allow`. Konstruksi registry memvalidasi semua metadata
//! dan menolak, dengan error (bukan panic), registrasi yang:
//! - duplikat method+path persis,
//! - template path yang ekuivalen secara semantik (`/items/{id}` vs
//!   `/items/{name}`) pada method yang sama,
//! - path tidak valid (tidak diawali `/`, mengandung `?`/`#`, segmen
//!   kosong, sintaks capture rusak, capture duplikat, wildcard bukan di
//!   segmen terakhir),
//! - parameter `path` di metadata yang tidak persis cocok dengan capture
//!   di template (kurang, lebih, duplikat, atau `required: false`),
//! - parameter duplikat (nama+lokasi sama) dalam satu endpoint.
//!
//! Dengan begitu konflik antar-plugin ketahuan di startup sebagai
//! [`RegistryError`] yang bisa dites, bukan panic matchit/axum.

use std::collections::HashSet;

use thiserror::Error;

use crate::plugins::params::{EndpointMeta, HttpMethod, ParamLocation};

#[derive(Debug, Error)]
pub enum RegistryError {
    #[error("duplicate endpoint registration: {method} {path}")]
    Duplicate { method: HttpMethod, path: String },
    #[error(
        "conflicting endpoint template: {method} {path} overlaps already registered {existing}"
    )]
    ConflictingTemplate {
        method: HttpMethod,
        path: String,
        existing: String,
    },
    #[error("invalid endpoint path {path:?}: {reason}")]
    InvalidPath { path: String, reason: String },
    #[error("invalid parameters for {method} {path}: {reason}")]
    InvalidParams {
        method: HttpMethod,
        path: String,
        reason: String,
    },
    #[error(
        "plugin name mismatch: plugin {expected:?} registered {method} {path} \
         with meta.plugin {found:?}"
    )]
    PluginMismatch {
        expected: String,
        found: String,
        method: HttpMethod,
        path: String,
    },
    #[error("duplicate plugin name: {plugin}")]
    DuplicatePlugin { plugin: String },
}

#[derive(Debug, Default)]
pub struct Registry {
    endpoints: Vec<EndpointMeta>,
}

impl Registry {
    /// Bangun registry dari metadata semua plugin, dengan validasi penuh
    /// (lihat dokumentasi modul). Urutan endpoint dipertahankan sesuai
    /// urutan registrasi.
    pub fn new(endpoints: Vec<EndpointMeta>) -> Result<Self, RegistryError> {
        let mut seen: HashSet<(HttpMethod, String)> = HashSet::with_capacity(endpoints.len());
        let mut templates: Vec<&str> = Vec::new();
        for endpoint in &endpoints {
            let captures = validate_path(&endpoint.path)?;
            validate_params(endpoint, &captures)?;

            if !seen.insert((endpoint.method, endpoint.path.clone())) {
                return Err(RegistryError::Duplicate {
                    method: endpoint.method,
                    path: endpoint.path.clone(),
                });
            }
            // Konflik template dicek lintas-method: matchit menolak dua
            // template yang capture-nya beda nama di posisi segmen yang
            // sama walau method-nya beda, jadi registry harus menolaknya
            // lebih dulu sebagai error, bukan panic saat router dibangun.
            for existing in &templates {
                if templates_conflict(existing, &endpoint.path) {
                    return Err(RegistryError::ConflictingTemplate {
                        method: endpoint.method,
                        path: endpoint.path.clone(),
                        existing: existing.to_string(),
                    });
                }
            }
            if !templates.contains(&endpoint.path.as_str()) {
                templates.push(endpoint.path.as_str());
            }
        }
        Ok(Self { endpoints })
    }

    pub fn endpoints(&self) -> &[EndpointMeta] {
        &self.endpoints
    }

    pub fn len(&self) -> usize {
        self.endpoints.len()
    }

    pub fn is_empty(&self) -> bool {
        self.endpoints.is_empty()
    }

    /// Cari satu endpoint persis berdasarkan method+path template.
    pub fn get(&self, method: HttpMethod, path: &str) -> Option<&EndpointMeta> {
        self.endpoints
            .iter()
            .find(|e| e.method == method && e.path == path)
    }

    /// Cari endpoint yang cocok dengan method + path request konkret
    /// (template `{id}` cocok dengan segmen konkret). Template yang
    /// persis sama dengan path didahulukan daripada template ber-capture
    /// yang juga cocok. Dipakai middleware query guard.
    pub fn match_endpoint(&self, method: HttpMethod, path: &str) -> Option<&EndpointMeta> {
        self.endpoints
            .iter()
            .find(|e| e.method == method && e.path == path)
            .or_else(|| {
                self.endpoints
                    .iter()
                    .find(|e| e.method == method && path_matches(&e.path, path))
            })
    }

    /// Filter endpoint. Semua argumen opsional dan digabung dengan AND:
    /// - `method`: method persis.
    /// - `plugin`: nama plugin persis (string kosong = tanpa filter).
    /// - `search`: substring case-insensitive pada method, path, plugin,
    ///   category, summary, dan description (string kosong = tanpa filter).
    pub fn filter(
        &self,
        method: Option<HttpMethod>,
        plugin: Option<&str>,
        search: Option<&str>,
    ) -> Vec<&EndpointMeta> {
        let plugin = plugin.map(str::trim).filter(|p| !p.is_empty());
        let needle = search
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty());

        self.endpoints
            .iter()
            .filter(|e| {
                if let Some(method) = method {
                    if e.method != method {
                        return false;
                    }
                }
                if let Some(plugin) = plugin {
                    if e.plugin != plugin {
                        return false;
                    }
                }
                if let Some(needle) = &needle {
                    let haystack = format!(
                        "{} {} {} {} {} {}",
                        e.method, e.path, e.plugin, e.category, e.summary, e.description
                    )
                    .to_lowercase();
                    if !haystack.contains(needle.as_str()) {
                        return false;
                    }
                }
                true
            })
            .collect()
    }

    /// Method yang terdaftar untuk sebuah path, tanpa duplikat, urutan
    /// registrasi. Cocok untuk header `Allow` pada respons OPTIONS/405.
    ///
    /// `path` boleh berupa path template terdaftar (`/items/{id}`) maupun
    /// path request konkret (`/items/42`); semua template yang cocok
    /// digabung (path statis dan template bisa sama-sama cocok).
    pub fn methods_for_path(&self, path: &str) -> Vec<HttpMethod> {
        let mut methods: Vec<HttpMethod> = Vec::new();
        for endpoint in &self.endpoints {
            if (endpoint.path == path || path_matches(&endpoint.path, path))
                && !methods.contains(&endpoint.method)
            {
                methods.push(endpoint.method);
            }
        }
        methods
    }

    /// Nama plugin yang terdaftar, tanpa duplikat, urutan registrasi.
    pub fn plugins(&self) -> Vec<&str> {
        let mut plugins: Vec<&str> = Vec::new();
        for endpoint in &self.endpoints {
            let plugin: &str = &endpoint.plugin;
            if !plugins.contains(&plugin) {
                plugins.push(plugin);
            }
        }
        plugins
    }
}

/// Validasi template path axum 0.8 dan kembalikan nama capture-nya
/// (`{id}` -> `id`, `{*rest}` -> `rest`).
fn validate_path(path: &str) -> Result<Vec<String>, RegistryError> {
    let invalid = |reason: &str| RegistryError::InvalidPath {
        path: path.to_string(),
        reason: reason.to_string(),
    };
    if !path.starts_with('/') {
        return Err(invalid("path must start with '/'"));
    }
    if path.contains(['?', '#', ' ', '\\']) {
        return Err(invalid(
            "path must not contain '?', '#', spaces, or backslashes",
        ));
    }
    if path.len() > 1 && path.ends_with('/') {
        return Err(invalid("path must not end with '/' (except the root path)"));
    }

    let segments: Vec<&str> = path.split('/').skip(1).collect();
    let mut captures: Vec<String> = Vec::new();
    for (index, segment) in segments.iter().enumerate() {
        if segment.is_empty() {
            if path != "/" {
                return Err(invalid("path must not contain empty segments"));
            }
            continue;
        }
        if segment.starts_with(':') {
            return Err(invalid(
                "':param' syntax is not supported by axum 0.8; use '{param}'",
            ));
        }
        if segment.contains(['{', '}']) {
            let Some(inner) = segment.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
                return Err(invalid(
                    "capture segment must look like '{name}' or '{*name}'",
                ));
            };
            let (name, wildcard) = match inner.strip_prefix('*') {
                Some(name) => (name, true),
                None => (inner, false),
            };
            if name.is_empty()
                || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                || name.chars().next().is_some_and(|c| c.is_ascii_digit())
            {
                return Err(invalid("capture name must be a valid identifier"));
            }
            if wildcard && index != segments.len() - 1 {
                return Err(invalid("wildcard capture must be the last segment"));
            }
            if captures.iter().any(|c| c == name) {
                return Err(invalid("duplicate capture name in path"));
            }
            captures.push(name.to_string());
        }
    }
    Ok(captures)
}

/// Apakah dua template path konflik di pohon routing matchit: pada posisi
/// segmen yang sama (dengan awalan yang kompatibel), capture beda nama,
/// atau wildcard berhadapan dengan capture/statis lain.
fn templates_conflict(a: &str, b: &str) -> bool {
    if a == b {
        return false;
    }
    let seg_a: Vec<&str> = a.split('/').collect();
    let seg_b: Vec<&str> = b.split('/').collect();
    for (x, y) in seg_a.iter().zip(seg_b.iter()) {
        let cap_x = capture_name(x);
        let cap_y = capture_name(y);
        match (cap_x, cap_y) {
            (Some((name_x, wild_x)), Some((name_y, wild_y))) => {
                if name_x != name_y || wild_x != wild_y {
                    return true;
                }
            }
            (Some((_, true)), None) | (None, Some((_, true))) => return true,
            (Some(_), None) | (None, Some(_)) => {
                // Capture vs segmen statis: matchit mengizinkan, statis menang.
                return false;
            }
            (None, None) => {
                if x != y {
                    return false;
                }
            }
        }
    }
    false
}

/// Nama + flag wildcard bila segmen adalah capture `{name}`/`{*name}`.
fn capture_name(segment: &str) -> Option<(&str, bool)> {
    let inner = segment.strip_prefix('{')?.strip_suffix('}')?;
    match inner.strip_prefix('*') {
        Some(name) => Some((name, true)),
        None => Some((inner, false)),
    }
}

/// Parameter metadata harus konsisten: tidak ada duplikat nama+lokasi, dan
/// parameter lokasi `path` persis sama himpunannya dengan capture template
/// serta semuanya `required`.
fn validate_params(endpoint: &EndpointMeta, captures: &[String]) -> Result<(), RegistryError> {
    let invalid = |reason: String| RegistryError::InvalidParams {
        method: endpoint.method,
        path: endpoint.path.clone(),
        reason,
    };

    let mut seen: HashSet<(&str, ParamLocation)> = HashSet::new();
    let mut path_params: Vec<&str> = Vec::new();
    for param in &endpoint.params {
        if param.name.trim().is_empty() {
            return Err(invalid("parameter name must not be empty".to_string()));
        }
        if !seen.insert((param.name.as_str(), param.location)) {
            return Err(invalid(format!(
                "duplicate parameter {:?} in location {}",
                param.name, param.location
            )));
        }
        if param.location == ParamLocation::Path {
            if !param.required {
                return Err(invalid(format!(
                    "path parameter {:?} must be required",
                    param.name
                )));
            }
            path_params.push(param.name.as_str());
        }
    }

    for capture in captures {
        if !path_params.contains(&capture.as_str()) {
            return Err(invalid(format!(
                "missing path parameter metadata for capture {{{capture}}}"
            )));
        }
    }
    for name in &path_params {
        if !captures.iter().any(|c| c == name) {
            return Err(invalid(format!(
                "path parameter {name:?} has no matching capture in the path template"
            )));
        }
    }
    Ok(())
}

/// Apakah path request konkret cocok dengan path template terdaftar.
/// Capture `{name}` cocok dengan satu segmen non-kosong; wildcard
/// `{*name}` menelan sisa path (boleh kosong).
pub fn path_matches(template: &str, path: &str) -> bool {
    let template_segments: Vec<&str> = template.split('/').collect();
    let path_segments: Vec<&str> = path.split('/').collect();

    for (i, segment) in template_segments.iter().enumerate() {
        if segment.starts_with("{*") && segment.ends_with('}') {
            return path_segments.len() >= i;
        }
        match path_segments.get(i) {
            None => return false,
            Some(actual) => {
                let is_param = segment.starts_with('{') && segment.ends_with('}');
                if !is_param && segment != actual {
                    return false;
                }
                if is_param && actual.is_empty() {
                    return false;
                }
            }
        }
    }
    template_segments.len() == path_segments.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::params::{ParamDef, ParamType};

    fn ep(method: HttpMethod, path: &str, plugin: &str, summary: &str) -> EndpointMeta {
        let mut meta = EndpointMeta::new(method, path, plugin, summary);
        if path.contains("{id}") {
            meta.params.push(ParamDef::path("id", ParamType::Integer));
        }
        meta
    }

    fn sample() -> Registry {
        Registry::new(vec![
            ep(HttpMethod::Get, "/items", "items", "List items"),
            ep(HttpMethod::Post, "/items", "items", "Create item"),
            ep(HttpMethod::Get, "/items/{id}", "items", "Get item"),
            ep(HttpMethod::Get, "/health", "system", "Health check"),
        ])
        .unwrap()
    }

    #[test]
    fn duplicate_method_path_is_rejected() {
        let result = Registry::new(vec![
            ep(HttpMethod::Get, "/items", "items", "List items"),
            ep(HttpMethod::Get, "/items", "other", "Duplicate"),
        ]);
        match result {
            Err(RegistryError::Duplicate { method, path }) => {
                assert_eq!(method.as_str(), "GET");
                assert_eq!(path, "/items");
            }
            other => panic!("expected duplicate error, got {other:?}"),
        }
        // Method berbeda pada path yang sama bukan duplikat.
        assert!(Registry::new(vec![
            ep(HttpMethod::Get, "/items", "items", "List"),
            ep(HttpMethod::Post, "/items", "items", "Create"),
        ])
        .is_ok());
    }

    #[test]
    fn conflicting_template_is_rejected_not_panicked() {
        let mut other = ep(HttpMethod::Get, "/items/{name}", "items", "Get by name");
        other.params = vec![ParamDef::path("name", ParamType::String)];
        let result = Registry::new(vec![
            ep(HttpMethod::Get, "/items/{id}", "items", "Get item"),
            other,
        ]);
        assert!(
            matches!(result, Err(RegistryError::ConflictingTemplate { .. })),
            "expected conflicting template error, got {result:?}"
        );
    }

    #[test]
    fn invalid_path_and_param_mismatch_are_rejected() {
        for path in [
            "items",
            "/items/:id",
            "/items//x",
            "/items/{id",
            "/items?x=1",
        ] {
            let result = Registry::new(vec![ep(HttpMethod::Get, path, "items", "x")]);
            assert!(
                matches!(result, Err(RegistryError::InvalidPath { .. })),
                "path {path} should be invalid, got {result:?}"
            );
        }
        // Capture tanpa metadata parameter path.
        let mut missing = ep(HttpMethod::Get, "/items/{id}", "items", "x");
        missing.params.clear();
        assert!(matches!(
            Registry::new(vec![missing]),
            Err(RegistryError::InvalidParams { .. })
        ));
        // Metadata parameter path tanpa capture.
        let mut extra = ep(HttpMethod::Get, "/items", "items", "x");
        extra.params.push(ParamDef::path("id", ParamType::Integer));
        assert!(matches!(
            Registry::new(vec![extra]),
            Err(RegistryError::InvalidParams { .. })
        ));
    }

    #[test]
    fn filter_by_method_plugin_and_search() {
        let registry = sample();
        assert_eq!(registry.filter(None, None, None).len(), 4);
        assert_eq!(registry.filter(Some(HttpMethod::Get), None, None).len(), 3);
        assert_eq!(registry.filter(None, Some("items"), None).len(), 3);
        assert_eq!(registry.filter(None, Some("system"), None).len(), 1);
        assert_eq!(
            registry
                .filter(Some(HttpMethod::Get), Some("items"), None)
                .len(),
            2
        );
        // Search case-insensitive, kena summary maupun path.
        assert_eq!(registry.filter(None, None, Some("health")).len(), 1);
        assert_eq!(registry.filter(None, None, Some("ITEM")).len(), 3);
        assert_eq!(registry.filter(None, None, Some("tidak-ada")).len(), 0);
        // String kosong dianggap tanpa filter.
        assert_eq!(registry.filter(None, Some(""), Some("")).len(), 4);
    }

    #[test]
    fn methods_for_path_exact_and_template() {
        let registry = sample();
        let methods: Vec<&str> = registry
            .methods_for_path("/items")
            .iter()
            .map(|m| m.as_str())
            .collect();
        assert_eq!(methods, vec!["GET", "POST"]);

        // Path konkret cocok ke template /items/{id}.
        let methods: Vec<&str> = registry
            .methods_for_path("/items/42")
            .iter()
            .map(|m| m.as_str())
            .collect();
        assert_eq!(methods, vec!["GET"]);

        assert!(registry.methods_for_path("/tidak-ada").is_empty());
    }
}
