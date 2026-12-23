//! An agent process: what it is started with, what it is told, and what is made of its output.

use super::{OPENING, beginning, is_waiting, over::note_files, retell, wanted};
use crate::{
    App, accounts,
    agent::{self, door},
    attachments, background,
    disk::write_all,
    drafts,
    error::{Error, Result},
    logs::story,
    memory, moves, plugins, processes, protected,
    providers::{dsh, updates},
    secrets::mask::Mask,
    settings::settings,
    store::Tx,
    turns::{active, alone::slip_letters, left, live, pause, run::Run, work_replaced},
    words,
};
use agents::{Codec, Command, Event, Out, Protocol, TOKEN};
use api::{ThreadId, threads::Thread, turns::ToolCompleted};
use bytes::{Bytes, BytesMut};
use host::{Child, Exit, Host, Output, Spec, Status};
use std::mem::{replace, take};
use tokio::time::Instant;

/// Lines read in one change, so that the others do not wait behind a long replay.
const MOUTHFUL: usize = 1 << 20;
const STEER: &str = "data LIKE '{\"Steer\"%'";

pub struct Agent {
    pub app: &'static App,
    pub run: Run,
    pub child: Child,
    /// What it speaks to this core with.
    token: String,
    /// Its process, once there is one, and until then the program and all it is started with.
    pub(super) process: Result<u32, (String, String)>,
    pub(super) codec: Box<dyn Codec>,
    /// Output that is not a whole line yet.
    pub(super) line: BytesMut,
    /// How much of `line` is known to have no newline.
    scanned: usize,
    /// The end of what it said on its error stream.
    pub(super) complaint: String,
    pub(super) mask: Mask,
    /// How much of its output the host may forget.
    acked: u64,
    pub exit: Option<Exit>,
    /// When its output was last read.
    pub digested: Instant,
    pub show_at: Option<Instant>,
    pub close_at: Option<Instant>,
    /// What it has yet to answer before its first turn, and until when that is waited for.
    pub opening: Option<(String, Instant)>,
    pub kill_at: Option<Instant>,
    /// It had something running since its last answer, of which it may have to tell.
    pub lingers: bool,
    /// It was made ready for whoever has its conversation on a screen.
    pub is_ahead: bool,
    /// Its input is closed: it takes no other prompt.
    pub closed: bool,
}

impl Agent {
    /// Starts a process for the prompt that waits, or [ahead](ahead) of one that a person may write.
    pub fn start(app: &'static App, thread: ThreadId) -> Result<Option<Self>> {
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
            if !app.ahead.lock().take(thread) && first.is_none() {
                return Ok(None);
            }
            let about = tx.get::<Thread>(thread)?;
            if let Some(first) = first
                && about.is_private()
                && about.session_id.is_some()
            {
                retell(tx, thread, first)?;
            }
            let (protocol, session, env) = beginning(app, tx, thread, first)?;
            let codec = protocol.open(&session, &mut out);
            let child = Host::new_child()?;
            let token = door::open(tx, thread)?;
            let mut launch = protocol.launch(&session);
            launch.env.extend(env.iter().cloned());
            protected::dress(&session, protocol, &mut launch, &token)?;
            let spec = Spec {
                program: launch.program,
                args: launch.args,
                env: agent::env(app, thread, &token, launch.env)?,
                cwd: session.cwd.clone(),
                memory: memory::quota(&settings(tx)?),
                ..Spec::default()
            };
            let spec = match protocol {
                Protocol::Dsh => dsh::enclose(app, tx, &tx.get(thread)?, &session, spec)?,
                _ => spec,
            };
            write_all(&launch.files, |text| text.contains(TOKEN).then(|| text.replace(TOKEN, &token)))?;
            let codec_now = codec.save();
            let next = active(tx, thread)?.into_iter().next();
            let its = left::session(tx, &about, next.as_ref())?;
            let run = Run::new(&about, its.generation, child, (protocol, session, &env), codec_now);
            // The journal knows the process before there is one, so no core can lose sight of it.
            tx.put(&run)?;
            Ok(Some((run, codec, spec, token)))
        })?;
        let Some((run, codec, spec, token)) = started else { return Ok(None) };
        let line = [std::slice::from_ref(&spec.program), &spec.args].concat().join(" ");
        let process = Err((spec.program.clone(), line));
        // Its servers are there before it asks for them.
        app.mcp.begin(run.thread, spec.env.clone());
        let child = app.host.spawn(run.child, spec);
        let mut agent = Self::new(app, run, child, token, process, codec);
        agent.commit(|_, _, _| Ok(out))?;
        Ok(Some(agent))
    }

    /// The servers of a process that the last core started. It may ask one before anybody follows it again.
    pub fn has_servers(app: &'static App, run: &Run) -> Result<()> {
        let own = run.protocol.launch(&run.session).env;
        let token = app.write(|tx| door::open(tx, run.thread))?;
        app.mcp.begin(run.thread, agent::env(app, run.thread, &token, own)?);
        Ok(())
    }

    /// Takes back a process the last core started.
    pub fn adopt(app: &'static App, mut run: Run, status: Status) -> Result<Self> {
        let codec = run.protocol.resume(take(&mut run.codec))?;
        let token = app.write(|tx| {
            run.recall(tx)?;
            door::open(tx, run.thread)
        })?;
        let mut child = app.host.adopt(run.child, run.read, status.received);
        let missing = run.written.saturating_sub(status.received) as usize;
        let unsaid = &run.unsure[run.unsure.len().saturating_sub(missing)..];
        child.write(unsaid.replace(TOKEN, &token));
        let mut agent = Self::new(app, run, child, token, Ok(status.pid), codec);
        agent.acked = agent.run.read;
        if status.closed {
            agent.close();
        }
        Ok(agent)
    }

    fn new(
        app: &'static App,
        run: Run,
        child: Child,
        token: String,
        process: Result<u32, (String, String)>,
        codec: Box<dyn Codec>,
    ) -> Self {
        Self {
            app,
            run,
            child,
            token,
            process,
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
            opening: None,
            kill_at: None,
            lingers: false,
            is_ahead: false,
            closed: false,
        }
    }

    /// Gives the agent what waits for it.
    pub fn hand_over(&mut self) -> Result<()> {
        self.give(false)
    }

    /// The same. A prompt goes to an agent that has not said yet whether it is [fit](Codec::is_fit) for it only when
    /// it says nothing more: its turn then ends as the agent does.
    pub(super) fn give(&mut self, is_last: bool) -> Result<()> {
        let (app, mut full) = (self.app, self.closed);
        self.commit(|run, codec, tx| {
            let mut out = Out::default();
            let thread = tx.get::<Thread>(run.thread)?;
            let next = active(tx, run.thread)?.into_iter().next();
            let its = left::session(tx, &thread, next.as_ref())?;
            let rests = run.turn.is_none() && run.background.is_empty();
            // Put away, without its folder, or gone back to before what this one knows. When its conversation went to
            // another folder, what it left running in this one goes on until that needs an agent.
            let is_old = run.turn.is_none() && its.generation != run.generation;
            if is_old && run.account != Some(thread.account_id) {
                // Nobody would hear how it went.
                background::cancel(tx, run.thread, &mut run.background)?;
            }
            let stays = !run.background.is_empty() && thread.cwd != run.session.cwd;
            full = full || thread.archived || moves::is_locked(&thread) || thread.worktree_removed.is_some();
            full = full || is_old && !stays;
            // The update waits for a turn that began before it, and only for so long for what was left running.
            let is_replaced = !full && run.turn.is_none() && updates::is_held(tx.app, &thread.provider_id);
            if is_replaced && !is_waiting(tx, run.thread)? {
                full = true;
                if !run.background.is_empty() {
                    background::replaced(tx, run.thread, &mut run.background)?;
                    work_replaced(tx, run.thread)?;
                }
            }
            full = full || rests && plugins::is_held(tx, tx.app, thread.account_id)?;
            // Turned off, or of an account that is gone.
            full = full || rests && !accounts::is_usable(tx, &thread)?;
            if rests && codec.is_fit() == Some(false) {
                full = true;
                if app.ahead.lock().shows(run.thread) {
                    app.ahead.lock().ask(run.thread);
                }
            }
            // What a person adds comes after what it is added to.
            let sql = format!("SELECT seq, data FROM ready WHERE thread = ?1 ORDER BY {STEER}, seq");
            let waiting = tx.all(&sql, [run.thread], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))?;
            for (seq, data) in waiting {
                let mut command = serde_json::from_str(&data)?;
                match &command {
                    Command::Prompt(_) | Command::Compact => {
                        full = full || is_old || !run.takes(codec, wanted(app, tx, run.thread)?, &mut out);
                        if full {
                            // Another process will have it.
                            break;
                        }
                        if codec.is_fit().is_none() && !is_last {
                            // It says soon whether it can have it.
                            break;
                        }
                        let turn = active(tx, run.thread)?.into_iter().next();
                        if let Some(turn) = &turn {
                            story::attempted(turn, &thread, serde_json::to_value(run.protocol)?);
                        }
                        run.takes_up(tx, turn.as_ref())?;
                    }
                    Command::Interrupt if run.turn.is_none() => {
                        // All it still has is what it left running, which goes with it.
                        full = true;
                        tx.execute("DELETE FROM commands WHERE seq = ?1", [seq])?;
                        background::cancel(tx, run.thread, &mut run.background)?;
                        run.jobs.clear();
                        continue;
                    }
                    Command::Interrupt => (run.interrupted, run.starts_over) = (true, false),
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
            if !full {
                live::follow(run, codec, tx, &mut out)?;
            }
            // Somebody has the conversation on a screen, and chose something else for it.
            if app.ahead.lock().take(run.thread) && run.turn.is_none() && run.background.is_empty() {
                full = full || !run.takes(codec, wanted(app, tx, run.thread)?, &mut out);
                if full {
                    app.ahead.lock().ask(run.thread);
                }
            }
            Ok(out)
        })?;
        if full {
            self.close();
        }
        Ok(())
    }

    pub async fn hear(&mut self, output: Output) -> Result<()> {
        match output {
            Output::Started { pid } => {
                if let Err((program, line)) = replace(&mut self.process, Ok(pid)) {
                    self.app.write(|tx| processes::begin(tx, self.run.thread, pid, program, line))?;
                }
            }
            Output::Wrote { bytes, received, .. } => {
                self.line.extend_from_slice(&bytes);
                let sure = self.run.unsure.len().saturating_sub(self.run.written.saturating_sub(received) as usize);
                self.run.unsure.drain(..sure);
                if self.line.len() > MOUTHFUL {
                    self.digest().await?;
                }
            }
            Output::Errors(bytes) => {
                self.complaint += &self.mask.over(&self.app.secrets.known, String::from_utf8_lossy(&bytes));
                words::keep_end(&mut self.complaint, 2048);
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
    pub async fn digest(&mut self) -> Result<()> {
        self.digested = Instant::now();
        let newline = |byte: &u8| *byte == b'\n';
        loop {
            let fresh = &self.line[self.scanned..];
            // As many lines as make a mouthful, or one that is longer by itself.
            let near = fresh[..fresh.len().min(MOUTHFUL)].iter().rposition(newline);
            let Some(end) = near.or_else(|| fresh.iter().position(newline)) else { break };
            let lines = self.line.split_to(self.scanned + end + 1).freeze();
            self.scanned = 0;
            self.read(&lines).await?;
        }
        self.scanned = self.line.len();
        // The host holds only so much before the agent has to wait, and it would wait for ever.
        if self.scanned > host::AHEAD / 2 {
            return Err(Error::Refused("The agent wrote a line that never ends.".into()));
        }
        Ok(())
    }

    /// Has the codec read some lines, and does what they say.
    pub(super) async fn read(&mut self, lines: &Bytes) -> Result<()> {
        let (mut out, known) = (Out::default(), &self.app.secrets.known);
        let was_unsure = self.codec.is_fit().is_none();
        for line in lines.split(|byte| *byte == b'\n').filter(|line| !line.is_empty()) {
            // Before anything reads it. What is cut between two lines is masked where the pieces come together.
            self.codec.line(&known.over(&String::from_utf8_lossy(line)), &mut out);
        }
        self.run.read += lines.len() as u64;
        if out.events.iter().any(|event| matches!(event, Event::Done(_))) {
            note_files(self.app, self.run.turn).await;
        }
        self.commit(|_, _, _| Ok(out))?;
        // What waited for its word is for it now, or for another one.
        if was_unsure && self.codec.is_fit().is_some() { self.hand_over() } else { Ok(()) }
    }

    /// Makes what the codec answers true: in the journal, for the clients, then for the agent.
    pub(super) fn commit(&mut self, ask: impl FnOnce(&mut Run, &mut dyn Codec, &mut Tx) -> Result<Out>) -> Result<()> {
        let (app, acked) = (self.app, self.acked);
        let Self { run, codec, .. } = self;
        let (saved, stdin) = app.write(|tx| {
            let Out { events, mut stdin } = ask(run, &mut **codec, tx)?;
            events.into_iter().try_for_each(|event| run.apply(tx, event))?;
            if take(&mut run.unwanted) {
                let mut out = Out::default();
                codec.command(Command::Interrupt, &mut out);
                stdin += &out.stdin;
            }
            if let Some(boundary) = run.between.take()
                && let Some(turn_id) = run.turn
            {
                tx.emit(&ToolCompleted { thread_id: run.thread, turn_id, boundary });
                let goes_on = !run.interrupted;
                if goes_on && !run.is_calling() && pause::begin(tx, turn_id)? {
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
            self.child.write(stdin.replace(TOKEN, &self.token));
        }
        if saved {
            self.acked = self.run.read;
            self.child.ack(self.acked);
        }
        self.settle()
    }
}
