//! Whether a mochi that began a turn by itself has something to say.
//!
//! It ends a turn that found nothing with a [line](is_marked) that says so, and nobody hears of it. Its last words decide:
//! the short sentences on the way were how it worked, and a step that failed is one it got past. What asks its person,
//! what was found for them, a [message](is_message) it wrote on the way and a turn that failed reach them whatever that
//! line says.

use super::{open, words::start};
use crate::{
    error::Result,
    messages,
    store::{Db, Document, Tx},
};
pub use api::turns::{is_its_own, is_marked};
use api::{
    ThreadId, Time, TurnId,
    messages::{MessageState, Role},
    turns::{SPOTTED, Turn, TurnStatus, is_alert, is_message},
};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// What a routine is told while its person has yet to answer the last find of the day.
pub const HELD: &str = "Boite: you sent a [spotted] finding today and the user has not answered it yet: send no other today. Keep what you find for later, or for your morning brief.";

/// What a turn came to.
#[derive(PartialEq)]
pub enum Said {
    Nothing,
    Quiet,
    News,
    /// Something its person has to see.
    Alert,
}

pub fn of(db: &Db, turn: TurnId) -> Result<Said> {
    if alerts(db, turn)? {
        return Ok(Said::Alert);
    }
    let mut said = messages::texts(db, turn)?;
    Ok(match said.pop() {
        None => Said::Nothing,
        Some(last) if is_marked(&last) && !said.iter().any(|said| is_message(said)) => Said::Quiet,
        Some(_) => Said::News,
    })
}

/// Whether the last words of a turn of its own are the [line](is_marked), whatever else is in it.
pub fn says_so(db: &Db, turn: &Turn) -> Result<bool> {
    let is_over = turn.status == TurnStatus::Done && is_its_own(turn);
    Ok(is_over && messages::texts(db, turn.id)?.last().is_some_and(|last| is_marked(last)))
}

/// Whether a turn failed, or anything in it asked, was found or was said by a person, whatever its answer says.
pub fn alerts(db: &Db, turn: TurnId) -> Result<bool> {
    let all = db.all("SELECT seq FROM messages WHERE turn = ?1 ORDER BY seq", [turn], |row| row.get::<_, i64>(0))?;
    for (place, message) in all.into_iter().enumerate() {
        let head = messages::head(db, message)?;
        // The first one is what it was told. A person who wrote after that waits for an answer.
        if head.state == MessageState::Error || place > 0 && head.role == Role::User {
            return Ok(true);
        }
        for part in messages::heads(db, message)? {
            if is_alert(&part.read()?, head.role == Role::Assistant) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// What a mochi waited for as its last turn ended, or as it began one by itself. What it adds then is news to its person.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Before {
    waited: Option<Vec<String>>,
    /// It was told of news that its person has yet to read.
    owes: bool,
}

impl Document for Before {
    const NAME: &'static str = "waited";
    type Id = ThreadId;
}

pub fn began(tx: &mut Tx, thread: ThreadId, brain: &Path, owes: bool) -> Result<()> {
    Before { waited: open::waiting(brain).ok(), owes }.put(tx, thread)
}

/// Whether it waits for more than it did, or has news to pass on. One that cannot tell says it does.
pub fn waits_for_more(db: &Db, thread: ThreadId, brain: &Path) -> Result<bool> {
    let Before { waited: Some(before), owes: false } = Before::of(db, thread)? else { return Ok(true) };
    Ok(open::waiting(brain).map_or(true, |now| now.iter().any(|id| !before.contains(id))))
}

/// Its turn is over: what it waits for now is no news in the next one.
pub fn over(tx: &mut Tx, thread: ThreadId, brain: &Path) -> Result<()> {
    began(tx, thread, brain, false)
}

/// When a mochi last sent a find.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Spotted(Option<Time>);

impl Document for Spotted {
    const NAME: &'static str = "spotted";
    type Id = ThreadId;
}

impl Spotted {
    /// One that another Boite sent since is the last one.
    pub fn again(self, tx: &mut Tx, thread: ThreadId) -> Result<()> {
        Self(self.0.max(Self::of(tx, thread)?.0)).put(tx, thread)
    }
}

/// A turn it began by itself is over: a find in it is the one of the day.
pub fn sent(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let is_find = |line: &str| start(line.trim(), SPOTTED.len()).eq_ignore_ascii_case(SPOTTED);
    match messages::answer(tx, turn.id)? {
        Some(said) if said.lines().any(is_find) => Spotted(Some(tx.now)).put(tx, turn.thread_id),
        _ => Ok(()),
    }
}

/// Whether its person has said nothing since the find of today.
pub fn is_unanswered(db: &Db, thread: ThreadId, midnight: Time) -> Result<bool> {
    let Some(at) = Spotted::of(db, thread)?.0.filter(|at| *at >= midnight) else { return Ok(false) };
    let since = "SELECT 1 FROM turns WHERE thread = ?1 AND queued > ?2 AND data ->> '$.execution.operation' IS NULL
        AND coalesce(data ->> '$.execution.automatic', 0) = 0 LIMIT 1";
    Ok(db.one::<i64>(since, (thread, at))?.is_none())
}
