//! A conversation put aside until later. It comes back at that moment, or earlier if something waits for a person.

use crate::{
    error::{Result, refuse},
    pulls,
    store::Tx,
    timers::{self, Timer},
};
use api::{
    ThreadId, Time,
    threads::{SnoozeParams, Thread},
};
use std::time::Duration;

const LONGEST: Duration = Duration::from_secs(366 * 24 * 60 * 60);

pub fn snooze(tx: &mut Tx, SnoozeParams { thread_id, until }: SnoozeParams) -> Result<()> {
    if let Some(until) = until {
        let thread = tx.get::<Thread>(thread_id)?;
        if thread.archived {
            refuse!("This conversation is archived already.");
        }
        if thread.incognito {
            refuse!("This conversation is incognito: no list would bring it back.");
        }
        if until <= tx.now || until > tx.now + LONGEST {
            refuse!("Choose a moment within a year from now.");
        }
        timers::set(tx, &Timer::Snooze(thread_id), until)?;
    }
    put(tx, thread_id, until)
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
