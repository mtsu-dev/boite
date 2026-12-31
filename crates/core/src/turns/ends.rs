//! Every way a turn can end, and what comes of it.
//!
//! Its agent [says](End::Said) how it went, or [goes away](End::Cut) without a word. The turn closes, and the
//! conversation is free for the next one. Two failures leave it running: an agent with no room is waited for, and one
//! that lost the conversation is told it again. So do a [pause] and other permissions, which some agents [come back](live)
//! with.
//!
//! What can go on later is told to [`resume`].

use super::{
    LEAVE, active, add,
    after::{Cause, go_on_after},
    alone::{self, read_letters},
    clock, compact, copies, full, has_running, is_ping, is_upkeep, left, limited, live, new_turn, pause, pump, queue,
    resets, resume, session, warm,
};
use crate::{
    accounts::{set_status, signed_out},
    agent, asks, background, bounds, browser, checkpoints, desktop, drafts,
    error::{Result, log},
    gateway, goals, letters,
    logs::{pace, story},
    messages, mochis, moves, pulls, push, secrets,
    store::Tx,
    talk, team,
    telemetry::Fact,
    threads, titles,
};
use agents::{Failure, Outcome};
use api::{
    Audience, ThreadId, Time, TurnId,
    accounts::AccountStatus,
    messages::{MessageState, Role},
    threads::{Thread, ThreadStatus},
    turns::{Finished, Turn, TurnStatus, Usage},
};

pub enum End {
    Said(Outcome),
    /// It stopped to go on with the same turn, [under other permissions](live::follow).
    StartsOver,
    /// The gateway refused it with a key that was changed since: the same turn goes on in a process with the new one.
    HadOldKey,
    /// It stopped to go on with the same turn, in a [compacted copy](copies::step) of its conversation.
    Swaps,
    /// It was to stop for a message that waits, and failed instead. That message comes next, whatever the reason.
    GaveWay {
        why: String,
    },
    /// The agent is gone, for this reason.
    Cut {
        why: String,
        again: Again,
    },
}

/// Whether a turn that was cut goes on by itself.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Again {
    /// The core or the machine went away under it.
    AfterCrash,
    /// The Boite before this one stopped it at this moment as it left, for this one to go on with. That is no failure.
    HandedOver(Time),
    /// Somebody closed Boite with its agent at work. That is no failure either.
    Closed,
    /// Its agent failed, or ended before its answer did.
    AfterError,
    /// Somebody wanted it to stop, or it would only be cut again.
    IfAsked,
}

/// What the agent used so far in a turn is of that turn.
pub(super) fn count(tx: &mut Tx, turn: TurnId, usage: Option<Usage>) -> Result<Turn> {
    tx.edit(turn, |turn: &mut Turn| {
        turn.usage = match (turn.usage.take(), usage) {
            (Some(before), Some(more)) => Some(before + more),
            (before, more) => before.or(more),
        };
        if let Some(usage) = &mut turn.usage {
            usage.buckets = Some(1);
        }
    })
}

pub fn end(tx: &mut Tx, turn: TurnId, end: End, usage: Option<Usage>) -> Result<()> {
    let turn = count(tx, turn, usage)?;
    let account = turn.execution.account_id;
    story::attempt_ended(tx, &turn, &end);
    // The passes over a memory wait together for a model that refuses them, and none of them by itself.
    let waits_apart = match &end {
        End::Said(Outcome::Failed { why, message }) if why.lasts() => {
            mochis::refused(tx, &turn, resets::after(*why, message, tx.now), message)?
        }
        _ => false,
    };
    match end {
        End::Said(Outcome::Done) => {
            set_status(tx, account, AccountStatus::Ok)?;
            if messages::ends_on_a_compaction(tx, &turn)? {
                limited::cleared(tx, turn.thread_id)?;
                go_on_after(tx, &turn, Cause::Compaction)?;
            } else {
                resume::forget(tx, turn.thread_id)?;
            }
            close(tx, turn, TurnStatus::Done, None)
        }
        End::Said(Outcome::Stopped) if pause::holds(tx, turn.id)? => {
            leave_open(tx, &turn)?;
            pause::stand(tx, &turn)
        }
        End::Said(Outcome::Stopped) => {
            resume::forget(tx, turn.thread_id)?;
            close(tx, turn, TurnStatus::Stopped, None)
        }
        End::StartsOver => {
            leave_open(tx, &turn)?;
            live::go_on(tx, &turn)
        }
        End::HadOldKey => {
            leave_open(tx, &turn)?;
            resume::say_again(tx, &turn, "The last attempt was refused for a key that has changed since.")
        }
        End::Swaps => {
            leave_open(tx, &turn)?;
            copies::go_on(tx, &turn)
        }
        End::Said(Outcome::Failed { why, message }) => match why {
            Failure::Busy if resume::wait_for_room(tx, &turn, &message)? => leave_open(tx, &turn),
            Failure::Lost if resume::tell_again(tx, &turn)? => leave_open(tx, &turn),
            Failure::Unsure if was_unsure(tx, &turn, &message)? && resume::tell_again(tx, &turn)? => {
                leave_open(tx, &turn)
            }
            Failure::Limit { .. } | Failure::LimitFor { .. } | Failure::Cap { .. } => {
                if !waits_apart {
                    limited::after_limit(tx, &turn, why, &message)?;
                }
                close(tx, turn, TurnStatus::Error, Some(message))
            }
            Failure::SignedOut => {
                let provider = tx.app.providers.get(&turn.execution.provider_id)?;
                let what = if let Some(gateway) = gateway::of(tx, &provider)? {
                    gateway.refused()
                } else if provider.has_many_logins() {
                    message
                } else {
                    signed_out(tx, account)?;
                    format!("{} is signed out. Sign in again, then resume this conversation.", provider.name)
                };
                close(tx, turn, TurnStatus::Error, Some(what))
            }
            Failure::Busy | Failure::Lost | Failure::Unsure | Failure::Full | Failure::Unpaid | Failure::Other => {
                let again = if why == Failure::Other { Again::AfterError } else { Again::IfAsked };
                resume::after_cut(tx, &turn, again, &message)?;
                let folder = tx.get::<Thread>(turn.thread_id)?.cwd;
                let full = (why == Failure::Full).then(|| full::why(&folder)).flatten();
                close(tx, turn, TurnStatus::Error, Some(full.unwrap_or(message)))
            }
        },
        End::GaveWay { why } => {
            resume::forget(tx, turn.thread_id)?;
            close(tx, turn, TurnStatus::Error, Some(why))
        }
        End::Cut { why, again } => {
            let goes_on = resume::after_cut(tx, &turn, again, &why)?;
            match again {
                Again::HandedOver(at) => close_as(tx, turn, TurnStatus::Stopped, None, false, at),
                Again::Closed => {
                    let now = tx.now;
                    close_as(tx, turn, TurnStatus::Stopped, None, false, now)
                }
                // It goes on at once, so nobody reads that it failed. The log keeps what cut it.
                Again::AfterCrash if goes_on => {
                    log!("{}: a turn was cut and goes on: {why}", turn.thread_id);
                    let now = tx.now;
                    close_as(tx, turn, TurnStatus::Stopped, None, false, now)
                }
                _ => close(tx, turn, TurnStatus::Error, Some(why)),
            }
        }
    }
}

/// Whether the turn before failed in the same words, up to the reason they give.
fn was_unsure(tx: &Tx, turn: &Turn, message: &str) -> Result<bool> {
    let last =
        "WHERE thread = ?1 AND id <> ?2 AND data ->> 'startedAt' IS NOT NULL ORDER BY queued DESC, rowid DESC LIMIT 1";
    let before = tx.rows::<Turn>(last, (turn.thread_id, turn.id))?.pop().and_then(|before| before.error);
    let words = |message: &str| message.split(" (").next().map(str::to_string);
    Ok(before.is_some_and(|before| words(&before) == words(message)))
}

/// Whether a turn that is over left something to read. A stop is the doing of its person, and making room is only
/// housekeeping.
fn left_something(turn: &Turn) -> bool {
    turn.status != TurnStatus::Stopped && !is_upkeep(turn)
}

/// The agent is done with what it was told, and the turn is not over.
fn leave_open(tx: &mut Tx, turn: &Turn) -> Result<()> {
    asks::withdraw(tx, turn.thread_id, None)?;
    threads::count_asks(tx, turn.thread_id)?;
    messages::close(tx, turn.id, MessageState::Complete)
}

/// A turn is over, and its conversation is free for the next one.
fn close(tx: &mut Tx, turn: Turn, status: TurnStatus, error: Option<String>) -> Result<()> {
    let now = tx.now;
    close_as(tx, turn, status, error, status == TurnStatus::Stopped, now)
}

/// The same, with whether somebody stopped it and when it ended.
fn close_as(
    tx: &mut Tx,
    turn: Turn,
    status: TurnStatus,
    error: Option<String>,
    is_stopped: bool,
    at: Time,
) -> Result<()> {
    let (now, thread) = (tx.now, turn.thread_id);
    secrets::turn_over(tx, &turn)?;
    pause::forget(tx, turn.id)?;
    left::answered(tx, &turn, status)?;
    background::turn_over(tx, &turn, status == TurnStatus::Done)?;
    if turn.started_at.is_some() {
        asks::withdraw(tx, thread, None)?;
        if let Some(why) = &error {
            messages::fail(tx, &turn, why)?;
        }
        let state = if error.is_some() { MessageState::Error } else { MessageState::Complete };
        messages::close(tx, turn.id, state)?;
        carry_over(tx, thread, is_stopped)?;
        // The rest of what it had yet to be told was about this turn, unless it has to go now.
        tx.execute("DELETE FROM commands WHERE thread = ?1 AND data <> ?2", (thread, LEAVE))?;
        if tx.one::<i64>("SELECT 1 FROM commands WHERE thread = ?1", [thread])?.is_some() {
            session::review(tx, thread);
        }
        tx.live(move |live| live.clear(thread));
        let id = turn.id;
        tx.then(move |app| drop(host::task::spawn(checkpoints::after(app, id))));
    }
    // One that nobody waited for is still to be answered.
    let open = tx.one::<u32>("SELECT count(*) FROM questions WHERE thread = ?1", [thread])?.unwrap_or(0);
    let is_started = turn.started_at.is_some();
    // The row has it below, with the rest: each write of one is among what takes the longest here.
    let waited = if is_started {
        let mut row = tx.get::<Thread>(thread)?;
        clock::stand(&mut row, false, at);
        row.waited
    } else {
        None
    };
    let mut turn = tx.edit(turn.id, |turn: &mut Turn| {
        turn.status = status;
        turn.waited = waited.filter(|waited| *waited > 0);
        turn.finished_at = Some(at);
        turn.error = error;
        turn.queue_hold = None;
    })?;
    letters::ended(tx, &turn)?;
    let is_news = mochis::ended(tx, &mut turn)? && left_something(&turn);
    if is_news {
        push::finished(tx, &turn)?;
    }
    let ended = turn.clone();
    // The mochi it works for says what is wrong with it, once, and nobody has its conversation to open.
    let is_kept_quiet = team::is_pass(tx, thread)? && team::is_sealed(tx, thread)?;
    tx.then(move |app| {
        story::finished(&ended, !is_kept_quiet);
        pace::ended(&ended);
        app.providers.ended.notify_waiters();
        desktop::computer::rest(app, thread);
        // The agent that asked for it hears no more of it.
        desktop::pointer::stop(app, thread);
    });
    let (app, ended) = (tx.app, turn.clone());
    tx.live(move |_| _ = app.telemetry.count(&Fact::Turn(&ended)));
    browser::turn_ends(tx, turn.thread_id);
    team::native::turn_over(tx, &turn)?;
    tx.emit(&Finished(turn.clone()));

    let rest = active(tx, thread)?;
    let is_unseen = is_news && !tx.app.hub.lock().is_watched(Audience::Watchers(thread));
    let reply = if is_unseen { messages::first_reply(tx, turn.id)? } else { None };
    tx.edit(thread, |thread: &mut Thread| {
        if is_started {
            clock::stand(thread, false, at);
        }
        thread.updated_at = now;
        if rest.first().is_some_and(|turn| turn.status == TurnStatus::Running) {
            return;
        }
        thread.status = match status {
            _ if !rest.is_empty() => ThreadStatus::Queued,
            // Nobody asked for a ping, nor has to see to one.
            TurnStatus::Error if !is_ping(&turn) => ThreadStatus::Error,
            _ => ThreadStatus::Idle,
        };
        (thread.running_since, thread.waited) = (None, None);
        clock::rest(thread);
        thread.open_questions = open;
        if is_unseen && !thread.unread {
            (thread.unread, thread.first_unread_message_id) = (true, reply);
        }
    })?;
    titles::consider(tx, thread)?;
    bounds::rested(tx, thread, turn.id);
    // Whoever stopped it, letters do not start it again before somebody writes.
    if is_stopped && turn.started_at.is_some() && rest.is_empty() && !is_ping(&turn) {
        talk::stopped(tx, thread)?;
    }
    if !is_ping(&turn) {
        copies::consider(tx, &turn)?;
        compact::consider(tx, thread)?;
    }
    warm::consider(tx, &turn)?;
    alone::rested(tx, thread)?;
    // Before the next one starts, on what was chosen for it. A turn that only changed its model is not over for anybody.
    if agent::rested(tx, &turn)? {
        return Ok(());
    }
    moves::rested(tx, thread)?;
    goals::ended(tx, &turn)?;
    let is_followed = drafts::waits(tx, thread)?;
    // This one may have ended hours ago, with a Boite that was closed. What follows begins now.
    tx.now = tx.now.max(Time::now());
    pump(tx, thread)?;
    // The one place where whoever waits for the end of a turn hears of it.
    team::ended(tx, &turn)?;
    agent::answer(tx, &turn)?;
    read_letters(tx, thread)?;
    pulls::rested(tx, thread)?;
    agent::ended(tx, thread, is_followed)?;
    mochis::rested(tx, &turn)
}

/// What was added to a turn and no agent heard, by a person or in letters, is said in turns of its own. What the core
/// itself had to say waits for one, and so does what a person added to a turn that they stopped.
fn carry_over(tx: &mut Tx, thread: ThreadId, is_stopped: bool) -> Result<()> {
    drafts::untell(tx, thread)?;
    let untold =
        "SELECT data ->> '$.Steer.added' FROM commands WHERE thread = ?1 AND data ->> '$.Steer.added' IS NOT NULL
          ORDER BY 1";
    let untold = tx.all(untold, [thread], |row| row.get::<_, i64>(0))?;
    let own = "SELECT data ->> '$.Steer.text' FROM commands
                WHERE thread = ?1 AND data ->> '$.Steer.text' IS NOT NULL AND data ->> '$.Steer.added' IS NULL
                ORDER BY seq";
    for text in tx.all(own, [thread], |row| row.get::<_, String>(0))? {
        background::leave(tx, thread, &text)?;
    }
    tx.execute("DELETE FROM commands WHERE thread = ?1 AND data LIKE '{\"Steer\"%'", [thread])?;
    let thread = tx.get::<Thread>(thread)?;
    for message in untold {
        let is_letters = messages::head(tx, message)?.role == Role::System;
        if is_stopped && !is_letters {
            continue;
        }
        let operation = if is_letters { Some(letters::back(tx, message)?) } else { None };
        let mut next = new_turn(&thread, tx.now, operation);
        next.queued_at = messages::move_to(tx, message, next.id)?;
        queue(tx, &next)?;
    }
    Ok(())
}

/// The agent gives back what a person added: its turn may be over, and the next one has it then.
pub fn give_back(tx: &mut Tx, thread: ThreadId, message: i64) -> Result<()> {
    add(tx, thread, message)?;
    if has_running(tx, thread)? {
        return Ok(());
    }
    let said_in = messages::head(tx, message)?.turn_id;
    let is_stopped = tx.get::<Turn>(said_in)?.status == TurnStatus::Stopped;
    carry_over(tx, thread, is_stopped)?;
    pump(tx, thread)
}

/// Whether a person can go on with a turn that failed.
pub fn can_resume(turn: &Turn) -> bool {
    !is_upkeep(turn)
}
