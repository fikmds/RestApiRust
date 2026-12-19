use axum::extract::State;
use axum::Json;
use serde::Serialize;
use serde_json::json;

use crate::modules::error::ApiResult;
use crate::modules::extractors::ValidatedQuery;
use crate::modules::response::{ok, SuccessEnvelope};
use crate::modules::state::AppState;

use super::service::{self, ExtractResult, ProbeResult, TikTokResult, YouTubeResult};
use super::types::{ExtractQuery, TikTokQuery, UrlOnlyQuery};

fn degraded<T: Serialize>(
    data: T,
    degraded: bool,
    upstream_status: Option<u16>,
) -> Json<SuccessEnvelope<T>> {
    if !degraded {
        return ok(data);
    }
    let mut meta = json!({ "degraded": true });
    if let Some(status) = upstream_status {
        meta["upstream_status"] = json!(status);
    }
    Json(SuccessEnvelope::with_meta(data, meta))
}

pub(crate) async fn tiktok(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<TikTokQuery>,
) -> ApiResult<Json<SuccessEnvelope<TikTokResult>>> {
    let data = service::tiktok(&state, &query).await?;
    let (d, st) = (data.degraded, data.upstream_status);
    Ok(degraded(data, d, st))
}

pub(crate) async fn youtube(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<UrlOnlyQuery>,
) -> ApiResult<Json<SuccessEnvelope<YouTubeResult>>> {
    let data = service::youtube(&state, &query).await?;
    let (d, st) = (data.degraded, data.upstream_status);
    Ok(degraded(data, d, st))
}

pub(crate) async fn extract(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<ExtractQuery>,
) -> ApiResult<Json<SuccessEnvelope<ExtractResult>>> {
    let data = service::extract(&state, &query).await?;
    let (d, st) = (data.degraded, data.upstream_status);
    Ok(degraded(data, d, st))
}

pub(crate) async fn probe(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<UrlOnlyQuery>,
) -> ApiResult<Json<SuccessEnvelope<ProbeResult>>> {
    let data = service::probe(&state, &query).await?;
    let (d, st) = (data.degraded, data.upstream_status);
    Ok(degraded(data, d, st))
}
