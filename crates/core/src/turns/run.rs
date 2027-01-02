//! What the events of an agent do to the journal and to the clients.
//!
//! A [`Run`] is an agent process at work in a conversation, and how far the journal has followed it. Its row is saved
//! in the same change as what it wrote, so the next core goes on from the very byte where this one stopped.

mod leaving;
mod measured;
mod memory;
mod named;
mod over;
mod parts;
mod phase;
mod requests;
mod writing;

use super::{
    alone, copies,
    ends::{End, count, give_back},
    last_begun, live, tell,
};
use crate::{
    App, accounts, asks, drafts,
    error::{Error, Result, log},
    files::place,
    gateway, hooks, limits,
    logs::story,
    providers::models,
    store::{Db, Row, Tx},
    tasks, threads, token,
};
use agents::{Ask, Cached, Codec, Command, Env, Event, Out, Protocol, Reply, Session};
use api::{
    AccountId, ThreadId, Time, TurnId,
    accounts::Account,
    messages::{Artifact, Part, ToolStatus},
    threads::{BackgroundRecord, Context, Phase, Progress, Thread},
    turns::{Turn, Usage},
};
use host::{ChildId, Outbound};
pub use leaving::Leaves;
use leaving::Unread;
use named::Early;
pub use phase::progress;
use requests::Request;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json, value::RawValue};
use std::{mem::replace, path::Path};
use writing::{Ahead, Writing};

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
    /// The hash of the variables it was started with, and that of the key among them. It has no key any more once the
    /// gateway refused that one for another.
    #[serde(default)]
    env: String,
    #[serde(default)]
    key: Option<String>,
    /// The outbound source addresses of this machine when the process opened. `None` for runs saved by an older core.
    #[serde(default)]
    pub outbound: Option<Outbound>,
    /// The machine's outbound source address changed since this process opened, even if it later moved back.
    #[serde(default)]
    pub outbound_moved: bool,
    /// The codec, as it [saved](agents::Codec::save) itself.
    pub codec: Box<RawValue>,
    /// How much of its output the journal has.
    pub read: u64,
    /// That is inside a line too long to be one, which goes as it comes.
    #[serde(default)]
    pub skips: bool,
    /// How much was ever written to it, and the end of that, which the host may not have.
    pub written: u64,
    pub unsure: String,
    /// When it first said something.
    #[serde(default)]
    pub spoke: Option<Time>,
    /// When it last did something.
    pub seen: Time,
    /// The turn it works on.
    pub turn: Option<TurnId>,
    pub interrupted: bool,
    /// It was, so that it goes on with the same turn under another permission mode.
    #[serde(default)]
    pub starts_over: bool,
    /// It ends where it is, so that the same turn goes on in a compacted copy of its conversation.
    #[serde(default)]
    pub swaps: bool,
    /// It was asked to stop where it is, for a message that waits.
    #[serde(default)]
    pub yields: bool,
    /// It did, or said that it could not, and that message is about to come.
    #[serde(default)]
    pub is_kept: bool,
    /// The last turn it stopped for one, all of which it was told.
    #[serde(default)]
    pub received: Option<TurnId>,
    /// The effort and the speed of the conversation when it last looked, in this turn.
    #[serde(default)]
    pub tuned: Option<(Option<String>, Option<String>)>,
    /// It gave back something that was added to this turn, which waits for the next one with all that comes after it.
    #[serde(default)]
    pub is_deaf: bool,
    /// What it left running, which keeps it open.
    #[serde(default)]
    pub background: Vec<BackgroundRecord>,
    /// What it will start by itself, which keeps it open too.
    #[serde(default)]
    pub jobs: Vec<String>,
    /// Whether it is about to end, for another one to come after it.
    #[serde(default)]
    pub leaves: Leaves,
    #[serde(default)]
    unread: Unread,
    /// It began a turn although it leaves, and is ended at once.
    #[serde(skip)]
    pub is_late: bool,
    writing: Option<Writing>,
    /// What the clients had seen of that and the journal did not have, as the last core [left](Self::leave).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ahead: Vec<Ahead>,
    /// What it asked its model last, the oldest first.
    #[serde(default)]
    requests: Vec<Request>,
    usage: Option<Usage>,
    /// The turn that ended last, which may still be counted.
    last: Option<TurnId>,
    context: Option<Context>,
    /// The context its conversation shows.
    context_shown: u64,
    /// When its provider last read or wrote its prompt cache in this turn, and for how long that keeps it, if it said so.
    #[serde(default)]
    cached: Option<(Time, Option<Cached>)>,
    /// What it is busy with.
    #[serde(default)]
    progress: Option<Progress>,
    /// When the clients heard of that last.
    #[serde(skip)]
    told_at: Time,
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
    /// It has started what nobody wants any more, or goes on as nobody wants it to: it is told to stop.
    #[serde(skip)]
    pub unwanted: bool,
    /// The end of what it said on its error stream since its last turn.
    #[serde(skip)]
    pub complaint: String,
    /// The last call that ended between two steps of its turn, for what was written before that and comes after.
    #[serde(default)]
    pub last_call: Option<(TurnId, String)>,
    /// What its answer shows and is not shown yet, once it is about to end.
    #[serde(skip)]
    pub pictures: Vec<Artifact>,
    /// The addresses of this machine as a turn is about to end. The system is asked for them, which the journal does not
    /// wait for.
    #[serde(skip)]
    pub leaves_by: Option<Outbound>,
}

/// What tells two sets of variables apart: all but the key of the gateway, then that one.
fn marks(env: &Env) -> (String, String) {
    let (key, env): (Vec<_>, Vec<_>) = env.iter().partition(|(name, _)| gateway::KEYS.contains(&name.as_str()));
    let mark = |env: &[_]| token::hash(json!(env).to_string());
    (mark(&env), mark(&key))
}

impl Row for Run {
    const TABLE: &'static str = "runs";
    const NAME: &'static str = "agent at work";
    type Id = ThreadId;
    // Some 16 KB, written with every step of its agent, and most of it is how the agent was started.
    const ROOM: usize = 1024;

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
        codec: Box<RawValue>,
    ) -> Self {
        let context = thread.context.clone().filter(|_| generation == thread.session_generation);
        let (env, key) = marks(env);
        Self {
            thread: thread.id,
            child,
            generation,
            protocol,
            account: Some(thread.account_id),
            session: session.running(),
            env,
            key: Some(key),
            outbound: None,
            outbound_moved: false,
            codec,
            read: 0,
            skips: false,
            written: 0,
            unsure: String::new(),
            spoke: None,
            seen: Time::now(),
            turn: None,
            ended: vec![],
            between: false,
            yields: false,
            is_kept: false,
            received: None,
            last_call: None,
            pictures: vec![],
            leaves_by: None,
            interrupted: false,
            starts_over: false,
            swaps: false,
            tuned: None,
            is_deaf: false,
            background: vec![],
            jobs: vec![],
            leaves: Leaves::No,
            unread: Unread::default(),
            is_late: false,
            unwanted: false,
            complaint: String::new(),
            writing: None,
            ahead: vec![],
            requests: vec![],
            usage: None,
            last: None,
            context_shown: context.as_ref().map_or(0, |context| context.tokens),
            context,
            cached: None,
            progress: None,
            told_at: Time::default(),
            resume_at: None,
            early: Early::default(),
        }
    }

    /// A change that an agent makes, as long as it has its conversation: one that is deleted takes it from its agent
    /// at once, and may come back with another one before the task of the first is over.
    #[track_caller]
    pub fn change<T>(&mut self, app: &'static App, make: impl FnOnce(&mut Self, &mut Tx) -> Result<T>) -> Result<T> {
        app.write(|tx| {
            let its = tx.one::<String>("SELECT data -> 'child' FROM runs WHERE id = ?1", [self.thread])?;
            if its.is_none_or(|child| child != self.child.to_string()) {
                // It may have started after it was told to end.
                app.host.discard(self.child);
                return Err(Error::missing(Self::NAME, self.thread));
            }
            make(self, tx)
        })
    }

    /// A core from before the key had a hash of its own saved one of all the variables, and what it started goes on.
    fn has_marks(&mut self, env: &Env) {
        if self.key.is_none() && self.env == token::hash(json!(env).to_string()) {
            let (env, key) = marks(env);
            (self.env, self.key) = (env, Some(key));
        }
    }

    /// Whether something of it runs, or will by itself, that ends when it does.
    const fn holds(&self) -> bool {
        !self.background.is_empty() || !self.jobs.is_empty()
    }

    /// The process that a conversation keeps for what it left running, and the words of Boite that it was started with.
    pub fn kept(db: &Db, thread: ThreadId) -> Result<Option<(ChildId, String)>> {
        let run = db.find::<Self>(thread)?.filter(Self::holds);
        Ok(run.map(|run| (run.child, run.session.instructions)))
    }

    /// The words of Boite that its last process was started with.
    pub fn words(db: &Db, thread: ThreadId) -> Result<Option<String>> {
        Ok(db.find::<Self>(thread)?.map(|run| run.session.instructions))
    }

    /// Compares the machine's current outbound addresses against what this process opened with, latching a change so
    /// switching away and back still reopens it once it rests.
    pub fn note_outbound(&mut self, now: impl FnOnce() -> Outbound) {
        // Muse can run background work without emitting background or job events; never close it on a network change.
        if self.protocol == Protocol::Muse || self.outbound_moved {
            return;
        }
        let now = now();
        match &mut self.outbound {
            Some(opened) if opened.changed_to(now) => self.outbound_moved = true,
            Some(opened) => opened.learn(now),
            None => self.outbound = Some(now),
        }
    }

    /// Whether this process can take a prompt that wants such a session: the one it has, or one it can be told to
    /// move to.
    pub fn takes(
        &mut self,
        codec: &mut dyn Codec,
        (protocol, session, env): (Protocol, Session, Env),
        outbound: impl FnOnce() -> Outbound,
        out: &mut Out,
    ) -> bool {
        let mut wanted = session.running();
        // What it left running would go with it.
        let holds = self.holds() || !codec.lost().is_empty();
        if holds {
            // Another edition of its program, or other words of Boite, are for the next one, and so is what an agent
            // only hears as it starts.
            wanted.edition.clone_from(&self.session.edition);
            wanted.instructions.clone_from(&self.session.instructions);
            let Session { suggests, sums_up, .. } = self.session;
            (wanted.suggests, wanted.sums_up) = (suggests, sums_up);
        }
        self.has_marks(&env);
        let (env, key) = marks(&env);
        // The key changed: the one it has is good until the gateway says otherwise.
        let has_key = self.key.as_ref().is_some_and(|has| holds || *has == key);
        self.note_outbound(outbound);
        // An idle process whose outbound source address changed may still hold a dead socket, so another resumes its
        // session. A private conversation has no session to resume: what this one knows, no other would.
        let rests = self.turn.is_none()
            && !holds
            && !self.session.private
            && !codec.may_wake()
            && !codec.may_have_unseen_work();
        let is_near = protocol == self.protocol && env == self.env && has_key && !(rests && self.outbound_moved);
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
            (Event::Session { id, .. }, None) if tx.get::<Thread>(thread_id)?.session_id.is_none() => {
                self.early.session = Some(id);
                Ok(())
            }
            (Event::Session { id, resume_at }, _) => self.name(tx, id, resume_at),
            (Event::Wrote(file), _) => self.wrote(tx, &file),
            (Event::Model(model), None) => {
                self.early.model = Some(model);
                Ok(())
            }
            (Event::Commands(commands), _) => threads::offers(tx, thread_id, commands),
            (event @ (Event::Background(_) | Event::Over { .. }), _) => self.follows_work(tx, event),
            (Event::Jobs(jobs), _) => {
                self.jobs = jobs;
                Ok(())
            }
            (Event::Begin { is_wake, .. }, None) if self.is_left(tx)? => {
                self.begins_late(is_wake);
                Ok(())
            }
            (Event::Begin { is_wake: true, .. }, None) if tx.get::<Thread>(thread_id)?.wake.is_none() => {
                self.unwanted = true;
                Ok(())
            }
            (Event::Begin { text, label, is_wake }, None) => {
                self.has_read();
                self.turn = Some(alone::begun(tx, thread_id, text, label, is_wake)?);
                Ok(())
            }
            (Event::Begin { is_wake: true, .. }, Some(_)) => alone::woke(tx, thread_id),
            (Event::Begin { .. }, Some(_)) => Ok(()),
            (Event::Tasks(tasks), _) => tasks::set(tx, thread_id, tasks).map(drop),
            (Event::Untold(message), _) => self.untold(tx, message),
            (Event::Taken(mark), _) => drafts::taken(tx, thread_id, mark),
            (Event::Suggestion(text), _) => {
                let last = last_begun(tx, thread_id)?;
                last.map_or(Ok(()), |turn| tasks::suggest(tx, thread_id, Some((turn.id, text))))
            }
            (Event::Hook(ran), _) => hooks::ran(tx, thread_id, ran),
            (Event::Effort(effort), turn) => live::took(self, tx, turn, |session| session.effort = effort),
            (Event::Begins(effort), turn) => live::begins(self, tx, turn, effort),
            (Event::Speed(speed), turn) => live::took(self, tx, turn, |session| session.speed = speed),
            (Event::Warning(why), _) => {
                log!("{thread_id}: {why}");
                Ok(())
            }
            (Event::Late(usage), _) => {
                // A rewind may have taken that turn out of the conversation since: what is left of it is no turn.
                let here = "SELECT 1 FROM turns WHERE id = ?1 AND thread = ?2";
                match self.last {
                    Some(turn) if tx.one::<i64>(here, (turn, thread_id))?.is_some() => {
                        count(tx, turn, Some(usage)).map(drop)
                    }
                    _ => Ok(()),
                }
            }
            (Event::Context { tokens, window, breakdown }, _) => self.measured(tx, tokens, window, breakdown),
            (Event::Billed(sum), _) => self.billed(tx, sum),
            (Event::SumsUpEarly(why), _) => {
                copies::leave_to(tx.app, self.protocol, thread_id, &why);
                Ok(())
            }
            (Event::Emptied, _) => self.shortened(tx, None, None),
            (Event::Summed(summary), Some(_)) => self.summed(tx, summary),
            (Event::CountsAnew, _) => accounts::counts_anew(tx, thread_id),
            // It is no part of an answer, and starts nothing.
            (Event::Part(part), None) if matches!(part.0, Part::Notice { .. }) => alone::note(tx, thread_id, part.0),
            (Event::Models(offered), _) => {
                let account = self.its_account(tx)?;
                account.map_or(Ok(()), |account| models::heard(tx, &account, offered, self.session.model.as_deref()))
            }
            (Event::Offers(known), _) => self.account.map_or(Ok(()), |account| models::learned(tx, account, known)),
            (Event::Log(level, text), _) => {
                story::about(thread_id, level, ("agents", "agent"), text, Value::Null);
                Ok(())
            }
            (Event::Limits(used), _) => {
                let account = self.its_account(tx)?;
                account.map_or(Ok(()), |account| limits::heard(tx, account.id, used))
            }
            // Between two turns there is no message to say the rest in.
            (_, None) => Ok(()),
            (Event::Text(text), _) => {
                self.is_at(tx, Phase::Working, None);
                self.write(tx, false, text)
            }
            (Event::Thinking(text), _) => {
                self.is_at(tx, Phase::Thinking, None);
                self.write(tx, true, text)
            }
            (Event::Tool(tool), _) => {
                let runs = tool.status == ToolStatus::Running;
                let phase = if runs { Phase::Tool } else { Phase::Working };
                self.is_at(tx, phase, runs.then_some(&*tool.name));
                self.call(tx, *tool)
            }
            (Event::Input { tool_id, text }, _) => {
                self.calls_on(tx, &tool_id);
                self.input(tx, &tool_id, text)
            }
            (Event::Output { tool_id, text }, _) => {
                self.calls_on(tx, &tool_id);
                self.output(&tx.app.secrets.known, tool_id, text);
                Ok(())
            }
            (Event::Part(part), _) => {
                self.is_at(tx, Phase::Working, None);
                self.part(tx, part.0)
            }
            (Event::Request(id), _) => {
                self.has_read();
                self.asks_again(tx, id)
            }
            (Event::TakeBack(id), _) => self.take_back(tx, &id),
            (Event::Apart, _) => self.settle(tx, false),
            (Event::Aloud, _) => self.aloud(tx),
            (Event::Label { tool_ids, text }, _) => self.label(tx, &tool_ids, &text),
            (Event::Ask(ask), Some(turn)) => self.ask(tx, turn, *ask),
            (Event::Edit { ask, path }, Some(turn)) => self.edit(tx, turn, *ask, &path),
            (Event::Withdraw(ask), _) => {
                asks::withdraw(tx, thread_id, Some(&ask))?;
                threads::count_asks(tx, thread_id)
            }
            (Event::Granted(ask), _) => {
                asks::granted(tx, thread_id, &ask)?;
                threads::count_asks(tx, thread_id)
            }
            (Event::StartsOver, _) => {
                self.starts_over = !replace(&mut self.interrupted, true);
                Ok(())
            }
            (Event::Progress { phase, detail }, _) => {
                if phase == Phase::Thinking && self.is_answering() {
                    self.settle(tx, true)?;
                }
                self.is_at(tx, phase, detail.as_deref());
                Ok(())
            }
            (Event::Usage(usage), _) => {
                self.usage = Some(usage);
                Ok(())
            }
            (Event::Mode(mode), Some(turn)) => live::allowed(self, tx, turn, mode),
            (Event::Question { text, options }, _) => asks::mention(tx, thread_id, text, options),
            (Event::Cached(life), _) => self.caches(tx.now, life),
            (Event::Model(model), Some(turn)) => {
                tx.edit(turn, |turn: &mut Turn| turn.execution.effective_model = Some(model)).map(drop)
            }
            (Event::Done(outcome), Some(turn)) => self.end(tx, turn, End::Said(outcome)),
        }
    }

    fn its_account(&self, tx: &Tx) -> Result<Option<Account>> {
        self.account.map_or(Ok(None), |account| tx.find(account))
    }

    fn untold(&mut self, tx: &mut Tx, message: i64) -> Result<()> {
        let thread = tx.get::<Thread>(self.thread)?;
        // Nobody is left to say it to, or another agent was told already.
        let is_over = thread.archived || thread.session_generation != self.generation;
        if is_over {
            return Ok(());
        }
        // Told again at once, it would give it back again and again, and nothing else would have its turn in the core.
        self.is_deaf = self.turn.is_some();
        if message < 0 {
            // It never left: the next turn has it with all that waits.
            return drafts::let_go_of(tx, self.thread, message);
        }
        give_back(tx, self.thread, message)
    }

    /// It wants to change a file, which it may where the conversation is.
    fn edit(&mut self, tx: &mut Tx, turn: TurnId, ask: Ask, path: &str) -> Result<()> {
        if !place::takes(Path::new(&tx.get::<Thread>(self.thread)?.cwd), path) {
            return self.ask(tx, turn, ask);
        }
        tell(tx, self.thread, &Command::Answer { ask: ask.id, reply: Reply::Allow { always: false } })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::threads::{BackgroundKind, BackgroundState, BackgroundTask};
    use std::net::Ipv4Addr;

    #[derive(Default)]
    struct StubCodec {
        lost: Vec<String>,
        may_wake: bool,
        adapted: bool,
    }

    impl Codec for StubCodec {
        fn line(&mut self, _: &str, _: &mut Out) {}
        fn command(&mut self, _: Command, _: &mut Out) {}
        fn adapt(&mut self, _: &Session, _: &Session, _: &mut Out) -> bool {
            self.adapted = true;
            true
        }
        fn may_wake(&self) -> bool {
            self.may_wake
        }
        fn lost(&self) -> Vec<String> {
            self.lost.clone()
        }
        fn save(&self) -> Box<RawValue> {
            RawValue::from_string("{}".into()).unwrap()
        }
    }

    fn sample_run(outbound: Option<Outbound>) -> Run {
        let (env, key) = marks(&Env::new());
        let mut saved = json!({
            "thread": ThreadId::new(), "child": 1, "generation": 0, "protocol": "claude-sdk",
            "session": Session::default(), "env": env, "key": key,
            "outbound": outbound, "codec": {}, "read": 0, "written": 0, "unsure": "",
            "seen": 0, "interrupted": false, "context_shown": 0,
        });
        for name in ["turn", "writing", "usage", "last", "context", "resume_at"] {
            saved[name] = Value::Null;
        }
        api::from_value(&saved).unwrap()
    }

    fn v4(d: u8) -> Outbound {
        Outbound { v4: Some(Ipv4Addr::new(198, 18, d, 2)), v6: None }
    }

    #[test]
    fn the_run_of_an_older_core_learns_which_key_it_has() {
        let env = |key: &str| {
            [("ANTHROPIC_BASE_URL", "http://here"), ("ANTHROPIC_AUTH_TOKEN", key)]
                .map(|(name, value)| (name.to_string(), Some(value.to_string())))
                .to_vec()
        };
        let mut saved = json!({
            "thread": ThreadId::new(), "child": 1, "generation": 0, "protocol": "claude-sdk",
            "session": Session::default(), "env": token::hash(json!(env("one")).to_string()), "codec": {}, "read": 0,
            "written": 0, "unsure": "", "seen": 0, "interrupted": false, "context_shown": 0,
        });
        for name in ["turn", "writing", "usage", "last", "context", "resume_at"] {
            saved[name] = Value::Null;
        }
        for (key, is_known) in [("one", true), ("two", false)] {
            let mut run: Run = api::from_value(&saved).unwrap();
            run.has_marks(&env(key));
            assert_eq!((run.env, run.key.is_some()) == (marks(&env(key)).0, true), is_known, "{key}");
        }
    }

    #[test]
    fn rejects_idle_run_when_outbound_changes_without_adapting() {
        let mut run = sample_run(Some(v4(1)));
        let mut codec = StubCodec::default();
        let mut out = Out::default();

        assert!(run.takes(&mut codec, (Protocol::Claude, Session::default(), vec![]), || v4(1), &mut out));

        let wanted = Session { model: Some("other".into()), ..Session::default() };
        assert!(!run.takes(&mut codec, (Protocol::Claude, wanted, vec![]), || v4(2), &mut out));
        assert!(!codec.adapted, "must not adapt a process that is about to close");
    }

    #[test]
    fn keeps_busy_or_legacy_run_when_outbound_changes() {
        let bg = |thread_id| BackgroundRecord {
            task: BackgroundTask {
                id: "b1".into(),
                kind: BackgroundKind::Shell,
                description: "dev server".into(),
                tool_id: None,
                started_at: Time::default(),
            },
            thread_id,
            provider_id: "claude".into(),
            session_generation: 0,
            parent_turn_id: None,
            checkpoint_turn_id: None,
            state: BackgroundState::Running,
            observed_at: Time::default(),
            finished_at: None,
            reason: None,
        };

        // Active turn: kept while busy, and once it finishes even switching back to A still rejects.
        let mut run = sample_run(Some(v4(1)));
        run.turn = Some(TurnId::new());
        assert!(run.takes(
            &mut StubCodec::default(),
            (Protocol::Claude, Session::default(), vec![]),
            || v4(2),
            &mut Out::default()
        ));
        assert!(run.outbound_moved);
        run.turn = None;
        assert!(!run.takes(
            &mut StubCodec::default(),
            (Protocol::Claude, Session::default(), vec![]),
            || v4(1),
            &mut Out::default()
        ));

        // Background command / server: kept while running, then rejected once resting even back on A.
        let mut run = sample_run(Some(v4(1)));
        run.background.push(bg(run.thread));
        assert!(run.takes(
            &mut StubCodec::default(),
            (Protocol::Claude, Session::default(), vec![]),
            || v4(2),
            &mut Out::default()
        ));
        run.background.clear();
        assert!(!run.takes(
            &mut StubCodec::default(),
            (Protocol::Claude, Session::default(), vec![]),
            || v4(1),
            &mut Out::default()
        ));

        // Scheduled jobs.
        let mut run = sample_run(Some(v4(1)));
        run.jobs.push("cron-1".into());
        assert!(run.takes(
            &mut StubCodec::default(),
            (Protocol::Claude, Session::default(), vec![]),
            || v4(2),
            &mut Out::default()
        ));

        // Codec work that would be lost if closed (e.g. Codex/ACP/Pi background command or subagent).
        let mut run = sample_run(Some(v4(1)));
        let mut codec = StubCodec { lost: vec!["npm run dev".into()], ..StubCodec::default() };
        assert!(run.takes(&mut codec, (Protocol::Claude, Session::default(), vec![]), || v4(2), &mut Out::default()));

        // Codec that may still wake for unconfirmed scheduled jobs.
        let mut run = sample_run(Some(v4(1)));
        let mut codec = StubCodec { may_wake: true, ..StubCodec::default() };
        assert!(run.takes(&mut codec, (Protocol::Claude, Session::default(), vec![]), || v4(2), &mut Out::default()));

        // Private conversation: its session is never resumed, so another process would only have its messages.
        let mut run = sample_run(Some(v4(1)));
        let private = Session { private: true, ..Session::default() };
        run.session = private.clone().running();
        assert!(run.takes(
            &mut StubCodec::default(),
            (Protocol::Claude, private, vec![]),
            || v4(2),
            &mut Out::default()
        ));

        // Legacy run saved by an older core without `outbound` learns its baseline, then catches later moves.
        let mut run = sample_run(None);
        assert!(run.takes(
            &mut StubCodec::default(),
            (Protocol::Claude, Session::default(), vec![]),
            || v4(2),
            &mut Out::default()
        ));
        assert_eq!(run.outbound, Some(v4(2)));
        assert!(!run.takes(
            &mut StubCodec::default(),
            (Protocol::Claude, Session::default(), vec![]),
            || v4(3),
            &mut Out::default()
        ));
    }

    #[test]
    fn skips_muse_and_learns_late_address_family() {
        // Muse can run background work without emitting background/job events, so never close it on network change.
        let mut muse = sample_run(Some(v4(1)));
        muse.protocol = Protocol::Muse;
        assert!(muse.takes(
            &mut StubCodec::default(),
            (Protocol::Muse, Session::default(), vec![]),
            || v4(2),
            &mut Out::default()
        ));
        assert!(!muse.outbound_moved);

        // Late IPv6 arrival keeps the idle run and records the family so a later IPv6 loss reopens it.
        let dual = Outbound { v4: v4(1).v4, v6: Some("2001:db8:1::2".parse().unwrap()) };
        let mut run = sample_run(Some(v4(1)));
        assert!(run.takes(
            &mut StubCodec::default(),
            (Protocol::Claude, Session::default(), vec![]),
            || dual,
            &mut Out::default()
        ));
        assert_eq!(run.outbound, Some(dual));
        assert!(!run.takes(
            &mut StubCodec::default(),
            (Protocol::Claude, Session::default(), vec![]),
            || v4(1),
            &mut Out::default()
        ));
    }

    #[test]
    fn keeps_acp_with_unseen_delegated_work_and_reopens_idle_acp() {
        let drive = |title: &str| {
            let session = Session { program: "hermes".into(), args: vec!["acp".into()], ..Session::default() };
            let mut out = Out::default();
            let mut codec = Protocol::Acp.open(&session, &mut out);
            let last_id = |out: &Out| {
                out.stdin
                    .lines()
                    .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                    .filter_map(|msg| msg["id"].as_u64())
                    .next_back()
                    .unwrap()
            };
            let init_id = last_id(&out);
            let prompt = agents::Prompt { text: "go".into(), ..Default::default() };
            codec.command(Command::Prompt(prompt), &mut out);
            out.stdin.clear();
            let can = json!({ "loadSession": true });
            codec.line(
                &json!({ "id": init_id, "result": { "agentInfo": {}, "agentCapabilities": can } }).to_string(),
                &mut out,
            );
            let new_id = last_id(&out);
            out.stdin.clear();
            codec.line(&json!({ "id": new_id, "result": { "sessionId": "s" } }).to_string(), &mut out);
            let prompt_id = last_id(&out);
            let update =
                json!({ "sessionUpdate": "tool_call", "toolCallId": "c", "title": title, "status": "completed" });
            codec.line(
                &json!({ "method": "session/update", "params": { "sessionId": "s", "update": update } }).to_string(),
                &mut out,
            );
            codec.line(&json!({ "id": prompt_id, "result": { "stopReason": "end_turn" } }).to_string(), &mut out);
            let mut run = sample_run(Some(v4(1)));
            run.protocol = Protocol::Acp;
            run.session = session.clone().running();
            (run, codec, session)
        };

        // Delegated task may still run after the turn: keep the process even when outbound changes.
        let (mut run, mut codec, session) = drive("delegate_task: tests");
        assert!(codec.may_have_unseen_work());
        assert!(run.takes(&mut *codec, (Protocol::Acp, session, vec![]), || v4(2), &mut Out::default()));
        assert!(run.outbound_moved);

        // Ordinary completed tool call leaves no unseen work: reopen when outbound changes.
        let (mut run, mut codec, session) = drive("ls");
        assert!(!codec.may_have_unseen_work());
        assert!(!run.takes(&mut *codec, (Protocol::Acp, session, vec![]), || v4(2), &mut Out::default()));
    }
}
