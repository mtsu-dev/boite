//! What the events of an agent do to the journal and to the clients.
//!
//! A [`Run`] is an agent process at work in a conversation, and how far the journal has followed it. Its row is saved
//! in the same change as what it wrote, so the next core goes on from the very byte where this one stopped.

mod writing;

use super::{
    alone,
    ends::{End, end, give_back},
    last_begun,
};
use crate::{
    asks, background,
    error::Result,
    hooks, limits, processes,
    providers::models,
    store::{Document, Row, Tx},
    tasks,
    threads::{self, Slash},
    token,
};
use agents::{Cached, Codec, Env, Event, Out, Outcome, Protocol, Session};
use api::{
    AccountId, ThreadId, Time, TurnId,
    accounts::Account,
    branches::Checkpoint,
    close,
    messages::ToolStatus,
    threads::{
        BackgroundRecord, CacheSource, CommandsChanged, Context, Phase, Progress, ProgressChanged, PromptCache, Thread,
    },
    turns::{Turn, Usage},
};
use host::ChildId;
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
    /// The one it speaks for: that of its turn, or before any the one its conversation is on.
    #[serde(default)]
    account: Option<AccountId>,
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
    /// What it left running, which keeps it open.
    #[serde(default)]
    pub background: Vec<BackgroundRecord>,
    writing: Option<Writing>,
    usage: Option<Usage>,
    context: Option<Context>,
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
    /// The last call that ended while no other ran, as the clients name it: this is when an agent takes what is added to
    /// its turn. The next call can have begun since.
    #[serde(skip)]
    pub between: Option<String>,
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
            account: Some(thread.account_id),
            session: Session { resume: None, resume_at: None, ..session },
            env: hash(env),
            codec,
            read: 0,
            written: 0,
            unsure: String::new(),
            seen: Time::now(),
            turn: None,
            chosen: 0,
            between: None,
            interrupted: false,
            background: vec![],
            writing: None,
            usage: None,
            context: None,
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
        let wanted = Session { resume: None, resume_at: None, ..session };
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
            (Event::Over { id, how }, _) => background::over(tx, thread_id, &mut self.background, &id, how),
            (Event::Begin { text, label }, None) => {
                self.turn = Some(alone::begun(tx, thread_id, text, label)?);
                Ok(())
            }
            (Event::Begin { .. }, Some(_)) => Ok(()),
            (Event::Tasks(tasks), _) => tasks::set(tx, thread_id, tasks).map(drop),
            (Event::Untold(message), _) => {
                let thread = tx.get::<Thread>(thread_id)?;
                // Nobody is left to say it to, or another agent was told already.
                let is_over = thread.archived || thread.session_generation != self.generation;
                if is_over { Ok(()) } else { give_back(tx, thread_id, message) }
            }
            (Event::Suggestion(text), _) => {
                let last = last_begun(tx, thread_id)?;
                last.map_or(Ok(()), |turn| tasks::suggest(tx, thread_id, Some((turn.id, text))))
            }
            (Event::Hook(ran), _) => hooks::ran(tx, thread_id, ran),
            (Event::Models(offered), _) => {
                let account = self.account.map_or(Ok(None), |account| tx.find::<Account>(account))?;
                account.map_or(Ok(()), |account| models::heard(tx, &account, offered, self.session.model.as_deref()))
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

    /// It has a prompt to work on.
    pub fn takes_up(&mut self, tx: &mut Tx, turn: Option<&Turn>) -> Result<()> {
        self.turn = turn.map(|turn| turn.id);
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

    /// How long the provider keeps the conversation from here, for whoever wonders whether to go on now or later.
    fn keep_cache(&mut self, tx: &mut Tx) -> Result<()> {
        let Some((at, life)) = self.cached.take() else { return Ok(()) };
        let thread = tx.get::<Thread>(self.thread)?;
        if thread.session_generation != self.generation {
            return Ok(());
        }
        let read_tokens = self.usage.as_ref().map_or(0, |usage| usage.cache_read_tokens);
        let known = thread.prompt_cache.filter(|it| it.model == thread.model && it.account_id == thread.account_id);
        let cache = match (life, known) {
            (Some(life), _) => PromptCache {
                at,
                ttl_seconds: life.seconds,
                max_seconds: life.most,
                source: if life.reported { CacheSource::Reported } else { CacheSource::Documented },
                read_tokens,
                model: thread.model,
                account_id: thread.account_id,
            },
            // What was only read is kept for as long again as when it was written.
            (None, Some(known)) => PromptCache { at, read_tokens, ..known },
            (None, None) => return Ok(()),
        };
        tx.edit(self.thread, |thread: &mut Thread| thread.prompt_cache = Some(cache)).map(drop)
    }

    /// The process has nothing more to say in this turn, whether it said so or not.
    pub fn end(&mut self, tx: &mut Tx, turn: TurnId, how: End) -> Result<()> {
        self.leave_calls(tx)?;
        self.writing = None;
        self.show_context(tx)?;
        self.keep_cache(tx)?;
        if let Some((entry, session_id)) = self.resume_at.take().zip(tx.get::<Thread>(self.thread)?.session_id) {
            tx.edit(turn, |turn: &mut Turn| turn.checkpoint = Some(Checkpoint { session_id, entry }))?;
        }
        self.background.iter_mut().for_each(|left| left.checkpoint_turn_id = Some(turn));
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
