use axum::extract::State;
use axum::Json;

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

pub(crate) async fn wikipedia(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<WikipediaSearchQuery>,
) -> ApiResult<Json<SuccessEnvelope<WikipediaSearchResult>>> {
    Ok(ok(service::wikipedia(&state, &query).await?))
}

pub(crate) async fn github(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<GitHubSearchQuery>,
) -> ApiResult<Json<SuccessEnvelope<GitHubSearchResult>>> {
    Ok(ok(service::github(&state, &query).await?))
}

pub(crate) async fn crates(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<BasicSearchQuery>,
) -> ApiResult<Json<SuccessEnvelope<CratesSearchResult>>> {
    Ok(ok(service::crates(&state, &query).await?))
}

pub(crate) async fn music(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<MusicSearchQuery>,
) -> ApiResult<Json<SuccessEnvelope<MusicSearchResult>>> {
    Ok(ok(service::music(&state, &query).await?))
}

pub(crate) async fn books(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<BasicSearchQuery>,
) -> ApiResult<Json<SuccessEnvelope<BookSearchResult>>> {
    Ok(ok(service::books(&state, &query).await?))
}

pub(crate) async fn dictionary(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<DictionaryQuery>,
) -> ApiResult<Json<SuccessEnvelope<DictionaryResult>>> {
    Ok(ok(service::dictionary(&state, &query).await?))
}
