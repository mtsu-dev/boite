//! The requests of a page to its servers: whether some are still under way, and what each carried, so that an agent
//! can repeat one by itself. What a password or a token was is never told.

use crate::{
    masks::{HIDDEN, masked_address, masked_body, masked_headers},
    tab::{Page, Tab},
    wire::Event,
};
use anyhow::{Context, Result};
use api::{
    Time,
    browser::{NetworkCall, NetworkDetail},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};

const KEPT: usize = 300;
/// Of a body, in characters.
const BODY: usize = 50_000;

/// The last requests of a page for what it reads. Scripts, styles, pictures and fonts are not among them.
#[derive(Default)]
pub struct Calls {
    made: u64,
    list: VecDeque<Call>,
    /// When the last one ended.
    ended: Option<Instant>,
    /// What the last page was answered with, and its address.
    answered: Option<(String, u16)>,
}

struct Call {
    said: NetworkCall,
    request: String,
    began: Instant,
    ended: bool,
    /// The browser keeps the answer of the last one of a chain.
    redirected: bool,
    page: String,
    sent: Headers,
    received: Option<Headers>,
    body: Option<String>,
    has_body: bool,
}

pub type Headers = BTreeMap<String, String>;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asked {
    request_id: String,
    r#type: Option<String>,
    #[serde(rename = "documentURL")]
    page: String,
    request: Request,
    redirect_response: Option<Response>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    url: String,
    method: String,
    headers: Headers,
    post_data: Option<String>,
    #[serde(default)]
    has_post_data: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answered {
    request_id: String,
    r#type: String,
    response: Response,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Response {
    url: String,
    status: u16,
    mime_type: String,
    headers: Headers,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Ended {
    request_id: String,
    r#type: Option<String>,
    encoded_data_length: Option<f64>,
    error_text: Option<String>,
    #[serde(default)]
    canceled: bool,
}

impl Page {
    pub(crate) fn hear_call(&mut self, event: &Event) -> Result<()> {
        match event.name.as_str() {
            "Network.requestWillBeSent" => self.calls.asked(event.read()?),
            "Network.responseReceived" => {
                let answered: Answered = event.read()?;
                self.failed_scripts += u32::from(answered.r#type == "Script" && answered.response.status >= 400);
                self.calls.answered(answered);
            }
            "Network.loadingFinished" | "Network.loadingFailed" => {
                let ended: Ended = event.read()?;
                let failed = ended.error_text.is_some() && !ended.canceled;
                self.failed_scripts += u32::from(ended.r#type.as_deref() == Some("Script") && failed);
                self.calls.ended(&ended);
            }
            _ => {}
        }
        Ok(())
    }
}

impl Calls {
    fn of(&mut self, request: &str) -> Option<&mut Call> {
        self.list.iter_mut().rev().find(|call| call.request == request)
    }

    fn asked(&mut self, asked: Asked) {
        let Asked { request_id, r#type: Some(kind), page, request, redirect_response } = asked else { return };
        if !matches!(kind.as_str(), "Fetch" | "XHR" | "Document" | "EventSource") || !request.url.starts_with("http") {
            return;
        }
        if let (Some(response), Some(before)) = (redirect_response, self.of(&request_id)) {
            (before.ended, before.redirected) = (true, true);
            before.said.status = Some(response.status);
            before.said.duration_ms = Some(before.began.elapsed().as_millis() as u64);
            before.received = Some(response.headers);
        }
        if self.list.len() == KEPT {
            self.list.pop_front();
        }
        self.made += 1;
        let (id, url) = (format!("n{}", self.made), masked_address(&request.url));
        self.list.push_back(Call {
            said: NetworkCall {
                id,
                at: Time::now(),
                method: request.method,
                url,
                r#type: kind,
                ..NetworkCall::default()
            },
            request: request_id,
            began: Instant::now(),
            ended: false,
            redirected: false,
            page,
            sent: request.headers,
            received: None,
            has_body: request.has_post_data || request.post_data.is_some(),
            body: request.post_data,
        });
    }

    fn answered(&mut self, Answered { request_id, r#type, response }: Answered) {
        if r#type == "Document" {
            self.answered = Some((response.url, response.status));
        }
        if let Some(call) = self.of(&request_id) {
            call.said.status = Some(response.status);
            call.said.mime_type = Some(response.mime_type).filter(|mime| !mime.is_empty());
            call.received = Some(response.headers);
        }
    }

    fn ended(&mut self, ended: &Ended) {
        if let Some(call) = self.of(&ended.request_id) {
            call.ended = true;
            call.said.duration_ms = Some(call.began.elapsed().as_millis() as u64);
            call.said.bytes = ended.encoded_data_length.map(|length| length as u64);
            call.said.failed =
                ended.error_text.clone().map(|text| if ended.canceled { "canceled".into() } else { text });
            self.ended = Some(Instant::now());
        }
    }

    /// What a server refused this address with.
    pub(crate) fn refusal(&self, url: &str) -> Option<u16> {
        let same = |of: &str| of.split('#').next() == url.split('#').next();
        self.answered.as_ref().filter(|(of, status)| same(of) && *status >= 400).map(|(_, status)| *status)
    }

    /// Whether a request is under way. One that has been for longer than `young` is a page that listens.
    pub(crate) fn busy(&self, young: Duration) -> bool {
        let waits = |call: &Call| !call.ended && call.said.r#type != "EventSource" && call.began.elapsed() < young;
        self.list.iter().any(waits)
    }

    pub(crate) fn quiet_since(&self) -> Option<Instant> {
        self.ended
    }

    pub(crate) fn told(&self, filter: Option<&str>) -> Vec<NetworkCall> {
        let wanted = filter.unwrap_or_default().to_lowercase();
        let is = |call: &NetworkCall| {
            format!("{} {} {}", call.method, call.url, call.r#type).to_lowercase().contains(&wanted)
        };
        self.list.iter().map(|call| call.said.clone()).filter(is).collect()
    }

    pub(crate) fn forget(&mut self) {
        self.list.retain(|call| !call.ended);
    }
}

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
