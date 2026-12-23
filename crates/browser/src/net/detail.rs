//! One request in full, and the line of a script that makes it again.

use crate::{
    masks::{HIDDEN, masked_body, masked_headers},
    tab::Tab,
};
use anyhow::{Context, Result};
use api::browser::NetworkDetail;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

/// Of a body, in characters.
const BODY: usize = 50_000;

/// All that a request carried and brought back.
pub async fn detail(tab: &Tab, id: &str) -> Result<NetworkDetail> {
    let (mut told, request, page, asks, reads) = {
        let state = tab.page();
        let found = state.calls.list.iter().find(|call| call.said.id == id);
        let call = found.with_context(|| format!("no call {id} in this tab's capture; browser network lists them"))?;
        let mut notes = vec![];
        let why = if call.redirected {
            Some("a redirect: the next call holds the page it led to".into())
        } else if let Some(failed) = &call.said.failed {
            Some(format!("the call failed ({failed}) and has no body"))
        } else if !call.ended {
            Some("the response is still loading; read it again in a moment".into())
        } else if call.said.r#type == "EventSource" {
            Some("an event stream keeps no body to read".into())
        } else {
            None
        };
        notes.extend(why.clone());
        let told = NetworkDetail {
            call: call.said.clone(),
            request_headers: masked_headers(&call.sent),
            response_headers: call.received.as_ref().map(masked_headers),
            request_body: call.body.clone(),
            notes,
            ..NetworkDetail::default()
        };
        (
            told,
            json!({ "requestId": call.request }),
            call.page.clone(),
            call.has_body && call.body.is_none(),
            why.is_none(),
        )
    };
    if asks {
        let read: Result<Value> = tab.session.ask("Network.getRequestPostData", request.clone()).await;
        told.request_body = read.ok().and_then(|read| read["postData"].as_str().map(Into::into));
        if told.request_body.is_none() {
            told.notes.push("the browser no longer holds the request body".into());
        }
    }
    if reads {
        let read: Result<Value> = tab.session.ask("Network.getResponseBody", request).await;
        let mime = told.call.mime_type.clone().unwrap_or_default();
        match read.map(|read| text(&read)) {
            Ok(Ok(body)) => told.response_body = Some(cut(masked_body(&body), "response", &mut told.notes)),
            Ok(Err(bytes)) => {
                let mime = if mime.is_empty() { "no type" } else { &mime };
                told.notes.push(format!("a binary body ({mime}, {bytes} bytes), not shown"));
            }
            Err(_) => told
                .notes
                .push("the browser no longer holds the response body: repeat the call, then read it sooner".into()),
        }
    }
    told.request_body = told.request_body.map(|body| cut(masked_body(&body), "request", &mut told.notes));
    repeat(&mut told, &page);
    Ok(told)
}

/// A body as text, or how long it is when it is none.
fn text(read: &Value) -> Result<String, usize> {
    let body = read["body"].as_str().unwrap_or_default();
    if read["base64Encoded"] != true {
        return Ok(body.into());
    }
    let bytes = STANDARD.decode(body).unwrap_or_default();
    String::from_utf8(bytes).map_err(|error| error.as_bytes().len())
}

fn cut(body: String, which: &str, notes: &mut Vec<String>) -> String {
    let length = body.chars().count();
    if length <= BODY {
        return body;
    }
    notes.push(format!("the {which} body is cut at {BODY} of its {length} characters"));
    body.chars().take(BODY).collect()
}

/// A longer body is told beside the line that repeats the request.
const IN_LINE: usize = 4000;
/// Those a browser sets by itself.
const ITS_OWN: [&str; 13] = [
    "cookie",
    "host",
    "origin",
    "referer",
    "user-agent",
    "content-length",
    "connection",
    "accept-encoding",
    "accept-language",
    "priority",
    "upgrade-insecure-requests",
    "cache-control",
    "pragma",
];

/// Writes the line of a script that makes the same request from the page.
fn repeat(told: &mut NetworkDetail, page: &str) {
    let mut options = vec![];
    if told.call.method != "GET" {
        options.push(format!("method: {}", json!(told.call.method)));
    }
    let own = |name: &str| ITS_OWN.contains(&name) || name.starts_with("sec-");
    let headers = told.request_headers.iter().filter(|(name, _)| !own(name));
    let headers: Vec<_> = headers.map(|(name, value)| format!("{}: {}", json!(name), json!(value))).collect();
    if !headers.is_empty() {
        options.push(format!("headers: {{ {} }}", headers.join(", ")));
    }
    match &told.request_body {
        Some(body) if body.len() > IN_LINE => {
            options.push("body: BODY".into());
            told.notes.push("BODY stands for the request body shown above".into());
        }
        // As the value it is, which reads better than a text in a text.
        Some(body) => options.push(match serde_json::from_str::<Value>(body) {
            Ok(value) => format!("body: JSON.stringify({value})"),
            Err(_) => format!("body: {}", json!(body)),
        }),
        None => {}
    }
    let site = |url: &str| url.split('/').take(3).collect::<Vec<_>>().join("/");
    if site(page) != site(&told.call.url) {
        options.push("credentials: \"include\"".into());
        told.notes.push(
            "the call goes to another origin than the page: page.fetch must run on a page of the same site, which open \
             reaches first"
                .into(),
        );
    }
    let options = if options.is_empty() { String::new() } else { format!(", {{ {} }}", options.join(", ")) };
    told.fetch = format!("await page.fetch({}{options})", json!(told.call.url));
    if told.fetch.contains(HIDDEN) || told.request_body.as_ref().is_some_and(|body| body.contains(HIDDEN)) {
        told.notes.push(
            "read the hidden values in the page each time (a meta tag, a cookie the page reads, an earlier call): they \
             change"
                .into(),
        );
    }
}
