//! The requests of a page to its servers: whether some are still under way, and what each carried, so that an agent
//! can repeat one by itself. What a password or a token was is never told.

mod detail;

use crate::{
    hears::complaint,
    masks::{bare, masked_address},
    tab::Page,
    wire::Event,
};
use anyhow::Result;
use api::{Time, browser::NetworkCall};
pub use detail::detail;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};

const KEPT: usize = 300;
/// The most requests of which the address is remembered, for when they fail.
const ALL: usize = 500;

/// The last requests of a page for what it reads. Scripts, styles, pictures and fonts are not among them.
#[derive(Default)]
pub struct Calls {
    made: u64,
    list: VecDeque<Call>,
    /// When the last one ended.
    ended: Option<Instant>,
    /// What the last page was answered with, and its address.
    answered: Option<(String, u16)>,
    /// The last requests of any kind.
    all: VecDeque<Sent>,
}

struct Sent {
    request: String,
    url: String,
    /// A script of the site itself, without which its page may not work. One of others, as a tracker that a network
    /// refuses, leaves it working.
    matters: bool,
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

// The desktop app passes on only what is used of each request, so most of these can be missing.

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asked {
    request_id: String,
    #[serde(default)]
    r#type: String,
    #[serde(rename = "documentURL", default)]
    page: String,
    request: Request,
    redirect_response: Option<Response>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    url: String,
    #[serde(default)]
    method: String,
    #[serde(default)]
    headers: Headers,
    post_data: Option<String>,
    #[serde(default)]
    has_post_data: bool,
    #[serde(default)]
    is_same_site: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answered {
    request_id: String,
    #[serde(default)]
    r#type: String,
    response: Response,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Response {
    #[serde(default)]
    url: String,
    status: u16,
    #[serde(default)]
    status_text: String,
    #[serde(default)]
    mime_type: String,
    #[serde(default)]
    headers: Headers,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Ended {
    request_id: String,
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
                if answered.response.status >= 400 {
                    let Response { url, status, status_text, .. } = &answered.response;
                    self.fails(&answered.request_id, format!("HTTP {status} {status_text}").trim(), Some(url));
                }
                self.calls.answered(answered);
            }
            "Network.loadingFinished" | "Network.loadingFailed" => {
                let ended: Ended = event.read()?;
                if let Some(error) = ended.error_text.as_ref().filter(|_| !ended.canceled) {
                    self.fails(&ended.request_id, error, None);
                }
                self.calls.ended(&ended);
            }
            _ => {}
        }
        Ok(())
    }

    /// A script counts once, whatever its server and the browser each say of it.
    fn fails(&mut self, request: &str, why: &str, url: Option<&str>) {
        let sent = self.calls.all.iter_mut().rev().find(|sent| sent.request == request);
        self.failed_scripts += u32::from(sent.as_ref().is_some_and(|sent| sent.matters));
        let url = match (sent, url) {
            (Some(sent), _) => {
                sent.matters = false;
                Some(sent.url.clone())
            }
            (None, url) => url.map(bare),
        };
        self.complain(complaint("network", "error", why, url));
    }
}

impl Calls {
    fn of(&mut self, request: &str) -> Option<&mut Call> {
        self.list.iter_mut().rev().find(|call| call.request == request)
    }

    fn asked(&mut self, asked: Asked) {
        let Asked { request_id, r#type: kind, page, request, redirect_response } = asked;
        // The address of a file that is written in the page can weigh megabytes, and names no server.
        if !request.url.starts_with("data:") && !request.url.starts_with("blob:") {
            // One that is sent on keeps its number: its new address decides.
            self.all.retain(|sent| sent.request != request_id);
            if self.all.len() == ALL {
                self.all.pop_front();
            }
            let matters = kind == "Script" && request.is_same_site;
            self.all.push_back(Sent { request: request_id.clone(), url: bare(&request.url), matters });
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Wire;
    use serde_json::{Value, json};
    use tokio::sync::mpsc::unbounded_channel;

    /// What `compactPageEvent` of the desktop app passes on.
    #[test]
    fn a_page_of_the_desktop_app_says_what_failed() {
        let (root, mut events) = Wire::new(unbounded_channel().0).session("");
        let mut page = Page::default();
        let mut hear = |name: &str, params: Value| {
            root.hear(&json!({ "method": format!("Network.{name}"), "params": params }).to_string());
            page.hear_call(&events.try_recv().unwrap()).unwrap();
        };
        let script = |request| json!({ "url": request, "isSameSite": true });
        hear("requestWillBeSent", json!({ "requestId": "1", "request": { "url": "https://a.dev/photo.png" } }));
        hear(
            "responseReceived",
            json!({ "requestId": "1", "response": { "status": 404, "url": "https://a.dev/photo.png" } }),
        );
        hear(
            "requestWillBeSent",
            json!({ "requestId": "2", "type": "Script", "request": script("https://a.dev/app.js") }),
        );
        hear(
            "responseReceived",
            json!({ "requestId": "2", "type": "Script", "response": { "status": 500, "url": "https://a.dev/app.js" } }),
        );
        let asked = |url: &str| {
            json!({
                "requestId": "3", "type": "Fetch", "documentURL": "https://a.dev/",
                "request": { "url": url, "method": "GET", "headers": {}, "hasPostData": false },
            })
        };
        hear("requestWillBeSent", asked("https://a.dev/old"));
        let mut sent_on = asked("https://a.dev/new");
        sent_on["redirectResponse"] = json!({ "status": 302, "headers": {}, "mimeType": "" });
        hear("requestWillBeSent", sent_on);
        assert_eq!(page.failed_scripts, 1);
        let failed: Vec<_> = page.complaints.iter().filter_map(|complaint| complaint.url.as_deref()).collect();
        assert_eq!(failed, ["https://a.dev/photo.png", "https://a.dev/app.js"]);
        let calls: Vec<_> = page.calls.told(None).into_iter().map(|call| (call.url, call.status)).collect();
        assert_eq!(calls, [("https://a.dev/old".into(), Some(302)), ("https://a.dev/new".into(), None)]);
    }
}
