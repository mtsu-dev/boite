//! What the events of an agent do to the journal and to the clients.
//!
//! A [`Run`] is an agent process at work in a conversation, and how far the journal has followed it. Its row is saved
//! in the same change as what it wrote, so the next core goes on from the very byte where this one stopped.

mod writing;

use super::{
    alone,
    ends::{End, count, end, give_back},
    last_begun, live, tell,
};
use crate::{
    asks, background,
    error::Result,
    files::place,
    hooks, limits, processes,
    providers::{models, pi},
    store::{Document, Row, Tx},
    tasks,
    threads::{self, Slash},
    token,
};
use agents::{Codec, Command, Env, Event, Out, Outcome, Protocol, Reply, Session};
use api::{
    ThreadId, Time, TurnId,
    accounts::Account,
    branches::Checkpoint,
    close,
    messages::ToolStatus,
    threads::{BackgroundRecord, Breakdown, CommandsChanged, Context, Phase, Progress, ProgressChanged, Thread},
    turns::{Turn, Usage},
};
use host::ChildId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{mem::take, path::Path};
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
    /// It was, so that it goes on with the same turn under another permission mode.
    #[serde(default)]
    pub starts_over: bool,
    /// The effort and the speed of the conversation when it last looked, in this turn.
    #[serde(default)]
    pub tuned: Option<(Option<String>, Option<String>)>,
    /// What it left running, which keeps it open.
    #[serde(default)]
    pub background: Vec<BackgroundRecord>,
    writing: Option<Writing>,
    usage: Option<Usage>,
    /// The turn that ended last, which may still be counted.
    last: Option<TurnId>,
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
}

/// What of a session makes another process of it when it changes.
fn lasting(session: Session) -> Session {
    Session { name: None, resume: None, resume_at: None, measured: None, ..session }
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
            session: lasting(session),
            env: hash(env),
            codec,
            read: 0,
            written: 0,
            unsure: String::new(),
            seen: Time::now(),
            turn: None,
            between: None,
            interrupted: false,
            starts_over: false,
            tuned: None,
            background: vec![],
            writing: None,
            usage: None,
            last: None,
            context: thread.context.clone(),
            context_shown: thread.context.as_ref().map_or(0, |context| context.tokens),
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
        let wanted = lasting(session);
        let is_near = protocol == self.protocol && hash(&env) == self.env;
        let takes =
            is_near && !codec.is_spent() && (wanted == self.session || codec.adapt(&self.session, &wanted, out));
        if takes {
            let is_same = wanted.model == self.session.model;
            self.context.iter_mut().filter(|_| !is_same).for_each(|context| context.window = None);
            self.session = wanted;
        }
        takes
    }

    pub fn apply(&mut self, tx: &mut Tx, event: Event) -> Result<()> {
        let thread_id = self.thread;
        match (event, self.turn) {
            (Event::Session { id, resume_at }, _) => self.name(tx, id, resume_at),
            (Event::Wrote(file), _) => {
                let id = tx.get::<Thread>(thread_id)?.session_id;
                self.resume_at = pi::last_entry(&self.session, id.as_deref(), &file);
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
            (Event::Late(usage), _) => self.last.map_or(Ok(()), |turn| count(tx, turn, Some(usage)).map(drop)),
            (Event::Context { tokens, window, breakdown }, _) => self.measured(tx, tokens, window, breakdown),
            (Event::Billed(sum), _) => {
                let Some(context) = self.context.as_mut().filter(|context| context.pending.is_some()) else {
                    return Ok(());
                };
                context.billed = Some(sum);
                tx.edit(thread_id, |thread: &mut Thread| thread.context = self.context.clone()).map(drop)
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
            (Event::Edit { ask, path }, Some(turn)) => {
                if !place::takes(Path::new(&tx.get::<Thread>(thread_id)?.cwd), &path) {
                    return self.ask(tx, turn, *ask);
                }
                tell(tx, thread_id, &Command::Answer { ask: ask.id, reply: Reply::Allow { always: false } })
            }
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
            (Event::Effort(effort), Some(turn)) => live::took(self, tx, turn, |session| session.effort = effort),
            (Event::Speed(speed), Some(turn)) => live::took(self, tx, turn, |session| session.speed = speed),
            (Event::Question { text, options }, _) => asks::mention(tx, thread_id, text, options),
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

    /// How full the window is, as the agent says. One that says no window means the one it had.
    fn measured(&mut self, tx: &mut Tx, tokens: u64, window: Option<u64>, breakdown: Option<Breakdown>) -> Result<()> {
        let known = self.context.take().unwrap_or_default();
        let window = window.or(known.window);
        // An agent may say the same size again without it. One that does not add up is of another count.
        let breakdown = breakdown
            .filter(|of| (of.input + of.cache + of.output).abs_diff(tokens) <= 1)
            .or(known.breakdown.filter(|_| known.tokens == tokens));
        self.context = Some(Context { tokens, window, at: tx.now, breakdown, ..Context::default() });
        // Every answer moves it a little. The row follows by steps that someone could see.
        let moved = tokens.abs_diff(self.context_shown) > window.unwrap_or(200_000) / 100;
        if moved { self.show_context(tx) } else { Ok(()) }
    }

    /// The conversation is shorter from here on. What is left of it is not known until the agent measures it.
    fn shortened(&mut self, tx: &mut Tx, before: Option<u64>, after: Option<u64>) -> Result<()> {
        let known = self.context.take().unwrap_or_default();
        let (tokens, before) = (after.unwrap_or_default(), before.or(known.before).filter(|_| after.is_none()));
        let pending = after.is_none().then_some(true);
        self.context_shown = tokens;
        self.context =
            Some(Context { tokens, window: known.window, at: tx.now, pending, before, ..Context::default() });
        tx.edit(self.thread, |thread: &mut Thread| thread.context = self.context.clone()).map(drop)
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
        let is_asked = tx.one::<i64>(untold, [self.thread])?.is_some();
        let starts_over = take(&mut self.starts_over) && !is_asked;
        let how = match how {
            End::Said(Outcome::Done) => how,
            _ if starts_over => End::StartsOver,
            End::Said(Outcome::Failed { .. }) | End::Cut { .. } if self.interrupted || is_asked => {
                End::Said(Outcome::Stopped)
            }
            how => how,
        };
        (self.turn, self.phase, self.interrupted, self.tuned) = (None, None, false, None);
        self.last = Some(turn);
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
