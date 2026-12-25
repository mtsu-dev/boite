//! One server at work: a program that runs in a folder, or a session at an address. Whoever has something to ask of it
//! goes through the same [`Link`].

pub mod address;
pub mod lines;
mod program;

use super::{cover::Cover, launch::launch, safe::Own, session::Env};
use crate::App;
use address::Address;
use agents::rpc::Fault;
use api::{
    ThreadId,
    mcp::{Failure, Server, Way},
};
use program::Program;
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};

/// The versions of the protocol that begin with a handshake, the newest first.
pub const VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
/// The largest message.
pub const LARGEST: usize = 16 << 20;
const READY: &str = "notifications/initialized";

pub type Answer = Result<Value, Trouble>;
/// Hears what a server says by itself. What it gives is said to the server at once.
pub type Ear = Arc<dyn Fn(Value) -> Option<Value> + Send + Sync>;

/// Why there is no result.
#[derive(Clone, Debug)]
pub enum Trouble {
    /// The server says so.
    Said(Fault),
    /// Its program ended.
    Gone {
        /// The end of what it complained of.
        last: String,
        /// That is all it complained of.
        is_whole: bool,
    },
    /// It said nothing.
    Failed { why: Option<Failure>, status: Option<u16>, text: String },
}

impl Trouble {
    pub fn new(why: Failure, text: impl Into<String>) -> Self {
        Self::Failed { why: Some(why), status: None, text: text.into() }
    }

    /// It speaks, and not as the protocol has it.
    fn odd(text: &str) -> Self {
        Self::Failed { why: None, status: None, text: text.into() }
    }

    pub fn cut() -> Self {
        Self::odd("The MCP server was ended")
    }

    pub fn silent(text: &str) -> Self {
        Self::new(Failure::Timeout, text)
    }

    pub fn text(&self) -> String {
        match self {
            Self::Said(fault) => fault.message.clone(),
            Self::Failed { text, .. } => text.clone(),
            Self::Gone { last, .. } if last.is_empty() => "it exited".into(),
            Self::Gone { last, .. } => format!("it exited: {last}"),
        }
    }

    /// Whether the server does not know the session any more.
    pub fn is_forgotten(&self) -> bool {
        matches!(self, Self::Failed { status: Some(404), .. })
    }
}

pub struct Link {
    way: Line,
    asked: AtomicU64,
    /// Its answer to the greeting.
    pub about: Value,
}

enum Line {
    Program(Program),
    Address(Arc<Address>),
}

/// Which server, and how its program runs.
pub struct Target<'a> {
    pub server: &'a Server,
    pub own: Own,
    pub folder: &'a str,
    /// The time it has to leave by itself at the end.
    pub grace: Duration,
    /// The variables of the agent, for a server of its own file.
    pub env: Option<Arc<Env>>,
    /// Whose agent it works for, and is held to the same bounds as.
    pub agent: Option<ThreadId>,
}

impl Link {
    /// Starts the program of a server, or begins a session at its address, with the greeting of a client.
    pub async fn open(app: &'static App, to: Target<'_>, hello: Value, ear: Ear) -> Result<Self, Trouble> {
        let Target { server, own, folder, grace, env, agent } = to;
        let way = match &server.way {
            Way::Stdio { command, args } => {
                let given = [&server.env, &own.env];
                let launch = launch((command, args), &given, Path::new(folder), env.as_deref());
                let launch = launch.map_err(|text| Trouble::new(Failure::CommandMissing, text))?;
                Line::Program(Program::start(app, launch, agent, (folder, grace), Cover::new(app, &own), ear)?)
            }
            Way::Http { .. } => {
                let address = Arc::new(Address::new(app, server, &own, ear));
                let about = address.greet(hello).await?;
                return Ok(Self { way: Line::Address(address), asked: AtomicU64::new(0), about });
            }
        };
        let mut link = Self { way, asked: AtomicU64::new(0), about: Value::Null };
        link.about = link.ask("initialize", hello).await?;
        greeted(&link.about)?;
        link.tell(json!({ "jsonrpc": "2.0", "method": READY })).await?;
        Ok(link)
    }

    /// Ends its program, whatever is being asked of it.
    pub fn end(&self) {
        if let Line::Program(program) = &self.way {
            program.end();
        }
    }

    /// Whether its program has ended.
    pub fn is_over(&self) -> bool {
        matches!(&self.way, Line::Program(program) if program.is_over())
    }

    /// Says something that needs no answer: a notice, or the answer to what the server asked.
    pub async fn tell(&self, message: Value) -> Result<(), Trouble> {
        match &self.way {
            Line::Program(program) => program.tell(message),
            Line::Address(address) => address.tell(&message).await?,
        }
        Ok(())
    }

    /// Asks it something. It is told when nobody waits for the answer any more.
    pub async fn ask(&self, method: &str, params: Value) -> Answer {
        let number = self.asked.fetch_add(1, Relaxed) + 1;
        let mut message = json!({ "jsonrpc": "2.0", "id": number, "method": method });
        // An agent that has none to give leaves them out, and many a server drops a request with a null there.
        if !params.is_null() {
            message["params"] = params;
        }
        match &self.way {
            Line::Program(program) => program.ask(number, message).await,
            // On the heap: a call holds on to all of this at each step on its way there.
            Line::Address(address) => Box::pin(address.ask(number, message)).await,
        }
    }

    /// Everything of a list, page by page.
    pub async fn all(&self, method: &str, field: &str) -> Result<Vec<Value>, Trouble> {
        let (mut all, mut params) = (vec![], json!({}));
        for _ in 0..100 {
            let mut page = self.ask(method, params).await?;
            match page[field].as_array_mut() {
                Some(items) => all.append(items),
                None => return Err(Trouble::odd("The MCP server returned no tool list")),
            }
            match page["nextCursor"].as_str() {
                Some(cursor) => params = json!({ "cursor": cursor }),
                None => break,
            }
        }
        Ok(all)
    }
}

/// A session at an address ends with the last who has it.
impl Drop for Link {
    fn drop(&mut self) {
        if let Line::Address(address) = &self.way {
            address.leave();
        }
    }
}

/// The version a server chose, in what it says of itself.
fn greeted(about: &Value) -> Result<&str, Trouble> {
    about["protocolVersion"].as_str().ok_or_else(|| Trouble::odd("The MCP server returned no protocol version"))
}

/// The answer in a message, if it is that.
fn answer(message: &mut Value) -> Answer {
    if message["error"].is_object() {
        let mut fault = message["error"].take();
        let text = fault["message"].as_str().unwrap_or("The MCP server rejected the request").into();
        return Err(Trouble::Said(Fault {
            code: fault["code"].as_i64().unwrap_or(-32603),
            message: text,
            data: fault["data"].take(),
        }));
    }
    match message.get_mut("result") {
        Some(result) => Ok(result.take()),
        None => Err(Trouble::odd("The MCP server returned no result")),
    }
}
