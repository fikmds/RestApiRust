use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;

use crate::modules::error::ApiResult;
use crate::modules::extractors::{ValidatedBody, ValidatedQuery};
use crate::modules::response::{ok, SuccessEnvelope};

use super::service::{self, EncodeResult, HashResult, PasswordResult, TextResult, TimeResult};
use super::types::{
    EncodeRequest, HashRequest, PasswordQuery, QrQuery, TextToolRequest, TimeQuery,
};

pub(crate) async fn qr(ValidatedQuery(query): ValidatedQuery<QrQuery>) -> ApiResult<Response> {
    if query.format == "svg" {
        let (svg_str, _, _) = service::generate_qr_svg(&query)?;
        let mut resp = (StatusCode::OK, svg_str).into_response();
        resp.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("image/svg+xml; charset=utf-8"),
        );
        return Ok(resp);
    }
    let data = service::qr_json(&query)?;
    Ok(ok(data).into_response())
}

pub(crate) async fn hash(
    ValidatedBody(payload): ValidatedBody<HashRequest>,
) -> ApiResult<Json<SuccessEnvelope<HashResult>>> {
    Ok(ok(service::hash(&payload)?))
}

pub(crate) async fn encode(
    ValidatedBody(payload): ValidatedBody<EncodeRequest>,
) -> ApiResult<Json<SuccessEnvelope<EncodeResult>>> {
    Ok(ok(service::encode_decode(&payload)?))
}

pub(crate) async fn password(
    ValidatedQuery(query): ValidatedQuery<PasswordQuery>,
) -> Json<SuccessEnvelope<PasswordResult>> {
    ok(service::password(&query))
}

pub(crate) async fn text_tool(
    ValidatedBody(payload): ValidatedBody<TextToolRequest>,
) -> Json<SuccessEnvelope<TextResult>> {
    ok(service::text_tool(&payload))
}

pub(crate) async fn time_tool(
    ValidatedQuery(query): ValidatedQuery<TimeQuery>,
) -> ApiResult<Json<SuccessEnvelope<TimeResult>>> {
    Ok(ok(service::time_tool(&query)?))
}
