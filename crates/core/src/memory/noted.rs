//! What a conversation keeps of the programs that were ended for their memory: the lines a person reads in it, and what
//! its agent is still to hear when nothing worked in it.

use crate::{
    error::Result,
    store::{Db, Document, Tx},
    turns::Run,
};
use api::{
    ThreadId,
    trace::{Anchor, MemoryEvent, Noted},
};
use serde::{Deserialize, Serialize};

/// The lines of a conversation, the oldest forgotten first.
const MOST: usize = 100;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Notes {
    events: Vec<MemoryEvent>,
    /// For the agent, in its next turn.
    untold: Vec<String>,
}

impl Document for Notes {
    const NAME: &'static str = "memory";
    type Id = ThreadId;
}

/// A line in the conversation, where its answer stands. Its agent hears of it later, unless it did.
pub fn note(tx: &mut Tx, thread: ThreadId, mut event: MemoryEvent, untold: Option<String>) -> Result<()> {
    let run = tx.find::<Run>(thread)?;
    event.anchor =
        run.and_then(|run| run.stands_at()).map(|(message_id, part_index)| Anchor { message_id, part_index });
    let mut notes = Notes::of(tx, thread)?;
    notes.events.push(event.clone());
    let old = notes.events.len().saturating_sub(MOST);
    notes.events.drain(..old);
    notes.untold.extend(untold);
    notes.put(tx, thread)?;
    tx.emit(&Noted(event));
    Ok(())
}

pub fn of(db: &Db, thread: ThreadId) -> Result<Vec<MemoryEvent>> {
    Ok(Notes::of(db, thread)?.events)
}

/// The same of the Boite before this one.
pub fn take_over(tx: &mut Tx, thread: ThreadId, events: Vec<MemoryEvent>, untold: Vec<String>) -> Result<()> {
    if events.is_empty() && untold.is_empty() { Ok(()) } else { Notes { events, untold }.put(tx, thread) }
}

/// What its agent did not hear yet, before what it is asked.
pub fn before_prompt(tx: &mut Tx, thread: ThreadId) -> Result<String> {
    let mut notes = Notes::of(tx, thread)?;
    if notes.untold.is_empty() {
        return Ok(String::new());
    }
    let told = std::mem::take(&mut notes.untold).into_iter().map(|text| text + "\n\n").collect();
    notes.put(tx, thread)?;
    Ok(told)
}
