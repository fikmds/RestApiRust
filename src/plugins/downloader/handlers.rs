use axum::extract::State;
use axum::Json;

use crate::modules::error::ApiResult;
use crate::modules::extractors::ValidatedQuery;
use crate::modules::response::{ok, SuccessEnvelope};
use crate::modules::state::AppState;

use super::service::{self, ExtractResult, ProbeResult, TikTokResult, YouTubeResult};
use super::types::{ExtractQuery, TikTokQuery, UrlOnlyQuery};

pub(crate) async fn tiktok(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<TikTokQuery>,
) -> ApiResult<Json<SuccessEnvelope<TikTokResult>>> {
    Ok(ok(service::tiktok(&state, &query).await?))
}

pub(crate) async fn youtube(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<UrlOnlyQuery>,
) -> ApiResult<Json<SuccessEnvelope<YouTubeResult>>> {
    Ok(ok(service::youtube(&state, &query).await?))
}

pub(crate) async fn extract(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<ExtractQuery>,
) -> ApiResult<Json<SuccessEnvelope<ExtractResult>>> {
    Ok(ok(service::extract(&state, &query).await?))
}

pub(crate) async fn probe(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<UrlOnlyQuery>,
) -> ApiResult<Json<SuccessEnvelope<ProbeResult>>> {
    Ok(ok(service::probe(&state, &query).await?))
}
