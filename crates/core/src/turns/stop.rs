//! Stopping what goes on in a conversation: its turn, those that wait, and what was left running.

use super::{
    LEAVE, active,
    alone::read_letters,
    ends::{Again, End, end},
    has_running, pause, pump, put, resume, tell, warm,
};
use crate::{
    agent, drafts,
    error::Result,
    goals, mochis, pulls,
    store::{Db, Document, Tx},
    talk, team, wakes,
};
use agents::{Command, Outcome};
use api::{
    Cancelled, Stopped, ThreadId, TurnId,
    threads::{Thread, ThreadParams, ThreadStatus},
    turns::{RetryKind, StopParams, Turn, TurnStatus},
};

pub fn stop_one(tx: &mut Tx, StopParams { thread_id, expected_turn_id }: StopParams) -> Result<Stopped> {
    let turns = active(tx, thread_id)?;
    // One that is held for a person does not go on, so it stays unless it is the one to stop.
    let turn =
        turns.iter().find(|turn| expected_turn_id.map_or(turn.queue_hold.is_none(), |expected| expected == turn.id));
    if turn.is_none() && expected_turn_id.is_some() {
        // It is over, and nobody asked to stop what came after it.
        return Ok(Stopped { stopped: false, pending: None });
    }
    mochis::stopped(tx, thread_id)?;
    if let Some(turn) = turn {
        wakes::forget(tx, thread_id)?;
        agent::stays(tx, thread_id)?;
        team::stopped(tx, thread_id)?;
        talk::stopped(tx, thread_id)?;
        pulls::stop(tx, thread_id)?;
        stop(tx, turn)?;
        return Ok(Stopped { stopped: true, pending: team::far::unheard(tx, thread_id, None)? });
    }
    let team = team::stopped(tx, thread_id)?;
    agent::stays(tx, thread_id)?;
    talk::stopped(tx, thread_id)?;
    let rest = stop_rest(tx, thread_id)?;
    Ok(Stopped { stopped: team || rest, pending: team::far::unheard(tx, thread_id, None)? })
}

/// Ends a turn for a person, who wants nothing of it to go on: its agent goes, with all it left running.
pub fn stop(tx: &mut Tx, turn: &Turn) -> Result<()> {
    if turn.status == TurnStatus::Running {
        put(tx, turn.thread_id, LEAVE)?;
    }
    interrupt(tx, turn)
}

/// Ends a turn, or has the agent that works on it do so, which stays for the next one.
pub fn interrupt(tx: &mut Tx, turn: &Turn) -> Result<()> {
    pause::forget(tx, turn.id)?;
    let at_work = "SELECT 1 FROM runs WHERE id = ?1 AND data ->> 'turn' = ?2";
    if tx.one::<i64>(at_work, (turn.thread_id, turn.id))?.is_some() {
        return tell(tx, turn.thread_id, &Command::Interrupt);
    }
    resume::give_up(tx, turn.thread_id)?;
    end(tx, turn.id, End::Said(Outcome::Stopped), None)
}

/// Whether the turn that runs was told to stop, which its agent may take a moment to do.
pub fn is_stopping(db: &Db, thread: ThreadId) -> Result<bool> {
    let told = "SELECT 1 FROM runs WHERE id = ?1 AND data ->> 'turn' IS NOT NULL AND data ->> 'interrupted'
                UNION ALL SELECT 1 FROM commands WHERE thread = ?1 AND data = '\"Interrupt\"'";
    Ok(db.one::<i64>(told, [thread])?.is_some())
}

/// Ends what the agent of a conversation left running.
pub fn stop_background(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    if tx.get::<Thread>(thread)?.background_work.is_none() {
        return Ok(());
    }
    put(tx, thread, LEAVE)?;
    // It can begin a turn by itself before it hears that.
    tell(tx, thread, &Command::Interrupt)
}

/// A turn that waits to begin does not.
pub fn drop_queued(tx: &mut Tx, turn: TurnId) -> Result<()> {
    end(tx, turn, End::Said(Outcome::Stopped), None)
}

/// Ends what goes on in a conversation without a turn.
fn stop_rest(tx: &mut Tx, thread: ThreadId) -> Result<bool> {
    let Thread { background_work, wake, .. } = tx.get(thread)?;
    let (watched, woken) = (pulls::stop(tx, thread)?, wakes::forget(tx, thread)?);
    // With a turn that still ends, it was told already.
    if !has_running(tx, thread)? {
        stop_background(tx, thread)?;
    }
    if wake.is_some() {
        tx.edit(thread, |thread: &mut Thread| thread.wake = None)?;
    }
    goals::stopped(tx, thread)?;
    warm::stopped(tx, thread)?;
    let cancelled = cancel(tx, ThreadParams { thread_id: thread })?.cancelled;
    Ok(cancelled || watched || woken || background_work.is_some() || wake.is_some())
}

/// Stops the turn that runs, for a prompt that does not wait for it, and gives up what was planned instead of one. What
/// the agent left running goes on.
pub fn make_way(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let Some(Thread { status, retry, .. }) = tx.find(thread)? else { return Ok(()) };
    match active(tx, thread)?.first() {
        // A person has something to answer first.
        _ if status == ThreadStatus::Waiting => Ok(()),
        Some(turn) if turn.status == TurnStatus::Running => interrupt(tx, turn),
        None if retry.is_some() => resume::give_up(tx, thread),
        _ => Ok(()),
    }
}

pub fn stop_all(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    drafts::pause(tx, thread)?;
    pulls::stop(tx, thread)?;
    // Nobody is left to say these to, and no turn is to be made of them.
    tx.execute("DELETE FROM commands WHERE thread = ?1 AND data LIKE '{\"Steer\"%'", [thread])?;
    // The ones that wait first, or the end of the one that runs would start them.
    active(tx, thread)?.iter().rev().try_for_each(|turn| stop(tx, turn))?;
    stop_rest(tx, thread).map(drop)
}

/// A person gives up what was planned.
pub fn cancel(tx: &mut Tx, ThreadParams { thread_id }: ThreadParams) -> Result<Cancelled> {
    let Thread { retry, recovery, .. } = tx.get(thread_id)?;
    if let Some(cut) = recovery {
        resume::note(tx, thread_id, |trouble| trouble.let_be = Some(cut.turn_id))?;
    }
    let Some(retry) = retry else { return Ok(Cancelled { cancelled: false }) };
    if retry.kind != RetryKind::Capacity {
        stay(tx, retry.turn_id)?;
    } else {
        resume::give_up(tx, thread_id)?;
        let why = resume::Trouble::of(tx, thread_id)?.refusal;
        end(tx, retry.turn_id, End::Cut { why, again: Again::IfAsked }, None)?;
        goals::stopped(tx, thread_id)?;
    }
    Ok(Cancelled { cancelled: true })
}

/// Nothing goes on after a turn that was to be tried again: whoever waited for that hears how it ended.
pub fn stay(tx: &mut Tx, turn: TurnId) -> Result<()> {
    let turn = tx.get::<Turn>(turn)?;
    resume::give_up(tx, turn.thread_id)?;
    left(tx, &turn)?;
    goals::stopped(tx, turn.thread_id)
}

/// A turn does not go on after all: whoever waited for its end hears of it.
pub(super) fn left(tx: &mut Tx, turn: &Turn) -> Result<()> {
    team::ended(tx, turn)?;
    read_letters(tx, turn.thread_id)?;
    pump(tx, turn.thread_id)?;
    mochis::rested(tx, turn)
}
