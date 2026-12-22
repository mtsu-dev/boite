//! Every way a turn can end, and what comes of it.
//!
//! Its agent [says](End::Said) how it went, or [goes away](End::Cut) without a word. The turn closes, and the
//! conversation is free for the next one. Only an agent with no room is waited for: its turn is still running.
//!
//! What can go on later is told to [`resume`].

use super::{active, compact, new_turn, pump, resume};
use crate::{accounts::set_status, asks, checkpoints, error::Result, messages, push, store::Tx};
use agents::{Failure, Outcome};
use api::{
    Audience, TurnId,
    accounts::AccountStatus,
    messages::MessageState,
    threads::{Thread, ThreadStatus},
    turns::{Finished, Operation, Turn, TurnStatus, Usage},
};

pub enum End {
    Said(Outcome),
    /// The agent is gone, for this reason.
    Cut {
        why: String,
        again: Again,
    },
}

/// Whether a turn that was cut goes on by itself.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Again {
    Alone,
    /// Somebody wanted it to stop, or it would only be cut again.
    IfAsked,
}

pub fn end(tx: &mut Tx, turn: TurnId, end: End, usage: Option<Usage>) -> Result<()> {
    let turn = tx.edit(turn, |turn: &mut Turn| {
        turn.usage = match (turn.usage.take(), usage) {
            (Some(before), Some(more)) => Some(before + more),
            (before, more) => before.or(more),
        };
    })?;
    let account = turn.execution.account_id;
    match end {
        End::Said(Outcome::Done) => {
            set_status(tx, account, AccountStatus::Ok)?;
            resume::forget(tx, turn.thread_id)?;
            compact::consider(tx, &turn)?;
            close(tx, turn, TurnStatus::Done, None)
        }
        End::Said(Outcome::Stopped) => close(tx, turn, TurnStatus::Stopped, None),
        End::Said(Outcome::Failed { why, message }) => match why {
            Failure::Busy if resume::wait_for_room(tx, &turn, &message)? => {
                asks::withdraw(tx, turn.thread_id, None)?;
                messages::close(tx, turn.id, MessageState::Complete)
            }
            Failure::Limit { resets_at } => {
                resume::after_limit(tx, &turn, resets_at.map(api::Time))?;
                close(tx, turn, TurnStatus::Error, Some(message))
            }
            Failure::SignedOut => {
                set_status(tx, account, AccountStatus::Unauthenticated)?;
                let provider = &tx.app.providers.get(&turn.execution.provider_id)?.name;
                let what = format!("{provider} is signed out. Sign in again, then resume this conversation.");
                close(tx, turn, TurnStatus::Error, Some(what))
            }
            Failure::Busy | Failure::Other => {
                resume::after_cut(tx, &turn, Again::IfAsked)?;
                close(tx, turn, TurnStatus::Error, Some(message))
            }
        },
        End::Cut { why, again } => {
            resume::after_cut(tx, &turn, again)?;
            close(tx, turn, TurnStatus::Error, Some(why))
        }
    }
}

/// A turn is over, and its conversation is free for the next one.
fn close(tx: &mut Tx, turn: Turn, status: TurnStatus, error: Option<String>) -> Result<()> {
    let (now, thread) = (tx.now, turn.thread_id);
    if turn.started_at.is_some() {
        asks::withdraw(tx, thread, None)?;
        if let Some(why) = &error {
            messages::fail(tx, &turn, why)?;
        }
        let state = if error.is_some() { MessageState::Error } else { MessageState::Complete };
        messages::close(tx, turn.id, state)?;
        carry_over(tx, &turn)?;
        // The rest of what it had yet to be told was about this turn.
        tx.execute("DELETE FROM commands WHERE thread = ?1", [thread])?;
        tx.live(move |live| live.clear(thread));
        let id = turn.id;
        tx.then(move |app| drop(tokio::spawn(checkpoints::after(app, id))));
    }
    let turn = tx.edit(turn.id, |turn: &mut Turn| {
        turn.status = status;
        turn.finished_at = Some(now);
        turn.error = error;
        turn.queue_hold = None;
    })?;
    push::finished(tx, &turn)?;
    tx.emit(&Finished(turn));

    let rest = active(tx, thread)?;
    let seen = tx.app.hub.lock().is_watched(Audience::Watchers(thread));
    tx.edit(thread, |thread: &mut Thread| {
        thread.updated_at = now;
        if rest.first().is_some_and(|turn| turn.status == TurnStatus::Running) {
            return;
        }
        thread.status = match status {
            _ if !rest.is_empty() => ThreadStatus::Queued,
            TurnStatus::Error => ThreadStatus::Error,
            _ => ThreadStatus::Idle,
        };
        thread.running_since = None;
        thread.open_questions = 0;
        thread.unread = !seen;
    })?;
    pump(tx, thread)
}

/// What a person added too late for this turn to hear is said in the next ones.
fn carry_over(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let untold = "SELECT count(*) FROM commands WHERE thread = ?1 AND data LIKE '{\"Steer\"%'";
    let untold = tx.one::<i64>(untold, [turn.thread_id])?.unwrap_or_default();
    let thread = tx.get::<Thread>(turn.thread_id)?;
    for message in messages::last_said(tx, turn.id, untold)? {
        let mut next = new_turn(&thread, tx.now, None);
        next.queued_at = messages::move_to(tx, message, next.id)?;
        tx.put(&next)?;
    }
    Ok(())
}

/// Whether a person can go on with a turn that failed. Making room is not work to go on with.
pub fn can_resume(turn: &Turn) -> bool {
    turn.execution.operation != Some(Operation::Compact)
}
