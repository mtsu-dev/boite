//! What the events of an agent do to the journal and to the clients.
//!
//! A [`Run`] is an agent process at work in a conversation, and how far the journal has followed it. Its row is saved
//! in the same change as what it wrote, so the next core goes on from the very byte where this one stopped.

mod requests;
mod writing;

use super::{
    alone,
    ends::{End, end, give_back},
    last_begun,
};
use crate::{
    asks, background,
    error::Result,
    guide, hooks, limits, mochis, processes,
    providers::models,
    snooze,
    store::{Document, Row, Tx},
    tasks,
    threads::{self, Slash},
    token,
};
use agents::{Ask, Codec, Env, Event, Out, Outcome, Protocol, Session};
use api::{
    ThreadId, Time, TurnId,
    accounts::Account,
    branches::Checkpoint,
    close,
    messages::{Part, ToolStatus},
    threads::{BackgroundEnd, BackgroundRecord, CommandsChanged, Context, Phase, Progress, ProgressChanged, Thread},
    turns::{Turn, Usage},
};
use host::ChildId;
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
    /// The hash of the token it speaks to this core with.
    #[serde(default)]
    pub token: String,
    pub protocol: Protocol,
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
    pub interrupted: bool,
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
    /// The context its conversation shows.
    context_shown: u64,
    /// What it is busy with, and since when.
    phase: Option<(Phase, Option<String>, Time)>,
    resume_at: Option<String>,
    /// The last call that ended while no other ran, as the clients name it: this is when an agent takes what is added to
    /// its turn. The next call can have begun since.
    #[serde(skip)]
    pub between: Option<String>,
    /// It has started what nobody wants any more, and nothing of that is shown.
    #[serde(skip)]
    pub unwanted: bool,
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
        child: ChildId,
        token: String,
        protocol: Protocol,
        session: Session,
        env: &Env,
        codec: Value,
    ) -> Self {
        Self {
            thread: thread.id,
            child,
            generation: thread.session_generation,
            token,
            protocol,
            session: session.running(),
            env: hash(env),
            codec,
            read: 0,
            written: 0,
            unsure: String::new(),
            seen: Time::now(),
            turn: None,
            between: None,
            interrupted: false,
            background: vec![],
            jobs: vec![],
            unwanted: false,
            writing: None,
            requests: vec![],
            usage: None,
            context: None,
            context_shown: 0,
            phase: None,
            resume_at: None,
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
        let wanted = session.running();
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
            (Event::Session { id, resume_at }, _) => self.name(tx, id, resume_at),
            (Event::Commands(commands), _) => {
                let slash = Slash(commands);
                slash.put(tx, thread_id)?;
                tx.emit(&CommandsChanged { thread_id, commands: slash.0 });
                Ok(())
            }
            (Event::Background(tasks), turn) => background::follow(tx, thread_id, turn, &mut self.background, tasks),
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
            // It is no part of an answer, and starts nothing.
            (Event::Part(part), None) if matches!(part.0, Part::Notice { .. }) => alone::note(tx, thread_id, part.0),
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
            (Event::Part(part), _) => self.part(tx, &part.0),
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
            (Event::Context { tokens, window }, _) => {
                self.context = Some(Context { tokens, window, at: tx.now });
                // Every answer moves it a little. The row follows by steps that someone could see.
                let moved = tokens.abs_diff(self.context_shown) > window.unwrap_or(200_000) / 100;
                if moved { self.show_context(tx) } else { Ok(()) }
            }
            (Event::Model(model), Some(turn)) => {
                tx.edit(turn, |turn: &mut Turn| turn.execution.effective_model = Some(model)).map(drop)
            }
            (Event::Models(offered), Some(turn)) => {
                let execution = tx.get::<Turn>(turn)?.execution;
                let account = tx.get::<Account>(execution.account_id)?;
                models::heard(tx, &account, offered, execution.model.as_deref())
            }
            (Event::Limits(used), Some(turn)) => {
                let account = tx.get::<Turn>(turn)?.execution.account_id;
                limits::heard(tx, account, used)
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

    /// The agent says which conversation of its own this is.
    fn name(&mut self, tx: &mut Tx, id: String, resume_at: Option<String>) -> Result<()> {
        let thread = tx.get::<Thread>(self.thread)?;
        if thread.session_generation != self.generation {
            return Ok(());
        }
        self.resume_at = resume_at;
        if thread.session_id.as_ref() != Some(&id) || thread.session_resume_at.is_some() {
            tx.edit(self.thread, |thread: &mut Thread| {
                (thread.session_id, thread.session_resume_at) = (Some(id), None);
            })?;
        }
        Ok(())
    }

    fn part(&mut self, tx: &mut Tx, part: &Part) -> Result<()> {
        let place = self.next(tx)?;
        self.put(tx, place, part)?;
        if let Part::Compaction { .. } = part {
            mochis::compacted(tx, self.thread)?;
            guide::compacted(tx, self.thread)?;
        }
        Ok(())
    }

    fn ask(&mut self, tx: &mut Tx, turn: TurnId, ask: Ask) -> Result<()> {
        let place = self.next(tx)?;
        let part = asks::open(tx, self.thread, turn, place, ask)?;
        self.put(tx, place, &part)?;
        threads::count_asks(tx, self.thread)?;
        snooze::end(tx, self.thread)
    }

    /// It sums up its conversation.
    pub fn is_compacting(&self) -> bool {
        matches!(self.phase, Some((Phase::Compacting, ..)))
    }

    /// What its words and its tools say it is at, for few agents tell it themselves.
    fn shows(&mut self, tx: &mut Tx, phase: Phase, detail: Option<String>) {
        if self.phase.as_ref().is_none_or(|(before, known, _)| (before, known) != (&phase, &detail)) {
            self.is_at(tx, phase, detail);
        }
    }

    fn is_at(&mut self, tx: &mut Tx, phase: Phase, detail: Option<String>) {
        let since = self.phase.as_ref().filter(|(before, ..)| *before == phase).map_or(tx.now, |(.., since)| *since);
        self.phase = Some((phase, detail.clone(), since));
        if let Some(turn) = self.turn {
            progress(tx, self.thread, turn, phase, detail, since);
        }
    }

    fn show_context(&mut self, tx: &mut Tx) -> Result<()> {
        if let Some(context) = self.context.clone().filter(|context| context.tokens != self.context_shown) {
            self.context_shown = context.tokens;
            tx.edit(self.thread, |thread: &mut Thread| thread.context = Some(context))?;
        }
        Ok(())
    }

    /// The process has nothing more to say in this turn, whether it said so or not.
    pub fn end(&mut self, tx: &mut Tx, turn: TurnId, how: End) -> Result<()> {
        self.leave_calls(tx)?;
        self.writing = None;
        self.requests.clear();
        self.show_context(tx)?;
        if let Some((entry, session_id)) = self.resume_at.take().zip(tx.get::<Thread>(self.thread)?.session_id) {
            tx.edit(turn, |turn: &mut Turn| turn.checkpoint = Some(Checkpoint { session_id, entry }))?;
        }
        // Whoever hears of this end asks what is left running.
        tx.put(&*self)?;
        if tx.get::<Thread>(self.thread)?.archived {
            background::cancel(tx, self.thread, &mut self.background)?;
        }
        // However an agent takes it, one that was told to stop has stopped. It may not have heard of it yet.
        let untold = "SELECT 1 FROM commands WHERE thread = ?1 AND data = '\"Interrupt\"'";
        let stops = self.interrupted || tx.one::<i64>(untold, [self.thread])?.is_some();
        let how = match how {
            End::Said(Outcome::Failed { .. }) | End::Cut { .. } if stops => End::Said(Outcome::Stopped),
            how => how,
        };
        (self.turn, self.phase, self.interrupted) = (None, None, false);
        end(tx, turn, how, self.usage.take())
    }

    /// The process is over, and with it what it left running and what it would have started.
    pub fn lose_work(&mut self, tx: &mut Tx, why: BackgroundEnd) -> Result<()> {
        background::lose(tx, self.thread, &mut self.background, &take(&mut self.jobs), why)
    }

    /// The process is over: nobody speaks with its token any more.
    pub fn forget(tx: &mut Tx, thread: ThreadId) -> Result<()> {
        if let Some(key) = tx.one::<String>("SELECT coalesce(token, '') FROM runs WHERE id = ?1", [thread])? {
            tx.remove::<Self>(thread)?;
            processes::note(tx, thread, &[])?;
            tx.then(move |app| {
                app.hub.lock().dismiss(&key, close::UNAUTHORIZED, "The agent that had this token is gone.");
                app.providers.ended.notify_waiters();
            });
        }
        Ok(())
    }
}

/// Says what the agent of a turn is busy with.
pub fn progress(tx: &mut Tx, thread_id: ThreadId, turn_id: TurnId, phase: Phase, detail: Option<String>, since: Time) {
    let progress = Progress { turn_id, phase, detail, at: tx.now, since };
    tx.emit(&ProgressChanged { thread_id, progress: progress.clone() });
    tx.live(move |live| live.edit(thread_id).progress = Some(progress));
}
