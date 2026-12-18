use axum::extract::State;
use axum::Json;

use crate::modules::error::ApiResult;
use crate::modules::extractors::ValidatedQuery;
use crate::modules::response::{ok, SuccessEnvelope};
use crate::modules::state::AppState;

use super::service::{self, FactsSearchResult, OnThisDayResult, QuotesResult, RandomFactResult};
use super::types::{FactsSearchQuery, OnThisDayQuery, QuotesQuery, RandomFactQuery};

pub(crate) async fn search(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<FactsSearchQuery>,
) -> ApiResult<Json<SuccessEnvelope<FactsSearchResult>>> {
    Ok(ok(service::search(&state, &query).await?))
}

pub(crate) async fn random(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<RandomFactQuery>,
) -> ApiResult<Json<SuccessEnvelope<RandomFactResult>>> {
    Ok(ok(service::random(&state, &query).await?))
}

pub(crate) async fn on_this_day(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<OnThisDayQuery>,
) -> ApiResult<Json<SuccessEnvelope<OnThisDayResult>>> {
    Ok(ok(service::on_this_day(&state, &query).await?))
}

pub(crate) async fn quotes(
    State(state): State<AppState>,
    ValidatedQuery(query): ValidatedQuery<QuotesQuery>,
) -> ApiResult<Json<SuccessEnvelope<QuotesResult>>> {
    Ok(ok(service::quotes(&state, &query).await?))
}
