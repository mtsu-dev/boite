//! One server at work: a program that runs in a folder, or a session at an address. Whoever has something to ask of it
//! goes through the same [`Link`], so it is there once however many agents there are.
//!
//! A program ends by itself once nobody has asked it anything for a while.

use super::{links, oauth::challenge, safe::Own, signin};
use crate::{App, secrets::mask::Mask, update, web};
use agents::{
    Out,
    rpc::{self, Fault, Message, Rpc},
};
use api::mcp::{Failure, Server, Way};
use bytes::{Bytes, BytesMut};
use host::{Child, Host, Output, Spec};
use http_body_util::{BodyExt, Collected, Limited};
use hyper::{
    Method, Request, Response, StatusCode,
    body::Incoming,
    header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderName},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    env,
    mem::{replace, take},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::{
    sync::{
        mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
        oneshot,
    },
    time::{Instant, sleep, sleep_until, timeout},
};

/// The versions of the protocol that begin with a handshake, the newest first.
pub const VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
/// How long a server that is away or silent is waited for.
const SILENCE: Duration = Duration::from_secs(300);
/// How long a program stays with nothing to do.
const IDLE: Duration = Duration::from_secs(10 * 60);
/// The largest message.
const LARGEST: usize = 16 << 20;
const READY: &str = "notifications/initialized";
const SOON: Duration = Duration::from_secs(5);
const SESSION: &str = "mcp-session-id";
const VERSION: &str = "mcp-protocol-version";

/// What a program finds of the variables of the core, which may hold keys that are none of its business.
const VARIABLES: [&str; 39] = [
    "ALL_PROXY",
    "APPDATA",
    "COMMONPROGRAMFILES",
    "COMSPEC",
    "HOME",
    "HOMEDRIVE",
    "HOMEPATH",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "LANG",
    "LANGUAGE",
    "LC_ALL",
    "LC_CTYPE",
    "LOCALAPPDATA",
    "NODE_EXTRA_CA_CERTS",
    "NO_PROXY",
    "NPM_CONFIG_REGISTRY",
    "PATH",
    "PATHEXT",
    "PIP_INDEX_URL",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "SSL_CERT_DIR",
    "SSL_CERT_FILE",
    "SYSTEMDRIVE",
    "SYSTEMROOT",
    "TEMP",
    "TMP",
    "TMPDIR",
    "TZ",
    "USER",
    "USERPROFILE",
    "UV_INDEX_URL",
    "WINDIR",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
];

pub type Answer = Result<Value, Trouble>;

/// Why there is no result.
#[derive(Clone, Debug)]
pub enum Trouble {
    /// The server says so.
    Said(Fault),
    /// It said nothing.
    Failed { why: Failure, status: Option<u16>, text: String },
}

impl Trouble {
    pub fn new(why: Failure, text: impl Into<String>) -> Self {
        Self::Failed { why, status: None, text: text.into() }
    }

    fn cut() -> Self {
        Self::new(Failure::Exited, "The MCP server hung up before it answered.")
    }

    pub fn silent() -> Self {
        Self::new(Failure::Timeout, "The MCP server did not answer in time.")
    }

    fn stranger() -> Self {
        Self::new(Failure::Exited, "What answers there is no MCP server.")
    }

    pub fn text(&self) -> &str {
        match self {
            Self::Said(fault) => &fault.message,
            Self::Failed { text, .. } => text,
        }
    }

    /// Whether the server does not know the session any more.
    pub fn is_forgotten(&self) -> bool {
        matches!(self, Self::Failed { status: Some(404), .. })
    }
}

/// Where the messages go that a server sends while it works on an answer.
pub type Heard = UnboundedSender<Value>;

/// The same, with the name that whoever asks has for the progress of it, and the one the server was given instead: two
/// agents may have chosen the same.
struct Ear {
    to: Heard,
    progress: Option<(u64, Value)>,
}

impl Ear {
    fn hear(&self, method: &str, params: &Value) {
        let mut params = params.clone();
        if method == "notifications/progress" {
            match &self.progress {
                Some((number, own)) if params["progressToken"] == *number => params["progressToken"] = own.clone(),
                _ => return,
            }
        }
        let _ = self.to.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }
}

pub struct Link {
    app: &'static App,
    /// The id of the server.
    id: String,
    line: Line,
    asked: AtomicU64,
    /// What it said of itself.
    pub about: Value,
}

enum Line {
    Program(UnboundedSender<Order>),
    Address {
        url: String,
        headers: HeaderMap,
        session: OnceLock<String>,
        /// The server itself, when the person signs in there.
        signs_in: Option<Box<Server>>,
    },
}

/// What the task of a program is told.
enum Order {
    Ask {
        number: u64,
        method: String,
        params: Value,
        ear: Option<Ear>,
        answer: oneshot::Sender<Answer>,
    },
    Tell(&'static str),
    /// Nobody waits for this answer any more.
    Leave(u64),
    End,
}

/// Tells the task of a program, once dropped, that nobody waits any more.
struct Left<'a>(&'a UnboundedSender<Order>, u64);

impl Drop for Left<'_> {
    fn drop(&mut self) {
        let _ = self.0.send(Order::Leave(self.1));
    }
}

impl Link {
    /// Starts the program of a server in a folder, or begins a session at its address.
    pub async fn open(app: &'static App, server: &Server, own: Own, cwd: &str) -> Result<Self, Trouble> {
        let line = match &server.way {
            Way::Stdio { command, args } => {
                let Some(program) = host::locate(command) else {
                    let text = format!("{command} is not installed on this machine.");
                    return Err(Trouble::new(Failure::CommandMissing, text));
                };
                let is_kept = |name: &str| VARIABLES.contains(&&*name.to_uppercase());
                let others = env::vars_os().filter_map(|(name, _)| name.into_string().ok());
                let others = others.filter(|name| !is_kept(name)).map(|name| (name, None));
                let given = server.env.clone().into_iter().chain(own.env).map(|(name, value)| (name, Some(value)));
                let spec = Spec {
                    program: program.to_string_lossy().into(),
                    args: args.clone(),
                    env: others.chain(given).collect(),
                    cwd: cwd.into(),
                    ..Spec::default()
                };
                let child = Host::new_child().map_err(|error| Trouble::new(Failure::Exited, error.to_string()))?;
                let (orders, asked) = unbounded_channel();
                tokio::spawn(serve(app, server.id.clone(), app.host.spawn(child, spec), asked));
                Line::Program(orders)
            }
            Way::Http { url, oauth } => {
                let headers = server.headers.iter().chain(&own.headers);
                let headers = headers
                    .filter_map(|(name, value)| Some((name.parse::<HeaderName>().ok()?, value.parse().ok()?)))
                    .collect();
                let signs_in = oauth.as_ref().map(|_| Box::new(server.clone()));
                Line::Address { url: url.clone(), headers, session: OnceLock::new(), signs_in }
            }
        };
        let mut link = Self { app, id: server.id.clone(), line, asked: AtomicU64::new(0), about: Value::Null };
        let hello = json!({ "protocolVersion": VERSIONS[0], "capabilities": {},
            "clientInfo": { "name": "Boite", "version": *update::VERSION } });
        link.about = link.ask("initialize", hello, None).await?;
        if !link.about["protocolVersion"].is_string() {
            return Err(Trouble::stranger());
        }
        match &link.line {
            Line::Program(orders) => drop(orders.send(Order::Tell(READY))),
            Line::Address { .. } => {
                let mut out = Out::default();
                rpc::notify(&mut out, READY, json!({}));
                link.send(Method::POST, out.stdin, None).await?;
            }
        }
        Ok(link)
    }

    /// Whether its program has ended.
    pub fn is_over(&self) -> bool {
        matches!(&self.line, Line::Program(orders) if orders.is_closed())
    }

    /// Ends it, whatever is being asked of it.
    pub fn end(&self) {
        match &self.line {
            Line::Program(orders) => drop(orders.send(Order::End)),
            Line::Address { url, headers, session, signs_in } => {
                let Some(session) = session.get() else { return };
                let mut request = Request::delete(url).header(SESSION, session);
                request.headers_mut().expect("the address was parsed before").extend(headers.clone());
                let grant = signs_in.as_ref().and_then(|server| self.app.mcp.safe.of(&server.id).grant);
                if let Some(tokens) = grant.and_then(|grant| grant.tokens) {
                    request = request.header(AUTHORIZATION, format!("Bearer {}", tokens.access_token));
                }
                let request = request.body(vec![]);
                // One that hears nothing forgets the session by itself.
                tokio::spawn(async move { anyhow::Ok(web::send(request?).await?) });
            }
        }
    }

    /// Asks it something. The messages about it that come before the answer are `heard`. It is told when nobody waits
    /// for the answer any more.
    pub async fn ask(&self, method: &str, mut params: Value, heard: Option<Heard>) -> Answer {
        let number = self.asked.fetch_add(1, Relaxed) + 1;
        let own = params.pointer_mut("/_meta/progressToken").map(|token| replace(token, json!(number)));
        let ear = heard.map(|to| Ear { to, progress: own.map(|own| (number, own)) });
        match &self.line {
            Line::Program(orders) => {
                let (answer, answered) = oneshot::channel();
                let _left = Left(orders, number);
                let _ = orders.send(Order::Ask { number, method: method.into(), params, ear, answer });
                answered.await.unwrap_or_else(|_| Err(Trouble::cut()))
            }
            // On the heap: a call holds on to all of this at each step on its way there.
            Line::Address { .. } => Box::pin(self.post(number, method, params, ear)).await,
        }
    }

    /// Asks over HTTP. The answer comes at once, or in a stream that the server may cut and go on with later.
    async fn post(&self, number: u64, method: &str, params: Value, ear: Option<Ear>) -> Answer {
        let Line::Address { session, .. } = &self.line else { return Err(Trouble::cut()) };
        let (mut rpc, mut out) = (Rpc::after(number - 1), Out::default());
        rpc.ask(&mut out, method, params, ());
        let mut response = self.send(Method::POST, out.stdin, None).await?;
        if let Some(name) = response.headers().get(SESSION).and_then(|name| name.to_str().ok()) {
            session.get_or_init(|| name.into());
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
        let Line::Address { signs_in, .. } = &self.line else { return Err(Trouble::cut()) };
        let Some(server) = signs_in else { return self.check(self.request(&method, &body, last, None).await?).await };
        let token = Box::pin(signin::token(self.app, server, None)).await?;
        let mut response = self.request(&method, &body, last, Some(&token)).await?;
        if response.status() == StatusCode::UNAUTHORIZED {
            let token = Box::pin(signin::token(self.app, server, Some(&token))).await?;
            response = self.request(&method, &body, last, Some(&token)).await?;
        }
        let refusal = challenge(response.headers());
        if response.status() == StatusCode::FORBIDDEN && refusal.error.as_deref() == Some("insufficient_scope") {
            signin::wants(self.app, &self.id, refusal.scope.as_deref().unwrap_or_default());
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
        let Line::Address { url, headers, session, .. } = &self.line else { return Err(Trouble::cut()) };
        let bearer = token.map(|token| format!("Bearer {token}"));
        let own = [
            (AUTHORIZATION, bearer.as_deref()),
            (ACCEPT, Some("application/json, text/event-stream")),
            (CONTENT_TYPE, (!body.is_empty()).then_some("application/json")),
            (HeaderName::from_static(VERSION), self.about["protocolVersion"].as_str()),
            (HeaderName::from_static(SESSION), session.get().map(String::as_str)),
            (HeaderName::from_static("last-event-id"), last),
        ];
        let mut request = Request::new(body.as_bytes().to_vec());
        *request.method_mut() = method.clone();
        *request.uri_mut() = url.parse().map_err(|_| Trouble::stranger())?;
        *request.headers_mut() = headers.clone();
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

/// What a server asks for is nothing Boite offers, but a sign of life.
fn reply(out: &mut Out, id: &Value, method: &str) {
    match method {
        "ping" => rpc::answer(out, id, json!({})),
        _ => rpc::refuse(out, id, -32601, "Boite offers nothing of the kind."),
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

/// Text that comes in pieces, a line at a time.
#[derive(Default)]
struct Lines {
    rest: BytesMut,
    /// How much of it is known to have no end of a line.
    scanned: usize,
}

impl Lines {
    fn push(&mut self, bytes: &[u8]) -> Result<(), Trouble> {
        self.rest.extend_from_slice(bytes);
        if self.rest.len() > LARGEST {
            return Err(Trouble::new(Failure::Exited, "The MCP server sent more than 16 MB at once."));
        }
        Ok(())
    }

    fn next(&mut self) -> Option<String> {
        let Some(end) = self.rest[self.scanned..].iter().position(|byte| *byte == b'\n') else {
            self.scanned = self.rest.len();
            return None;
        };
        let line = self.rest.split_to(self.scanned + end + 1);
        self.scanned = 0;
        Some(String::from_utf8_lossy(&line).trim_end_matches(['\r', '\n']).into())
    }
}

/// The events of a stream over HTTP.
struct Events {
    lines: Lines,
    data: String,
    /// Where to go on from if the stream is cut, and how long to wait before that.
    last: Option<String>,
    pause: Duration,
}

impl Default for Events {
    fn default() -> Self {
        Self { lines: Lines::default(), data: String::new(), last: None, pause: Duration::from_secs(1) }
    }
}

impl Events {
    /// The data of the next event that is all there.
    fn next(&mut self) -> Option<String> {
        while let Some(line) = self.lines.next() {
            let (field, value) = line.split_once(':').unwrap_or((&line, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            match field {
                "" if line.is_empty() && !self.data.is_empty() => {
                    self.data.pop();
                    return Some(take(&mut self.data));
                }
                "data" => {
                    self.data += value;
                    self.data.push('\n');
                }
                "id" => self.last = Some(value.into()),
                "retry" => self.pause = value.parse().map_or(self.pause, Duration::from_millis),
                _ => {}
            }
        }
        None
    }
}

/// What somebody waits for.
struct Waiting {
    /// The name of the request, as the program knows it.
    id: u64,
    ear: Option<Ear>,
    answer: oneshot::Sender<Answer>,
}

/// Follows a program until it ends, or has had nothing to do for long enough.
async fn serve(app: &'static App, server: String, mut child: Child, mut orders: UnboundedReceiver<Order>) {
    let (mut rpc, mut waiting) = (Rpc::<u64>::default(), HashMap::<u64, Waiting>::new());
    let (mut lines, mut complaint, mut mask) = (Lines::default(), String::new(), Mask::default());
    let mut rests = Instant::now();
    let why = loop {
        let mut out = Out::default();
        tokio::select! {
            output = child.next() => match output {
                Output::Started { .. } => {}
                Output::Wrote { at, bytes, .. } => {
                    child.ack(at + bytes.len() as u64);
                    if let Err(trouble) = lines.push(&bytes) {
                        break trouble;
                    }
                    while let Some(line) = lines.next() {
                        match rpc.read(&app.secrets.known.over(&line)) {
                            Some(Message::Answer { to, result }) => {
                                if let Some(waiting) = waiting.remove(&to) {
                                    let _ = waiting.answer.send(result.map_err(Trouble::Said));
                                }
                            }
                            Some(Message::Notice { method, params }) => {
                                waiting.values().flat_map(|one| &one.ear).for_each(|ear| ear.hear(&method, &params));
                                links::noticed(app, &server, &method);
                            }
                            Some(Message::Request { id, method, .. }) => reply(&mut out, &id, &method),
                            // Many a program greets a person first.
                            None => {}
                        }
                    }
                }
                Output::Errors(bytes) => {
                    complaint += &mask.over(&app.secrets.known, String::from_utf8_lossy(&bytes));
                    let extra = complaint.len().saturating_sub(700);
                    complaint.drain(..complaint.ceil_char_boundary(extra));
                }
                Output::Exited(exit) => {
                    child.forget();
                    complaint += &mask.rest(&app.secrets.known);
                    let how = exit.code.map_or_else(|| "a signal".into(), |code| format!("code {code}"));
                    let text = format!("The MCP server ended with {how}. {}", complaint.trim());
                    return leave(waiting, &Trouble::new(Failure::Exited, text.trim()));
                }
                Output::Lost(error) => {
                    let text = format!("The MCP server could not run: {error}");
                    return leave(waiting, &Trouble::new(Failure::Exited, text));
                }
            },
            order = orders.recv() => match order {
                Some(Order::Ask { number, method, params, ear, answer }) => {
                    let id = rpc.ask(&mut out, &method, params, number);
                    waiting.insert(number, Waiting { id, ear, answer });
                }
                Some(Order::Tell(method)) => rpc::notify(&mut out, method, json!({})),
                Some(Order::Leave(number)) => {
                    if let Some(waiting) = waiting.remove(&number) {
                        rpc::notify(&mut out, "notifications/cancelled", json!({ "requestId": waiting.id }));
                    }
                }
                Some(Order::End) | None => break Trouble::cut(),
            },
            () = sleep_until(rests + IDLE), if waiting.is_empty() => break Trouble::cut(),
        }
        if !waiting.is_empty() {
            rests = Instant::now();
        }
        if !out.stdin.is_empty() {
            child.write(out.stdin);
        }
    };
    // From here on whoever comes starts another.
    drop(orders);
    leave(waiting, &why);
    child.close_input();
    child.kill(Duration::from_secs(2));
    while !matches!(child.next().await, Output::Exited(_) | Output::Lost(_)) {}
    child.forget();
}

fn leave(waiting: HashMap<u64, Waiting>, why: &Trouble) {
    waiting.into_values().for_each(|one| drop(one.answer.send(Err(why.clone()))));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_come_whole_however_they_are_cut() {
        let stream =
            ": hello\n\nid: 7\nretry: 20\ndata: {\"a\":\ndata: 1}\r\n\r\nevent: message\ndata:two\n\ndata: cut";
        for size in [1, 2, 5, stream.len()] {
            let (mut events, mut heard) = (Events::default(), vec![]);
            for piece in stream.as_bytes().chunks(size) {
                events.lines.push(piece).unwrap();
                heard.extend(std::iter::from_fn(|| events.next()));
            }
            assert_eq!(heard, ["{\"a\":\n1}", "two"], "{size} bytes at a time");
            assert_eq!((events.last.as_deref(), events.pause), (Some("7"), Duration::from_millis(20)));
        }
    }
}
