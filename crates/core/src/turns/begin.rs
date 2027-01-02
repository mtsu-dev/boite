//! Beginning a turn once its conversation is free, and what its agent is told first.

use super::{
    Turn, active, ahead, alone, clock,
    ends::{Again, End, end},
    execution, is_ping, is_upkeep, resume, review, run, session, switched,
};
use crate::{
    App, accounts, agent,
    attachments::for_agent,
    background, browser,
    checkpoints::{self, Copying},
    drafts,
    error::{Result, log},
    guide, import, letters,
    logs::{
        pace::{self, Step},
        story,
    },
    messages, mochis, moves, plugins, protected,
    providers::updates,
    secrets::pastes,
    store::Tx,
    tasks, team,
    telemetry::Fact,
    workflows, worktrees,
};
use agents::{Command, Prompt, Protocol};
use api::{
    ThreadId, TurnId,
    threads::{Phase, Thread, ThreadStatus},
    turns::{Execution, Operation, Started, TurnStatus},
};
use std::time::Instant;
use tokio::join;

/// A new turn waits for its agent.
pub fn queue(tx: &mut Tx, turn: &Turn) -> Result<()> {
    tx.put(turn)?;
    let waits = turn.clone();
    tx.then(move |_| story::queued(&waits));
    Ok(())
}

/// Begins the next turn of a conversation, unless one still runs, its agent or Boite is being updated, or what was said
/// in it before is still to come. When there is none, what a person queued makes one.
pub fn pump(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    if is_away(tx, thread)? || import::holds(tx, thread)? {
        return Ok(());
    }
    let turns = active(tx, thread)?;
    match turns.iter().find(|turn| turn.queue_hold.is_none()) {
        Some(turn) if turn.status == TurnStatus::Queued => {
            if is_updated(tx, &turn.execution)? {
                Ok(())
            } else {
                begin(tx, turn.id)
            }
        }
        None if turns.is_empty() => drafts::next(tx, thread),
        _ => Ok(()),
    }
}

/// Whether nothing begins in a conversation for now: this Boite is about to leave, or the conversation is.
fn is_away(tx: &Tx, thread: ThreadId) -> Result<bool> {
    Ok(tx.app.update.is_near() || moves::is_held(tx, thread)?)
}

/// Whether the agent of a turn is being changed.
fn is_updated(tx: &Tx, on: &Execution) -> Result<bool> {
    Ok(updates::is_held(tx.app, &on.provider_id) || plugins::is_held(tx, tx.app, on.account_id)?)
}

/// Whether a turn would only wait if it were added now.
pub fn is_held(tx: &Tx, thread: &Thread) -> Result<bool> {
    Ok(is_away(tx, thread.id)? || import::is_coming(tx, thread.id)? || is_updated(tx, &execution(thread))?)
}

/// Begins what waited for an agent that was held.
pub fn begin_waiting(tx: &mut Tx) -> Result<()> {
    let waiting: Vec<ThreadId> =
        tx.all("SELECT DISTINCT thread FROM turns INDEXED BY turns_active WHERE status = 'queued'", [], |row| {
            row.get(0)
        })?;
    waiting.into_iter().try_for_each(|thread| pump(tx, thread))
}

/// Ends the processes that have nothing to do of an agent that [is held](updates::is_held), or of an account that
/// [is](plugins::is_held): the conversations whose `field` is `value`. Says how many there still are.
pub fn let_go(tx: &mut Tx, field: &str, value: &str) -> Result<usize> {
    let sql = "SELECT runs.id FROM runs CROSS JOIN threads ON threads.id = runs.id WHERE threads.data ->> ?1 = ?2";
    let open: Vec<ThreadId> = tx.all(sql, [field, value], |row| row.get(0))?;
    open.iter().for_each(|thread| review(tx, *thread));
    Ok(open.len())
}

fn begin(tx: &mut Tx, turn: TurnId) -> Result<()> {
    let began = Instant::now();
    let turn = started(tx, turn)?;
    pastes::lend(tx, turn.thread_id, turn.id)?;
    run::progress(tx, turn.thread_id, turn.id, Phase::Starting, None, tx.now);
    let mut command = opening(tx, &turn)?;
    says_loss(tx, &turn, &mut command)?;
    if let Command::Prompt(prompt) = &mut command {
        alone::join_letters(tx, &turn, prompt)?;
    }
    let held = "INSERT INTO commands (thread, data, held) VALUES (?1, ?2, ?3)";
    tx.execute(held, (turn.thread_id, serde_json::to_string(&command)?, turn.id))?;
    tx.then(move |app| {
        pace::begun(turn.thread_id, began);
        prepare(app, turn.thread_id, turn.id);
    });
    Ok(())
}

/// Puts what was lost of the work left running ahead of the prompt of a turn, if that is where it is said.
pub fn says_loss(tx: &mut Tx, turn: &Turn, command: &mut Command) -> Result<bool> {
    if let Command::Prompt(prompt) = command
        && (hears_of_losses(tx, turn)? || background::is_told_in(tx, turn)?)
        && !messages::is_command(&prompt.text)
        && let Some(lost) = background::say_loss(tx, turn)?
    {
        prompt.text = format!("{lost}\n\n{}", prompt.text);
        return Ok(true);
    }
    Ok(false)
}

/// Whether the prompt of a turn says what its agent had left running and lost. Letters and wakes are about something else,
/// but for the task of a subagent.
fn hears_of_losses(tx: &Tx, turn: &Turn) -> Result<bool> {
    Ok(match turn.execution.operation {
        None | Some(Operation::Resume) => true,
        Some(Operation::Delegation) => team::is_child(tx, &tx.get(turn.thread_id)?)?,
        Some(_) => false,
    })
}

/// Makes what a prompt is held for: a folder to work in, and a copy of its files as they are. Then it is told. One whose
/// agent [asks before each call](agents::Codec::asks_first) is told while the copy is made, and its calls wait for it.
pub fn prepare(app: &'static App, thread: ThreadId, turn: TurnId) {
    host::task::spawn(async move {
        let ready = async {
            let now = worktrees::ready(app, thread, Some(turn)).await?;
            pace::mark(thread, Step::Folder);
            let copied = async {
                checkpoints::before(app, &now, turn).await;
                pace::mark(thread, Step::Copied);
            };
            let agent = async {
                protected::ready(app, thread).await?;
                ahead::expect(app, thread);
                // Only its files are missing from here on, and some agents need not wait for them.
                let goes = app.write(|tx| {
                    can_run(tx, turn)?;
                    if is_untold(tx, turn)? { Copying::begin(tx, thread, turn) } else { Ok(()) }
                });
                if goes.is_ok() {
                    session::ring(app, thread);
                }
                Ok(())
            };
            join!(copied, agent).1
        };
        let ready = ready.await;
        let told = app.write(|tx| {
            // What it needed ended with this core. The next one [makes it again](super::recover).
            let is_ending = app.ending.borrow().is_some();
            if !is_ending {
                Copying::end(tx, thread, turn)?;
            }
            match ready.and_then(|_| can_run(tx, turn)) {
                Ok(()) => tx.execute("UPDATE commands SET held = NULL WHERE held = ?1", [turn]).map(drop),
                Err(error) if !is_ending && is_untold(tx, turn)? => {
                    end(tx, turn, End::Cut { why: error.problem().message, again: Again::IfAsked }, None)
                }
                // Its agent works already, or somebody stopped it meanwhile.
                Err(_) => Ok(()),
            }
        });
        if let Err(error) = told {
            log!("turn {turn}: {error:?}");
        }
        pace::mark(thread, Step::Free);
        session::wake(app, thread);
    });
}

/// Whether the prompt of a turn still waits for what is made ready.
fn is_untold(tx: &Tx, turn: TurnId) -> Result<bool> {
    Ok(tx.one::<i64>("SELECT 1 FROM commands WHERE held = ?1", [turn])?.is_some())
}

/// Refuses to go on with a turn whose account was signed out since it was asked for, or taken from its mochi.
pub fn can_run(tx: &mut Tx, turn: TurnId) -> Result<()> {
    let Some(turn) = tx.find::<Turn>(turn)? else { return Ok(()) };
    mochis::check_turn(tx, &turn)?;
    accounts::check_login(tx, turn.execution.account_id)
}

pub fn started(tx: &mut Tx, turn: TurnId) -> Result<Turn> {
    let now = tx.now;
    let row = tx.get(turn)?;
    let (switched, asked_at) = (switched::since(tx, &row)?, clock::asked_at(tx, &row, now)?);
    let turn = tx.edit(turn, |turn: &mut Turn| {
        turn.status = TurnStatus::Running;
        turn.started_at = Some(now);
        turn.switched = switched;
    })?;
    let thread = tx.edit(turn.thread_id, |thread: &mut Thread| {
        (thread.status, thread.updated_at) = (ThreadStatus::Running, now);
        (thread.running_since, thread.request_since) = (Some(now), Some(asked_at));
        (thread.waited, thread.waiting_since) = (Some(0), None);
        thread.agent_done_at = None;
        // Upkeep says nothing of the task.
        if !is_upkeep(&turn) {
            thread.background_wait = None;
        }
    })?;
    if !is_upkeep(&turn) {
        workflows::taken_up(tx, &turn)?;
    }
    if !is_ping(&turn) {
        resume::begun(tx, &turn)?;
        tasks::suggest(tx, turn.thread_id, None)?;
        agent::moved(tx, turn.thread_id, true)?;
    }
    letters::begun(tx, turn.id)?;
    mochis::began(tx, turn.thread_id)?;
    browser::turn_begins(tx, turn.thread_id);
    tx.emit(&Started(turn.clone()));
    let begun = turn.clone();
    tx.then(move |_| story::started(&begun));
    let run = turn.execution.clone();
    if thread.parent_thread_id.is_some() && !is_upkeep(&turn) {
        let app = tx.app;
        tx.live(move |_| _ = app.telemetry.count(&Fact::Child(&run)));
    }
    Ok(turn)
}

/// What the agent of a turn is told first.
pub fn opening(tx: &mut Tx, turn: &Turn) -> Result<Command> {
    if turn.execution.operation == Some(Operation::Compact) {
        // Not every agent says that its session is shorter now.
        mochis::forget(tx, turn.thread_id)?;
        // One that keeps what it began with does, and has all of it until then.
        let agent = tx.app.providers.get(&turn.execution.provider_id)?;
        if !agent.protocol.is_some_and(Protocol::keeps_instructions) {
            guide::compacted(tx, turn.thread_id)?;
        }
        return Ok(Command::Compact);
    }
    if is_ping(turn) {
        // Whatever else it said would be new to the cache, and is for a turn that somebody reads.
        let text = messages::prompt(tx, turn.id, None)?.0;
        return Ok(Command::Prompt(Prompt { text, ..Prompt::default() }));
    }
    moves::begun(tx, turn)?;
    let received = "SELECT data ->> 'received' FROM runs WHERE id = ?1";
    let received = tx.one::<Option<TurnId>>(received, [turn.thread_id])?.flatten();
    let (said, attachments) = messages::prompt(tx, turn.id, received)?;
    let text = if messages::is_command(&said) {
        guide::unsaid(tx, turn.thread_id)?;
        said
    } else {
        guide::before(tx, turn, &said)?
    };
    let (typed, files) = messages::prompt_of(tx, turn.id)?;
    let (wordless, earlier) = (typed.trim().is_empty(), attachments.len() - files.len());
    let attachments = for_agent(tx.app, tx, attachments)?;
    Ok(Command::Prompt(Prompt { text, attachments, earlier, wordless, ..Prompt::default() }))
}
