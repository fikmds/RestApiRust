use axum::extract::State;
use axum::Json;
use serde_json::{json, Value};

use crate::modules::error::ApiResult;
use crate::modules::extractors::ValidatedQuery;
use crate::modules::response::{ok, SuccessEnvelope};
use crate::modules::state::AppState;

use super::service::{self, FactsSearchResult, OnThisDayResult, QuotesResult, RandomFactResult};
use super::types::{FactsSearchQuery, OnThisDayQuery, QuotesQuery, RandomFactQuery};

fn list_meta(
    limit: usize,
    returned: usize,
    total: usize,
    degraded: bool,
    status: Option<u16>,
) -> Value {
    let mut meta = json!({ "limit": limit, "returned": returned, "total": total });
    if degraded {
        meta["degraded"] = json!(true);
        if let Some(status) = status {
            meta["upstream_status"] = json!(status);
        }
    }
    meta
}

pub(crate) async fn search(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<FactsSearchQuery>,
) -> ApiResult<Json<SuccessEnvelope<FactsSearchResult>>> {
    let data = service::search(&state, &query).await?;
    let meta = list_meta(
        query.limit,
        data.items.len(),
        data.total,
        data.degraded,
        data.upstream_status,
    );
    Ok(Json(SuccessEnvelope::with_meta(data, meta)))
}

pub(crate) async fn random(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<RandomFactQuery>,
) -> ApiResult<Json<SuccessEnvelope<RandomFactResult>>> {
    let data = service::random(&state, &query).await?;
    if data.degraded {
        let mut meta = json!({ "degraded": true });
        if let Some(status) = data.upstream_status {
            meta["upstream_status"] = json!(status);
        }
        return Ok(Json(SuccessEnvelope::with_meta(data, meta)));
    }
    Ok(ok(data))
}

pub(crate) async fn on_this_day(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<OnThisDayQuery>,
) -> ApiResult<Json<SuccessEnvelope<OnThisDayResult>>> {
    let data = service::on_this_day(&state, &query).await?;
    let meta = list_meta(query.limit, data.items.len(), data.total, false, None);
    Ok(Json(SuccessEnvelope::with_meta(data, meta)))
}

pub(crate) async fn quotes(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<QuotesQuery>,
) -> ApiResult<Json<SuccessEnvelope<QuotesResult>>> {
    let data = service::quotes(&state, &query).await?;
    let meta = list_meta(
        query.limit,
        data.items.len(),
        data.total,
        data.degraded,
        data.upstream_status,
    );
    Ok(Json(SuccessEnvelope::with_meta(data, meta)))
}
