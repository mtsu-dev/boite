//! A server at an address, spoken to over HTTP. It gives a session a name, and may answer in a stream that it cuts and
//! goes on with later.

use super::{Answer, Ear, LARGEST, Trouble, lines::Events, reply};
use crate::{
    App,
    mcp::{discover::challenge, gmail, links, safe::Own, tokens},
    web,
};
use agents::{
    Out,
    rpc::{self, Message, Rpc},
};
use api::mcp::{Failure, Server};
use bytes::Bytes;
use http_body_util::{BodyExt, Collected, Limited};
use hyper::{
    Method, Request, Response, StatusCode,
    body::Incoming,
    header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderName},
};
use serde_json::{Value, json};
use std::{sync::OnceLock, time::Duration};
use tokio::time::{sleep, timeout};

/// How long one that is away or silent is waited for.
const SILENCE: Duration = Duration::from_secs(300);
const SOON: Duration = Duration::from_secs(5);
const SESSION: &str = "mcp-session-id";
const VERSION: &str = "mcp-protocol-version";

pub struct Address {
    app: &'static App,
    id: String,
    url: String,
    headers: HeaderMap,
    session: OnceLock<String>,
    /// The version both speak, once the server chose.
    pub version: OnceLock<String>,
    /// The server itself, when the person signs in there.
    signs_in: Option<Box<Server>>,
}

impl Address {
    pub fn new(app: &'static App, server: &Server, url: &str, signs_in: bool, own: &Own) -> Self {
        let headers = server.headers.iter().chain(&own.headers);
        Self {
            app,
            id: server.id.clone(),
            url: url.into(),
            headers: headers
                .filter_map(|(name, value)| Some((name.parse::<HeaderName>().ok()?, value.parse().ok()?)))
                .collect(),
            session: OnceLock::new(),
            version: OnceLock::new(),
            signs_in: signs_in.then(|| Box::new(server.clone())),
        }
    }

    /// Ends the session. One that hears nothing forgets it by itself.
    pub fn end(&self) {
        let Some(session) = self.session.get() else { return };
        let mut request = Request::delete(&self.url).header(SESSION, session);
        request.headers_mut().expect("the address was parsed before").extend(self.headers.clone());
        let grant = self.signs_in.as_ref().and_then(|server| self.app.mcp.safe.of(&server.id).grant);
        if let Some(tokens) = grant.and_then(|grant| grant.tokens) {
            request = request.header(AUTHORIZATION, format!("Bearer {}", tokens.access_token));
        }
        let request = request.body(vec![]);
        tokio::spawn(async move { anyhow::Ok(web::send(request?).await?) });
    }

    pub async fn tell(&self, method: &str) -> Result<(), Trouble> {
        let mut out = Out::default();
        rpc::notify(&mut out, method, json!({}));
        self.send(Method::POST, out.stdin, None).await.map(drop)
    }

    /// Asks over HTTP. The answer comes at once, or in a stream that the server may cut and go on with later.
    pub async fn ask(&self, number: u64, method: &str, params: Value, ear: Option<Ear>) -> Answer {
        let (mut rpc, mut out) = (Rpc::after(number - 1), Out::default());
        rpc.ask(&mut out, method, params, ());
        let mut response = self.send(Method::POST, out.stdin, None).await?;
        if let Some(name) = response.headers().get(SESSION).and_then(|name| name.to_str().ok()) {
            self.session.get_or_init(|| name.into());
        }
        let mut events = Events::default();
        loop {
            let kind = response.headers().get(CONTENT_TYPE).and_then(|kind| kind.to_str().ok()).unwrap_or_default();
            let is_stream = kind.to_lowercase().starts_with("text/event-stream");
            let mut body = response.into_body();
            while let Some(bytes) = piece(&mut body).await? {
                events.lines.push(&bytes)?;
                while let Some(event) = is_stream.then(|| events.next()).flatten() {
                    if let Some(answer) = self.read(&mut rpc, &event, ear.as_ref()).await {
                        return answer;
                    }
                }
            }
            if !is_stream {
                let text = String::from_utf8_lossy(&events.lines.rest);
                return self.read(&mut rpc, &text, None).await.unwrap_or_else(|| Err(Trouble::stranger()));
            }
            let Some(last) = events.last.take() else { return Err(Trouble::cut()) };
            sleep(events.pause).await;
            response = self.send(Method::GET, String::new(), Some(&last)).await?;
        }
    }

    /// Reads a message that came over HTTP. Gives the answer, once it is that.
    async fn read(&self, rpc: &mut Rpc<()>, message: &str, ear: Option<&Ear>) -> Option<Answer> {
        match rpc.read(&self.app.secrets.known.over(message))? {
            Message::Answer { result, .. } => return Some(result.map_err(Trouble::Said)),
            Message::Notice { method, params } => {
                if let Some(ear) = ear {
                    ear.hear(&method, &params);
                }
                links::noticed(self.app, &self.id, &method);
            }
            Message::Request { id, method, .. } => {
                let mut out = Out::default();
                reply(&mut out, &id, &method);
                let _ = self.send(Method::POST, out.stdin, None).await;
            }
        }
        None
    }

    /// Sends something with what opens the server. A token that it does not take any more is renewed once.
    async fn send(&self, method: Method, body: String, last: Option<&str>) -> Result<Response<Incoming>, Trouble> {
        let Some(server) = &self.signs_in else {
            return self.check(self.request(&method, &body, last, None).await?).await;
        };
        let token = Box::pin(tokens::token(self.app, server, None)).await?;
        let mut response = self.request(&method, &body, last, Some(&token)).await?;
        if response.status() == StatusCode::UNAUTHORIZED {
            let token = Box::pin(tokens::token(self.app, server, Some(&token))).await?;
            response = self.request(&method, &body, last, Some(&token)).await?;
        }
        let refusal = challenge(response.headers());
        if response.status() == StatusCode::FORBIDDEN && refusal.error.as_deref() == Some("insufficient_scope") {
            if gmail::is_one(server) {
                return Err(gmail::only_reads(server));
            }
            tokens::wants(self.app, &self.id, refusal.scope.as_deref().unwrap_or_default());
        }
        self.check(response).await
    }

    async fn request(
        &self,
        method: &Method,
        body: &str,
        last: Option<&str>,
        token: Option<&str>,
    ) -> Result<Response<Incoming>, Trouble> {
        let bearer = token.map(|token| format!("Bearer {token}"));
        let own = [
            (AUTHORIZATION, bearer.as_deref()),
            (ACCEPT, Some("application/json, text/event-stream")),
            (CONTENT_TYPE, (!body.is_empty()).then_some("application/json")),
            (HeaderName::from_static(VERSION), self.version.get().map(String::as_str)),
            (HeaderName::from_static(SESSION), self.session.get().map(String::as_str)),
            (HeaderName::from_static("last-event-id"), last),
        ];
        let mut request = Request::new(body.as_bytes().to_vec());
        *request.method_mut() = method.clone();
        *request.uri_mut() = self.url.parse().map_err(|_| Trouble::stranger())?;
        *request.headers_mut() = self.headers.clone();
        for (name, value) in own {
            if let Some(value) = value.and_then(|value| value.parse().ok()) {
                request.headers_mut().insert(name, value);
            }
        }
        let host = request.uri().host().unwrap_or_default().to_string();
        let response = timeout(SILENCE, Box::pin(web::open(request))).await.map_err(|_| Trouble::silent())?;
        response.map_err(|error| {
            Trouble::new(Failure::Unreachable, format!("{host} cannot be reached: {}", error.root_cause()))
        })
    }

    /// Why a server gives no answer, when it does not.
    async fn check(&self, response: Response<Incoming>) -> Result<Response<Incoming>, Trouble> {
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        // What the protocol has a word for is said in the words of the protocol.
        let body = Limited::new(response.into_body(), LARGEST).collect();
        let body = timeout(SOON, body).await.ok().and_then(Result::ok).map(Collected::to_bytes).unwrap_or_default();
        let said = self.app.secrets.known.over(&String::from_utf8_lossy(&body)).into_owned();
        let fault = serde_json::from_str::<Value>(&said).ok().map(|mut said| said["error"].take());
        let fault = fault.and_then(|fault| serde_json::from_value(fault).ok()).filter(|_| status != 404);
        Err(fault.map_or_else(
            || {
                let text = format!("The MCP server answers {status}.");
                Trouble::Failed { why: Failure::HttpStatus, status: Some(status.as_u16()), text }
            },
            Trouble::Said,
        ))
    }
}

/// The next bytes of an answer.
async fn piece(body: &mut Incoming) -> Result<Option<Bytes>, Trouble> {
    loop {
        match timeout(SILENCE, body.frame()).await.map_err(|_| Trouble::silent())? {
            None => return Ok(None),
            Some(Err(_)) => return Ok(None),
            Some(Ok(frame)) => {
                if let Ok(bytes) = frame.into_data() {
                    return Ok(Some(bytes));
                }
            }
        }
    }
}
