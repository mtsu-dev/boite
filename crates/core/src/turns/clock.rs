//! What the row of a conversation counts the time of: its last request, which Boite carries on by itself through many
//! turns, and how long the turn that runs stood on a person.

use crate::{
    council,
    error::Result,
    letters,
    store::{Db, Tx},
    team,
};
use api::{
    Time,
    letters::Origin,
    threads::{Thread, ThreadStatus},
    turns::{Operation, Turn},
};

/// Turns that go on with a request, and are none themselves.
const CARRIES_ON: &str = "coalesce(data ->> '$.execution.operation', '')
    IN ('background', 'delegation', 'coordination', 'resume', 'pull-request') OR data ->> '$.execution.automatic' IS 1";

/// Whether a turn carries on what was asked before it.
fn carries_on(turn: &Turn) -> bool {
    use Operation::{Background, Coordination, Delegation, PullRequest, Resume};
    let on = &turn.execution;
    let is_ours = matches!(on.operation, Some(Background | Coordination | Delegation | PullRequest | Resume));
    (is_ours || on.automatic == Some(true)) && on.opens_request.is_none()
}

/// When the request that a turn is about began. The turn begins now.
pub fn asked_at(db: &Db, turn: &Turn, now: Time) -> Result<Time> {
    if !carries_on(turn) {
        return Ok(now);
    }
    let last = format!(
        "SELECT data ->> 'startedAt' FROM turns WHERE thread = ?1 AND id <> ?2 AND data ->> 'startedAt' IS NOT NULL
            AND (data ->> '$.execution.opensRequest' IS 1 OR NOT ({CARRIES_ON})) ORDER BY queued DESC, id DESC LIMIT 1"
    );
    let first =
        "SELECT data ->> 'startedAt' FROM turns WHERE thread = ?1 AND id <> ?2 AND data ->> 'startedAt' IS NOT NULL
                  ORDER BY queued, id LIMIT 1";
    let of = (turn.thread_id, turn.id);
    let known = db.one::<i64>(&last, of)?.map_or_else(|| db.one::<i64>(first, of), |at| Ok(Some(at)))?;
    Ok(known.map_or(now, Time))
}

/// Whether what an agent is about to read asks something new of it: somebody writes or reports on what was asked between
/// two turns, and nothing of its last request still goes on.
pub fn is_new(tx: &Tx, reader: &Thread) -> Result<bool> {
    let mut is_written = false;
    for letter in letters::ready(tx, reader)? {
        is_written |= letter.origin != Origin::Result || council::answers_anew(tx, &letter)?;
    }
    Ok(is_written && !goes_on(reader) && !team::others_work(tx, reader.id, &[])?)
}

/// A pull request whose checks it waits for carries a request on, like what an agent left running.
fn goes_on(thread: &Thread) -> bool {
    matches!(thread.status, ThreadStatus::Queued | ThreadStatus::Running | ThreadStatus::Waiting)
        || thread.background_work.is_some()
        || thread.pull_request_watches.iter().any(|watch| watch.waits())
}

/// Something of a conversation ended. Its request is over once nothing is left.
pub fn rest(thread: &mut Thread) {
    if !goes_on(thread) {
        thread.request_since = None;
    }
}

/// An agent waits for a person from now on, or no longer does.
pub fn stand(thread: &mut Thread, waits: bool, now: Time) {
    if waits {
        thread.waiting_since.get_or_insert(now);
    } else if let Some(since) = thread.waiting_since.take() {
        *thread.waited.get_or_insert(0) += u64::try_from(now.0 - since.0).unwrap_or(0);
    }
}
