//! Beginning a turn once its conversation is free, and what its agent is told first.

use super::{
    Turn, active,
    ends::{Again, End, end},
    resume, review, run, session, switched,
};
use crate::{
    App, agent,
    attachments::for_agent,
    background, browser, checkpoints, drafts,
    error::{Result, log},
    guide,
    import::is_coming,
    letters, messages, mochis, moves, plugins,
    providers::updates,
    secrets::pastes,
    store::Tx,
    tasks, workflows, worktrees,
};
use agents::{Command, Prompt};
use api::{
    ThreadId, TurnId,
    threads::{Phase, Thread, ThreadStatus},
    turns::{Operation, Started, TurnStatus},
};

/// Begins the next turn of a conversation, unless one still runs, its agent or Boite is being updated, or what was said
/// in it before is still to come. When there is none, what a person queued makes one.
pub fn pump(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    if tx.app.update.is_near() || moves::is_held(tx, thread)? || is_coming(tx, thread)? {
        return Ok(());
    }
    let turns = active(tx, thread)?;
    match turns.iter().find(|turn| turn.queue_hold.is_none()) {
        Some(turn) if turn.status == TurnStatus::Queued => {
            let of = &turn.execution;
            if updates::is_held(tx.app, &of.provider_id) || plugins::is_held(tx, tx.app, of.account_id)? {
                return Ok(());
            }
            begin(tx, turn.id)
        }
        None if turns.is_empty() => drafts::next(tx, thread),
        _ => Ok(()),
    }
}

/// Begins what waited for an agent that was held.
pub fn begin_waiting(tx: &mut Tx) -> Result<()> {
    let waiting: Vec<ThreadId> =
        tx.all("SELECT DISTINCT thread FROM turns WHERE status = 'queued'", [], |row| row.get(0))?;
    waiting.into_iter().try_for_each(|thread| pump(tx, thread))
}

/// Ends the processes that have nothing to do of an agent that [is held](updates::is_held), or of an account that
/// [is](plugins::is_held): the conversations whose `field` is `value`. Says how many there still are.
pub fn let_go(tx: &mut Tx, field: &str, value: &str) -> Result<usize> {
    let sql = "SELECT runs.id FROM runs JOIN threads ON threads.id = runs.id WHERE threads.data ->> ?1 = ?2";
    let open: Vec<ThreadId> = tx.all(sql, [field, value], |row| row.get(0))?;
    open.iter().for_each(|thread| review(tx, *thread));
    Ok(open.len())
}

fn begin(tx: &mut Tx, turn: TurnId) -> Result<()> {
    let turn = started(tx, turn)?;
    pastes::lend(tx, turn.thread_id, turn.id)?;
    run::progress(tx, turn.thread_id, turn.id, Phase::Starting, None, tx.now);
    let mut command = opening(tx, &turn)?;
    if let Command::Prompt(prompt) = &mut command
        && let Some(lost) = background::take_loss(tx, turn.thread_id)?
    {
        prompt.text = format!("{lost}\n\n{}", prompt.text);
    }
    let held = "INSERT INTO commands (thread, data, held) VALUES (?1, ?2, ?3)";
    tx.execute(held, (turn.thread_id, serde_json::to_string(&command)?, turn.id))?;
    tx.then(move |app| prepare(app, turn.thread_id, turn.id));
    Ok(())
}

/// Makes what a prompt is held for: a folder to work in, and a copy of its files as they are. Then it is told.
pub fn prepare(app: &'static App, thread: ThreadId, turn: TurnId) {
    tokio::spawn(async move {
        let ready = worktrees::ready(app, thread, Some(turn)).await;
        if let Ok(thread) = &ready {
            checkpoints::before(app, thread, turn).await;
        }
        let told = app.write(|tx| match ready {
            Ok(_) => tx.execute("UPDATE commands SET held = NULL WHERE held = ?1", [turn]).map(drop),
            Err(error) if tx.find::<Turn>(turn)?.is_some_and(|turn| turn.status == TurnStatus::Running) => {
                end(tx, turn, End::Cut { why: error.problem().message, again: Again::IfAsked }, None)
            }
            // Somebody stopped it meanwhile.
            Err(_) => Ok(()),
        });
        if let Err(error) = told {
            log!("turn {turn}: {error:?}");
        }
        session::wake(app, thread);
    });
}

pub fn started(tx: &mut Tx, turn: TurnId) -> Result<Turn> {
    let now = tx.now;
    let switched = switched::since(tx, &tx.get(turn)?)?;
    let turn = tx.edit(turn, |turn: &mut Turn| {
        turn.status = TurnStatus::Running;
        turn.started_at = Some(now);
        turn.switched = switched;
    })?;
    tx.edit(turn.thread_id, |thread: &mut Thread| {
        thread.status = ThreadStatus::Running;
        thread.running_since = Some(now);
        thread.agent_done_at = None;
        // Making room says nothing of the task.
        if turn.execution.operation != Some(Operation::Compact) {
            thread.background_wait = None;
        }
    })?;
    if turn.execution.operation != Some(Operation::Compact) {
        workflows::taken_up(tx, &turn)?;
    }
    resume::begun(tx, &turn)?;
    letters::begun(tx, turn.id)?;
    agent::moved(tx, turn.thread_id)?;
    tasks::suggest(tx, turn.thread_id, None)?;
    mochis::began(tx, turn.thread_id)?;
    browser::turn_begins(tx, turn.thread_id);
    tx.emit(&Started(turn.clone()));
    Ok(turn)
}

/// What the agent of a turn is told first.
pub fn opening(tx: &mut Tx, turn: &Turn) -> Result<Command> {
    if turn.execution.operation == Some(Operation::Compact) {
        return Ok(Command::Compact);
    }
    moves::begun(tx, turn)?;
    let (said, attachments) = messages::prompt(tx, turn.id)?;
    // A command of the agent has to come first.
    let guide = if said.starts_with('/') { String::new() } else { guide::before_prompt(tx, turn)? };
    let text = guide + &mochis::before_prompt(tx, turn)? + &said;
    Ok(Command::Prompt(Prompt { text, attachments: for_agent(tx.app, tx, attachments)?, added: None }))
}
