//! What Boite knows of each agent's own protocol, and nothing else.
//!
//! A [`Codec`] turns the lines an agent writes into [`Event`]s, and the core's [`Command`]s into lines for the
//! agent. It starts no process and keeps no clock: the same input gives the same output, but for the time it tells an
//! agent that asks, and for the efforts that Muse only writes in a file of its own.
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
pub mod dsh;
pub mod echo;
mod event;
mod hooks;
mod look;
pub mod muse;
pub mod opencode;
pub mod past;
pub mod pi;
pub mod protected;
mod read;
pub mod rpc;
mod session;
mod writing;

use api::threads::PermissionMode;
pub use command::{Attachment, BY_SCRIPT, Command, Prompt, Reply, Stand};
pub use deeds::describe;
pub use event::{About, Ask, Background, Cached, Event, Failure, Out, Outcome, PartEvent};
pub use look::{Look, Seen, Step};
pub use protected::Machine;
pub use read::task;
use serde::{Deserialize, Serialize};
use serde_json::{
    Value,
    value::{RawValue, to_raw_value},
};
pub use session::{Bridge, Compaction, Env, Launch, Protected, Server, Session, TOKEN};
use std::time::Duration;

/// No request has as many tokens as this, whatever its model: who counts more does not count.
pub const MOST: u64 = 100_000_000;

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

    /// Moves the turn that runs to the effort and the speed of `to`, as far as the agent can. What it has from then on
    /// comes back as [`Event::Effort`] and [`Event::Speed`]. The rest is for the next turn.
    fn retune(&mut self, from: &Session, to: &Session, out: &mut Out) {
        let _ = (from, to, out);
    }

    /// Whether the turn that runs has this permission mode, once the agent has read what this adds to `out`. If not, it
    /// is stopped and goes on with the mode of a new prompt.
    fn allow(&mut self, mode: PermissionMode, out: &mut Out) -> bool {
        let _ = (mode, out);
        false
    }

    /// Whether it has yet to say if it took the mode it was last asked to [allow](Self::allow). It does with
    /// [`Event::Mode`].
    fn considers(&self) -> bool {
        false
    }

    /// Whether it is what it was asked to be, or `None` while it has not said so. Until it has, no prompt goes to it.
    /// If it is not, it is closed, and another one gets the prompt.
    fn is_fit(&self) -> Option<bool> {
        Some(true)
    }

    /// Whether it asks before each call that may change a file. Its prompt need not wait for the copy of the files then.
    fn asks_first(&self) -> bool {
        false
    }

    /// The copy is still being made: these calls wait until they are [let go](Self::frees_calls).
    fn holds_calls(&mut self) {}

    /// Whether they wait, or would.
    fn is_holding(&self) -> bool {
        false
    }

    fn frees_calls(&mut self, out: &mut Out) {
        let _ = out;
    }

    /// Whether the agent hears a [`Command::Interrupt`] now. One that does not is ended instead.
    fn hears(&self) -> bool {
        true
    }

    /// Whether the agent hears a [`Command::Steer`] before its turn ends. If not, it is kept for the next one.
    fn steers(&self) -> bool {
        true
    }

    /// Whether it says when it [took](Event::Taken) what was added to its turn, which waits until then.
    fn says_taken(&self) -> bool {
        false
    }

    /// Whether it [waits](Self::is_between) after the calls of each answer: what is added is told there, or it would lie
    /// in the agent for as long as the next calls take.
    fn lets_in(&self) -> bool {
        false
    }

    /// It waits between two requests, and takes what it is told before it [goes on](Self::goes_on).
    fn is_between(&self) -> bool {
        false
    }

    /// The longest side of a picture that it can be given, if there is one. A longer one is made smaller first.
    fn widest(&self) -> Option<u32> {
        None
    }

    /// Whether it takes pictures, as far as it said.
    fn sees(&self) -> bool {
        true
    }

    /// Where its turn stands between two requests, if the agent waits there to hear whether it [goes on](Self::goes_on).
    fn stands(&self) -> Option<Stand> {
        None
    }

    /// It does, or its turn ends here and another process has the rest of it, in a compacted copy of the conversation.
    fn goes_on(&mut self, in_copy: bool, out: &mut Out) {
        let _ = (in_copy, out);
    }

    /// How long the codec wants to wait before it is [woken](Codec::woken), for an agent that may answer otherwise later.
    fn waits(&self) -> Option<Duration> {
        None
    }

    /// Distinguishes what [waits](Codec::waits) is waiting for so a new wait gets a fresh deadline.
    fn wait_kind(&self) -> u64 {
        0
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

    /// Whether a message waits in the composer for this turn, and whether the thread waits on a person outside the codec,
    /// before the agent is [between](Self::is_between) two requests.
    fn makes_room(&mut self, waiting: bool, asked: bool, out: &mut Out) {
        let _ = (waiting, asked, out);
    }

    /// Whether the agent may have something scheduled in its process that it has not listed yet. It is kept until it has.
    fn may_wake(&self) -> bool {
        false
    }

    /// Whether the process may have delegated or background work that is not tracked in [`Self::lost`].
    fn may_have_unseen_work(&self) -> bool {
        false
    }

    /// Whether its provider gave a sign of life since this was last asked, whatever else came of it.
    fn is_heard(&mut self) -> bool {
        false
    }

    /// Whether nothing more comes of the process: another one has the next prompt.
    fn is_spent(&self) -> bool {
        false
    }

    /// What the agent has yet to answer before it can take a turn, in the words of a failure, and how long it is waited
    /// for.
    fn unanswered(&self) -> Option<(String, Duration)> {
        None
    }

    /// That time is over. Whether it can do without the answer: if not, it is ended.
    fn late(&mut self, out: &mut Out) -> bool {
        let _ = out;
        false
    }

    /// The agent is gone in the middle of a turn. Ends it when the agent had already said why, be it only in its
    /// `complaint`: what it said beside its protocol.
    fn dies(&mut self, complaint: &str, out: &mut Out) {
        let _ = (complaint, out);
    }

    /// What ends with its process, by the names a person knows it by, beside what [`Event::Background`] told of.
    fn lost(&self) -> Vec<String> {
        vec![]
    }

    /// The conversation whose file says what it had its model do after its last turn ended, once its process is over.
    fn bills(&self) -> Option<&str> {
        None
    }

    /// The last record of its costs in that file.
    fn billed(&mut self, tally: &Value, out: &mut Out) {
        let _ = (tally, out);
    }

    /// Everything it takes to go on from here in another process: [`Protocol::resume`] reads it back.
    fn save(&self) -> Box<RawValue>;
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
    #[serde(rename = "dsh")]
    Dsh,
    #[serde(rename = "echo")]
    Echo,
    #[serde(rename = "muse")]
    Muse,
    #[serde(rename = "pi")]
    Pi,
}

impl Protocol {
    /// Whether it can go on from a [point](Session::resume_at) of a conversation. The others are told what was said.
    pub fn goes_back(self) -> bool {
        match self {
            Self::Claude | Self::Codex | Self::Dsh | Self::Echo | Self::Muse | Self::Pi => true,
            Self::Acp => false,
        }
    }

    /// Whether that goes for another folder than the one the conversation was in.
    pub fn goes_anywhere(self) -> bool {
        matches!(self, Self::Codex | Self::Dsh | Self::Pi)
    }

    /// Whether it can be asked something [without its tools](Session::bare).
    pub fn answers_bare(self) -> bool {
        match self {
            Self::Claude | Self::Codex | Self::Dsh | Self::Echo | Self::Pi => true,
            // Nothing in it takes the tools from an agent.
            Self::Acp | Self::Muse => false,
        }
    }

    /// Whether an agent that ended before it said a word can be started again as it was: Codex cannot open its journal
    /// while another one brings it up to date.
    pub fn starts_again(self, code: Option<i32>, said: &str) -> bool {
        const LOCKED: &str = "failed to initialize sqlite state runtime";
        self == Self::Codex && code == Some(1) && said.to_lowercase().contains(LOCKED)
    }

    /// Whether it did not answer a [bare](Session::bare) question only because its model needs something of the person's.
    /// The one it runs by itself can then answer.
    pub fn lacks_model(self, session: &Session, why: &str) -> bool {
        self == Self::Pi && pi::lacks_model(session, why)
    }

    /// The sounds it passes on to a model that listens, by the ends of their names.
    pub fn sounds(self) -> &'static [&'static str] {
        if self == Self::Codex { &codex::SOUNDS } else { &[] }
    }

    /// Whether it opens a conversation before anybody asks something in it.
    pub fn starts_ahead(self) -> bool {
        match self {
            Self::Acp | Self::Claude | Self::Codex | Self::Dsh | Self::Muse | Self::Pi => true,
            Self::Echo => false,
        }
    }

    /// Whether a session has a place for [instructions](Session::instructions). They go before a prompt otherwise.
    pub fn takes_instructions(self) -> bool {
        match self {
            Self::Claude | Self::Codex | Self::Echo => true,
            Self::Acp | Self::Dsh | Self::Muse | Self::Pi => false,
        }
    }

    /// Whether a session keeps the instructions it began with until it is made shorter, whatever another process of it is
    /// started with.
    pub fn keeps_instructions(self) -> bool {
        self == Self::Claude
    }

    /// What reads the file it keeps of a conversation. Boite does not know those of the others.
    pub fn past(self) -> Option<Box<dyn past::Reader>> {
        match self {
            Self::Claude => Some(Box::<claude::File>::default()),
            Self::Codex => Some(Box::<codex::File>::default()),
            Self::Acp | Self::Dsh | Self::Echo | Self::Muse | Self::Pi => None,
        }
    }

    /// Whether a copy of a conversation is compacted for it while it goes on. The others do that themselves, or never.
    pub fn compacts_a_copy(self) -> bool {
        match self {
            Self::Claude | Self::Codex | Self::Echo => true,
            Self::Acp | Self::Dsh | Self::Muse | Self::Pi => false,
        }
    }

    pub fn launch(self, session: &Session) -> Launch {
        match self {
            Self::Acp => acp::launch(session),
            Self::Claude => claude::launch(session),
            Self::Codex => codex::launch(session),
            Self::Dsh => dsh::launch(session),
            Self::Echo => echo::launch(session),
            Self::Muse => muse::launch(session),
            Self::Pi => pi::launch(session),
        }
    }

    /// A conversation with a process that has just started. It may already have something to say to it.
    pub fn open(self, session: &Session, out: &mut Out) -> Box<dyn Codec> {
        match self {
            Self::Acp => Box::new(acp::Acp::open(session, out)),
            Self::Claude => Box::new(claude::Claude::open(session, out)),
            Self::Codex => Box::new(codex::Codex::open(session, out)),
            Self::Dsh => Box::new(dsh::Dsh::open(session, out)),
            Self::Echo => Box::new(echo::Echo::open(session, out)),
            Self::Muse => Box::new(muse::Muse::open(session, out)),
            Self::Pi => Box::new(pi::Pi::open(session, out)),
        }
    }

    /// The conversation a previous core [saved](Codec::save).
    pub fn resume(self, saved: &RawValue) -> serde_json::Result<Box<dyn Codec>> {
        let saved = saved.get();
        Ok(match self {
            Self::Acp => Box::new(serde_json::from_str::<acp::Acp>(saved)?),
            Self::Claude => Box::new(serde_json::from_str::<claude::Claude>(saved)?),
            Self::Codex => Box::new(serde_json::from_str::<codex::Codex>(saved)?),
            Self::Dsh => Box::new(serde_json::from_str::<dsh::Dsh>(saved)?),
            Self::Echo => Box::new(serde_json::from_str::<echo::Echo>(saved)?),
            Self::Muse => Box::new(serde_json::from_str::<muse::Muse>(saved)?),
            Self::Pi => Box::new(serde_json::from_str::<pi::Pi>(saved)?),
        })
    }
}

/// What a codec saves: its text, which goes as it is into the row of its process.
fn written(codec: &impl Serialize) -> Box<RawValue> {
    to_raw_value(codec).expect("the state serialises")
}

/// Never the same twice, even from another process: an agent drops an order it has seen before.
pub fn uuid(version: char) -> String {
    let id = api::random::<32>("").map(|letter| char::from(b"0123456789abcdef"[usize::from(letter % 16)]));
    let part = |range: std::ops::Range<usize>| id[range].iter().collect::<String>();
    format!("{}-{}-{version}{}-a{}-{}", part(0..8), part(8..12), part(13..16), part(17..20), part(20..32))
}
