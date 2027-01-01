//! An agent process: what it is started with, what it is told, and how it ends.

mod reading;

use super::{
    OPENING, beginning,
    due::GOES,
    is_waiting,
    prepared::{self, Begun},
    remind, retell, wanted,
};
use crate::{
    App, accounts,
    agent::{self, door},
    attachments, background,
    checkpoints::Copying,
    drafts,
    error::Result,
    logs::{pace, story},
    messages, moves, plugins, processes,
    providers::updates,
    secrets::mask::Mask,
    store::{Document, Tx},
    turns::{
        LEAVE, active, ahead,
        alone::slip_letters,
        copies::{self, Step},
        left, live,
        run::{Leaves, Run},
        work_replaced,
    },
    words,
};
use agents::{Codec, Command, Out, Prompt, TOKEN};
use api::{
    ThreadId, Time,
    threads::{Thread, ThreadStatus},
};
use bytes::BytesMut;
use host::{Child, Exit, Output, Status};
use std::{
    mem::{replace, take},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::Duration,
};
use tokio::time::Instant;

/// Lines read in one change, so that the others do not wait behind a long replay.
const MOUTHFUL: usize = 1 << 20;
const STEER: &str = "data LIKE '{\"Steer\"%'";
/// What an agent may be told now, as in the view `ready`, and what is held for one of these turns.
const READY: &str = "SELECT seq, data FROM commands AS told
                      WHERE thread = ?1 AND NOT EXISTS (SELECT 1 FROM commands
                                     WHERE thread = told.thread AND seq <= told.seq AND held IS NOT NULL
                                       AND held NOT IN (SELECT value FROM json_each(?2)))";

/// Whether an agent may have this while its files are copied: its calls wait then, but a command of its own may run
/// something without one.
fn may_go_ahead(codec: &dyn Codec, prompt: &Prompt) -> bool {
    codec.asks_first() && !messages::is_command(&prompt.text)
}

pub struct Agent {
    pub app: &'static App,
    pub run: Run,
    pub child: Child,
    /// What it speaks to this core with.
    token: String,
    /// Its process, once there is one, and until then the program and all it is started with.
    pub(super) process: Result<u32, (String, String)>,
    pub(super) codec: Box<dyn Codec>,
    /// What it said before anybody listened.
    pub unread: Vec<Output>,
    /// Output that is not a whole line yet.
    pub(super) line: BytesMut,
    /// How much of `line` is known to have no newline.
    scanned: usize,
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
    pub wake_at: Option<(u64, Instant)>,
    /// It had something running since its last answer, of which it may have to tell.
    pub lingers: bool,
    /// It was made ready for whoever has its conversation on a screen.
    pub is_ahead: bool,
    /// It had a turn.
    pub has_worked: bool,
    /// Its input is closed: it takes no other prompt.
    pub closed: bool,
}

impl Agent {
    /// Starts a process for the prompt that waits, or [ahead](ahead) of one that is held or that a person may write,
    /// unless one is there, or its conversation was taken from the task that asks.
    pub fn start(app: &'static App, thread: ThreadId, is_over: &AtomicBool) -> Result<Option<Self>> {
        let mut prepared = prepared::take_one(app, thread);
        let started = app.write(|tx| {
            if is_over.load(Relaxed) {
                return Ok(None);
            }
            // One that is held still finds its agent on the way.
            let opening =
                format!("SELECT seq, held IS NULL FROM commands WHERE thread = ?1 AND {OPENING} ORDER BY seq");
            let opening = tx.all(&opening, [thread], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, bool>(1)?)))?;
            let (first, is_free) = opening.first().copied().unzip();
            // Whatever comes before a prompt was for an agent that is already gone, but for the word of a person who
            // wanted nothing to go on.
            let stopped = "SELECT 1 FROM ready WHERE thread = ?1 AND seq < ?2 AND data = ?3";
            let is_stopped = tx.one::<i64>(stopped, (thread, first.unwrap_or(i64::MAX), LEAVE))?.is_some();
            if is_stopped {
                ahead::goes(tx, thread)?;
            }
            let gone = format!(
                "DELETE FROM commands
                  WHERE seq IN (SELECT seq FROM ready WHERE thread = ?1 AND seq < ?2 AND NOT {STEER})"
            );
            tx.execute(&gone, (thread, first.unwrap_or(i64::MAX)))?;
            if !ahead::is_due(app, tx, thread, is_stopped)? && is_free != Some(true) {
                return Ok(None);
            }
            let about = tx.get::<Thread>(thread)?;
            if let Some(first) = first
                && about.is_private()
                && about.session_id.is_some()
            {
                retell(tx, thread, first)?;
            } else if let Some(first) = first {
                remind(tx, thread, first)?;
            }
            let wanted = beginning(app, tx, thread, first)?;
            let mut begun = match prepared.take_if(|prepared| prepared.serves(app, &wanted)) {
                Some(prepared) => prepared.begun,
                None => Begun::new(app, tx, &tx.get(thread)?, &wanted)?,
            };
            let (about, next) = (tx.get(thread)?, active(tx, thread)?.into_iter().next());
            let its = left::session(tx, &about, next.as_ref())?;
            let (protocol, session, env) = wanted;
            let mut run = Run::new(&about, its.generation, begun.id, (protocol, session, &env), begun.codec.save());
            (run.written, run.unsure, run.read) = (begun.told.len() as u64, begun.told.clone(), begun.read);
            run.spoke = begun.spoke;
            run.outbound = Some(begun.outbound);
            // It will not say again what it said before it had a conversation.
            take(&mut begun.out.events).into_iter().try_for_each(|event| run.apply(tx, event))?;
            // The journal knows the process before there is one, so no core can lose sight of it.
            tx.put(&run)?;
            Ok(Some((run, begun)))
        });
        if let Some(prepared) = prepared {
            host::task::spawn(prepared.discard());
        }
        let Some((run, begun)) = started? else { return Ok(None) };
        pace::comes(thread, if begun.child.is_ok() { "ready" } else { "new" });
        pace::mark(thread, pace::Step::Dressed);
        // Its servers are there before it asks for them. One that was prepared may have them open.
        if begun.child.is_err() {
            app.mcp.begin(run.thread, begun.env);
        }
        let is_ahead = begun.child.is_ok();
        let child = begun.child.unwrap_or_else(|spec| app.host.spawn(run.child, spec));
        let mut agent = Self::new(app, run, child, begun.token, Err(begun.program), begun.codec);
        // Its turn may be over before a screen says that it shows the conversation.
        agent.is_ahead = is_ahead;
        (agent.unread, agent.line) = (begun.said, begun.line);
        agent.commit(|_, _, _| Ok(begun.out))?;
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
        let codec = run.protocol.resume(&run.codec)?;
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
            unread: vec![],
            line: BytesMut::new(),
            scanned: 0,
            mask: Mask::default(),
            acked: 0,
            exit: None,
            digested: Instant::now(),
            show_at: None,
            close_at: None,
            opening: None,
            kill_at: None,
            wake_at: None,
            lingers: false,
            is_ahead: false,
            has_worked: false,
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
        let (app, is_leaving, mut full, mut goes) = (self.app, self.closed, self.closed, None);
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
                if run.leaves != Leaves::Stopped && app.ahead.lock().shows(run.thread) {
                    app.ahead.lock().ask(run.thread);
                }
            }
            if let Some(turn) = run.turn.filter(|_| codec.is_between() && !full && !run.is_deaf)
                && !run.interrupted
                && !run.swaps
            {
                drafts::join(tx, turn, codec.says_taken())?;
            }
            // What a person adds comes after what it is added to.
            let copying = Copying::of(tx, run.thread)?;
            let is_copying = !copying.is_empty();
            if is_copying && codec.asks_first() {
                codec.holds_calls();
            } else if codec.is_holding() {
                codec.frees_calls(&mut out);
            }
            if run.turn.is_some() && codec.steers() && codec.lets_in() && thread.status == ThreadStatus::Waiting {
                codec.makes_room(false, true, &mut out);
            }
            let sql = format!("{READY} ORDER BY {STEER}, seq");
            let waiting = tx.all(&sql, (run.thread, serde_json::to_string(&copying)?), |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?;
            for (seq, data) in waiting {
                if data == LEAVE {
                    if run.turn.is_none() {
                        // One that only starts has nothing to save, and one that leaves already keeps its time.
                        full = true;
                        goes = if codec.hears() { (!is_leaving).then_some(GOES) } else { Some(Duration::ZERO) };
                        run.goes(tx)?;
                    }
                    continue;
                }
                let mut command = serde_json::from_str(&data)?;
                match &command {
                    Command::Prompt(_) | Command::Compact => {
                        full = full || is_old || codec.is_spent();
                        full = full || !run.takes(codec, wanted(app, tx, run.thread)?, host::outbound, &mut out);
                        if full {
                            // Another process will have it.
                            break;
                        }
                        if codec.is_fit().is_none() && !is_last {
                            // It says soon whether it can have it.
                            break;
                        }
                        if is_copying && !matches!(&command, Command::Prompt(prompt) if may_go_ahead(codec, prompt)) {
                            break;
                        }
                        let turn = active(tx, run.thread)?.into_iter().next();
                        if let Some(turn) = &turn {
                            story::attempted(turn, &thread, api::to_value(&run.protocol)?);
                        }
                        run.takes_up(tx, turn.as_ref())?;
                        pace::mark(run.thread, pace::Step::Told);
                    }
                    // Its turn was over first.
                    Command::Interrupt if run.turn.is_none() => {
                        tx.execute("DELETE FROM commands WHERE seq = ?1", [seq])?;
                        continue;
                    }
                    Command::Interrupt => {
                        (run.interrupted, run.starts_over, run.swaps) = (true, false, false);
                    }
                    // It stays, for the turn or for the next, or for the copy where the turn goes on.
                    Command::Steer(_) if run.turn.is_none() || run.swaps || !codec.steers() => continue,
                    Command::Steer(prompt) if run.is_deaf && prompt.added.is_some() => continue,
                    Command::Steer(prompt) if is_copying && !may_go_ahead(codec, prompt) => continue,
                    Command::Steer(_) | Command::Answer { .. } => {}
                }
                if let Command::Prompt(prompt) | Command::Steer(prompt) = &mut command {
                    attachments::load(prompt, codec.widest())?;
                }
                codec.command(command, &mut out);
                tx.execute("DELETE FROM commands WHERE seq = ?1", [seq])?;
            }
            if let Some(turn) = run.turn.filter(|_| codec.steers() && !full && !run.interrupted && !run.swaps)
                && let Some(letters) = slip_letters(tx, &thread, turn)?
            {
                codec.command(letters, &mut out);
            }
            if !full {
                live::follow(run, codec, tx, &mut out)?;
                step(run, codec, tx, &mut out)?;
            }
            if let Some(turn) = run.turn.filter(|_| codec.steers() && codec.lets_in()) {
                let asked = tx.get::<Thread>(run.thread)?.status == ThreadStatus::Waiting;
                let waits = !asked
                    && !full
                    && !run.is_deaf
                    && !run.interrupted
                    && !run.swaps
                    && !codec.is_between()
                    && drafts::may_join(tx, turn)?;
                codec.makes_room(waits, asked, &mut out);
            }
            if codec.is_between() && codec.stands().is_none() && codec.waits().is_none() {
                // It has all that was added.
                codec.goes_on(false, &mut out);
            }
            // Somebody has the conversation on a screen, and chose something else for it.
            if app.ahead.lock().take(run.thread) && run.turn.is_none() && run.background.is_empty() {
                full = full || !run.takes(codec, wanted(app, tx, run.thread)?, host::outbound, &mut out);
                if full {
                    app.ahead.lock().ask(run.thread);
                }
            }
            Ok(out)
        })?;
        if full {
            self.close();
        }
        if let Some(limit) = goes {
            self.kill_at = Some(Instant::now() + limit);
        }
        Ok(())
    }

    /// Tells the codec that it waited as long as it wanted.
    pub fn wake(&mut self) -> Result<()> {
        self.commit(|_, codec, _| {
            let mut out = Out::default();
            codec.woken(&mut out);
            Ok(out)
        })
    }

    pub async fn hear(&mut self, output: Output) -> Result<()> {
        match output {
            Output::Started { pid } => {
                pace::mark(self.run.thread, pace::Step::Process);
                if let Err((program, line)) = replace(&mut self.process, Ok(pid)) {
                    self.run.change(self.app, |run, tx| processes::begin(tx, run.thread, pid, program, line))?;
                }
            }
            Output::Wrote { bytes, received, .. } => {
                pace::mark(self.run.thread, pace::Step::Line);
                self.run.spoke.get_or_insert_with(Time::now);
                self.line.extend_from_slice(&bytes);
                let sure = self.run.unsure.len().saturating_sub(self.run.written.saturating_sub(received) as usize);
                self.run.unsure.drain(..sure);
                if self.line.len() > MOUTHFUL {
                    self.digest().await?;
                }
            }
            Output::Errors(bytes) => {
                self.run.complaint += &self.mask.over(&self.app.secrets.known, String::from_utf8_lossy(&bytes));
                words::keep_end(&mut self.run.complaint, 2048);
            }
            Output::Exited(exit) => self.exit = Some(exit),
            Output::Lost(why) => {
                self.run.complaint = why;
                self.exit = Some(Exit::default());
            }
        }
        Ok(())
    }
}

/// Its agent waits between two requests to hear where its turn goes on.
fn step(run: &mut Run, codec: &mut dyn Codec, tx: &mut Tx, out: &mut Out) -> Result<()> {
    let Some((stand, turn)) = codec.stands().zip(run.turn.filter(|_| !run.interrupted)) else { return Ok(()) };
    let turn = tx.get(turn)?;
    match copies::step(tx, run, &turn, stand)? {
        Step::Waits => {}
        step => {
            run.swaps = step == Step::Swaps;
            codec.goes_on(run.swaps, out);
        }
    }
    Ok(())
}
