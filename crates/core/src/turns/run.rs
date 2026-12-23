//! What the events of an agent do to the journal and to the clients.
//!
//! A [`Run`] is an agent process at work in a conversation, and how far the journal has followed it. Its row is saved
//! in the same change as what it wrote, so the next core goes on from the very byte where this one stopped.

mod memory;
mod meter;
mod over;
mod parts;
mod phase;
mod requests;
mod writing;

use super::{
    alone,
    ends::{End, give_back},
    last_begun, left, session,
};
use crate::{
    accounts, asks, background,
    error::Result,
    hooks, limits,
    logs::story,
    providers::models,
    store::{Document, Row, Tx},
    tasks,
    threads::{self, Slash},
    token,
};
use agents::{Cached, Codec, Env, Event, Out, Protocol, Session};
use api::{
    AccountId, ThreadId, Time, TurnId,
    accounts::Account,
    messages::{Part, ToolStatus},
    threads::{BackgroundRecord, CommandsChanged, Context, Phase, Thread},
    turns::{Turn, Usage},
};
use host::ChildId;
pub use phase::progress;
use requests::Request;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::mem::take;
use writing::Writing;

#[derive(Serialize, Deserialize)]
pub struct Run {
    pub thread: ThreadId,
    pub child: ChildId,
    /// Of its conversation as it started. One that went back since has nothing more to hear from it.
    pub generation: u64,
    pub protocol: Protocol,
    /// The one it speaks for: that of its turn, or before any the one its conversation is on.
    #[serde(default)]
    pub account: Option<AccountId>,
    /// What it was started with, except for the conversation it resumed. A prompt that wants the same can use it.
    pub session: Session,
    /// The hash of the variables it was started with, which can hold a key.
    #[serde(default)]
    env: String,
    /// The codec, as it [saved](agents::Codec::save) itself.
    pub codec: Value,
    /// How much of its output the journal has.
    pub read: u64,
    /// How much was ever written to it, and the end of that, which the host may not have.
    pub written: u64,
    pub unsure: String,
    /// When it last did something.
    pub seen: Time,
    /// The turn it works on.
    pub turn: Option<TurnId>,
    /// The number of what its person had chosen when that turn began. What is chosen after it can reach the turn.
    #[serde(default)]
    pub chosen: u64,
    pub interrupted: bool,
    /// It was, so that it goes on with the same turn under other permissions.
    #[serde(default)]
    pub starts_over: bool,
    /// It was asked to stop where it is, for a message that waits.
    #[serde(default)]
    pub yields: bool,
    /// It did, or said that it could not, and that message is about to come.
    #[serde(default)]
    pub is_kept: bool,
    /// The last turn it stopped for one, all of which it was told.
    #[serde(default)]
    pub received: Option<TurnId>,
    /// What it left running, which keeps it open.
    #[serde(default)]
    pub background: Vec<BackgroundRecord>,
    /// What it will start by itself, which keeps it open too.
    #[serde(default)]
    pub jobs: Vec<String>,
    writing: Option<Writing>,
    /// What it asked its model last, the oldest first.
    #[serde(default)]
    requests: Vec<Request>,
    usage: Option<Usage>,
    context: Option<Context>,
    /// The model that context is of.
    #[serde(default)]
    measured_on: Option<String>,
    /// The context its conversation shows.
    context_shown: u64,
    /// When its provider last read or wrote its prompt cache in this turn, and for how long that keeps it, if it said so.
    #[serde(default)]
    cached: Option<(Time, Option<Cached>)>,
    /// What it is busy with, and since when.
    phase: Option<(Phase, Option<String>, Time)>,
    resume_at: Option<String>,
    /// What it said of itself before anybody asked it something.
    #[serde(default)]
    early: Early,
    /// The calls that just ended, as the clients name them.
    #[serde(skip)]
    pub ended: Vec<String>,
    /// One of them ended while no other ran: this is when an agent takes what is added to its turn. The next call can
    /// have begun since.
    #[serde(skip)]
    pub between: bool,
    /// It has started what nobody wants any more, and nothing of that is shown.
    #[serde(skip)]
    pub unwanted: bool,
}

/// The conversation an agent opened [ahead](super::ahead) of its first prompt, and what it runs on. Neither is worth
/// keeping if no prompt comes.
#[derive(Default, Serialize, Deserialize)]
struct Early {
    session: Option<String>,
    model: Option<String>,
}

fn hash(env: &Env) -> String {
    token::hash(json!(env).to_string())
}

impl Row for Run {
    const TABLE: &'static str = "runs";
    const NAME: &'static str = "agent at work";
    type Id = ThreadId;

    fn id(&self) -> ThreadId {
        self.thread
    }
}

impl Run {
    pub fn new(
        thread: &Thread,
        generation: u64,
        child: ChildId,
        (protocol, session, env): (Protocol, Session, &Env),
        codec: Value,
    ) -> Self {
        Self {
            thread: thread.id,
            child,
            generation,
            protocol,
            account: Some(thread.account_id),
            session: session.running(),
            env: hash(env),
            codec,
            read: 0,
            written: 0,
            unsure: String::new(),
            seen: Time::now(),
            turn: None,
            chosen: 0,
            ended: vec![],
            between: false,
            yields: false,
            is_kept: false,
            received: None,
            interrupted: false,
            starts_over: false,
            background: vec![],
            jobs: vec![],
            unwanted: false,
            writing: None,
            requests: vec![],
            usage: None,
            context: None,
            measured_on: None,
            context_shown: 0,
            cached: None,
            phase: None,
            resume_at: None,
            early: Early::default(),
        }
    }

    /// Whether this process can take a prompt that wants such a session: the one it has, or one it can be told to
    /// move to.
    pub fn takes(
        &mut self,
        codec: &mut dyn Codec,
        (protocol, session, env): (Protocol, Session, Env),
        out: &mut Out,
    ) -> bool {
        let mut wanted = session.running();
        if !self.background.is_empty() {
            // What it left running would go with it.
            wanted.stamp.clone_from(&self.session.stamp);
        }
        let is_near = protocol == self.protocol && hash(&env) == self.env;
        let takes = is_near && (wanted == self.session || codec.adapt(&self.session, &wanted, out));
        if takes {
            self.session = wanted;
        }
        takes
    }

    pub fn apply(&mut self, tx: &mut Tx, event: Event) -> Result<()> {
        let thread_id = self.thread;
        match (event, self.turn) {
            (Event::Session { id, .. }, None) if tx.get::<Thread>(thread_id)?.session_id.is_none() => {
                self.early.session = Some(id);
                Ok(())
            }
            (Event::Session { id, resume_at }, _) => self.name(tx, id, resume_at),
            (Event::Model(model), None) => {
                self.early.model = Some(model);
                Ok(())
            }
            (Event::Commands(commands), _) => {
                let slash = Slash(commands);
                slash.put(tx, thread_id)?;
                tx.emit(&CommandsChanged { thread_id, commands: slash.0 });
                Ok(())
            }
            (Event::Background(tasks), turn) => background::follow(tx, thread_id, turn, &mut self.background, tasks),
            (Event::Over { id, state }, _) => background::over(tx, thread_id, &mut self.background, &id, state),
            (Event::Jobs(jobs), _) => {
                self.jobs = jobs;
                Ok(())
            }
            (Event::Begin { is_wake: true, .. }, None) if tx.get::<Thread>(thread_id)?.wake.is_none() => {
                self.unwanted = true;
                Ok(())
            }
            (Event::Begin { text, label, .. }, None) => {
                self.turn = Some(alone::begun(tx, thread_id, text, label)?);
                Ok(())
            }
            (Event::Begin { .. }, Some(_)) => Ok(()),
            (Event::Tasks(tasks), _) => tasks::set(tx, thread_id, tasks).map(drop),
            (Event::Untold(message), _) => self.untold(tx, message),
            (Event::Suggestion(text), _) => {
                let last = last_begun(tx, thread_id)?;
                last.map_or(Ok(()), |turn| tasks::suggest(tx, thread_id, Some((turn.id, text))))
            }
            (Event::Hook(ran), _) => hooks::ran(tx, thread_id, ran),
            (Event::Context { tokens, window }, _) => self.measured(tx, tokens, window),
            (Event::Emptied, _) => self.emptied(tx),
            (Event::Summed(summary), Some(turn)) => self.summed(tx, turn, summary),
            (Event::CountsAnew, _) => accounts::counts_anew(tx, thread_id),
            // It is no part of an answer, and starts nothing.
            (Event::Part(part), None) if matches!(part.0, Part::Notice { .. }) => alone::note(tx, thread_id, part.0),
            (Event::Models(offered), _) => {
                let account = self.account.map_or(Ok(None), |account| tx.find::<Account>(account))?;
                account.map_or(Ok(()), |account| models::heard(tx, &account, offered, self.session.model.as_deref()))
            }
            (Event::Offers(known), _) => self.account.map_or(Ok(()), |account| models::learned(tx, account, known)),
            // It answers for the turn once it is asked again.
            (Event::Adapted, _) => {
                session::review(tx, thread_id);
                Ok(())
            }
            (Event::Log(level, text), _) => {
                story::about(thread_id, level, ("agents", "agent"), text, Value::Null);
                Ok(())
            }
            (Event::Limits(used), _) => {
                let account = self.account.map_or(Ok(None), |account| tx.find::<Account>(account))?;
                account.map_or(Ok(()), |account| limits::heard(tx, account.id, used))
            }
            // Between two turns there is no message to say the rest in.
            (_, None) => Ok(()),
            (Event::Text(text), _) => {
                self.shows(tx, Phase::Working, None);
                self.write(tx, false, text)
            }
            (Event::Thinking(text), _) => {
                self.shows(tx, Phase::Thinking, None);
                self.write(tx, true, text)
            }
            (Event::Tool(tool), _) => {
                let runs = tool.status == ToolStatus::Running;
                let phase = if runs { Phase::Tool } else { Phase::Working };
                self.shows(tx, phase, runs.then(|| tool.name.clone()));
                self.call(tx, *tool)
            }
            (Event::Input { tool_id, text }, _) => self.input(tx, &tool_id, text),
            (Event::Output { tool_id, text }, _) => {
                self.output(&tx.app.secrets.known, tool_id, text);
                Ok(())
            }
            (Event::Part(part), _) => self.part(tx, part.0),
            (Event::Request(id), _) => self.asks_again(tx, id),
            (Event::TakeBack(id), _) => self.take_back(tx, &id),
            (Event::Apart, _) => self.settle(tx, false),
            (Event::Aloud, _) => self.aloud(tx),
            (Event::Label { tool_ids, text }, _) => self.label(tx, &tool_ids, &text),
            (Event::Ask(ask), Some(turn)) => self.ask(tx, turn, *ask),
            (Event::Withdraw(ask), _) => {
                asks::withdraw(tx, thread_id, Some(&ask))?;
                threads::count_asks(tx, thread_id)
            }
            (Event::Progress { phase, detail }, _) => {
                if phase == Phase::Thinking && self.is_answering() {
                    self.settle(tx, true)?;
                }
                self.is_at(tx, phase, detail);
                Ok(())
            }
            (Event::Usage(usage), _) => {
                self.usage = Some(usage);
                Ok(())
            }
            (Event::Cached(life), _) => {
                let known = self.cached.take().and_then(|(_, known)| known);
                self.cached = Some((tx.now, life.or(known)));
                Ok(())
            }
            (Event::Model(model), Some(turn)) => {
                tx.edit(turn, |turn: &mut Turn| turn.execution.effective_model = Some(model)).map(drop)
            }
            (Event::Done(outcome), Some(turn)) => self.end(tx, turn, End::Said(outcome)),
        }
    }

    fn untold(&self, tx: &mut Tx, message: i64) -> Result<()> {
        let thread = tx.get::<Thread>(self.thread)?;
        // Nobody is left to say it to, or another agent was told already.
        let is_over = thread.archived || thread.session_generation != self.generation;
        if is_over { Ok(()) } else { give_back(tx, self.thread, message) }
    }

    /// It has a prompt to work on.
    pub fn takes_up(&mut self, tx: &mut Tx, turn: Option<&Turn>) -> Result<()> {
        self.turn = turn.map(|turn| turn.id);
        (self.yields, self.is_kept) = (false, false);
        self.chosen = tx.get::<Thread>(self.thread)?.selection_version;
        self.account = turn.map(|turn| turn.execution.account_id).or(self.account);
        let Early { session, model } = take(&mut self.early);
        let session = session.map(|id| Event::Session { id, resume_at: None });
        session.into_iter().chain(model.map(Event::Model)).try_for_each(|event| self.apply(tx, event))
    }

    /// The agent says which conversation of its own this is.
    fn name(&mut self, tx: &mut Tx, id: String, resume_at: Option<String>) -> Result<()> {
        let thread = tx.get::<Thread>(self.thread)?;
        if thread.session_generation != self.generation {
            return left::named(tx, self.thread, self.generation, id);
        }
        self.resume_at = resume_at;
        if thread.session_id.as_ref() != Some(&id) || thread.session_resume_at.is_some() {
            tx.edit(self.thread, |thread: &mut Thread| {
                (thread.session_id, thread.session_resume_at) = (Some(id), None);
            })?;
        }
        Ok(())
    }
}
