//! Plugin `items`: contoh resource CRUD in-memory (tanpa database).
//!
//! Endpoint (kategori `items`):
//! - `GET    /api/items`        list + search/tag/has_description/sort/pagination
//! - `POST   /api/items`        create -> 201 + `Location: /api/items/{id}`
//! - `GET    /api/items/{id}`   ambil satu item
//! - `PUT    /api/items/{id}`   full replace (field opsional hilang = default/null)
//! - `PATCH  /api/items/{id}`   partial update
//! - `DELETE /api/items/{id}`   hapus -> 204 tanpa body
//! - `HEAD   /api/items/{id}`   header saja, tanpa body
//! - `OPTIONS /api/items` dan `OPTIONS /api/items/{id}` -> 204 + `Allow`
//!   + `Accept-Patch: application/json`
//!
//! Pembagian file: [`routes`] registrasi + metadata, [`handlers`] HTTP
//! saja, [`service`] logika + store tanpa HTTP, [`types`] tipe +
//! validasi body/query agregasi.
//!
//! Keputusan API yang disengaja (didokumentasikan, bukan kebetulan):
//! - DELETE yang berhasil = 204 tanpa body; DELETE item yang tidak ada
//!   (termasuk DELETE kedua atas id yang sama) = 404 envelope. Jadi
//!   DELETE di sini tidak idempoten secara status: panggilan pertama
//!   204, berikutnya 404, supaya client tahu resource-nya memang sudah
//!   tidak ada.
//! - PATCH `description: null` menghapus deskripsi (double-option:
//!   field hilang = tidak diubah, `null` = clear, string = set).
//!   `name`/`quantity`/`tags` bernilai `null` adalah `INVALID_TYPE`
//!   pada field tersebut; body PATCH tanpa field yang dikenal -> 422
//!   `NO_FIELDS` pada field `body`.
//! - `name` dan tiap `tags` disimpan setelah di-trim; `description`
//!   disimpan apa adanya. Tag duplikat dipertahankan apa adanya.
//! - Field tak dikenal di body maupun query ditolak supaya typo
//!   ketahuan, bukan diam-diam diabaikan. Semua error field diagregasi
//!   jadi `details.errors: [{field, code, message}]` (error tag per
//!   indeks `tags[i]`): body 422, query 400 (termasuk error semantik
//!   pagination dan `per_page` melebihi `limits.max_per_page`).
//! - `search` mencocokkan substring case-insensitive pada name,
//!   description, dan tags. `tag` menyaring tag eksak case-insensitive.
//!   `sort` (`id`/`name`/`quantity`/`created_at`) dan `order`
//!   case-insensitive; seri dipecahkan `id` menaik walau `order=desc`.
//! - Id path diparsing manual: `abc`/`-1`/`0`/melebihi u64 -> 400
//!   `INVALID_PATH` (HEAD: status + header saja, tanpa body).
//! - OPTIONS pada `/api/items/{id}` menjawab untuk template path-nya
//!   dan tidak memeriksa keberadaan item (204 + Allow walau id belum
//!   ada, tapi id tidak valid tetap 400); HEAD sebaliknya memeriksa
//!   keberadaan (404 tanpa body bila tidak ada).
//! - Create saat store mencapai `limits.max_items` -> 507
//!   `STORE_FULL`, diperiksa sebelum id dialokasikan.
//! - Timestamp `created_at`/`updated_at` unix seconds (u64);
//!   `updated_at` selalu berubah pada replace/patch (minimal +1 detik
//!   dari nilai sebelumnya), walau dalam detik yang sama.

pub(crate) mod handlers;
pub(crate) mod routes;
pub(crate) mod service;
pub mod types;

pub use types::{CreateItem, Item, ListItemsQuery, PatchItem, ReplaceItem, SortField, SortOrder};

use crate::modules::loader::{Plugin, PluginBuilder};

pub(crate) const PLUGIN_NAME: &str = "items";
pub(crate) const COLLECTION_PATH: &str = "/api/items";
pub(crate) const ITEM_PATH: &str = "/api/items/{id}";

pub struct ItemsPlugin;

impl Plugin for ItemsPlugin {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn register(&self, builder: &mut PluginBuilder) {
        routes::register(builder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Arc;

    use axum::body::Body;
    use axum::http::{header, HeaderMap, Request, StatusCode};
    use axum::Router;
    use serde_json::{json, Value};
    use tower::ServiceExt;

    use crate::modules::state::AppState;
    use crate::plugins::params::HttpMethod;

    fn app() -> Router {
        let mut builder = PluginBuilder::new();
        ItemsPlugin.register(&mut builder);
        let (router, registry) = builder.build().expect("items plugin must register");
        router.with_state(AppState::new(Arc::new(registry)))
    }

    struct TestResponse {
        status: StatusCode,
        headers: HeaderMap,
        body: Vec<u8>,
    }

    impl TestResponse {
        fn json(&self) -> Value {
            serde_json::from_slice(&self.body).expect("response body must be JSON")
        }
        fn header(&self, name: &str) -> Option<String> {
            self.headers
                .get(name)
                .map(|value| value.to_str().unwrap().to_string())
        }
        /// Pasangan (field, code) dari `details.errors`.
        fn error_fields(&self) -> Vec<(String, String)> {
            self.json()["error"]["details"]["errors"]
                .as_array()
                .expect("error details must carry errors[]")
                .iter()
                .map(|error| {
                    (
                        error["field"].as_str().unwrap().to_string(),
                        error["code"].as_str().unwrap().to_string(),
                    )
                })
                .collect()
        }
    }

    async fn request(
        app: &Router,
        method: &str,
        uri: &str,
        json_body: Option<&str>,
    ) -> TestResponse {
        let mut builder = Request::builder().method(method).uri(uri);
        let body = match json_body {
            Some(text) => {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
                Body::from(text.to_string())
            }
            None => Body::empty(),
        };
        let response = app
            .clone()
            .oneshot(builder.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec();
        TestResponse {
            status,
            headers,
            body,
        }
    }

    async fn create(app: &Router, body: &str) -> TestResponse {
        request(app, "POST", "/api/items", Some(body)).await
    }

    #[test]
    fn plugin_name_is_items_and_metadata_is_complete() {
        assert_eq!(ItemsPlugin.name(), "items");
        let mut builder = PluginBuilder::new();
        ItemsPlugin.register(&mut builder);
        let (_router, registry) = builder.build().expect("items plugin must register");
        assert_eq!(registry.len(), 9);
        assert!(
            registry
                .endpoints()
                .iter()
                .all(|endpoint| endpoint.plugin == "items" && endpoint.category == "items"),
            "all endpoints must be plugin/category items"
        );
        assert_eq!(
            registry.methods_for_path("/api/items"),
            vec![HttpMethod::Get, HttpMethod::Post, HttpMethod::Options]
        );
        assert_eq!(
            registry.methods_for_path("/api/items/42"),
            vec![
                HttpMethod::Get,
                HttpMethod::Put,
                HttpMethod::Patch,
                HttpMethod::Delete,
                HttpMethod::Head,
                HttpMethod::Options,
            ]
        );
        // Metadata query list memuat parameter baru.
        let list = registry
            .endpoints()
            .iter()
            .find(|endpoint| endpoint.method == HttpMethod::Get && endpoint.path == "/api/items")
            .expect("list endpoint must be registered");
        let param_names: Vec<&str> = list
            .params
            .iter()
            .map(|param| param.name.as_str())
            .collect();
        assert_eq!(
            param_names,
            vec![
                "page",
                "per_page",
                "search",
                "sort",
                "order",
                "tag",
                "has_description"
            ]
        );
    }

    #[tokio::test]
    async fn create_get_and_location_header() {
        let app = app();
        let created = create(
            &app,
            r#"{"name":"  Kopi  ","description":"tubruk","quantity":3,"tags":[" minuman "]}"#,
        )
        .await;
        assert_eq!(created.status, StatusCode::CREATED);
        assert_eq!(created.header("location").as_deref(), Some("/api/items/1"));
        let body = created.json();
        assert_eq!(body["success"], json!(true));
        assert_eq!(body["data"]["id"], json!(1));
        assert_eq!(body["data"]["name"], json!("Kopi"));
        assert_eq!(body["data"]["tags"], json!(["minuman"]));
        assert!(body["data"]["created_at"].as_u64().unwrap() > 0);
        assert_eq!(body["data"]["created_at"], body["data"]["updated_at"]);

        let fetched = request(&app, "GET", "/api/items/1", None).await;
        assert_eq!(fetched.status, StatusCode::OK);
        assert_eq!(fetched.json()["data"], body["data"]);

        // Default quantity/tags/description; description null = None.
        let minimal = create(&app, r#"{"name":"Teh","description":null}"#).await;
        assert_eq!(minimal.status, StatusCode::CREATED);
        let data = &minimal.json()["data"];
        assert_eq!(data["description"], Value::Null);
        assert_eq!(data["quantity"], json!(0));
        assert_eq!(data["tags"], json!([]));
    }

    #[tokio::test]
    async fn validation_rejects_bad_payloads_with_422_aggregated_errors() {
        let app = app();
        for body in [
            r#"{"name":"   "}"#,
            r#"{"name":null}"#,
            r#"{"name":"x","quantity":null}"#,
            r#"{"name":"x","quantity":1000001}"#,
            r#"{"name":"x","quantity":-1}"#,
            r#"{"name":"x","tags":null}"#,
            r#"{"name":"x","tags":["a","b","c","d","e","f","g","h","i","j","k"]}"#,
            r#"{"name":"x","tags":["  "]}"#,
            r#"{"name":"x","unknown_field":1}"#,
            r#"{"quantity":1}"#,
        ] {
            let response = create(&app, body).await;
            assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
            let json = response.json();
            assert_eq!(json["success"], json!(false), "{body}");
            assert_eq!(json["error"]["code"], json!("VALIDATION_ERROR"), "{body}");
            assert!(!response.error_fields().is_empty(), "{body}");
        }
        let long_name = format!(r#"{{"name":"{}"}}"#, "a".repeat(101));
        assert_eq!(
            create(&app, &long_name).await.status,
            StatusCode::UNPROCESSABLE_ENTITY
        );

        // Agregasi: beberapa field rusak dilaporkan sekaligus, tags per
        // indeks.
        let aggregated = create(
            &app,
            r#"{"name":null,"quantity":-2,"tags":["ok",""],"bogus":1}"#,
        )
        .await;
        assert_eq!(aggregated.status, StatusCode::UNPROCESSABLE_ENTITY);
        let fields = aggregated.error_fields();
        for expected in [
            ("name", "INVALID_TYPE"),
            ("quantity", "OUT_OF_RANGE"),
            ("tags[1]", "EMPTY"),
            ("bogus", "UNKNOWN_FIELD"),
        ] {
            assert!(
                fields.contains(&(expected.0.to_string(), expected.1.to_string())),
                "{expected:?} missing from {fields:?}"
            );
        }

        // Tidak ada yang tersimpan dari payload rusak di atas.
        let list = request(&app, "GET", "/api/items", None).await;
        assert_eq!(list.json()["meta"]["pagination"]["total"], json!(0));
    }

    #[tokio::test]
    async fn list_search_sort_filter_and_pagination() {
        let app = app();
        create(&app, r#"{"name":"banana","quantity":5,"tags":["buah"]}"#).await;
        create(
            &app,
            r#"{"name":"Apple","description":"buah segar","quantity":5}"#,
        )
        .await;
        create(&app, r#"{"name":"cherry","quantity":9,"tags":["Buah"]}"#).await;

        let page = request(
            &app,
            "GET",
            "/api/items?sort=name&order=asc&per_page=2&page=1",
            None,
        )
        .await;
        assert_eq!(page.status, StatusCode::OK);
        let json = page.json();
        assert_eq!(json["meta"]["pagination"]["total"], json!(3));
        assert_eq!(json["meta"]["pagination"]["total_pages"], json!(2));
        assert_eq!(json["data"][0]["name"], json!("Apple"));
        assert_eq!(json["data"][1]["name"], json!("banana"));

        let desc = request(&app, "GET", "/api/items?sort=id&order=DESC", None).await;
        assert_eq!(desc.json()["data"][0]["id"], json!(3));

        // Sort baru quantity desc: 9 dulu, seri 5 id menaik.
        let by_quantity = request(&app, "GET", "/api/items?sort=quantity&order=desc", None).await;
        let ids: Vec<Value> = by_quantity.json()["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].clone())
            .collect();
        assert_eq!(ids, vec![json!(3), json!(1), json!(2)]);

        // Sort created_at diterima (seri satu detik -> id menaik).
        let by_created = request(&app, "GET", "/api/items?sort=created_at", None).await;
        assert_eq!(by_created.status, StatusCode::OK);
        assert_eq!(by_created.json()["data"][0]["id"], json!(1));

        let search = request(&app, "GET", "/api/items?search=BUAH", None).await;
        assert_eq!(search.json()["meta"]["pagination"]["total"], json!(3));

        // Tag eksak case-insensitive + has_description.
        let tagged = request(&app, "GET", "/api/items?tag=BUAH", None).await;
        assert_eq!(tagged.json()["meta"]["pagination"]["total"], json!(2));
        let no_desc = request(&app, "GET", "/api/items?has_description=false", None).await;
        assert_eq!(no_desc.json()["meta"]["pagination"]["total"], json!(2));
        let with_desc = request(
            &app,
            "GET",
            "/api/items?tag=buah&has_description=true",
            None,
        )
        .await;
        assert_eq!(with_desc.json()["meta"]["pagination"]["total"], json!(0));

        let beyond = request(&app, "GET", "/api/items?page=99", None).await;
        assert_eq!(beyond.status, StatusCode::OK);
        assert_eq!(beyond.json()["data"], json!([]));

        // Error query semantik sekarang 400 dengan errors[].
        for uri in [
            "/api/items?page=0",
            "/api/items?page=abc",
            "/api/items?per_page=0",
            "/api/items?per_page=101",
            "/api/items?sort=price",
            "/api/items?order=sideways",
            "/api/items?has_description=yes",
            "/api/items?bogus=1",
            "/api/items?page=1&page=2",
        ] {
            let response = request(&app, "GET", uri, None).await;
            assert_eq!(response.status, StatusCode::BAD_REQUEST, "{uri}");
            assert_eq!(response.json()["success"], json!(false), "{uri}");
            assert!(!response.error_fields().is_empty(), "{uri}");
        }
    }

    #[tokio::test]
    async fn put_replaces_patch_updates_and_clears_description() {
        let app = app();
        let created = create(
            &app,
            r#"{"name":"A","description":"lama","quantity":9,"tags":["x"]}"#,
        )
        .await;
        let created_at = created.json()["data"]["created_at"].clone();
        let updated_at = created.json()["data"]["updated_at"].as_u64().unwrap();

        let replaced = request(&app, "PUT", "/api/items/1", Some(r#"{"name":"B"}"#)).await;
        assert_eq!(replaced.status, StatusCode::OK);
        let data = &replaced.json()["data"];
        assert_eq!(data["name"], json!("B"));
        assert_eq!(data["description"], Value::Null);
        assert_eq!(data["quantity"], json!(0));
        assert_eq!(data["tags"], json!([]));
        assert_eq!(data["created_at"], created_at);
        // updated_at selalu berubah walau dalam detik yang sama.
        assert!(data["updated_at"].as_u64().unwrap() > updated_at);

        let patched = request(
            &app,
            "PATCH",
            "/api/items/1",
            Some(r#"{"description":"baru","quantity":2}"#),
        )
        .await;
        assert_eq!(patched.json()["data"]["description"], json!("baru"));
        assert_eq!(patched.json()["data"]["name"], json!("B"));

        // null membersihkan deskripsi, field lain tidak berubah.
        let cleared = request(
            &app,
            "PATCH",
            "/api/items/1",
            Some(r#"{"description":null}"#),
        )
        .await;
        assert_eq!(cleared.status, StatusCode::OK);
        assert_eq!(cleared.json()["data"]["description"], Value::Null);
        assert_eq!(cleared.json()["data"]["quantity"], json!(2));

        // Patch kosong = NO_FIELDS; name null = INVALID_TYPE.
        let empty = request(&app, "PATCH", "/api/items/1", Some(r#"{}"#)).await;
        assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            empty.error_fields(),
            vec![("body".to_string(), "NO_FIELDS".to_string())]
        );
        let null_name = request(&app, "PATCH", "/api/items/1", Some(r#"{"name":null}"#)).await;
        assert_eq!(null_name.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            null_name.error_fields(),
            vec![("name".to_string(), "INVALID_TYPE".to_string())]
        );

        for (method, body) in [("PUT", r#"{"name":"X"}"#), ("PATCH", r#"{"name":"X"}"#)] {
            let missing = request(&app, method, "/api/items/999", Some(body)).await;
            assert_eq!(missing.status, StatusCode::NOT_FOUND, "{method}");
            assert_eq!(missing.json()["error"]["code"], json!("NOT_FOUND"));
        }
    }

    #[tokio::test]
    async fn delete_head_options_and_not_found() {
        let app = app();
        create(&app, r#"{"name":"A"}"#).await;

        let fetched = request(&app, "GET", "/api/items/1", None).await;
        let head = request(&app, "HEAD", "/api/items/1", None).await;
        assert_eq!(head.status, StatusCode::OK);
        assert!(head.body.is_empty());
        assert_eq!(head.header("x-item-id").as_deref(), Some("1"));
        assert_eq!(
            head.header("content-type").as_deref(),
            Some("application/json")
        );
        // content-length HEAD = panjang body GET envelope.
        assert_eq!(
            head.header("content-length")
                .unwrap()
                .parse::<usize>()
                .unwrap(),
            fetched.body.len()
        );

        // HEAD error: status + header, tanpa body.
        for (uri, status) in [
            ("/api/items/999", StatusCode::NOT_FOUND),
            ("/api/items/abc", StatusCode::BAD_REQUEST),
            ("/api/items/0", StatusCode::BAD_REQUEST),
            ("/api/items/-1", StatusCode::BAD_REQUEST),
        ] {
            let head = request(&app, "HEAD", uri, None).await;
            assert_eq!(head.status, status, "{uri}");
            assert!(head.body.is_empty(), "{uri}");
            assert_eq!(
                head.header("content-type").as_deref(),
                Some("application/json"),
                "{uri}"
            );
            assert!(head.header("x-item-id").is_some(), "{uri}");
        }

        let options_collection = request(&app, "OPTIONS", "/api/items", None).await;
        assert_eq!(options_collection.status, StatusCode::NO_CONTENT);
        assert!(options_collection.body.is_empty());
        assert_eq!(
            options_collection.header("allow").as_deref(),
            Some("GET, POST, OPTIONS")
        );
        assert_eq!(
            options_collection.header("accept-patch").as_deref(),
            Some("application/json")
        );

        let options_item = request(&app, "OPTIONS", "/api/items/999", None).await;
        assert_eq!(options_item.status, StatusCode::NO_CONTENT);
        assert_eq!(
            options_item.header("allow").as_deref(),
            Some("GET, PUT, PATCH, DELETE, HEAD, OPTIONS")
        );
        assert_eq!(
            options_item.header("accept-patch").as_deref(),
            Some("application/json")
        );

        let deleted = request(&app, "DELETE", "/api/items/1", None).await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT);
        assert!(deleted.body.is_empty());

        // DELETE kedua = 404 envelope (keputusan yang didokumentasikan).
        let deleted_again = request(&app, "DELETE", "/api/items/1", None).await;
        assert_eq!(deleted_again.status, StatusCode::NOT_FOUND);
        assert_eq!(deleted_again.json()["success"], json!(false));

        let missing = request(&app, "GET", "/api/items/1", None).await;
        assert_eq!(missing.status, StatusCode::NOT_FOUND);
        assert_eq!(missing.json()["error"]["code"], json!("NOT_FOUND"));
    }

    #[tokio::test]
    async fn invalid_id_is_400_invalid_path_on_all_item_methods() {
        let app = app();
        create(&app, r#"{"name":"A"}"#).await;
        for bad_id in ["abc", "-1", "0", "18446744073709551616", "1.5"] {
            for (method, body) in [
                ("GET", None),
                ("PUT", Some(r#"{"name":"X"}"#)),
                ("PATCH", Some(r#"{"name":"X"}"#)),
                ("DELETE", None),
                ("OPTIONS", None),
            ] {
                let response = request(&app, method, &format!("/api/items/{bad_id}"), body).await;
                assert_eq!(
                    response.status,
                    StatusCode::BAD_REQUEST,
                    "{method} {bad_id}"
                );
                assert_eq!(
                    response.json()["error"]["code"],
                    json!("INVALID_PATH"),
                    "{method} {bad_id}"
                );
                assert_eq!(
                    response.error_fields(),
                    vec![("id".to_string(), "INVALID_PATH".to_string())],
                    "{method} {bad_id}"
                );
            }
        }
        // Item asli tidak tersentuh percobaan di atas.
        let fetched = request(&app, "GET", "/api/items/1", None).await;
        assert_eq!(fetched.json()["data"]["name"], json!("A"));
    }
}
