//! A model that says what a test wrote for it, behind the HTTP APIs that real agents call. The agent works as it
//! always does, with no account, no network and nothing to pay.
//!
//! One dialect a file. It answers the requests of its path, each with the next [`Line`] of the script.

mod anthropic;
mod chat;
mod responses;

use bytes::Bytes;
use futures_util::stream::{self, BoxStream};
use host::task::Task;
use http_body_util::{BodyExt, Either, Full, StreamBody};
use hyper::{
    Method, Request, Response,
    body::{Frame, Incoming},
    header::{ALLOW, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use serde_json::Value;
use std::{
    collections::{HashMap, VecDeque},
    convert::Infallible,
    mem::take,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{net::TcpListener, sync::watch, time::sleep};

/// Where a real agent is. A test of one that is not installed here has nothing to say, and says so.
pub fn installed(program: &str) -> Option<PathBuf> {
    let found = host::locate(program);
    if found.is_none() {
        eprintln!("skipped: {program} is not installed");
    }
    found
}

/// One thing the model does.
#[derive(Clone, Debug)]
pub enum Say {
    Think(&'static str),
    Text(&'static str),
    /// Calls a tool of the agent, whose result comes with the next request. Of `bash|shell`, the one it has: programs
    /// rename their tools from one version to the next.
    Call(&'static str, Value),
    /// Says nothing for a while.
    Wait(Duration),
    /// Says nothing until the test [lets it go on](Stage::go_on).
    Hold,
    /// It is not the subscription that pays, which only Douane tells.
    Unpaid,
    /// The conversation takes that many tokens, whatever its length. `responses` does not count so.
    Fills(u32),
    /// Instead of all the rest: the API refuses, with this status and this message.
    Fail(u16, &'static str),
}

/// Where Douane says which source answered.
const SOURCE: HeaderName = HeaderName::from_static("x-douane-source");

/// What the model answers to one request.
pub type Line = Vec<Say>;

pub struct Stage {
    /// Where the agent finds the model, without a path.
    pub url: String,
    play: Arc<Mutex<Play>>,
    server: Task<()>,
}

#[derive(Default)]
struct Play {
    script: VecDeque<Line>,
    /// What it says to a question on the side, when a test wants that.
    aside: Option<&'static str>,
    asked: Vec<Value>,
    given: HashMap<&'static str, (u16, Value)>,
    /// The models that it refuses.
    refused: HashMap<&'static str, u16>,
    /// Which source answers for a model that stands for several.
    sources: HashMap<&'static str, &'static str>,
    calls: Vec<Call>,
    /// Of how many requests the answers are held no more.
    open: watch::Sender<usize>,
}

/// A request, whatever became of it.
#[derive(Clone, Debug)]
pub struct Call {
    /// The method and the path, with what is asked of it.
    pub what: String,
    /// What it brought, if that was JSON.
    pub body: Value,
    headers: HeaderMap,
}

impl Call {
    pub fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", |value| value.to_str().unwrap())
    }
}

/// How an API writes an answer and a refusal.
struct Dialect {
    answer: fn(&Value, &[Say], &mut Pieces),
    refusal: fn(u16, &str) -> Value,
    /// The headers of a 429, which say when to come back.
    limit: &'static [(&'static str, &'static str)],
    /// An answer in one piece, where a request can want that.
    aside: Option<fn(&Value) -> Value>,
}

fn dialect(path: &str) -> Option<Dialect> {
    match path {
        "/v1/messages" => {
            let aside = Some(anthropic::aside as fn(&Value) -> Value);
            Some(Dialect { answer: anthropic::answer, refusal: anthropic::refusal, limit: &anthropic::LIMIT, aside })
        }
        "/v1/responses" => {
            let aside = Some(responses::aside as fn(&Value) -> Value);
            Some(Dialect { answer: responses::answer, refusal: responses::refusal, limit: &[], aside })
        }
        "/v1/chat/completions" => {
            let aside = Some(chat::aside as fn(&Value) -> Value);
            Some(Dialect { answer: chat::answer, refusal: chat::refusal, limit: &[], aside })
        }
        _ => None,
    }
}

/// An answer in pieces, each after a pause.
#[derive(Default)]
struct Pieces {
    pause: Pause,
    said: Vec<(Pause, String)>,
}

#[derive(Default)]
struct Pause {
    is_held: bool,
    time: Duration,
}

impl Pieces {
    fn wait(&mut self, time: Duration) {
        self.pause.time += time;
    }

    fn hold(&mut self) {
        self.pause.is_held = true;
    }

    fn send(&mut self, piece: String) {
        self.said.push((take(&mut self.pause), piece));
    }

    /// An event named after its `type`.
    fn event(&mut self, event: &Value) {
        self.send(format!("event: {}\ndata: {event}\n\n", event["type"].as_str().expect("every event has one")));
    }
}

impl Stage {
    pub async fn open(script: impl IntoIterator<Item = Line>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let play = Arc::new(Mutex::new(Play { script: script.into_iter().collect(), ..Play::default() }));
        let playing = play.clone();
        let server = host::task::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let playing = playing.clone();
                let service = service_fn(move |request| answer(playing.clone(), request));
                host::task::spawn(http1::Builder::new().serve_connection(TokioIo::new(stream), service));
            }
        });
        Self { url, play, server }
    }

    /// Every answer that is held goes on.
    pub fn go_on(&self) {
        let play = self.play.lock().unwrap();
        play.open.send_replace(play.asked.len());
    }

    /// What it says from now on to a question on the side.
    pub fn says_aside(&self, text: &'static str) {
        self.play.lock().unwrap().aside = Some(text);
    }

    /// What a path answers from now on. A model only answers so to whoever reads. A method before the path is that one
    /// alone.
    pub fn give(&self, path: &'static str, status: u16, answer: Value) {
        self.play.lock().unwrap().given.insert(path, (status, answer));
    }

    /// Refuses a model from now on, whoever asks.
    pub fn refuses(&self, model: &'static str, status: u16) {
        self.play.lock().unwrap().refused.insert(model, status);
    }

    /// Says from now on which source answers for a model that stands for several, as Douane does.
    pub fn sends(&self, model: &'static str, source: &'static str) {
        self.play.lock().unwrap().sources.insert(model, source);
    }

    /// Every request since the last time this was asked.
    pub fn calls(&self) -> Vec<Call> {
        take(&mut self.play.lock().unwrap().calls)
    }

    /// The requests that got a line of the script, in order.
    pub fn asked(&self) -> Vec<Value> {
        self.play.lock().unwrap().asked.clone()
    }

    /// What the model was told last, by an agent that speaks as Codex does.
    pub fn heard(&self) -> String {
        self.asked().last().unwrap()["input"].to_string()
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.server.abort();
    }
}

type Body = Either<Full<Bytes>, StreamBody<BoxStream<'static, Result<Frame<Bytes>, Infallible>>>>;

async fn answer(play: Arc<Mutex<Play>>, request: Request<Incoming>) -> Result<Response<Body>, Infallible> {
    let (head, body) = request.into_parts();
    let body = body.collect().await.map(|body| body.to_bytes()).unwrap_or_default();
    let request = serde_json::from_slice::<Value>(&body).unwrap_or_default();
    let (path, what) = (head.uri.path(), format!("{} {}", head.method, head.uri));
    let given = {
        let mut play = play.lock().unwrap();
        play.calls.push(Call { what, body: request.clone(), headers: head.headers });
        let alone = play.given.get(&*format!("{} {path}", head.method));
        let read = || play.given.get(path).filter(|_| head.method == Method::GET || dialect(path).is_none());
        alone.or_else(read).cloned()
    };
    if let Some((status, answer)) = given {
        return Ok(whole(status, answer.to_string()));
    }
    let known = dialect(path).filter(|_| head.method == Method::POST);
    let Some(Dialect { answer, refusal, limit, aside }) = known else { return Ok(whole(404, "{}".into())) };
    let model = request["model"].as_str().unwrap_or_default();
    let refused = play.lock().unwrap().refused.get(model).copied();
    if let Some(status) = refused {
        return Ok(whole(status, refusal(status, "not now").to_string()));
    }
    let source = play.lock().unwrap().sources.get(model).map(|source| (SOURCE, HeaderValue::from_static(source)));
    if let Some(aside) = aside.filter(|_| request["stream"] != true) {
        let mut response = whole(200, aside(&request).to_string());
        response.headers_mut().extend(source);
        return Ok(response);
    }
    // An agent also asks for a title, a summary or a suggestion on the side. Those bring no tools, or the one with which
    // Codex asks the person or Grok gets a title, or say what they are, and are not in the script.
    let suggests = request["messages"]
        .as_array()
        // An effort may stand at the end, in a message that says nothing.
        .and_then(|said| said.iter().rfind(|said| said["content"].as_array().is_none_or(|parts| !parts.is_empty())))
        .is_some_and(|last| last["content"].to_string().contains("[SUGGESTION MODE:"));
    let is_aside = |tool: &Value| tool["name"] == "message_user" || tool["function"]["name"] == "session_title";
    let acts = |tools: &Vec<Value>| !tools.iter().all(is_aside) && !sums_up(&request);
    let held = play.lock().unwrap().open.subscribe();
    let mut number = 0;
    let line = if request["tools"].as_array().is_some_and(acts) && !suggests {
        let mut play = play.lock().unwrap();
        play.asked.push(request.clone());
        number = play.asked.len();
        play.script.pop_front().unwrap_or_else(|| vec![Say::Text("The script is over.")])
    } else {
        vec![Say::Text(play.lock().unwrap().aside.unwrap_or("aside"))]
    };
    if let [Say::Fail(status, message)] = line[..] {
        let mut response = whole(status, refusal(status, message).to_string());
        for (name, value) in limit.iter().filter(|_| status == 429) {
            response.headers_mut().insert(*name, HeaderValue::from_static(value));
        }
        return Ok(response);
    }
    let line = line.into_iter().map(|say| match say {
        Say::Call(names, input) => Say::Call(offered(&request, names), input),
        say => say,
    });
    let mut pieces = Pieces::default();
    answer(&request, &line.collect::<Line>(), &mut pieces);
    let pieces = stream::unfold((pieces.said.into_iter(), held), move |(mut pieces, mut held)| async move {
        let (pause, piece) = pieces.next()?;
        if pause.is_held {
            held.wait_for(|open| *open >= number).await.ok()?;
        }
        sleep(pause.time).await;
        Some((Ok(Frame::data(piece.into())), (pieces, held)))
    });
    let body = Either::Right(StreamBody::new(Box::pin(pieces) as BoxStream<_>));
    let mut response = Response::builder().header(CONTENT_TYPE, "text/event-stream").body(body).unwrap();
    response.headers_mut().extend(source);
    Ok(response)
}

/// Whether dsh wants the summary of a conversation, with the tools it always brings.
fn sums_up(request: &Value) -> bool {
    let last = request["messages"].as_array().and_then(|messages| messages.last());
    last.is_some_and(|last| last.to_string().contains("CONTEXT CHECKPOINT"))
}

fn offered(request: &Value, names: &'static str) -> &'static str {
    let has = |name: &str| tools(request).any(|(_, tool)| tool["name"] == name || tool["function"]["name"] == name);
    names.split('|').find(|name| has(name)).unwrap_or(names)
}

/// Every tool of a request, with the name of its group if it is in one.
fn tools(request: &Value) -> impl Iterator<Item = (Option<&str>, &Value)> {
    let all = || request["tools"].as_array().into_iter().flatten();
    let grouped = all().flat_map(|group| {
        let tools = group["tools"].as_array().into_iter().flatten();
        tools.map(|tool| (group["name"].as_str(), tool))
    });
    all().map(|tool| (None, tool)).chain(grouped)
}

fn whole(status: u16, text: String) -> Response<Body> {
    let body = Either::Left(Full::new(text.into()));
    let answer = Response::builder().status(status).header(CONTENT_TYPE, "application/json");
    let answer = if status == 405 { answer.header(ALLOW, "POST") } else { answer };
    answer.body(body).unwrap()
}
