//! A server at an address, spoken to over HTTP. It gives a session a name, and may answer in a stream that it cuts and
//! goes on with later.

use super::{Answer, Ear, LARGEST, READY, Trouble, answer, greeted, lines::Events};
use crate::{
    App,
    mcp::{check::is_sealed, cover::Cover, discover::challenge, page::is_read_only, safe::Own, tokens},
    web,
};
use api::mcp::{Failure, OAuth, Server, Way};
use bytes::Bytes;
use http_body_util::{BodyExt, Collected, Limited};
use hyper::{
    Method, Request, Response, StatusCode,
    body::Incoming,
    header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderName},
};
use serde_json::{Value, json};
use std::{
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::time::{sleep, timeout};

/// How long one that is away or silent is waited for.
pub const SILENCE: Duration = Duration::from_secs(300);
const SOON: Duration = Duration::from_secs(5);
/// What it may take to say goodbye.
const GOODBYE: Duration = Duration::from_secs(1);
pub const SESSION: &str = "mcp-session-id";
pub const VERSION: &str = "mcp-protocol-version";

pub struct Address {
    app: &'static App,
    id: String,
    url: String,
    headers: HeaderMap,
    /// Whether something in there, or a token, opens the server.
    has_keys: bool,
    pub cover: Cover,
    ear: Ear,
    pub session: OnceLock<String>,
    /// The version both speak, once the server chose.
    pub version: OnceLock<String>,
    /// The server itself, when the person signs in there.
    signs_in: Option<Box<Server>>,
}

impl Address {
    pub fn new(app: &'static App, server: &Server, own: &Own, ear: Ear) -> Self {
        let (url, oauth) = match &server.way {
            Way::Http { url, oauth } => (url.clone(), oauth.as_ref()),
            Way::Stdio { .. } => (String::new(), None::<&OAuth>),
        };
        let headers = server.headers.iter().chain(&own.headers);
        Self {
            app,
            id: server.id.clone(),
            url,
            headers: headers
                .filter_map(|(name, value)| Some((name.parse::<HeaderName>().ok()?, value.trim().parse().ok()?)))
                .collect(),
            has_keys: !own.headers.is_empty() || oauth.is_some(),
            cover: Cover::new(app, own),
            ear,
            session: OnceLock::new(),
            version: OnceLock::new(),
            signs_in: oauth.map(|_| Box::new(server.clone())),
        }
    }

    /// Begins a session with the greeting of a client. Gives what the server says of itself.
    pub async fn greet(self: &Arc<Self>, hello: Value) -> Answer {
        let message = json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": hello });
        let about = self.ask(0, message).await?;
        let version = greeted(&about)?;
        self.version.get_or_init(|| version.into());
        self.tell(&json!({ "jsonrpc": "2.0", "method": READY })).await?;
        Ok(about)
    }

    /// Ends the session. One that hears nothing forgets it by itself.
    pub fn leave(self: &Arc<Self>) {
        if self.session.get().is_none() || crate::policy::forbids(api::policy::Rule::Mcp) {
            return;
        }
        let address = self.clone();
        tokio::spawn(
            async move { timeout(GOODBYE, address.send(Method::DELETE, String::new(), HeaderMap::new())).await },
        );
    }

    pub async fn tell(&self, message: &Value) -> Result<(), Trouble> {
        let response = self.send(Method::POST, message.to_string(), HeaderMap::new()).await?;
        self.check(response).await.map(drop)
    }

    /// Asks over HTTP. The answer comes at once, or in a stream that the server may cut and go on with later.
    pub async fn ask(self: &Arc<Self>, number: u64, message: Value) -> Answer {
        let mut left = Left(Some(self.clone()), number);
        let answer = self.read(number, message).await;
        left.0 = None;
        answer
    }

    async fn read(&self, number: u64, message: Value) -> Answer {
        let mut response = self.send(Method::POST, message.to_string(), HeaderMap::new()).await?;
        if let Some(name) = response.headers().get(SESSION).and_then(|name| name.to_str().ok()) {
            self.session.get_or_init(|| name.into());
        }
        let mut events = Events::default();
        loop {
            response = self.check(response).await?;
            let is_stream = kind(&response).starts_with("text/event-stream");
            if !is_stream && !kind(&response).starts_with("application/json") {
                return Err(Trouble::odd("The MCP server returned no JSON-RPC answer"));
            }
            let mut body = response.into_body();
            while let Some(bytes) = timeout(SILENCE, piece(&mut body)).await.map_err(|_| silent())? {
                events.lines.push(&bytes)?;
                while let Some(event) = is_stream.then(|| events.next()).flatten() {
                    if let Some(data) = event.data
                        && let Some(answer) = self.hear(number, &data).await
                    {
                        return answer;
                    }
                }
            }
            if !is_stream {
                let text = String::from_utf8_lossy(&events.lines.rest);
                let answer = self.hear(number, &text).await;
                return answer.unwrap_or_else(|| Err(Trouble::odd("The MCP server returned no JSON-RPC answer")));
            }
            let Some(last) = events.last.take() else {
                return Err(Trouble::odd("The MCP server returned no JSON-RPC answer"));
            };
            sleep(events.pause).await;
            let last = last.parse().map_err(|_| Trouble::cut())?;
            let on = HeaderMap::from_iter([(HeaderName::from_static("last-event-id"), last)]);
            response = self.send(Method::GET, String::new(), on).await?;
        }
    }

    /// Reads a message that came over HTTP. Gives the answer, once it is that.
    async fn hear(&self, number: u64, text: &str) -> Option<Answer> {
        let mut message = serde_json::from_str::<Value>(text).ok().filter(Value::is_object)?;
        self.cover.message(&mut message);
        if !message["method"].is_string() {
            return (message["id"] == number).then(|| answer(&mut message));
        }
        if let Some(reply) = (self.ear)(message) {
            let _ = self.send(Method::POST, reply.to_string(), HeaderMap::new()).await;
        }
        None
    }

    /// Sends something with what opens the server. A token that it does not take any more is renewed once.
    pub async fn send(&self, method: Method, body: String, more: HeaderMap) -> Result<Response<Incoming>, Trouble> {
        let Some(server) = &self.signs_in else {
            return self.request(&method, &body, more, None).await;
        };
        let token = Box::pin(tokens::token(self.app, server, None)).await?;
        let mut response = self.request(&method, &body, more.clone(), Some(&token)).await?;
        if response.status() == StatusCode::UNAUTHORIZED {
            let token = Box::pin(tokens::token(self.app, server, Some(&token))).await?;
            response = self.request(&method, &body, more, Some(&token)).await?;
            if response.status() == StatusCode::UNAUTHORIZED {
                tokens::lose(self.app, &self.id, &token)?;
                return Err(tokens::signed_out());
            }
        }
        let refusal = challenge(response.headers());
        let is_short = refusal.error.as_deref() == Some("insufficient_scope");
        // One that may only read is asked for nothing more: its refusal stands.
        if response.status() == StatusCode::FORBIDDEN && is_short && is_read_only(server).is_none() {
            tokens::wants(self.app, &self.id, refusal.scope.as_deref().unwrap_or_default());
        }
        Ok(response)
    }

    async fn request(
        &self,
        method: &Method,
        body: &str,
        more: HeaderMap,
        token: Option<&str>,
    ) -> Result<Response<Incoming>, Trouble> {
        if self.has_keys && !is_sealed(&self.url) {
            // No form lets one in, but an older Boite may have.
            return Err(Trouble::odd("The MCP URL must use HTTPS or loopback HTTP when sending secret headers"));
        }
        let bearer = token.map(|token| format!("Bearer {token}"));
        let accepts = if method == Method::GET { "text/event-stream" } else { "application/json, text/event-stream" };
        let own = [
            (AUTHORIZATION, bearer.as_deref()),
            (ACCEPT, Some(accepts)),
            (CONTENT_TYPE, (!body.is_empty()).then_some("application/json")),
            (HeaderName::from_static(VERSION), self.version.get().map(String::as_str)),
            (HeaderName::from_static(SESSION), self.session.get().map(String::as_str)),
        ];
        let mut request = Request::new(body.as_bytes().to_vec());
        *request.method_mut() = method.clone();
        *request.uri_mut() = self.url.parse().map_err(|_| Trouble::odd("The address of the MCP server is none"))?;
        *request.headers_mut() = self.headers.clone();
        for (name, value) in own {
            if let Some(value) = value.and_then(|value| value.parse().ok()) {
                request.headers_mut().insert(name, value);
            }
        }
        request.headers_mut().extend(more);
        let host = request.uri().host().unwrap_or_default().to_string();
        let response = timeout(SILENCE, Box::pin(web::open(request))).await.map_err(|_| silent())?;
        let response = response.map_err(|error| {
            Trouble::new(Failure::Unreachable, format!("{host} cannot be reached: {}", error.root_cause()))
        })?;
        if response.status().is_redirection() {
            // It would take what opens the server somewhere else.
            return Err(Trouble::odd("The MCP server leads to another address: enter that one"));
        }
        Ok(response)
    }

    /// Why a server gives no answer, when it does not.
    async fn check(&self, response: Response<Incoming>) -> Result<Response<Incoming>, Trouble> {
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let body = Limited::new(response.into_body(), LARGEST).collect();
        let body = timeout(SOON, body).await.ok().and_then(Result::ok).map(Collected::to_bytes).unwrap_or_default();
        let mut said = serde_json::from_slice::<Value>(&body).unwrap_or_default();
        self.cover.message(&mut said);
        // What the protocol has a word for is said in the words of the server.
        let text = said["error"]["message"].as_str().map(str::to_string);
        let text = text.unwrap_or_else(|| format!("The MCP server returned HTTP {}", status.as_u16()));
        Err(Trouble::Failed { why: Some(Failure::HttpStatus), status: Some(status.as_u16()), text })
    }
}

/// Tells the server, once dropped, that nobody waits for an answer any more.
struct Left(Option<Arc<Address>>, u64);

impl Drop for Left {
    fn drop(&mut self) {
        if let Some(address) = self.0.take() {
            let params = json!({ "requestId": self.1 });
            let message = json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": params });
            tokio::spawn(async move { timeout(SOON, address.tell(&message)).await });
        }
    }
}

fn silent() -> Trouble {
    Trouble::silent("The MCP server did not answer in time")
}

/// What the body of an answer is, in lowercase.
pub fn kind(response: &Response<Incoming>) -> String {
    let kind = response.headers().get(CONTENT_TYPE).and_then(|kind| kind.to_str().ok());
    kind.unwrap_or_default().to_lowercase()
}

/// The next bytes of an answer. A body that breaks off is at its end.
pub async fn piece(body: &mut Incoming) -> Option<Bytes> {
    loop {
        if let Ok(bytes) = body.frame().await?.ok()?.into_data() {
            return Some(bytes);
        }
    }
}
