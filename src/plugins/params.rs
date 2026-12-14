//! Typed endpoint metadata: HTTP method, parameter definitions, and the
//! [`EndpointMeta`] record every plugin registers alongside its handler.
//!
//! This metadata is the single source of truth for routing (the loader takes
//! the path and method from [`EndpointMeta`]) and for the endpoint catalog
//! exposed by the registry, so the two can never drift apart.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// HTTP method of an endpoint.
///
/// Serializes as the uppercase verb (`"GET"`, `"POST"`, ...). Parsing via
/// [`FromStr`] is case-insensitive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HttpMethod {
    #[serde(rename = "GET")]
    Get,
    #[serde(rename = "POST")]
    Post,
    #[serde(rename = "PUT")]
    Put,
    #[serde(rename = "PATCH")]
    Patch,
    #[serde(rename = "DELETE")]
    Delete,
    #[serde(rename = "HEAD")]
    Head,
    #[serde(rename = "OPTIONS")]
    Options,
    #[serde(rename = "TRACE")]
    Trace,
}

impl HttpMethod {
    /// Uppercase verb, e.g. `"GET"`.
    pub const fn as_str(&self) -> &'static str {
        match self {
            HttpMethod::Get => "GET",
            HttpMethod::Post => "POST",
            HttpMethod::Put => "PUT",
            HttpMethod::Patch => "PATCH",
            HttpMethod::Delete => "DELETE",
            HttpMethod::Head => "HEAD",
            HttpMethod::Options => "OPTIONS",
            HttpMethod::Trace => "TRACE",
        }
    }
}

impl HttpMethod {
    /// Filter method axum yang persis method ini. Dipakai loader untuk
    /// membangun `MethodRouter` dari metadata, sehingga method handler
    /// tidak bisa beda dari `meta.method`. (Axum tetap melayani HEAD
    /// implisit dari GET; loader yang memblokirnya bila HEAD tidak
    /// terdaftar eksplisit di path itu.)
    pub const fn method_filter(&self) -> axum::routing::MethodFilter {
        use axum::routing::MethodFilter;
        match self {
            HttpMethod::Get => MethodFilter::GET,
            HttpMethod::Post => MethodFilter::POST,
            HttpMethod::Put => MethodFilter::PUT,
            HttpMethod::Patch => MethodFilter::PATCH,
            HttpMethod::Delete => MethodFilter::DELETE,
            HttpMethod::Head => MethodFilter::HEAD,
            HttpMethod::Options => MethodFilter::OPTIONS,
            HttpMethod::Trace => MethodFilter::TRACE,
        }
    }
}

impl fmt::Display for HttpMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Error returned when a string is not a known HTTP method.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseHttpMethodError {
    input: String,
}

impl fmt::Display for ParseHttpMethodError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid HTTP method {:?}: expected one of GET, POST, PUT, PATCH, DELETE, HEAD, OPTIONS, TRACE",
            self.input
        )
    }
}

impl std::error::Error for ParseHttpMethodError {}

impl FromStr for HttpMethod {
    type Err = ParseHttpMethodError;

    /// Case-insensitive: `"get"`, `"Get"`, and `"GET"` all parse.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_uppercase().as_str() {
            "GET" => Ok(HttpMethod::Get),
            "POST" => Ok(HttpMethod::Post),
            "PUT" => Ok(HttpMethod::Put),
            "PATCH" => Ok(HttpMethod::Patch),
            "DELETE" => Ok(HttpMethod::Delete),
            "HEAD" => Ok(HttpMethod::Head),
            "OPTIONS" => Ok(HttpMethod::Options),
            "TRACE" => Ok(HttpMethod::Trace),
            _ => Err(ParseHttpMethodError {
                input: s.to_owned(),
            }),
        }
    }
}

impl From<HttpMethod> for axum::http::Method {
    fn from(method: HttpMethod) -> Self {
        match method {
            HttpMethod::Get => axum::http::Method::GET,
            HttpMethod::Post => axum::http::Method::POST,
            HttpMethod::Put => axum::http::Method::PUT,
            HttpMethod::Patch => axum::http::Method::PATCH,
            HttpMethod::Delete => axum::http::Method::DELETE,
            HttpMethod::Head => axum::http::Method::HEAD,
            HttpMethod::Options => axum::http::Method::OPTIONS,
            HttpMethod::Trace => axum::http::Method::TRACE,
        }
    }
}

impl From<&HttpMethod> for axum::http::Method {
    fn from(method: &HttpMethod) -> Self {
        (*method).into()
    }
}

/// Where a parameter is carried in the request. Serializes lowercase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ParamLocation {
    Path,
    Query,
    Header,
    Body,
}

impl ParamLocation {
    pub const fn as_str(&self) -> &'static str {
        match self {
            ParamLocation::Path => "path",
            ParamLocation::Query => "query",
            ParamLocation::Header => "header",
            ParamLocation::Body => "body",
        }
    }
}

impl fmt::Display for ParamLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// JSON-ish type of a parameter. Serializes lowercase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ParamType {
    String,
    Integer,
    Number,
    Boolean,
    Object,
    Array,
}

impl ParamType {
    pub const fn as_str(&self) -> &'static str {
        match self {
            ParamType::String => "string",
            ParamType::Integer => "integer",
            ParamType::Number => "number",
            ParamType::Boolean => "boolean",
            ParamType::Object => "object",
            ParamType::Array => "array",
        }
    }
}

impl fmt::Display for ParamType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Definition of one endpoint parameter.
///
/// Build with [`ParamDef::path`], [`ParamDef::query`], [`ParamDef::header`],
/// or [`ParamDef::body`], then chain the setters. Path parameters default to
/// `required: true`; the others default to `false`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamDef {
    pub name: String,
    pub location: ParamLocation,
    #[serde(rename = "type")]
    pub param_type: ParamType,
    pub required: bool,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub example: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<serde_json::Value>,
}

impl ParamDef {
    fn new(name: impl Into<String>, location: ParamLocation, param_type: ParamType) -> Self {
        Self {
            name: name.into(),
            location,
            param_type,
            // A path segment is always present when the route matches.
            required: matches!(location, ParamLocation::Path),
            description: String::new(),
            example: None,
            default: None,
        }
    }

    pub fn path(name: impl Into<String>, param_type: ParamType) -> Self {
        Self::new(name, ParamLocation::Path, param_type)
    }

    pub fn query(name: impl Into<String>, param_type: ParamType) -> Self {
        Self::new(name, ParamLocation::Query, param_type)
    }

    pub fn header(name: impl Into<String>, param_type: ParamType) -> Self {
        Self::new(name, ParamLocation::Header, param_type)
    }

    pub fn body(name: impl Into<String>, param_type: ParamType) -> Self {
        Self::new(name, ParamLocation::Body, param_type)
    }

    pub fn required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    pub fn example(mut self, example: serde_json::Value) -> Self {
        self.example = Some(example);
        self
    }

    pub fn default(mut self, default: serde_json::Value) -> Self {
        self.default = Some(default);
        self
    }
}

/// Metadata describing one endpoint: its method, path, owning plugin,
/// catalog category, human summary, and typed parameters.
///
/// The loader routes on `method` + `path` from this struct, and the registry
/// catalogs the same record, so docs and routing share one source of truth.
///
/// `category` groups endpoints in the catalog (the `category` filter of
/// `GET /api/endpoints`) independently of the owning plugin. It defaults to
/// the plugin name in [`EndpointMeta::new`]; override it with
/// [`EndpointMeta::category`] when a plugin's endpoints belong to a
/// different (or several) catalog groups.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EndpointMeta {
    pub method: HttpMethod,
    pub path: String,
    pub plugin: String,
    /// Catalog group; serialized alongside the rest of the metadata.
    /// `default` keeps older catalog JSON (without this field) readable.
    #[serde(default)]
    pub category: String,
    pub summary: String,
    pub description: String,
    pub params: Vec<ParamDef>,
}

impl EndpointMeta {
    pub fn new(
        method: HttpMethod,
        path: impl Into<String>,
        plugin: impl Into<String>,
        summary: impl Into<String>,
    ) -> Self {
        let plugin = plugin.into();
        Self {
            method,
            path: path.into(),
            // Category defaults to the owning plugin; see `.category(...)`.
            category: plugin.clone(),
            plugin,
            summary: summary.into(),
            description: String::new(),
            params: Vec::new(),
        }
    }

    /// Override the catalog category (defaults to the plugin name).
    pub fn category(mut self, category: impl Into<String>) -> Self {
        self.category = category.into();
        self
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    pub fn param(mut self, param: ParamDef) -> Self {
        self.params.push(param);
        self
    }

    pub fn params(mut self, params: Vec<ParamDef>) -> Self {
        self.params.extend(params);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn http_method_serializes_uppercase_and_parses_case_insensitively() {
        assert_eq!(serde_json::to_value(HttpMethod::Get).unwrap(), json!("GET"));
        assert_eq!(
            serde_json::to_value(HttpMethod::Delete).unwrap(),
            json!("DELETE")
        );
        assert_eq!("get".parse::<HttpMethod>().unwrap(), HttpMethod::Get);
        assert_eq!("Patch".parse::<HttpMethod>().unwrap(), HttpMethod::Patch);
        assert_eq!(HttpMethod::Options.as_str(), "OPTIONS");
        assert_eq!(HttpMethod::Head.to_string(), "HEAD");
        let err = "FETCH".parse::<HttpMethod>().unwrap_err();
        assert!(err.to_string().contains("FETCH"), "{err}");
    }

    #[test]
    fn http_method_converts_to_axum_method() {
        assert_eq!(
            axum::http::Method::from(HttpMethod::Put),
            axum::http::Method::PUT
        );
        assert_eq!(
            axum::http::Method::from(&HttpMethod::Trace),
            axum::http::Method::TRACE
        );
    }

    #[test]
    fn param_def_builder_and_serialization() {
        let param = ParamDef::query("limit", ParamType::Integer)
            .required(false)
            .description("Max items")
            .example(json!(20))
            .default(json!(10));
        assert_eq!(param.location, ParamLocation::Query);
        let value = serde_json::to_value(&param).unwrap();
        assert_eq!(value["name"], json!("limit"));
        assert_eq!(value["location"], json!("query"));
        assert_eq!(value["type"], json!("integer"));
        assert_eq!(value["example"], json!(20));
        assert_eq!(value["default"], json!(10));

        // Path params are required by default; absent example/default are skipped.
        let path_param = ParamDef::path("id", ParamType::String);
        assert!(path_param.required);
        let value = serde_json::to_value(&path_param).unwrap();
        assert!(value.get("example").is_none());
        assert!(value.get("default").is_none());
    }

    #[test]
    fn endpoint_meta_builder() {
        let meta = EndpointMeta::new(HttpMethod::Get, "/items/{id}", "items", "Get one item")
            .description("Fetch a single item by id")
            .param(ParamDef::path("id", ParamType::String))
            .params(vec![ParamDef::header("x-request-id", ParamType::String)]);
        assert_eq!(meta.method, HttpMethod::Get);
        assert_eq!(meta.params.len(), 2);
        // Category defaults to the owning plugin and is serialized.
        assert_eq!(meta.category, "items");
        let value = serde_json::to_value(&meta).unwrap();
        assert_eq!(value["method"], json!("GET"));
        assert_eq!(value["plugin"], json!("items"));
        assert_eq!(value["category"], json!("items"));

        // ... and can be overridden independently of the plugin.
        let meta = meta.category("catalog");
        assert_eq!(meta.plugin, "items");
        assert_eq!(meta.category, "catalog");
        let value = serde_json::to_value(&meta).unwrap();
        assert_eq!(value["category"], json!("catalog"));
    }
}
