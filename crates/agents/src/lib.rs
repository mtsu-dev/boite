//! What Boite knows of each agent's own protocol, and nothing else.
//!
//! A [`Codec`] turns the lines an agent writes into [`Event`]s, and the core's [`Command`]s into lines for the
//! agent. It starts no process, reads no file and knows no clock: the same input always gives the same output.
//! A test replays a recorded conversation through it, and a core that restarted replays what it had not saved.
//!
//! A new agent is one file here: `launch`, `open` and a [`Codec`], added to [`Protocol`]. Those that speak JSON-RPC
//! share [`rpc`].

pub mod acp;
mod cache;
pub mod claude;
pub mod codex;
mod command;
mod deeds;
pub mod echo;
mod event;
mod hooks;
mod look;
pub mod muse;
pub mod opencode;
pub mod past;
mod read;
pub mod rpc;
mod session;
mod writing;

pub use command::{Attachment, Command, Prompt, Reply};
pub use deeds::describe;
pub use event::{About, Ask, Background, Cached, Event, Failure, Out, Outcome, PartEvent};
pub use look::{Look, Seen, Step};
use serde::{Deserialize, Serialize};
use serde_json::Value;
pub use session::{Env, Launch, Server, Session, TOKEN};
use std::time::Duration;

/// One conversation with one agent process.
pub trait Codec: Send {
    /// A line the agent wrote, without its newline.
    fn line(&mut self, line: &str, out: &mut Out);

    fn command(&mut self, command: Command, out: &mut Out);

    /// Whether the agent can go on as `to` in the same process, once it has read what this adds to `out`. If not, it
    /// is closed, and another one resumes the conversation.
    fn adapt(&mut self, from: &Session, to: &Session, out: &mut Out) -> bool {
        let _ = (from, to, out);
        false
    }

    /// The same in the middle of a turn, for its effort, its speed and its permissions. Gives what the rest of the turn is
    /// on: `from`, with as much of `to` as the agent takes on the way.
    fn adapt_now(&mut self, from: &Session, to: &Session, out: &mut Out) -> Session {
        let _ = (to, out);
        from.clone()
    }

    /// Whether the agent hears a [`Command::Interrupt`] now. One that does not is ended instead.
    fn hears(&self) -> bool {
        true
    }

    /// Whether the agent hears a [`Command::Steer`] before its turn ends. If not, it is kept for the next one.
    fn steers(&self) -> bool {
        true
    }

    /// How long the codec wants to wait before it is [woken](Codec::woken), for an agent that may answer otherwise later.
    fn waits(&self) -> Option<Duration> {
        None
    }

    fn woken(&mut self, out: &mut Out) {
        let _ = out;
    }

    /// What the codec wants to know of the files the agent keeps, before it does anything else.
    fn looks(&self) -> Option<Look> {
        None
    }

    /// What was found there.
    fn seen(&mut self, seen: Seen, out: &mut Out) {
        let _ = (seen, out);
    }

    /// Asks the agent to end its turn here, between two calls, for a message that waits in the composer, unless it is in the
    /// middle of something. Only for one that does not [steer](Codec::steers).
    fn yields(&mut self, out: &mut Out) {
        let _ = out;
    }

    /// Whether the process is of no use for another turn.
    fn is_worn(&self) -> bool {
        false
    }

    /// The agent is gone in the middle of a turn. Ends it when the agent had already said why.
    fn dies(&mut self, out: &mut Out) {
        let _ = out;
    }

    /// Everything it takes to go on from here in another process: [`Protocol::resume`] reads it back.
    fn save(&self) -> Value;
}

/// The protocols Boite speaks, under the names the provider files use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Protocol {
    #[serde(rename = "acp")]
    Acp,
    #[serde(rename = "claude-sdk")]
    Claude,
    #[serde(rename = "codex-appserver")]
    Codex,
    #[serde(rename = "echo")]
    Echo,
    #[serde(rename = "muse")]
    Muse,
}

impl Protocol {
    /// Whether it can go on from a [point](Session::resume_at) of a conversation. The others are told what was said.
    pub fn goes_back(self) -> bool {
        match self {
            Self::Claude | Self::Codex | Self::Echo | Self::Muse => true,
            Self::Acp => false,
        }
    }

    /// Whether it can be asked something [without its tools](Session::bare).
    pub fn answers_bare(self) -> bool {
        match self {
            Self::Claude | Self::Codex | Self::Echo => true,
            // Nothing in it takes the tools from an agent.
            Self::Acp | Self::Muse => false,
        }
    }

    /// Whether it opens a conversation before anybody asks something in it.
    pub fn starts_ahead(self) -> bool {
        match self {
            Self::Acp | Self::Claude | Self::Codex | Self::Muse => true,
            Self::Echo => false,
        }
    }

    /// Whether a session has a place for [instructions](Session::instructions). They go before a prompt otherwise.
    pub fn takes_instructions(self) -> bool {
        match self {
            Self::Claude | Self::Codex | Self::Echo => true,
            Self::Acp | Self::Muse => false,
        }
    }

    /// What reads the file it keeps of a conversation. Boite does not know those of the others.
    pub fn past(self) -> Option<Box<dyn past::Reader>> {
        match self {
            Self::Claude => Some(Box::<claude::File>::default()),
            Self::Codex => Some(Box::<codex::File>::default()),
            Self::Acp | Self::Echo | Self::Muse => None,
        }
    }

    pub fn launch(self, session: &Session) -> Launch {
        match self {
            Self::Acp => acp::launch(session),
            Self::Claude => claude::launch(session),
            Self::Codex => codex::launch(session),
            Self::Echo => echo::launch(session),
            Self::Muse => muse::launch(session),
        }
    }

    /// A conversation with a process that has just started. It may already have something to say to it.
    pub fn open(self, session: &Session, out: &mut Out) -> Box<dyn Codec> {
        match self {
            Self::Acp => Box::new(acp::Acp::open(session, out)),
            Self::Claude => Box::new(claude::Claude::open(session, out)),
            Self::Codex => Box::new(codex::Codex::open(session, out)),
            Self::Echo => Box::new(echo::Echo::open(session, out)),
            Self::Muse => Box::new(muse::Muse::open(session, out)),
        }
    }

    /// The conversation a previous core [saved](Codec::save).
    pub fn resume(self, saved: Value) -> serde_json::Result<Box<dyn Codec>> {
        Ok(match self {
            Self::Acp => Box::new(serde_json::from_value::<acp::Acp>(saved)?),
            Self::Claude => Box::new(serde_json::from_value::<claude::Claude>(saved)?),
            Self::Codex => Box::new(serde_json::from_value::<codex::Codex>(saved)?),
            Self::Echo => Box::new(serde_json::from_value::<echo::Echo>(saved)?),
            Self::Muse => Box::new(serde_json::from_value::<muse::Muse>(saved)?),
        })
    }
}

/// Never the same twice, even from another process: an agent drops an order it has seen before.
fn uuid(version: char) -> String {
    let id = api::random::<32>("").map(|letter| char::from(b"0123456789abcdef"[usize::from(letter % 16)]));
    let part = |range: std::ops::Range<usize>| id[range].iter().collect::<String>();
    format!("{}-{}-{version}{}-a{}-{}", part(0..8), part(8..12), part(13..16), part(17..20), part(20..32))
}
