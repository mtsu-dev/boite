//! A conversation put aside until later. It comes back at that moment, or earlier if something waits for a person.

use crate::{
    error::{Error, Result},
    pulls,
    store::Tx,
    timers::{self, Timer},
};
use api::{
    ThreadId, Time,
    threads::{SnoozeParams, Thread},
};
use serde_json::json;
use std::time::Duration;

const LONGEST: Duration = Duration::from_secs(366 * 24 * 60 * 60);

pub fn snooze(tx: &mut Tx, SnoozeParams { thread_id, until }: SnoozeParams) -> Result<Thread> {
    let thread = tx.get::<Thread>(thread_id)?;
    if let Some(until) = until {
        let refused = |field: &str, expected: &str, why: String| {
            let data = json!({ "threadId": thread_id, "field": field, "expected": expected });
            Err(Error::Because(why, data))
        };
        if thread.incognito {
            let why = format!("threadId: {thread_id} is an incognito conversation, which no list shows");
            return refused("threadId", "a thread that is not incognito", why);
        }
        if thread.archived {
            let why = format!("threadId: {thread_id} is archived; restore it before putting it off");
            return refused("threadId", "a thread that is not archived", why);
        }
        if until <= tx.now || until > tx.now + LONGEST {
            let why = "Choose a moment within a year from now.".into();
            return refused("until", "a future timestamp within a year, or null", why);
        }
        timers::set(tx, &Timer::Snooze(thread_id), until)?;
    }
    put(tx, thread_id, until)?;
    tx.get(thread_id)
}

/// Something in it cannot wait.
pub fn end(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    put(tx, thread, None)
}

fn put(tx: &mut Tx, thread: ThreadId, until: Option<Time>) -> Result<()> {
    if tx.get::<Thread>(thread)?.snoozed_until != until {
        tx.edit(thread, |thread: &mut Thread| thread.snoozed_until = until)?;
        if until.is_none() {
            pulls::back(tx, thread)?;
        }
    }
    Ok(())
}

pub fn due(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    if tx.find::<Thread>(thread)?.is_some_and(|thread| thread.snoozed_until.is_some()) {
        tx.edit(thread, |thread: &mut Thread| (thread.snoozed_until, thread.unread) = (None, true))?;
        pulls::back(tx, thread)?;
    }
    Ok(())
}
