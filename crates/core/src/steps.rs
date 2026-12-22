//! What was done in a turn, without its words: enough for a client to draw one it did not open.

use crate::{
    error::Result,
    messages,
    router::Routes,
    store::{Db, Tx, View},
};
use api::{
    MessageId, ThreadId, Time, TurnId,
    messages::Part,
    steps::{Step, Stepped, Steps, StepsAnswer, Work},
    turns::Turn,
};
use std::collections::BTreeMap;

pub fn routes(routes: &mut Routes) {
    routes.read::<Steps>(|view, asked| {
        let mut done = vec![];
        for thread in asked.thread_ids {
            for turn in turns(view, thread, asked.since)? {
                done.push(work(view, turn)?);
            }
        }
        Ok(StepsAnswer { turns: done })
    });
}

/// The last turn that began, or all those that went on after a moment.
fn turns(db: &Db, thread: ThreadId, since: Option<Time>) -> Result<Vec<Turn>> {
    const LAST: &str = "WHERE thread = ?1 AND status <> 'queued' ORDER BY rowid DESC LIMIT 1";
    const SINCE: &str = "WHERE thread = ?1 AND status <> 'queued' AND coalesce(data ->> 'finishedAt', ?2) >= ?2
                         ORDER BY rowid";
    match since {
        None => db.rows(LAST, [thread]),
        Some(since) => db.rows(SINCE, (thread, since)),
    }
}

fn work(view: &View, turn: Turn) -> Result<Work> {
    let Turn { id: turn_id, thread_id, status, started_at, finished_at, .. } = turn;
    let sql = "SELECT seq, id FROM messages WHERE turn = ?1 AND data ->> 'role' = 'assistant' ORDER BY seq";
    let said = view.all(sql, [turn_id], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, MessageId>(1)?)))?;
    let mut steps = vec![];
    for (message, id) in said {
        let step = |(index, part): (usize, &Part)| Some((index, Step::of(id, index, part)?));
        let written = messages::heads(view, message)?;
        let mut found: BTreeMap<_, _> =
            written.iter().enumerate().filter_map(|(index, part)| step((index, &part.read().ok()?))).collect();
        // What is still being written is not in the journal, or not as it is now.
        found.extend(view.live.get(thread_id).into_iter().flat_map(|running| running.parts_of(id)).filter_map(step));
        steps.extend(found.into_values());
    }
    Ok(Work { thread_id, turn_id, status, started_at, finished_at, steps })
}

/// Tells of a part, if it says that something was done.
pub fn tell(tx: &mut Tx, thread_id: ThreadId, turn_id: TurnId, message_id: MessageId, index: usize, part: &Part) {
    if let Some(step) = Step::of(message_id, index, part) {
        tx.emit(&Stepped { thread_id, turn_id, step });
    }
}
