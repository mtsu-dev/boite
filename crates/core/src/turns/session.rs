//! A conversation with an agent that runs: one task each, for as long as its process lives.
//!
//! It takes what the core [left](super::tell) for the agent, has the codec put it in the agent's words, and does the
//! same the other way with what the agent writes. The journal hears of everything first: whatever moment the core
//! stops at, the [next one](super::restart) goes on from there.

pub(super) mod agent;
mod due;
pub mod look;
mod over;

use super::{
    Turn, active, compact,
    ends::{Again, End, end},
    execution, left, opening, pause,
    resume::lose_session,
    run::Run,
    running, stop_all, work_lost,
};
use crate::{
    App, accounts, attachments, background,
    error::{Error, Result, log},
    guide, mcp, messages, mochis, opencode,
    settings::settings,
    store::{Db, Tx},
    team, worktrees,
};
use agent::Agent;
use agents::{Command, Env, Prompt, Protocol, Session};
use anyhow::anyhow;
use api::{
    ThreadId, TurnId,
    accounts::Account,
    threads::{BackgroundEnd, PermissionMode, Thread},
    turns::TurnStatus,
};
use futures_util::FutureExt;
use host::Status;
use std::{collections::HashMap, panic::AssertUnwindSafe, path::Path, sync::Arc, time::Duration};
use tokio::{sync::Notify, task::AbortHandle, time::sleep_until};

/// What an agent writes within this is one change: a screen shows no more.
const FRAME: Duration = Duration::from_millis(16);
/// What is told to an agent at rest: it opens a turn, and starts a process if there is none.
const OPENING: &str = "(data LIKE '{\"Prompt\"%' OR data = '\"Compact\"')";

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
    if let Ok(Some(mut run)) = tx.find::<Run>(thread) {
        run.interrupted = true;
        background::cancel(tx, thread, &mut run.background)?;
        tx.put(&run)?;
    }
    // Its task first, or it would take the end of its process for an accident.
    tx.then(move |app| {
        if let Some(followed) = app.sessions.lock().remove(&thread) {
            followed.leave();
            app.mcp.leave(thread);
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
            app.write(|tx| lost(tx, thread, &why, Again::AfterError))
        });
        app.mcp.leave(thread);
        // What came as it left rang a bell nobody hears any more. From here on, it starts another agent by itself.
        app.sessions.lock().remove(&thread);
        let waits = closed.and_then(|()| app.read(|view| is_waiting(view, thread)));
        match waits.map(|waits| waits || app.ahead.lock().asks(thread)) {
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
    let running = running(tx, thread)?;
    let retries = tx.find::<Thread>(thread)?.is_some_and(|thread| thread.retry.is_some());
    let waits = retries || running.as_ref().map_or(Ok(false), |turn| pause::holds(tx, turn.id))?;
    match tx.find::<Run>(thread) {
        Ok(Some(mut run)) => {
            let child = run.child;
            tx.then(move |app| app.host.discard(child));
            let left = background::names(&run.background);
            run.lose_work(tx, BackgroundEnd::CoreRestarted)?;
            if let Some(turn) = run.turn {
                run.recall(tx)?;
                run.end(tx, turn, cut())?;
            } else if again == Again::AfterCrash && !left.is_empty() {
                work_lost(tx, thread, left)?;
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

/// What the running turn of a conversation wants its agent started with, or the next one.
fn wanted(app: &'static App, db: &Db, thread: ThreadId) -> Result<(Protocol, Session, Env)> {
    let thread = db.get::<Thread>(thread)?;
    let turn = active(db, thread.id)?.into_iter().next();
    let its = left::session(db, &thread, turn.as_ref())?;
    let execution = turn.map_or_else(|| execution(&thread), |turn| turn.execution);
    let account = db.get::<Account>(execution.account_id)?;
    let (private, instructions) = (thread.is_private(), guide::instructions(app, db, &thread)?);
    let (servers, mochi) = (mcp::entries(app, db, &thread)?, mochis::works_in(db, &thread)?);
    let summary = compact::in_words(app, db, &thread)?;
    let (seated, is_plan) = (thread.council_id.is_some(), execution.permission_mode == PermissionMode::Plan);
    let settings = settings(db)?;
    // A person goes on with it, and neither another agent nor a routine.
    let is_led = !team::is_child(db, &thread)? && thread.agent_session_id.is_none();
    let attaches = is_led && !private && guide::tells_of_pictures(db, &thread)?;
    let repeated = worktrees::repeated(Path::new(&thread.cwd));
    let (rule, summary_focus, compacts_beside) = compact::rules(db, &thread)?;
    let session = Session {
        cwd: thread.cwd.clone(),
        model: execution.model,
        effort: execution.effort,
        speed: execution.speed,
        permission_mode: execution.permission_mode,
        resume: its.session,
        resume_at: its.resume_at,
        instructions,
        private,
        context: thread.context_mode.clone(),
        mochi,
        servers,
        strict: seated && is_plan,
        spent: spent(db, thread.id, thread.session_generation)?,
        summary,
        title: thread.title.trim().into(),
        repeated,
        suggests: settings.prompt_suggestions && is_led,
        sums_up: settings.tool_summaries,
        attaches,
        is_brief: settings.short_answers,
        compact_at: rule.and_then(|rule| rule.tokens).map(|limit| u64::from(limit.0)),
        compacts_beside,
        summary_focus,
        ..Session::default()
    };
    let (protocol, mut session, mut env) = accounts::outfit(app, db, &account, session)?;
    session.servers.extend(mcp::own::entries(app, protocol, &session));
    if account.provider_id == "opencode-v2" {
        opencode::set_apart(db, &thread, &session, &mut env)?;
    }
    Ok((protocol, session, env))
}

/// What the agent's conversation cost so far in dollars.
fn spent(db: &Db, thread: ThreadId, generation: u64) -> Result<Option<f64>> {
    let sql = "SELECT sum(cost) FROM turns WHERE thread = ?1 AND data ->> '$.execution.sessionGeneration' = ?2";
    Ok(db.one::<Option<f64>>(sql, (thread, generation.cast_signed()))?.flatten())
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

/// The agent that had received a turn it stopped for the next prompt is gone, and the one that takes this prompt, the
/// command at `place`, may not find that turn in its conversation. It is told of it again.
fn remind(tx: &mut Tx, thread: ThreadId, place: i64) -> Result<()> {
    let received = "SELECT id FROM turns WHERE thread = ?1 AND data ->> '$.execution.queuedInputSession' IS NOT NULL
                    ORDER BY queued DESC, rowid DESC LIMIT 1";
    let Some(received) = tx.one::<TurnId>(received, [thread])? else { return Ok(()) };
    let Some(turn) = active(tx, thread)?.into_iter().next() else { return Ok(()) };
    let told = tx.one::<String>("SELECT data FROM commands WHERE seq = ?1", [place])?.unwrap_or_default();
    let Command::Prompt(prompt) = serde_json::from_str(&told)? else { return Ok(()) };
    let ((short, _), (whole, files)) =
        (messages::prompt(tx, turn.id, Some(received))?, messages::prompt(tx, turn.id, None)?);
    // It was written for no agent in particular, and tells it already.
    let is_told = short == whole || prompt.text.ends_with(&*whole);
    if let Some(start) = prompt.text.strip_suffix(&*short).filter(|_| !is_told) {
        let attachments = attachments::for_agent(tx.app, tx, files)?;
        let told = Command::Prompt(Prompt { text: format!("{start}{whole}"), attachments, ..prompt });
        tx.execute("UPDATE commands SET data = ?2 WHERE seq = ?1", (place, serde_json::to_string(&told)?))?;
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
                agent.hear(output).await?;
                while let Some(output) = agent.child.try_next() {
                    agent.hear(output).await?;
                }
                agent.digest().await?;
            }
            () = bell.notified() => agent.hand_over()?,
            () = sleep_until(at) => agent.act(due)?,
        }
    }
    agent.leave().await
}
