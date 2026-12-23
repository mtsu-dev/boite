//! One server of OpenCode: its process, its events and its answers.

use super::News;
use crate::{token, web};
use agents::{
    opencode::{Call, config::INLINE},
    rpc::Fault,
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use http_body_util::BodyExt;
use hyper::{
    Request, Uri,
    body::Incoming,
    header::{AUTHORIZATION, CONTENT_TYPE},
};
use serde_json::Value;
use std::{process::Stdio, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, Command},
    sync::{mpsc::UnboundedSender, oneshot},
    time::timeout,
};

/// How long it may take to say where it is, and then to answer there.
const READY: Duration = Duration::from_secs(15);
/// How long it may take to leave, and to say its last words.
const LEAVE: Duration = Duration::from_secs(3);
const LARGEST: usize = 16 << 20;

#[derive(Clone)]
pub struct Plan {
    pub program: String,
    pub args: Vec<String>,
}

/// Where a server answers, and what opens it.
pub struct Server {
    url: String,
    key: String,
}

/// Starts a server and tells what it says, until it goes or is told to.
pub async fn follow(
    plan: &Plan,
    config: Option<String>,
    number: u64,
    news: &UnboundedSender<News>,
    mut stopped: oneshot::Receiver<()>,
) {
    let mut child = None;
    let opened = tokio::select! {
        opened = open(plan, config, &mut child) => opened,
        _ = &mut stopped => return leave(child).await,
    };
    let mut events = match opened {
        Ok((server, events)) => {
            let _ = news.send(News::Started(number, Ok(Arc::new(server))));
            events
        }
        Err(error) => {
            let _ = news.send(News::Started(number, Err(format!("{error:#}"))));
            return leave(child).await;
        }
    };
    let Some(mut process) = child else { return };
    // To wait for a process closes its input, and this one leaves once it is closed.
    let input = process.stdin.take();
    let ended = tokio::select! {
        ended = events.tell(number, news) => { ended.map(|()| None) }
        status = process.wait() => {
            let _ = timeout(LEAVE, events.tell(number, news)).await;
            Ok(status.ok())
        }
        _ = &mut stopped => {
            drop(input);
            return leave(Some(process)).await;
        }
    };
    drop(input);
    let status = match ended {
        Ok(Some(status)) => Some(status),
        Ok(None) => {
            eprintln!("OpenCode event stream closed");
            timeout(LEAVE, process.wait()).await.ok().and_then(Result::ok)
        }
        Err(error) => {
            eprintln!("{error:#}");
            None
        }
    };
    leave(Some(process)).await;
    let _ = news.send(News::Gone(number, status.and_then(|status| status.code()).unwrap_or(1)));
}

/// It goes once nobody holds its input, or is made to.
async fn leave(child: Option<Child>) {
    let Some(mut child) = child else { return };
    drop(child.stdin.take());
    if timeout(LEAVE, child.wait()).await.is_err() {
        let _ = child.kill().await;
    }
}

async fn open(plan: &Plan, config: Option<String>, child: &mut Option<Child>) -> Result<(Server, Events)> {
    let password = token::new();
    let mut command = Command::new(&plan.program);
    command.args(&plan.args).env("OPENCODE_PASSWORD", &password).envs(config.map(|config| (INLINE, config)));
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).kill_on_drop(true);
    let child = child.insert(command.spawn().with_context(|| format!("{} could not be started", plan.program))?);
    let mut said = BufReader::new(child.stdout.take().context("it has an output")?).lines();
    let line = timeout(READY, said.next_line())
        .await
        .map_err(|_| anyhow!("OpenCode serve did not report its loopback URL within 15 seconds"))?;
    let line = line.ok().flatten().context("OpenCode serve exited before reporting its loopback URL")?;
    // What else it says has to go somewhere.
    tokio::spawn(async move { while let Ok(Some(_)) = said.next_line().await {} });
    let url = address(&line).context("OpenCode serve readiness must contain an http://127.0.0.1 URL")?;
    let server = Server { url, key: format!("Basic {}", STANDARD.encode(format!("opencode:{password}"))) };
    let answer = timeout(READY, web::dial(server.request("GET", "/api/event", None)?, None))
        .await
        .map_err(|_| anyhow!("OpenCode event subscription did not answer within 15 seconds"))??;
    ensure!(answer.status().is_success(), "OpenCode event subscription returned HTTP {}", answer.status().as_u16());
    let mut events = Events { body: answer.into_body(), buffer: vec![], searched: 0 };
    let connected = async {
        while let Some(event) = events.next().await? {
            if event["type"] == "server.connected" {
                return Ok(());
            }
        }
        bail!("OpenCode event stream closed");
    };
    timeout(READY, connected)
        .await
        .map_err(|_| anyhow!("OpenCode events did not report server.connected within 15 seconds"))??;
    Ok((server, events))
}

/// The address of a server that only this machine reaches, from the line that says it.
fn address(line: &str) -> Option<String> {
    let told: Value = serde_json::from_str(line).ok()?;
    let uri: Uri = told["url"].as_str()?.parse().ok()?;
    let authority = uri.authority().filter(|at| at.host() == "127.0.0.1" && !at.as_str().contains('@'))?;
    (uri.scheme_str() == Some("http")).then(|| format!("http://{authority}"))
}

impl Server {
    fn request(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Request<Vec<u8>>> {
        let request = Request::builder().method(method).uri(format!("{}{path}", self.url));
        let request = request.header(AUTHORIZATION, &self.key).header(CONTENT_TYPE, "application/json");
        Ok(request.body(body.map(ToString::to_string).unwrap_or_default().into())?)
    }

    pub async fn answer(&self, call: &Call) -> Result<Value, Fault> {
        let answer = async {
            let request = self.request(call.method, &call.path, call.body.as_ref())?;
            web::whole(web::dial(request, None), call.patience, LARGEST).await
        };
        let answer = answer.await.map_err(|error| fault(format!("{error:#}")))?;
        if !answer.status().is_success() {
            let path = call.path.split('?').next().unwrap_or_default();
            let status = answer.status().as_u16();
            let message = format!("OpenCode {} {path} returned HTTP {status}", call.method);
            let code = if status == 404 { -32001 } else { -32603 };
            return Err(Fault { code, message, data: Value::Null });
        }
        match &answer.into_body()[..] {
            [] => Ok(Value::Null),
            body => serde_json::from_slice(body).map_err(|error| fault(format!("OpenCode answered no JSON: {error}"))),
        }
    }
}

pub fn fault(message: String) -> Fault {
    Fault { code: -32603, message, data: Value::Null }
}

struct Events {
    body: Incoming,
    buffer: Vec<u8>,
    /// How much of it is known to end no line.
    searched: usize,
}

impl Events {
    /// The next one, or that there is no more.
    async fn next(&mut self) -> Result<Option<Value>> {
        loop {
            while let Some(end) = self.buffer[self.searched..].iter().position(|byte| *byte == b'\n') {
                let line: Vec<_> = self.buffer.drain(..=self.searched + end).collect();
                self.searched = 0;
                if let Some(event) = line.strip_prefix(b"data:") {
                    return Ok(Some(serde_json::from_slice(event).context("OpenCode told an event that is no JSON")?));
                }
            }
            self.searched = self.buffer.len();
            ensure!(self.buffer.len() <= LARGEST, "OpenCode event exceeds 16 MiB");
            let Some(frame) = self.body.frame().await else { return Ok(None) };
            // A server that is gone says so in any way.
            let Ok(frame) = frame else { return Ok(None) };
            self.buffer.extend_from_slice(frame.data_ref().map_or(&[], |bytes| bytes));
        }
    }

    async fn tell(&mut self, number: u64, news: &UnboundedSender<News>) -> Result<()> {
        while let Some(event) = self.next().await? {
            let _ = news.send(News::Event(number, event));
        }
        Ok(())
    }
}
