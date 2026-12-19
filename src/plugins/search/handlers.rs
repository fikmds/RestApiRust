use axum::extract::State;
use axum::Json;
use serde_json::json;

use crate::modules::error::ApiResult;
use crate::modules::extractors::ValidatedQuery;
use crate::modules::response::{ok, SuccessEnvelope};
use crate::modules::state::AppState;

use super::service::{
    self, BookSearchResult, CratesSearchResult, DictionaryResult, GitHubSearchResult,
    MusicSearchResult, WikipediaSearchResult,
};
use super::types::{
    BasicSearchQuery, DictionaryQuery, GitHubSearchQuery, MusicSearchQuery, WikipediaSearchQuery,
};

fn list_meta(limit: usize, returned: usize, total: u64) -> serde_json::Value {
    json!({ "limit": limit, "returned": returned, "total": total })
}

pub(crate) async fn wikipedia(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<WikipediaSearchQuery>,
) -> ApiResult<Json<SuccessEnvelope<WikipediaSearchResult>>> {
    let data = service::wikipedia(&state, &query).await?;
    let meta = list_meta(query.limit, data.items.len(), data.total);
    Ok(Json(SuccessEnvelope::with_meta(data, meta)))
}

pub(crate) async fn github(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<GitHubSearchQuery>,
) -> ApiResult<Json<SuccessEnvelope<GitHubSearchResult>>> {
    let data = service::github(&state, &query).await?;
    let meta = list_meta(query.limit, data.items.len(), data.total);
    Ok(Json(SuccessEnvelope::with_meta(data, meta)))
}

pub(crate) async fn crates(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<BasicSearchQuery>,
) -> ApiResult<Json<SuccessEnvelope<CratesSearchResult>>> {
    let data = service::crates(&state, &query).await?;
    let meta = list_meta(query.limit, data.items.len(), data.total);
    Ok(Json(SuccessEnvelope::with_meta(data, meta)))
}

pub(crate) async fn music(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<MusicSearchQuery>,
) -> ApiResult<Json<SuccessEnvelope<MusicSearchResult>>> {
    let data = service::music(&state, &query).await?;
    let meta = list_meta(query.limit, data.items.len(), data.total as u64);
    Ok(Json(SuccessEnvelope::with_meta(data, meta)))
}

pub(crate) async fn books(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<BasicSearchQuery>,
) -> ApiResult<Json<SuccessEnvelope<BookSearchResult>>> {
    let data = service::books(&state, &query).await?;
    let meta = list_meta(query.limit, data.items.len(), data.total);
    Ok(Json(SuccessEnvelope::with_meta(data, meta)))
}

pub(crate) async fn dictionary(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<DictionaryQuery>,
) -> ApiResult<Json<SuccessEnvelope<DictionaryResult>>> {
    Ok(ok(service::dictionary(&state, &query).await?))
}
