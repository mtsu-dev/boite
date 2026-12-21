//! A conversation with an agent that runs: one task each, for as long as its process lives.
//!
//! It takes what the core [left](super::tell) for the agent, has the codec put it in the agent's words, and does the
//! same the other way with what the agent writes. The journal hears of everything first: whatever moment the core
//! stops at, [`recover`] goes on from there.

use super::{Turn, active, finish, pump, run::Run};
use crate::{
    App,
    error::{Error, Result, log},
    settings::settings,
    store::{Db, Tx, View},
};
use agents::{Codec, Command, Env, Failure, Out, Outcome, Protocol, Session};
use api::{ThreadId, accounts::Account, threads::Thread, turns::TurnStatus};
use bytes::{Buf, Bytes, BytesMut};
use host::{Child, Exit, Host, Output, Spec, Status};
use std::{collections::HashMap, mem::take, sync::Arc, time::Duration};
use tokio::{
    sync::Notify,
    time::{Instant, sleep_until},
};

/// What an agent writes within this is one change: a screen shows no more.
const FRAME: Duration = Duration::from_millis(16);
/// The same for the output of a call, which a person watches rather than reads.
const GLANCE: Duration = Duration::from_millis(100);
/// How long an agent has to do as it is told, before it is ended instead.
const PATIENCE: Duration = Duration::from_secs(10);
/// Lines read in one change, so that the others do not wait behind a long replay.
const MOUTHFUL: usize = 1 << 20;

/// The conversations whose agent runs, each with the bell that says something waits for it.
pub type Sessions = HashMap<ThreadId, Arc<Notify>>;

/// Something waits for the agent of a conversation: it is told now, and started if it has to be.
pub fn wake(app: &'static App, thread: ThreadId) {
    app.sessions.lock().entry(thread).or_insert_with(|| follow(app, thread, None)).notify_one();
}

/// Goes on with every agent the last core left, and with everything it had to tell them.
pub fn recover(app: &'static App, survivors: Vec<Status>) -> Result<()> {
    let mut survivors: HashMap<_, _> = survivors.into_iter().map(|status| (status.child, status)).collect();
    for run in app.read(|view| view.rows::<Run>("", []))? {
        match survivors.remove(&run.child) {
            Some(status) => drop(app.sessions.lock().insert(run.thread, follow(app, run.thread, Some((run, status))))),
            None => app.write(|tx| lost(tx, run.thread, "Boite was restarted, and the agent did not survive it."))?,
        }
    }
    survivors.into_keys().for_each(|child| app.host.discard(child));
    for thread in app.read(|view| view.all("SELECT DISTINCT thread FROM commands", [], |row| row.get(0)))? {
        wake(app, thread);
    }
    app.write(pump)
}

/// Starts the task of a conversation, which stays to see it end. Gives its bell, for the list of sessions: whoever
/// calls this holds its lock, so there never are two of them.
fn follow(app: &'static App, thread: ThreadId, left: Option<(Run, Status)>) -> Arc<Notify> {
    let bell = Arc::new(Notify::new());
    let hears = bell.clone();
    tokio::spawn(async move {
        // In a task of its own, so that a bug is an error in one conversation.
        let ended = tokio::spawn(serve(app, thread, hears, left)).await;
        let trouble = match ended {
            Ok(Ok(())) => None,
            Ok(Err(Error::Internal(error))) => {
                log!("{thread}: {error:?}");
                Some("Something went wrong in Boite. Try again.".to_string())
            }
            Ok(Err(error)) => Some(error.problem().message),
            Err(_) => Some("Something went wrong in Boite. Try again.".to_string()),
        };
        let closed = trouble.map_or(Ok(()), |trouble| app.write(|tx| lost(tx, thread, &trouble)));
        // What came as it left rang a bell nobody hears any more. From here on, it starts another agent by itself.
        app.sessions.lock().remove(&thread);
        match closed.and_then(|()| app.read(|view| waiting(view, thread))) {
            Ok(Some(_)) => wake(app, thread),
            Ok(None) => {}
            Err(error) => log!("{thread}: could not be closed: {error:?}"),
        }
    });
    bell
}

/// The agent of a conversation is gone, and did not say why.
fn lost(tx: &mut Tx, thread: ThreadId, why: &str) -> Result<()> {
    if let Some(mut run) = tx.find::<Run>(thread)? {
        let child = run.child;
        tx.then(move |app| app.host.discard(child));
        if let Some(turn) = run.turn {
            run.recall(tx)?;
            run.end(tx, turn, failed(why))?;
        }
        tx.remove::<Run>(thread)?;
        return Ok(());
    }
    // It did not even start.
    match active(tx, thread)?.first() {
        Some(turn) if turn.status == TurnStatus::Running => {
            finish(tx, turn.id, TurnStatus::Error, Some(why.into()), None)
        }
        _ => Ok(()),
    }
}

fn failed(why: &str) -> Outcome {
    Outcome::Failed { why: Failure::Other, message: why.into() }
}

/// The first thing that waits for the agent of a conversation, with its place.
fn waiting(db: &Db, thread: ThreadId) -> Result<Option<Command>> {
    let data = db.one::<String>("SELECT data FROM commands WHERE thread = ?1 ORDER BY seq LIMIT 1", [thread])?;
    Ok(data.map(|data| serde_json::from_str(&data)).transpose()?)
}

/// What the running turn of a conversation wants its agent started with.
fn wanted(view: &View, thread: ThreadId) -> Result<(Protocol, Session, Env)> {
    let thread = view.get::<Thread>(thread)?;
    let turn = active(view, thread.id)?.into_iter().next();
    let Some(Turn { execution, .. }) = turn else { return Err(Error::missing("turn in conversation", thread.id)) };
    let provider = view.app.providers.get(&execution.provider_id)?;
    let account = view.get::<Account>(execution.account_id)?;
    let (protocol, program) = provider.runnable()?;
    let session = Session {
        program: program.into(),
        args: provider.args.clone(),
        cwd: thread.cwd,
        model: execution.model,
        effort: execution.effort,
        speed: execution.speed,
        permission_mode: execution.permission_mode,
        resume: thread.session_id,
        resume_at: thread.session_resume_at,
        home: account.isolation_dir.clone(),
        instructions: String::new(),
    };
    Ok((protocol, session, provider.env(account.isolation_dir.as_deref())))
}

async fn serve(app: &'static App, thread: ThreadId, bell: Arc<Notify>, left: Option<(Run, Status)>) -> Result<()> {
    let mut agent = match left {
        Some((run, status)) => Agent::adopt(app, run, status)?,
        None => match Agent::start(app, thread)? {
            Some(agent) => agent,
            None => return Ok(()),
        },
    };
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

struct Agent {
    app: &'static App,
    run: Run,
    child: Child,
    codec: Box<dyn Codec>,
    /// Output that is not a whole line yet.
    line: BytesMut,
    /// The end of what it said on its error stream.
    complaint: String,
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
    /// Starts a process for what waits, unless nothing does.
    fn start(app: &'static App, thread: ThreadId) -> Result<Option<Self>> {
        // Anything but a prompt is for an agent that is already gone.
        app.write(|tx| {
            tx.execute("DELETE FROM commands WHERE thread = ?1 AND data NOT LIKE '{\"Prompt\"%'", [thread])
        })?;
        if app.read(|view| waiting(view, thread))?.is_none() {
            return Ok(None);
        }
        let (protocol, session, env) = app.read(|view| wanted(view, thread))?;
        let mut out = Out::default();
        let codec = protocol.open(&session, &mut out);
        let launch = protocol.launch(&session);
        let spec = Spec {
            program: launch.program,
            args: launch.args,
            env: [env, launch.env].concat(),
            cwd: session.cwd.clone(),
        };
        let id = Host::new_child()?;
        let run = Run::new(thread, id, protocol, session, codec.save());
        // The journal knows the process before there is one, so no core can lose sight of it.
        app.write(|tx| tx.put(&run))?;
        let mut agent = Self::new(app, run, app.host.spawn(id, spec), codec);
        agent.commit(out, |_, _| Ok(()))?;
        Ok(Some(agent))
    }

    /// Takes back a process the last core started.
    fn adopt(app: &'static App, mut run: Run, status: Status) -> Result<Self> {
        let codec = run.protocol.resume(take(&mut run.codec))?;
        app.write(|tx| run.recall(tx))?;
        let mut child = app.host.adopt(run.child, run.read, status.received);
        let missing = run.written.saturating_sub(status.received) as usize;
        child.write(run.unsure[run.unsure.len().saturating_sub(missing)..].to_string());
        let mut agent = Self::new(app, run, child, codec);
        agent.acked = agent.run.read;
        Ok(agent)
    }

    fn new(app: &'static App, run: Run, child: Child, codec: Box<dyn Codec>) -> Self {
        Self {
            app,
            run,
            child,
            codec,
            line: BytesMut::new(),
            complaint: String::new(),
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
        let thread = self.run.thread;
        let waiting = self.app.read(|view| {
            let sql = "SELECT seq, data FROM commands WHERE thread = ?1 ORDER BY seq";
            view.all(sql, [thread], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))
        })?;
        let (mut out, mut told) = (Out::default(), 0);
        for (seq, data) in waiting {
            let command = serde_json::from_str(&data)?;
            match &command {
                Command::Prompt(_) => {
                    if self.closed || !self.fits()? {
                        // Another process will have it.
                        self.close();
                        break;
                    }
                    self.run.turn = self.app.read(|view| active(view, thread))?.first().map(|turn| turn.id);
                    self.close_at = None;
                }
                Command::Interrupt => {
                    self.run.interrupted = true;
                    self.kill_at = Some(Instant::now() + PATIENCE);
                }
                _ => {}
            }
            self.codec.command(command, &mut out);
            told = seq;
        }
        if told > 0 {
            self.commit(out, |_, tx| {
                tx.execute("DELETE FROM commands WHERE thread = ?1 AND seq <= ?2", (thread, told)).map(drop)
            })?;
        }
        Ok(())
    }

    /// Whether the agent runs the way the turn that waits wants it to.
    fn fits(&self) -> Result<bool> {
        let (protocol, session, _) = self.app.read(|view| wanted(view, self.run.thread))?;
        Ok(protocol == self.run.protocol && Session { resume: None, resume_at: None, ..session } == self.run.session)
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
                self.complaint += &String::from_utf8_lossy(&bytes);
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
        while let Some(end) = self.line[..self.line.len().min(MOUTHFUL)].iter().rposition(|byte| *byte == b'\n') {
            let lines = self.line.split_to(end + 1).freeze();
            self.read(&lines)?;
        }
        if self.line.len() < MOUTHFUL {
            return Ok(());
        }
        // One line longer than a mouthful. The host holds only so much of it before the agent has to wait.
        match self.line.iter().position(|byte| *byte == b'\n') {
            Some(end) => {
                let line = self.line.split_to(end + 1).freeze();
                self.read(&line)?;
                self.digest()
            }
            None if self.line.len() >= host::AHEAD => {
                Err(Error::Refused("The agent wrote a line that never ends.".into()))
            }
            None => Ok(()),
        }
    }

    /// Has the codec read some lines, and does what they say.
    fn read(&mut self, lines: &Bytes) -> Result<()> {
        let mut out = Out::default();
        for line in lines.split(|byte| *byte == b'\n').filter(|line| !line.is_empty()) {
            self.codec.line(&String::from_utf8_lossy(line), &mut out);
        }
        self.run.read += lines.len() as u64;
        self.commit(out, |_, _| Ok(()))
    }

    /// Makes what the codec answered true: in the journal, for the clients, then for the agent.
    fn commit(&mut self, out: Out, also: impl FnOnce(&mut Run, &mut Tx) -> Result<()>) -> Result<()> {
        let Out { events, stdin } = out;
        let Self { run, codec, .. } = self;
        run.written += stdin.len() as u64;
        run.unsure += &stdin;
        // Text that only grows is not worth a write: the host still has it, and a core that restarts reads it again.
        let far = run.read - self.acked > host::AHEAD as u64 / 4;
        let saved = self.app.write(|tx| {
            also(run, tx)?;
            events.into_iter().try_for_each(|event| run.apply(tx, event))?;
            let save = tx.wrote || far || !stdin.is_empty();
            if save {
                run.codec = codec.save();
                tx.put(run)?;
            }
            Ok(save)
        })?;
        if !stdin.is_empty() {
            self.child.write(stdin);
        }
        if saved {
            self.acked = self.run.read;
            self.child.ack(self.acked);
        }
        self.settle()
    }

    /// What the end of a turn changes for the process, and what its calls have to show.
    fn settle(&mut self) -> Result<()> {
        let now = Instant::now();
        if self.run.has_unseen() {
            self.show_at.get_or_insert(now + GLANCE);
        }
        if self.run.turn.is_none() && !self.closed && self.close_at.is_none() {
            self.kill_at = None;
            let minutes = self.app.read(|view| settings(view))?.warm_process_minutes;
            self.close_at = Some(now + Duration::from_secs(60 * u64::from(minutes)));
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
            Due::Close => self.close(),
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
        let complaint = self.complaint.trim();
        self.app.write(|tx| {
            if let Some(turn) = self.run.turn {
                let how = match (exit.code, exit.signal) {
                    (Some(code), _) => format!("code {code}"),
                    (None, Some(signal)) => format!("signal {signal}"),
                    (None, None) => "no code".into(),
                };
                let why = if complaint.is_empty() {
                    format!("The agent ended before its answer did, with {how}.")
                } else {
                    format!("The agent ended with {how}: {complaint}")
                };
                self.run.end(tx, turn, failed(&why))?;
            }
            tx.remove::<Run>(self.run.thread).map(drop)
        })?;
        self.child.forget();
        Ok(())
    }
}
