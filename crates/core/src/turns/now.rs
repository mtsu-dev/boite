//! What runs, what waits, and which turn came last.

use super::{Run, pause::PAUSED, warm::is_ping};
use crate::{agent, error::Result, goals, store::Db};
use api::{
    ThreadId, TurnId,
    scheduler::{Queued, Running, Schedule},
    turns::{Operation, Turn, TurnStatus},
};

/// What runs and what waits, across every conversation.
pub fn schedule(db: &Db) -> Result<Schedule> {
    let mut schedule = Schedule::default();
    for turn in db.rows::<Turn>("WHERE status = 'queued' OR status = 'running' ORDER BY queued", [])? {
        let Turn { id: turn_id, thread_id, queued_at, started_at, queue_hold, .. } = turn;
        match started_at {
            Some(started_at) => schedule.running.push(Running { turn_id, thread_id, started_at }),
            None => {
                let position = schedule.queued.len();
                schedule.queued.push(Queued { turn_id, thread_id, position, queued_at, queue_hold });
            }
        }
    }
    Ok(schedule)
}

/// The same with nothing of these conversations. What waits has its place among what is left.
pub fn without(Schedule { running, queued }: &Schedule, hidden: &[ThreadId]) -> Schedule {
    let queued = queued.iter().filter(|turn| !hidden.contains(&turn.thread_id));
    Schedule {
        running: running.iter().filter(|turn| !hidden.contains(&turn.thread_id)).copied().collect(),
        queued: queued.enumerate().map(|(position, turn)| Queued { position, ..*turn }).collect(),
    }
}

/// What every agent at work was started from.
pub fn programs(db: &Db) -> Result<Vec<String>> {
    db.all("SELECT data ->> '$.session.program' FROM runs", [], |row| row.get(0))
}

/// The conversations where a turn of an agent runs that does not [stand still](super::pause).
pub fn moving(db: &Db, provider: &str) -> Result<Vec<ThreadId>> {
    let sql = "SELECT thread FROM turns WHERE status = 'running' AND provider = ?1
        AND id NOT IN (SELECT value FROM documents, json_each(documents.data) WHERE documents.id = ?2)";
    db.all(sql, (provider, PAUSED), |row| row.get(0))
}

/// The others where something runs that an agent left running.
pub fn left_running(db: &Db, provider: &str) -> Result<Vec<ThreadId>> {
    let sql = "SELECT runs.id FROM runs CROSS JOIN threads ON threads.id = runs.id
        WHERE threads.data ->> 'providerId' = ?1 AND json_array_length(runs.data, '$.background') > 0";
    let (moving, left) = (moving(db, provider)?, db.all(sql, [provider], |row| row.get(0))?);
    Ok(left.into_iter().filter(|thread| !moving.contains(thread)).collect())
}

/// The conversations an agent works in, in either way.
pub fn working(db: &Db, provider: &str) -> Result<Vec<ThreadId>> {
    Ok([moving(db, provider)?, left_running(db, provider)?].concat())
}

/// Whether no agent works, for whoever has to end them all.
pub fn is_quiet(db: &Db) -> Result<bool> {
    let sql = "SELECT 1 FROM turns WHERE status = 'running'
        UNION SELECT 1 FROM runs WHERE json_array_length(data, '$.background') > 0";
    Ok(db.one::<i64>(sql, [])?.is_none())
}

/// The turns of a conversation that are not over: the one that runs, then those that wait for it.
pub fn active(db: &Db, thread: ThreadId) -> Result<Vec<Turn>> {
    // The `+` has SQLite look among the few turns that are not over, rather than at every turn of the conversation.
    let sql =
        "WHERE +thread = ?1 AND (status = 'queued' OR status = 'running') ORDER BY status = 'queued', queued, rowid";
    db.rows(sql, [thread])
}

pub fn running(db: &Db, thread: ThreadId) -> Result<Option<Turn>> {
    Ok(active(db, thread)?.into_iter().next().filter(|turn| turn.status == TurnStatus::Running))
}

pub fn has_running(db: &Db, thread: ThreadId) -> Result<bool> {
    Ok(running(db, thread)?.is_some())
}

/// Whether nothing runs in a conversation, nor waits to.
pub fn is_free(db: &Db, thread: ThreadId) -> Result<bool> {
    Ok(active(db, thread)?.is_empty())
}

/// The turn whose agent takes what is added to it, and the last call that ended there.
pub fn last_call(db: &Db, thread: ThreadId) -> Result<Option<(TurnId, String)>> {
    let run = db.find::<Run>(thread)?.filter(|run| !run.interrupted);
    Ok(run.and_then(|run| run.last_call.filter(|(turn, _)| run.turn == Some(*turn))))
}

/// The turn under which a conversation shows what is new: the one that runs, or the last one.
pub fn shown_last(db: &Db, thread: ThreadId) -> Result<Option<Turn>> {
    if let Some(turn) = running(db, thread)?.filter(|turn| !is_ping(turn)) {
        return Ok(Some(turn));
    }
    last(db, thread)
}

/// Those that only [kept it warm](super::warm) are not its own: nobody is shown one.
pub fn last(db: &Db, thread: ThreadId) -> Result<Option<Turn>> {
    let last = "WHERE thread = ?1 AND coalesce(data ->> '$.execution.operation', '') <> 'keepalive'
                ORDER BY queued DESC, rowid DESC LIMIT 1";
    Ok(db.rows(last, [thread])?.pop())
}

/// The last one that says something of the task: making room and staying warm do not.
pub fn last_work(db: &Db, thread: ThreadId) -> Result<Option<Turn>> {
    let last = "WHERE thread = ?1 AND coalesce(data ->> '$.execution.operation', '') NOT IN ('compact', 'keepalive')
                ORDER BY queued DESC, rowid DESC LIMIT 1";
    Ok(db.rows(last, [thread])?.pop())
}

/// The same, of those that began.
pub fn last_own(db: &Db, thread: ThreadId) -> Result<Option<Turn>> {
    let last = "WHERE thread = ?1 AND status <> 'queued'
                AND coalesce(data ->> '$.execution.operation', '') <> 'keepalive'
                ORDER BY queued DESC, rowid DESC LIMIT 1";
    Ok(db.rows(last, [thread])?.pop())
}

/// Whether a turn is only a person's, who may want it to end for the next prompt: nobody else waits for what comes of
/// it, and nothing goes on after it.
pub fn can_be_cut(db: &Db, turn: TurnId) -> Result<bool> {
    let Turn { thread_id: thread, execution, .. } = db.get(turn)?;
    Ok(execution.operation.is_none() && !goals::goes_on(db, thread)? && !agent::is_awaited(db, thread)?)
}

/// Whether a turn is no work, only what keeps a conversation in shape: making room, or staying warm.
pub fn is_upkeep(turn: &Turn) -> bool {
    matches!(turn.execution.operation, Some(Operation::Compact | Operation::Keepalive))
}

pub fn last_begun(db: &Db, thread: ThreadId) -> Result<Option<Turn>> {
    let last = "WHERE thread = ?1 AND status <> 'queued' ORDER BY queued DESC, rowid DESC LIMIT 1";
    Ok(db.rows(last, [thread])?.pop())
}
