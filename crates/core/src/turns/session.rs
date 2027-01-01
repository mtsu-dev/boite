//! A conversation with an agent that runs: one task each, for as long as its process lives.
//!
//! It takes what the core [left](super::tell) for the agent, has the codec put it in the agent's words, and does the
//! same the other way with what the agent writes. The journal hears of everything first: whatever moment the core
//! stops at, the [next one](super::restart) goes on from there.

pub(super) mod agent;
mod due;
pub mod look;
mod over;
pub mod prepared;

use super::{
    Turn, active, comeback, copies,
    ends::{Again, End, end},
    execution, left, opening, pause,
    resume::lose_session,
    run::Run,
    running, stop_all, work_lost,
};
use crate::{
    App, accounts, attachments, background,
    error::{Error, Result, log},
    guide, mcp, messages, mochis, opencode, protected,
    providers::{self, acp, claude, codex, dsh, pi},
    server::Ending,
    store::{Db, Tx},
};
use agent::Agent;
use agents::{Command, Env, Prompt, Protocol, Session};
use anyhow::anyhow;
use api::{
    ThreadId, TurnId,
    accounts::Account,
    threads::{BackgroundEnd, Thread},
    turns::{Execution, TurnStatus},
};
use due::Due;
use futures_util::FutureExt;
use host::{Output, Status, task::Task};
use std::{
    collections::HashMap,
    mem::take,
    panic::AssertUnwindSafe,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::{
    sync::Notify,
    time::{Instant, sleep_until, timeout_at},
};

/// What an agent writes within this is one change: a screen shows no more.
const FRAME: Duration = Duration::from_millis(16);
/// What is told to an agent at rest: it opens a turn, and starts a process if there is none.
const OPENING: &str = "(data LIKE '{\"Prompt\"%' OR data = '\"Compact\"')";

/// The conversations whose agent runs.
pub type Sessions = HashMap<ThreadId, Followed>;

/// The task of a conversation, and the bell that says something waits for its agent.
pub struct Followed {
    bell: Arc<Notify>,
    /// Another agent may have the conversation from here on.
    is_left: Arc<AtomicBool>,
    task: Task<()>,
}

impl Followed {
    /// Nobody listens to the agent any more. The next core will.
    pub fn leave(self) {
        self.is_left.store(true, Relaxed);
        // It ends where it next waits for something, which is not at once.
        self.task.abort();
    }

    /// The agent ends with this core, once it was heard out.
    pub async fn finish(&mut self) {
        self.bell.notify_one();
        let _ = (&mut self.task).await;
    }
}

/// Whether the agents end with this core.
fn ends_them(app: &App) -> bool {
    app.ending.borrow().is_some_and(Ending::is_whole)
}

/// Something waits for the agent of a conversation: it is told now, and started if it has to be.
pub fn wake(app: &'static App, thread: ThreadId) {
    let mut sessions = app.sessions.lock();
    // No other agent starts. What waits is in the journal for the next core.
    if ends_them(app) {
        return;
    }
    sessions.entry(thread).or_insert_with(|| follow(app, thread, None)).bell.notify_one();
}

/// Has the agent of a conversation that changed look at it again, if there is one.
pub fn review(tx: &mut Tx, thread: ThreadId) {
    tx.then(move |app| {
        ring(app, thread);
    });
}

/// The same, now. Says whether there is one.
pub fn ring(app: &App, thread: ThreadId) -> bool {
    app.sessions.lock().get(&thread).inspect(|followed| followed.bell.notify_one()).is_some()
}

/// Ends at once whatever works in a conversation that goes away.
pub fn cut(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    stop_all(tx, thread)?;
    copies::forget(tx, thread, "the conversation is gone");
    if let Ok(Some(mut run)) = tx.find::<Run>(thread) {
        run.interrupted = true;
        background::cancel(tx, thread, &mut run.background)?;
        tx.put(&run)?;
    }
    // Its task first, or it would take the end of its process for an accident.
    tx.then(move |app| {
        part(app, thread);
        host::task::spawn(prepared::discard(app, thread));
    });
    lost(tx, thread, "This conversation was deleted.", Again::IfAsked)?;
    tx.execute("DELETE FROM commands WHERE thread = ?1", [thread]).map(drop)
}

/// Takes the agent of a conversation from its task, with the servers and the room that it had.
fn part(app: &App, thread: ThreadId) {
    let mut sessions = app.sessions.lock();
    if let Some(followed) = sessions.remove(&thread) {
        followed.leave();
        app.mcp.leave(thread);
    }
    app.protected.close(thread);
}

/// Ends the agent of a conversation at once, whatever it does, and its turn with the reason.
pub fn expel(app: &'static App, thread: ThreadId, why: &str) -> Result<()> {
    app.write(|tx| {
        // Its task first, as above. Nothing starts another one before its end is written.
        part(app, thread);
        lost(tx, thread, why, Again::IfAsked)
    })
}

/// Starts the task of a conversation, which stays to see it end. Whoever calls this holds the lock of the list of
/// sessions, so there never are two of them.
pub fn follow(app: &'static App, thread: ThreadId, left: Option<(Run, Status)>) -> Followed {
    let (bell, is_left) = (Arc::new(Notify::new()), Arc::new(AtomicBool::new(false)));
    let (hears, is_over) = (bell.clone(), is_left.clone());
    let task = host::task::spawn(async move {
        // A bug is an error in one conversation, not the end of its task.
        let ended = AssertUnwindSafe(serve(app, thread, &hears, &is_over, left)).catch_unwind().await;
        let ended = ended.unwrap_or_else(|_| Err(Error::Internal(anyhow!("a bug stopped it"))));
        let closed = ended.or_else(|error| {
            let why = error.problem().message;
            if let Error::Internal(error) = error {
                log!("{thread}: {error:?}");
            }
            // The turn that runs by now may be the one of the agent after it.
            app.write(|tx| if is_over.load(Relaxed) { Ok(()) } else { lost(tx, thread, &why, Again::AfterError) })
        });
        {
            let mut sessions = app.sessions.lock();
            if is_over.load(Relaxed) {
                return;
            }
            app.mcp.leave(thread);
            app.protected.close(thread);
            // What came as it left rang a bell nobody hears any more. From here on, it starts another agent by itself.
            sessions.remove(&thread);
        }
        let waits = closed.and_then(|()| app.read(|view| is_waiting(view, thread)));
        match waits.map(|waits| waits || app.ahead.lock().asks(thread)) {
            Ok(true) => wake(app, thread),
            Ok(false) => {}
            Err(error) => log!("{thread}: could not be closed: {error:?}"),
        }
    });
    Followed { bell, is_left, task }
}

/// The agent of a conversation is gone, and did not say why: its turn ends with the reason.
pub fn lost(tx: &mut Tx, thread: ThreadId, why: &str, again: Again) -> Result<()> {
    let cut = || End::Cut { why: why.into(), again };
    let running = running(tx, thread)?;
    let retries = tx.find::<Thread>(thread)?.is_some_and(|thread| thread.retry.is_some());
    let waits = retries || running.as_ref().map_or(Ok(false), |turn| pause::holds(tx, turn.id))?;
    match tx.find::<Run>(thread) {
        Ok(Some(mut run)) => {
            let left = background::names(&run.background);
            run.lose_work(tx, vec![], BackgroundEnd::CoreRestarted)?;
            if let Some(turn) = run.turn {
                run.catch_up(tx)?;
                run.recall(tx)?;
                run.end(tx, turn, cut())?;
            } else if matches!(again, Again::AfterCrash | Again::HandedOver(_)) && !left.is_empty() {
                work_lost(tx, thread, left)?;
            }
            tx.then(move |app| {
                app.host.discard(run.child);
                dsh::clear(&run);
            });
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

/// What an agent is started with, for the prompt at `first` or ahead of one. pi goes on only from where a conversation
/// ends, so one that goes back is copied up to there, or else told what was said. One that is held in is told as well
/// once its folder is another one: pi would begin an empty conversation there without a word.
fn beginning(app: &'static App, tx: &mut Tx, thread: ThreadId, first: Option<i64>) -> Result<(Protocol, Session, Env)> {
    let (protocol, mut session, env) = wanted(app, tx, thread)?;
    let is_pi = protocol == Protocol::Pi;
    let is_back = is_pi && session.resume_at.is_some();
    let is_away = is_pi && session.protected.is_some() && session.resume.is_some() && !pi::is_there(&session);
    // One that its conversation left stays as it is.
    let its = tx.get::<Thread>(thread)?;
    if !(is_back || is_away) || (&its.session_id, &its.session_resume_at) != (&session.resume, &session.resume_at) {
        return Ok((protocol, session, env));
    }
    let Some(copy) = pi::branch(&session)?.filter(|_| !is_away) else {
        match first {
            Some(first) => retell(tx, thread, first)?,
            None => lose_session(tx, thread)?,
        }
        return wanted(app, tx, thread);
    };
    (session.resume, session.resume_at) = (Some(copy.clone()), None);
    tx.edit(thread, |thread: &mut Thread| {
        (thread.session_id, thread.session_resume_at) = (Some(copy), None);
    })?;
    Ok((protocol, session, env))
}

/// What the running turn of a conversation wants its agent started with, or the next one.
pub(super) fn wanted(app: &'static App, db: &Db, thread: ThreadId) -> Result<(Protocol, Session, Env)> {
    let thread = db.get::<Thread>(thread)?;
    let turn = active(db, thread.id)?.into_iter().next();
    let its = left::session(db, &thread, turn.as_ref())?;
    let execution = turn.map_or_else(|| execution(&thread), |turn| turn.execution);
    outfit(app, db, thread, execution, (its.session, its.resume_at))
}

/// The same for what was chosen, whether the conversation is there or not, in the session it goes on from.
fn outfit(
    app: &'static App,
    db: &Db,
    thread: Thread,
    execution: Execution,
    (resume, resume_at): (Option<String>, Option<String>),
) -> Result<(Protocol, Session, Env)> {
    let account = db.get::<Account>(execution.account_id)?;
    let (private, instructions) = (thread.is_private(), guide::instructions(app, db, &thread)?);
    let (servers, mochi) = (mcp::entries(app, db, &thread)?, mochis::works_in(db, &thread)?);
    let mut session = Session {
        cwd: thread.cwd.clone(),
        model: execution.model,
        effort: execution.effort,
        speed: execution.speed,
        permission_mode: execution.permission_mode,
        resume,
        resume_at,
        instructions,
        private,
        context: thread.context_mode.clone(),
        mochi,
        servers,
        ..Session::default()
    };
    let provider = app.providers.get(&account.provider_id)?;
    if provider.protocol == Some(Protocol::Acp) {
        // Before what leads it, which reads its rules.
        acp::complete(app, db, &thread, &mut session)?;
    }
    let (protocol, mut session, mut env) = accounts::outfit(app, db, &account, session)?;
    session.servers.extend(mcp::own::entries(app, protocol, &session, &env));
    match protocol {
        Protocol::Claude => claude::complete(db, &thread, &mut session)?,
        Protocol::Codex => {
            codex::complete(db, &provider, &thread, &mut session, &mut env)?;
        }
        Protocol::Pi => pi::complete(app, db, &thread, &account, &mut session)?,
        Protocol::Dsh => {
            dsh::complete(app, db, &provider, &thread, &mut session)?;
        }
        Protocol::Muse => session.release = provider.version().map(Into::into),
        Protocol::Acp if provider.id == "opencode-v2" => opencode::set_apart(db, &thread, &session, &mut env)?,
        Protocol::Acp | Protocol::Echo => {}
    }
    // The last word: one that is held in has nothing of all that.
    protected::hold(app, db, &mut session, protocol, &thread)?;
    Ok((protocol, session, env))
}

/// What the last agent of an incognito conversation knew left with it. The prompt that waits for the next one, the
/// command at `place`, says it all again.
fn retell(tx: &mut Tx, thread: ThreadId, place: i64) -> Result<()> {
    lose_session(tx, thread)?;
    if let Some(turn) = active(tx, thread)?.into_iter().next() {
        let told = serde_json::to_string(&opening(tx, &turn)?)?;
        tx.execute("UPDATE commands SET data = ?2 WHERE seq = ?1", (place, told))?;
    }
    Ok(())
}

/// The last turn of a conversation that an agent received and stopped. There is hardly ever one.
const RECEIVED: &str = "SELECT id FROM turns INDEXED BY turns_received
    WHERE thread = ?1 AND data ->> '$.execution.queuedInputSession' IS NOT NULL ORDER BY queued DESC, rowid DESC LIMIT 1";

/// The agent that had received a turn it stopped for the next prompt is gone, and the one that takes this prompt, the
/// command at `place`, may not find that turn in its conversation. It is told of it again.
fn remind(tx: &mut Tx, thread: ThreadId, place: i64) -> Result<()> {
    let Some(received) = tx.one::<TurnId>(RECEIVED, [thread])? else { return Ok(()) };
    let Some(turn) = active(tx, thread)?.into_iter().next() else { return Ok(()) };
    let told = tx.one::<String>("SELECT data FROM commands WHERE seq = ?1", [place])?.unwrap_or_default();
    let Command::Prompt(prompt) = serde_json::from_str(&told)? else { return Ok(()) };
    let ((short, _), (whole, files)) =
        (messages::prompt(tx, turn.id, Some(received))?, messages::prompt(tx, turn.id, None)?);
    // It was written for no agent in particular, and tells it already.
    let is_told = short == whole || prompt.text.ends_with(&*whole);
    if let Some(start) = prompt.text.strip_suffix(&*short).filter(|_| !is_told) {
        let (text, earlier) = (format!("{start}{whole}"), prompt.earlier + files.len() - prompt.attachments.len());
        let attachments = attachments::for_agent(tx.app, tx, files)?;
        let told = Command::Prompt(Prompt { text, attachments, earlier, ..prompt });
        tx.execute("UPDATE commands SET data = ?2 WHERE seq = ?1", (place, serde_json::to_string(&told)?))?;
    }
    Ok(())
}

async fn serve(
    app: &'static App,
    thread: ThreadId,
    bell: &Notify,
    is_over: &AtomicBool,
    left: Option<(Run, Status)>,
) -> Result<()> {
    let agent = match left {
        Some((run, status)) => Some(Agent::adopt(app, run, status)?),
        None => {
            comeback::take_place(app, thread, bell).await;
            if ends_them(app) {
                return Ok(());
            }
            providers::known(app, thread).await?;
            Agent::start(app, thread, is_over)?
        }
    };
    let Some(mut agent) = agent else { return Ok(()) };
    agent.hand_over()?;
    let unread = take(&mut agent.unread);
    if !unread.is_empty() {
        for output in unread {
            agent.hear(output).await?;
        }
        agent.digest().await?;
    }
    while agent.exit.is_none() && !ends_them(app) {
        let (at, due) = agent.next_due();
        // One that is kept for no time ends with its turn, whatever it still writes.
        if matches!(due, Due::Close) && at <= Instant::now() {
            agent.act(due)?;
            continue;
        }
        tokio::select! {
            output = agent.child.next() => {
                let (at, mut next, mut waits) = (agent.digested + FRAME, Some(output), false);
                while let Some(output) = next {
                    // One that waits for an answer waits no longer than it has to.
                    waits |= asks(&output) || agent.line.starts_with(ASKS);
                    agent.hear(output).await?;
                    next = match agent.child.try_next() {
                        None if !waits && agent.exit.is_none() => timeout_at(at, agent.child.next()).await.ok(),
                        other => other,
                    };
                }
                agent.digest().await?;
            }
            () = bell.notified() => if !ends_them(app) { agent.hand_over()? },
            () = sleep_until(at) => agent.act(due)?,
        }
    }
    // The prompt it was started for says how it went, once its files have their copy.
    while !ends_them(app) && agent.codec.is_fit().is_none() && due::is_held(app, thread)? {
        bell.notified().await;
    }
    if ends_them(app) { agent.last_count().await } else { agent.leave().await }
}

/// How a line begins with which an agent asks something of this core.
const ASKS: &[u8] = b"{\"type\":\"control_request\"";

/// Whether an agent asks something of this core in what it wrote, and does nothing until it is answered.
fn asks(output: &Output) -> bool {
    let Output::Wrote { bytes, .. } = output else { return false };
    bytes.split(|byte| *byte == b'\n').any(|line| line.starts_with(ASKS))
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_agent_starts_without_a_look_at_every_turn() {
        let plan = crate::store::Db::empty().plan(super::RECEIVED);
        assert!(plan.contains("turns_received"), "{plan}");
    }
}
