use std::{io, str::FromStr};

use async_graphql_wasm::{BatchRequest, Executor, http::MultipartOptions};
use futures_util::TryStreamExt;
use warp::{
    Buf, Filter, Rejection, Reply,
    http::{HeaderName, HeaderValue},
    reply::Response as WarpResponse,
};

use crate::GraphQLBadRequest;

/// GraphQL batch request filter
///
/// It outputs a tuple containing the `async_graphql_wasm::Executor` and
/// `async_graphql_wasm::BatchRequest`.
pub fn graphql_batch<E>(
    executor: E,
) -> impl Filter<Extract = ((E, BatchRequest),), Error = Rejection> + Clone
where
    E: Executor,
{
    graphql_batch_opts(executor, Default::default())
}

/// Similar to graphql_batch, but you can set the options with
/// :`async_graphql_wasm::MultipartOptions`.
pub fn graphql_batch_opts<E>(
    executor: E,
    opts: MultipartOptions,
) -> impl Filter<Extract = ((E, BatchRequest),), Error = Rejection> + Clone
where
    E: Executor,
{
    warp::any()
        .and(warp::get().and(warp::filters::query::raw()).and_then(
            |query_string: String| async move {
                async_graphql_wasm::http::parse_query_string(&query_string)
                    .map(Into::into)
                    .map_err(|e| warp::reject::custom(GraphQLBadRequest(e)))
            },
        ))
        .or(warp::post()
            .and(warp::header::optional::<String>("content-type"))
            .and(warp::body::stream())
            .and_then(move |content_type, body| async move {
                async_graphql_wasm::http::receive_batch_body(
                    content_type,
                    TryStreamExt::map_err(body, io::Error::other)
                        .map_ok(|mut buf| {
                            let remaining = Buf::remaining(&buf);
                            Buf::copy_to_bytes(&mut buf, remaining)
                        })
                        .into_async_read(),
                    opts,
                )
                .await
                .map_err(|e| warp::reject::custom(GraphQLBadRequest(e)))
            }))
        .unify()
        .map(move |res| (executor.clone(), res))
}

/// Reply for `async_graphql_wasm::BatchRequest`.
#[derive(Debug)]
pub struct GraphQLBatchResponse(pub async_graphql_wasm::BatchResponse);

impl From<async_graphql_wasm::BatchResponse> for GraphQLBatchResponse {
    fn from(resp: async_graphql_wasm::BatchResponse) -> Self {
        GraphQLBatchResponse(resp)
    }
}

impl Reply for GraphQLBatchResponse {
    fn into_response(self) -> WarpResponse {
        let mut resp = warp::reply::with_header(
            warp::reply::json(&self.0),
            "content-type",
            "application/json",
        )
        .into_response();

        if self.0.is_ok() {
            if let Some(cache_control) = self.0.cache_control().value() {
                if let Ok(value) = cache_control.try_into() {
                    resp.headers_mut().insert("cache-control", value);
                }
            }
        }

        resp.headers_mut()
            .extend(self.0.http_headers().iter().filter_map(|(name, value)| {
                HeaderName::from_str(name.as_str())
                    .ok()
                    .zip(HeaderValue::from_bytes(value.as_bytes()).ok())
            }));
        resp
    }
}
