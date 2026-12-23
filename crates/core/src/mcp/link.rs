//! One server at work: a program that runs in a folder, or a session at an address. Whoever has something to ask of it
//! goes through the same [`Link`], so it is there once however many agents there are.

mod address;
mod lines;
mod program;

use super::safe::Own;
use crate::{App, update};
use address::Address;
use agents::{
    Out,
    rpc::{self, Fault},
};
use api::{
    code,
    mcp::{Failure, Server, Way},
};
use program::Program;
use serde_json::{Value, json};
use std::{
    mem::replace,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};
use tokio::sync::mpsc::UnboundedSender;

/// The versions of the protocol that begin with a handshake, the newest first.
pub const VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
/// The largest message.
const LARGEST: usize = 16 << 20;
const READY: &str = "notifications/initialized";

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
    way: Line,
    asked: AtomicU64,
    /// What it said of itself.
    pub about: Value,
}

enum Line {
    Program(Program),
    Address(Address),
}

impl Link {
    /// Starts the program of a server in a folder, or begins a session at its address.
    pub async fn open(app: &'static App, server: &Server, own: Own, cwd: &str) -> Result<Self, Trouble> {
        let way = match &server.way {
            Way::Stdio { command, args } => Line::Program(Program::start(app, server, (command, args), own, cwd)?),
            Way::Http { url, oauth } => Line::Address(Address::new(app, server, url, oauth.is_some(), &own)),
        };
        let mut link = Self { way, asked: AtomicU64::new(0), about: Value::Null };
        let hello = json!({ "protocolVersion": VERSIONS[0], "capabilities": {},
            "clientInfo": { "name": "Boite", "version": *update::VERSION } });
        link.about = link.ask("initialize", hello, None).await?;
        let Some(version) = link.about["protocolVersion"].as_str() else { return Err(Trouble::stranger()) };
        match &link.way {
            Line::Program(program) => program.tell(READY),
            Line::Address(address) => {
                address.version.get_or_init(|| version.into());
                address.tell(READY).await?;
            }
        }
        Ok(link)
    }

    /// Whether its program has ended.
    pub fn is_over(&self) -> bool {
        matches!(&self.way, Line::Program(program) if program.is_over())
    }

    /// Ends it, whatever is being asked of it.
    pub fn end(&self) {
        match &self.way {
            Line::Program(program) => program.end(),
            Line::Address(address) => address.end(),
        }
    }

    /// Asks it something. The messages about it that come before the answer are `heard`. It is told when nobody waits
    /// for the answer any more.
    pub async fn ask(&self, method: &str, mut params: Value, heard: Option<Heard>) -> Answer {
        let number = self.asked.fetch_add(1, Relaxed) + 1;
        let own = params.pointer_mut("/_meta/progressToken").map(|token| replace(token, json!(number)));
        let ear = heard.map(|to| Ear { to, progress: own.map(|own| (number, own)) });
        match &self.way {
            Line::Program(program) => program.ask(number, method, params, ear).await,
            // On the heap: a call holds on to all of this at each step on its way there.
            Line::Address(address) => Box::pin(address.ask(number, method, params, ear)).await,
        }
    }
}

/// What a server asks for is nothing Boite offers, but a sign of life.
fn reply(out: &mut Out, id: &Value, method: &str) {
    match method {
        "ping" => rpc::answer(out, id, json!({})),
        _ => rpc::refuse(out, id, code::UNKNOWN_METHOD, "Boite offers nothing of the kind."),
    }
}
