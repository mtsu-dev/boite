//! What the core answers over HTTP.

use bytes::Bytes;
use http_body_util::{BodyExt, Full, combinators::UnsyncBoxBody};
use hyper::{
    Response, StatusCode,
    header::{CACHE_CONTROL, CONTENT_TYPE, HeaderValue},
};
use serde::Serialize;
use serde_json::json;
use std::io;

pub type Body = UnsyncBoxBody<Bytes, io::Error>;

pub fn whole(content: impl Into<Bytes>) -> Body {
    Full::new(content.into()).map_err(|never| match never {}).boxed_unsync()
}

pub fn reply(status: StatusCode, content: &impl Serialize) -> Response<Body> {
    let mut response = Response::new(whole(serde_json::to_vec(content).expect("an answer serialises")));
    *response.status_mut() = status;
    response.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response.headers_mut().insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// Plain words, for a program that shows them as they are.
pub fn text(status: StatusCode, words: &'static str) -> Response<Body> {
    let mut response = Response::new(whole(words));
    *response.status_mut() = status;
    response.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static("text/plain;charset=utf-8"));
    response
}

pub fn too_many() -> Response<Body> {
    reply(StatusCode::TOO_MANY_REQUESTS, &json!({ "error": "Too many attempts. Try again in a minute." }))
}

pub fn too_old() -> Response<Body> {
    let mut response = Response::new(whole("unknown or expired ticket"));
    *response.status_mut() = StatusCode::NOT_FOUND;
    response
}
