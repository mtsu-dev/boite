//! A conversation with an agent that runs: one task each, for as long as its process lives.
//!
//! It takes what the core [left](super::tell) for the agent, has the codec put it in the agent's words, and does the
//! same the other way with what the agent writes. The journal hears of everything first: whatever moment the core
//! stops at, the [next one](super::restart) goes on from there.

use super::{
    Turn, active,
    alone::slip_letters,
    ends::{Again, End, end},
    pause,
    resume::lose_session,
    run::Run,
    stop_all,
};
use crate::{
    App, accounts, agent, attachments, background, drafts,
    error::{Error, Result, log},
    guide, mcp, memory, moves,
    providers::updates,
    secrets::mask::Mask,
    settings::settings,
    store::{Db, Tx},
    token,
};
use agents::{Codec, Command, Env, Out, Protocol, Session, TOKEN};
use anyhow::anyhow;
use api::{
    ThreadId,
    accounts::Account,
    threads::{BackgroundEnd, Thread},
    turns::{ToolCompleted, TurnStatus},
};
use bytes::{Buf, Bytes, BytesMut};
use futures_util::FutureExt;
use host::{Child, ChildId, Exit, Host, Output, Spec, Status};
use std::{collections::HashMap, mem::take, panic::AssertUnwindSafe, sync::Arc, time::Duration};
use tokio::{
    sync::Notify,
    task::AbortHandle,
    time::{Instant, sleep_until},
};

/// What an agent writes within this is one change: a screen shows no more.
const FRAME: Duration = Duration::from_millis(16);
/// The same for the output of a call, which a person watches rather than reads.
const GLANCE: Duration = Duration::from_millis(100);
/// How long an agent has to do as it is told, before it is ended instead.
const PATIENCE: Duration = Duration::from_secs(10);
/// How long an agent that alone knows its conversation is kept for the next prompt, in minutes.
const ONLY_COPY: u32 = 60;
/// Lines read in one change, so that the others do not wait behind a long replay.
const MOUTHFUL: usize = 1 << 20;

/// What is told to an agent at rest: it opens a turn, and starts a process if there is none.
const OPENING: &str = "(data LIKE '{\"Prompt\"%' OR data = '\"Compact\"')";
const STEER: &str = "data LIKE '{\"Steer\"%'";

/// The conversations whose agent runs.
pub type Sessions = HashMap<ThreadId, Followed>;

/// The task of a conversation, and the bell that says something waits for its agent.
pub struct Followed {
    bell: Arc<Notify>,
    task: AbortHandle,
}

impl Followed {
    /// Nobody listens to the agent any more. The next core will.
    pub fn leave(self) {
        self.task.abort();
    }
}

/// Something waits for the agent of a conversation: it is told now, and started if it has to be.
pub fn wake(app: &'static App, thread: ThreadId) {
    app.sessions.lock().entry(thread).or_insert_with(|| follow(app, thread, None)).bell.notify_one();
}

/// Has the agent of a conversation that changed look at it again, if there is one.
pub fn review(tx: &mut Tx, thread: ThreadId) {
    tx.then(move |app| {
        if let Some(followed) = app.sessions.lock().get(&thread) {
            followed.bell.notify_one();
        }
    });
}

/// Ends at once whatever works in a conversation that goes away.
pub fn cut(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    stop_all(tx, thread)?;
    if let Ok(Some(mut run)) = tx.find::<Run>(thread) {
        run.interrupted = true;
        background::cancel(tx, thread, &mut run.background)?;
        tx.put(&run)?;
    }
    // Its task first, or it would take the end of its process for an accident.
    tx.then(move |app| {
        if let Some(followed) = app.sessions.lock().remove(&thread) {
            followed.leave();
        }
    });
    lost(tx, thread, "This conversation was deleted.", Again::IfAsked)?;
    tx.execute("DELETE FROM commands WHERE thread = ?1", [thread]).map(drop)
}

/// Starts the task of a conversation, which stays to see it end. Whoever calls this holds the lock of the list of
/// sessions, so there never are two of them.
pub fn follow(app: &'static App, thread: ThreadId, left: Option<(Run, Status)>) -> Followed {
    let bell = Arc::new(Notify::new());
    let hears = bell.clone();
    let task = tokio::spawn(async move {
        // A bug is an error in one conversation, not the end of its task.
        let ended = AssertUnwindSafe(serve(app, thread, &hears, left)).catch_unwind().await;
        let ended = ended.unwrap_or_else(|_| Err(Error::Internal(anyhow!("a bug stopped it"))));
        let closed = ended.or_else(|error| {
            let why = error.problem().message;
            if let Error::Internal(error) = error {
                log!("{thread}: {error:?}");
            }
            app.write(|tx| lost(tx, thread, &why, Again::IfAsked))
        });
        // What came as it left rang a bell nobody hears any more. From here on, it starts another agent by itself.
        app.sessions.lock().remove(&thread);
        match closed.and_then(|()| app.read(|view| is_waiting(view, thread))) {
            Ok(true) => wake(app, thread),
            Ok(false) => {}
            Err(error) => log!("{thread}: could not be closed: {error:?}"),
        }
    });
    Followed { bell, task: task.abort_handle() }
}

/// The agent of a conversation is gone, and did not say why: its turn ends with the reason.
pub fn lost(tx: &mut Tx, thread: ThreadId, why: &str, again: Again) -> Result<()> {
    let cut = || End::Cut { why: why.into(), again };
    let running = active(tx, thread)?.into_iter().find(|turn| turn.status == TurnStatus::Running);
    let retries = tx.find::<Thread>(thread)?.is_some_and(|thread| thread.retry.is_some());
    let waits = retries || running.as_ref().map_or(Ok(false), |turn| pause::holds(tx, turn.id))?;
    match tx.find::<Run>(thread) {
        Ok(Some(mut run)) => {
            let child = run.child;
            tx.then(move |app| app.host.discard(child));
            background::lose(tx, thread, &mut run.background, BackgroundEnd::CoreRestarted)?;
            if let Some(turn) = run.turn {
                run.recall(tx)?;
                run.end(tx, turn, cut())?;
            }
        }
        Ok(None) => {}
        Err(error) => log!("{thread}: what is known of its agent makes no sense: {error:?}"),
    }
    Run::forget(tx, thread)?;
    // Its agent had not even been told.
    if let Some(turn) = running.filter(|_| !waits)
        && tx.get::<Turn>(turn.id)?.status == TurnStatus::Running
    {
        end(tx, turn.id, cut(), None)?;
    }
    Ok(())
}

/// Whether something waits that needs an agent. The rest is only for one that already runs.
fn is_waiting(db: &Db, thread: ThreadId) -> Result<bool> {
    let sql = format!("SELECT 1 FROM ready WHERE thread = ?1 AND {OPENING} LIMIT 1");
    Ok(db.one::<i64>(&sql, [thread])?.is_some())
}

/// What the running turn of a conversation wants its agent started with.
fn wanted(app: &App, db: &Db, thread: ThreadId) -> Result<(Protocol, Session, Env)> {
    let thread = db.get::<Thread>(thread)?;
    let turn = active(db, thread.id)?.into_iter().next();
    let Some(Turn { execution, .. }) = turn else { return Err(Error::missing("turn in conversation", thread.id)) };
    let account = db.get::<Account>(execution.account_id)?;
    let (private, instructions) = (thread.is_private(), guide::instructions(app, db, &thread)?);
    let servers = mcp::entries(app, db, &thread)?;
    let session = Session {
        cwd: thread.cwd,
        model: execution.model,
        effort: execution.effort,
        speed: execution.speed,
        permission_mode: execution.permission_mode,
        resume: thread.session_id,
        resume_at: thread.session_resume_at,
        instructions,
        private,
        context: thread.context_mode,
        servers,
        ..Session::default()
    };
    accounts::outfit(app, db, &account, session)
}

/// What the last agent of an incognito conversation knew left with it. The prompt that waits for the next one, its
/// `opening`, says it all again.
fn retell(tx: &mut Tx, thread: ThreadId, opening: i64) -> Result<()> {
    lose_session(tx, thread)?;
    if let Some(turn) = active(tx, thread)?.into_iter().next() {
        let told = serde_json::to_string(&super::opening(tx, &turn)?)?;
        tx.execute("UPDATE commands SET data = ?2 WHERE seq = ?1", (opening, told))?;
    }
    Ok(())
}

async fn serve(app: &'static App, thread: ThreadId, bell: &Notify, left: Option<(Run, Status)>) -> Result<()> {
    let agent = match left {
        Some((run, status)) => Some(Agent::adopt(app, run, status)?),
        None => Agent::start(app, thread)?,
    };
    let Some(mut agent) = agent else { return Ok(()) };
    agent.hand_over()?;
    while agent.exit.is_none() {
        let (at, due) = agent.next_due();
        tokio::select! {
            output = agent.child.next() => {
                sleep_until(agent.digested + FRAME).await;
                agent.hear(output)?;
                while let Some(output) = agent.child.try_next() {
                    agent.hear(output)?;
                }
                agent.digest()?;
            }
            () = bell.notified() => agent.hand_over()?,
            () = sleep_until(at) => agent.act(due)?,
        }
    }
    agent.leave()
}

/// What has to happen at some moment if nothing else does before.
#[derive(Clone, Copy)]
enum Due {
    Nothing,
    /// The clients see how far its calls are.
    Show,
    /// It worked, nobody asked for more, and it has been kept ready long enough.
    Close,
    /// It did not do as it was told.
    Kill,
}

/// The token of an agent, which any core of this folder finds again without having kept it.
fn token_of(app: &App, child: ChildId) -> String {
    token::hash(app.keys.sign(&format!("agent {child}")))
}

struct Agent {
    app: &'static App,
    run: Run,
    child: Child,
    codec: Box<dyn Codec>,
    /// Output that is not a whole line yet.
    line: BytesMut,
    /// How much of `line` is known to have no newline.
    scanned: usize,
    /// The end of what it said on its error stream.
    complaint: String,
    mask: Mask,
    /// How much of its output the host may forget.
    acked: u64,
    exit: Option<Exit>,
    /// When its output was last read.
    digested: Instant,
    show_at: Option<Instant>,
    close_at: Option<Instant>,
    kill_at: Option<Instant>,
    /// Its input is closed: it takes no other prompt.
    closed: bool,
}

impl Agent {
    /// Starts a process for the prompt that waits, unless none does.
    fn start(app: &'static App, thread: ThreadId) -> Result<Option<Self>> {
        let mut out = Out::default();
        let started = app.write(|tx| {
            // Whatever comes before a prompt was for an agent that is already gone.
            let opening = format!("SELECT min(seq) FROM ready WHERE thread = ?1 AND {OPENING}");
            let first = tx.one::<Option<i64>>(&opening, [thread])?.flatten();
            let gone = format!(
                "DELETE FROM commands
                  WHERE seq IN (SELECT seq FROM ready WHERE thread = ?1 AND seq < ?2 AND NOT {STEER})"
            );
            tx.execute(&gone, (thread, first.unwrap_or(i64::MAX)))?;
            let Some(first) = first else { return Ok(None) };
            let about = tx.get::<Thread>(thread)?;
            if about.is_private() && about.session_id.is_some() {
                retell(tx, thread, first)?;
            }
            let (protocol, session, env) = wanted(app, tx, thread)?;
            let codec = protocol.open(&session, &mut out);
            let launch = protocol.launch(&session);
            let child = Host::new_child()?;
            let token = token_of(app, child);
            let spec = Spec {
                program: launch.program,
                args: launch.args,
                env: agent::env(app, thread, &token, [launch.env, env.clone()].concat())?,
                cwd: session.cwd.clone(),
                memory: memory::quota(&settings(tx)?),
                ..Spec::default()
            };
            let codec_now = codec.save();
            let run = Run::new(&tx.get(thread)?, child, token::hash(&token), protocol, session, &env, codec_now);
            // The journal knows the process before there is one, so no core can lose sight of it.
            tx.put(&run)?;
            Ok(Some((run, codec, spec)))
        })?;
        let Some((run, codec, spec)) = started else { return Ok(None) };
        let child = app.host.spawn(run.child, spec);
        let mut agent = Self::new(app, run, child, codec);
        agent.commit(|_, _, _| Ok(out))?;
        Ok(Some(agent))
    }

    /// Takes back a process the last core started.
    fn adopt(app: &'static App, mut run: Run, status: Status) -> Result<Self> {
        let codec = run.protocol.resume(take(&mut run.codec))?;
        app.write(|tx| run.recall(tx))?;
        let mut child = app.host.adopt(run.child, run.read, status.received);
        let missing = run.written.saturating_sub(status.received) as usize;
        let unsaid = &run.unsure[run.unsure.len().saturating_sub(missing)..];
        child.write(unsaid.replace(TOKEN, &token_of(app, run.child)));
        let mut agent = Self::new(app, run, child, codec);
        agent.acked = agent.run.read;
        if status.closed {
            agent.close();
        }
        Ok(agent)
    }

    fn new(app: &'static App, run: Run, child: Child, codec: Box<dyn Codec>) -> Self {
        Self {
            app,
            run,
            child,
            codec,
            line: BytesMut::new(),
            scanned: 0,
            complaint: String::new(),
            mask: Mask::default(),
            acked: 0,
            exit: None,
            digested: Instant::now(),
            show_at: None,
            close_at: None,
            kill_at: None,
            closed: false,
        }
    }

    /// Gives the agent what waits for it.
    fn hand_over(&mut self) -> Result<()> {
        let (app, mut full) = (self.app, self.closed);
        self.commit(|run, codec, tx| {
            let mut out = Out::default();
            let thread = tx.get::<Thread>(run.thread)?;
            // Put away, without its folder, or gone back to before what this one knows.
            let moved = thread.session_generation != run.generation;
            full = full || thread.archived || moves::is_locked(&thread) || thread.worktree_removed.is_some() || moved;
            let rests = run.turn.is_none() && run.background.is_empty();
            // The update waits for a turn that began before it.
            full = full || rests && updates::is_held(tx.app, &thread.provider_id) && !is_waiting(tx, run.thread)?;
            // What a person adds comes after what it is added to.
            let sql = format!("SELECT seq, data FROM ready WHERE thread = ?1 ORDER BY {STEER}, seq");
            let waiting = tx.all(&sql, [run.thread], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))?;
            for (seq, data) in waiting {
                let mut command = serde_json::from_str(&data)?;
                match &command {
                    Command::Prompt(_) | Command::Compact => {
                        full = full || !run.takes(codec, wanted(app, tx, run.thread)?, &mut out);
                        if full {
                            // Another process will have it.
                            break;
                        }
                        run.turn = active(tx, run.thread)?.first().map(|turn| turn.id);
                    }
                    Command::Interrupt if run.turn.is_none() => {
                        // All it still has is what it left running, which goes with it.
                        full = true;
                        tx.execute("DELETE FROM commands WHERE seq = ?1", [seq])?;
                        background::cancel(tx, run.thread, &mut run.background)?;
                        continue;
                    }
                    Command::Interrupt => run.interrupted = true,
                    // It stays, for the turn or for the next.
                    Command::Steer(_) if run.turn.is_none() || !codec.steers() => continue,
                    Command::Steer(_) | Command::Answer { .. } => {}
                }
                if let Command::Prompt(prompt) | Command::Steer(prompt) = &mut command {
                    attachments::load(&mut prompt.attachments)?;
                }
                codec.command(command, &mut out);
                tx.execute("DELETE FROM commands WHERE seq = ?1", [seq])?;
            }
            if let Some(turn) = run.turn.filter(|_| codec.steers() && !full && !run.interrupted)
                && let Some(letters) = slip_letters(tx, &thread, turn)?
            {
                codec.command(letters, &mut out);
            }
            Ok(out)
        })?;
        if full {
            self.close();
        }
        Ok(())
    }

    fn hear(&mut self, output: Output) -> Result<()> {
        match output {
            Output::Started { .. } => {}
            Output::Wrote { bytes, received, .. } => {
                self.line.extend_from_slice(&bytes);
                let sure = self.run.unsure.len().saturating_sub(self.run.written.saturating_sub(received) as usize);
                self.run.unsure.drain(..sure);
                if self.line.len() > MOUTHFUL {
                    self.digest()?;
                }
            }
            Output::Errors(bytes) => {
                self.complaint += &self.mask.over(&self.app.secrets.known, String::from_utf8_lossy(&bytes));
                let extra = self.complaint.len().saturating_sub(2048);
                self.complaint.drain(..self.complaint.ceil_char_boundary(extra));
            }
            Output::Exited(exit) => self.exit = Some(exit),
            Output::Lost(why) => {
                self.complaint = why;
                self.exit = Some(Exit::default());
            }
        }
        Ok(())
    }

    /// Reads every whole line the agent wrote.
    fn digest(&mut self) -> Result<()> {
        self.digested = Instant::now();
        let newline = |byte: &u8| *byte == b'\n';
        loop {
            let fresh = &self.line[self.scanned..];
            // As many lines as make a mouthful, or one that is longer by itself.
            let near = fresh[..fresh.len().min(MOUTHFUL)].iter().rposition(newline);
            let Some(end) = near.or_else(|| fresh.iter().position(newline)) else { break };
            let lines = self.line.split_to(self.scanned + end + 1).freeze();
            self.scanned = 0;
            self.read(&lines)?;
        }
        self.scanned = self.line.len();
        // The host holds only so much before the agent has to wait, and it would wait for ever.
        if self.scanned > host::AHEAD / 2 {
            return Err(Error::Refused("The agent wrote a line that never ends.".into()));
        }
        Ok(())
    }

    /// Has the codec read some lines, and does what they say.
    fn read(&mut self, lines: &Bytes) -> Result<()> {
        let (mut out, known) = (Out::default(), &self.app.secrets.known);
        for line in lines.split(|byte| *byte == b'\n').filter(|line| !line.is_empty()) {
            // Before anything reads it. What is cut between two lines is masked where the pieces come together.
            self.codec.line(&known.over(&String::from_utf8_lossy(line)), &mut out);
        }
        self.run.read += lines.len() as u64;
        self.commit(|_, _, _| Ok(out))
    }

    /// Makes what the codec answers true: in the journal, for the clients, then for the agent.
    fn commit(&mut self, ask: impl FnOnce(&mut Run, &mut dyn Codec, &mut Tx) -> Result<Out>) -> Result<()> {
        let (app, acked) = (self.app, self.acked);
        let Self { run, codec, .. } = self;
        let (saved, stdin) = app.write(|tx| {
            let Out { events, mut stdin } = ask(run, &mut **codec, tx)?;
            events.into_iter().try_for_each(|event| run.apply(tx, event))?;
            if let Some(boundary) = run.between.take()
                && let Some(turn_id) = run.turn
            {
                tx.emit(&ToolCompleted { thread_id: run.thread, turn_id, boundary });
                let goes_on = !run.interrupted;
                // What it left running would go with its process.
                if goes_on && !run.is_calling() && run.background.is_empty() && pause::begin(tx, turn_id)? {
                    let mut out = Out::default();
                    codec.command(Command::Interrupt, &mut out);
                    run.interrupted = true;
                    out.events.into_iter().try_for_each(|event| run.apply(tx, event))?;
                    stdin += &out.stdin;
                } else if goes_on && codec.steers() {
                    drafts::join(tx, turn_id)?;
                }
            }
            run.written += stdin.len() as u64;
            run.unsure += &stdin;
            // Text that only grows is not worth a write: the host still has it, and a core that restarts reads it again.
            let far = run.read - acked > host::AHEAD as u64 / 4;
            let save = tx.wrote || far || !stdin.is_empty();
            if save {
                run.codec = codec.save();
                run.seen = tx.now;
                tx.put(run)?;
            }
            Ok((save, stdin))
        })?;
        if !stdin.is_empty() {
            self.child.write(stdin.replace(TOKEN, &token_of(app, self.run.child)));
        }
        if saved {
            self.acked = self.run.read;
            self.child.ack(self.acked);
        }
        self.settle()
    }

    /// What has to happen later if nothing else does first.
    fn settle(&mut self) -> Result<()> {
        let now = Instant::now();
        if self.run.has_unseen() {
            self.show_at.get_or_insert(now + GLANCE);
        }
        if self.closed {
            return Ok(());
        }
        if self.run.turn.is_some() {
            self.close_at = None;
            if self.run.interrupted {
                self.kill_at.get_or_insert(now + PATIENCE);
            }
        } else {
            self.kill_at = None;
            if !self.run.background.is_empty() {
                self.close_at = None;
            } else if self.close_at.is_none() {
                let minutes = self.app.read(|view| {
                    let private = view.get::<Thread>(self.run.thread)?.is_private();
                    let warm = settings(view)?.warm_process_minutes.0;
                    Ok(if private { warm.max(ONLY_COPY) } else { warm })
                })?;
                self.close_at = Some(now + Duration::from_secs(60 * u64::from(minutes)));
            }
        }
        Ok(())
    }

    fn next_due(&self) -> (Instant, Due) {
        let dues = [(self.show_at, Due::Show), (self.close_at, Due::Close), (self.kill_at, Due::Kill)];
        let first = dues.into_iter().filter_map(|(at, due)| Some((at?, due))).min_by_key(|(at, _)| *at);
        first.unwrap_or((Instant::now() + Duration::from_secs(3600), Due::Nothing))
    }

    fn act(&mut self, due: Due) -> Result<()> {
        match due {
            Due::Nothing => {}
            Due::Show => {
                self.show_at = None;
                self.app.write(|tx| self.run.show(tx))?;
            }
            Due::Close => {
                // A prompt of this very moment still finds it ready.
                self.hand_over()?;
                if self.run.turn.is_none() {
                    self.close();
                }
            }
            Due::Kill => {
                self.kill_at = None;
                self.child.kill(PATIENCE / 5);
            }
        }
        Ok(())
    }

    /// Lets the agent end by itself, which is how it saves its conversation.
    fn close(&mut self) {
        if !self.closed {
            self.closed = true;
            self.close_at = None;
            self.kill_at = Some(Instant::now() + PATIENCE);
            self.child.close_input();
        }
    }

    /// The process is over: so is its turn, if it did not say so itself.
    fn leave(mut self) -> Result<()> {
        if !self.line.is_empty() {
            let line = self.line.copy_to_bytes(self.line.len());
            self.read(&line)?;
        }
        let exit = self.exit.unwrap_or_default();
        self.complaint += &self.mask.rest(&self.app.secrets.known);
        let complaint = self.complaint.trim();
        // Not one that failed: one that nobody can say anything of, because its host went away.
        let vanished = self.run.read > 0 && exit.code.is_none() && exit.signal.is_none();
        let again = if vanished { Again::Alone } else { Again::IfAsked };
        self.app.write(|tx| {
            background::lose(tx, self.run.thread, &mut self.run.background, BackgroundEnd::SessionEnded)?;
            if let Some(turn) = self.run.turn {
                let how = exit.code.map(|code| format!("code {code}"));
                let why = match how.or_else(|| exit.signal.map(|signal| format!("signal {signal}"))) {
                    Some(how) if complaint.is_empty() => {
                        format!("The agent ended before its answer did, with {how}.")
                    }
                    Some(how) => format!("The agent ended with {how}: {complaint}"),
                    None => format!("The agent could not run: {complaint}"),
                };
                self.run.end(tx, turn, End::Cut { why, again })?;
            }
            Run::forget(tx, self.run.thread)
        })?;
        self.child.forget();
        Ok(())
    }
}
