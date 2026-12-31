//! What leaves a conversation that stays: an hour after a turn the pictures that its calls gave, and a week after it all
//! that nobody reads any more. What was said stays, and so does the row of each part: only [what is left](left) of it
//! is written again.
//!
//! No one waits for it. The turns are gone through in the order they ended in, and the journal remembers how far, so that
//! a core that stops in between goes on from there. What an import brings in later is older than that, and says so.

mod left;

use super::{Place, pack, unpack};
use crate::{
    App, attachments,
    error::{Result, log},
    store::{Db, Document, Tx},
};
use api::{
    ThreadId, Time, TurnId,
    messages::{Part, Role},
    turns::Turn,
};
use left::Age;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::{mem, time::Duration};

const HOUR: Duration = Duration::from_secs(60 * 60);
const WEEK: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// How many turns are gone through before the journal remembers it.
const TURNS: i64 = 100;
/// How many parts are read at once, and how many one change writes, or bytes of what was there and of what is left: every
/// other change waits for it.
const PARTS: usize = 64;
const BYTES: usize = 1 << 20;
/// How much of the log of our journal is filled before it goes into the file.
const LOG: usize = 4 << 20;

/// The last turns that were gone through, by when they ended: for those of an hour, and for those of a week.
#[derive(Clone, Copy, Default, Serialize, Deserialize)]
struct Through {
    hour: Time,
    week: Time,
}

impl Document for Through {
    const NAME: &'static str = "faded";
    type Id = &'static str;
}

impl Through {
    fn read(db: &Db) -> Result<Self> {
        Self::of(db, "turns")
    }

    /// The age to which a turn was gone through that ended then.
    fn age(self, ended: Time) -> Option<Age> {
        if ended <= self.week { Some(Age::Week) } else { (ended <= self.hour).then_some(Age::Hour) }
    }

    /// All that ended up to `last` has lost what it does at this age. A week is more than an hour.
    fn reach(tx: &mut Tx, age: Age, last: Time) -> Result<()> {
        let Self { hour, week } = Self::read(tx)?;
        let week = if age == Age::Week { last } else { week };
        Self { hour: hour.max(last), week }.put(tx, "turns")
    }
}

/// A conversation some of which came in, and when the last of it did.
#[derive(Default, PartialEq, Serialize, Deserialize)]
struct Late(Time);

impl Document for Late {
    const NAME: &'static str = "late";
    type Id = ThreadId;
}

/// Something came into a conversation that may be older than what was gone through.
pub fn came_late(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    Late(tx.now).put(tx, thread)
}

/// Whether a turn ended so long ago that hardly anything of it is left but what was said.
pub fn is_old(turn: &Turn) -> bool {
    turn.finished_at.is_some_and(|ended| ended <= Time::now() - WEEK)
}

/// What is left of a part of such a turn, [packed](pack) before and after.
pub fn left_of((copy, body): (String, Option<Vec<u8>>)) -> Result<(String, Option<Vec<u8>>)> {
    match left::left(unpack(&copy, None)?, Age::Week, || unpack(&copy, body.clone()))? {
        Some(part) => pack(&part, Role::Assistant, serde_json::to_string(&part)?),
        None => Ok((copy, body)),
    }
}

/// The same of one that shows a file, when that is not left.
pub fn left_of_file(part: &Part) -> Result<Option<Part>> {
    let is_file = matches!(part, Part::Image(_) | Part::File(_) | Part::Artifact(_));
    if is_file { left::left(part.clone(), Age::Week, || Ok(part.clone())) } else { Ok(None) }
}

/// Goes through what became old enough since the last time, unless that still goes on.
pub fn fade(app: &'static App) -> Result<()> {
    static ALONE: Mutex<()> = Mutex::new(());
    let Some(_alone) = ALONE.try_lock() else { return Ok(()) };
    let now = Time::now();
    let mut pass = Pass { app, logged: 0 };
    for (age, until) in [(Age::Week, now - WEEK), (Age::Hour, now - HOUR)] {
        while let Some((turns, last)) = app.read(|view| next(view, age, until))? {
            if !pass.go_through(turns, |tx| Through::reach(tx, age, last))? {
                return Ok(());
            }
        }
    }
    for thread in app.read(|view| Late::ids(view))? {
        let (came, turns) = app.read(|view| Ok((Late::of(view, thread)?, turns_of(view, thread)?)))?;
        // More of it may have come meanwhile.
        let done = |tx: &mut Tx| if Late::of(tx, thread)? == came { Late::forget(tx, thread) } else { Ok(()) };
        if !pass.go_through(turns, done)? {
            return Ok(());
        }
    }
    Ok(())
}

/// Turns to go through, each up to an age.
type Turns = Vec<(TurnId, Age)>;

/// The next turns that ended up to `until`, and when the last of them did: all those that did at that moment are here.
fn next(db: &Db, age: Age, until: Time) -> Result<Option<(Turns, Time)>> {
    let Through { hour, week } = Through::read(db)?;
    let from = if age == Age::Week { week } else { hour };
    let sql = "SELECT max(finished) FROM
        (SELECT finished FROM turns WHERE finished > ?1 AND finished <= ?2 ORDER BY finished LIMIT ?3)";
    let Some(last) = db.one::<Option<Time>>(sql, (from, until, TURNS))?.flatten() else { return Ok(None) };
    let ended = "SELECT id FROM turns WHERE finished > ?1 AND finished <= ?2 AND id IS NOT NULL ORDER BY finished";
    Ok(Some((db.all(ended, (from, last), |row| Ok((row.get(0)?, age)))?, last)))
}

/// Those of a conversation that others of their time were gone through with.
fn turns_of(db: &Db, thread: ThreadId) -> Result<Turns> {
    let through = Through::read(db)?;
    let sql =
        "SELECT id, finished FROM turns WHERE thread = ?1 AND finished IS NOT NULL AND id IS NOT NULL ORDER BY queued";
    let turns = db.all(sql, [thread], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(turns.into_iter().filter_map(|(turn, ended)| Some((turn, through.age(ended)?))).collect())
}

struct Pass {
    app: &'static App,
    /// How many bytes of changes the log may still hold.
    logged: usize,
}

impl Pass {
    /// Leaves of each turn what it has from its age on, then says that it is `done`. Whether the core goes on.
    fn go_through(&mut self, turns: Turns, done: impl FnOnce(&mut Tx) -> Result<()>) -> Result<bool> {
        let mut change = Change::default();
        for (turn, age) in turns {
            let mut from = Some(Place { message: i64::MIN, index: 0 });
            while let Some(place) = from {
                let (found, next) = self.app.read(|view| parts(view, turn, place, age))?;
                for part in found {
                    if change.is_full(&part) && !self.write(mem::take(&mut change), |_| Ok(()))? {
                        return Ok(false);
                    }
                    change.bytes += part.bytes;
                    change.parts.push(part);
                }
                from = next;
            }
        }
        self.write(change, done)
    }

    /// Nobody else writes so much in a row, and the log would grow as long as this goes on.
    fn write(&mut self, change: Change, also: impl FnOnce(&mut Tx) -> Result<()>) -> Result<bool> {
        let write = |tx: &mut Tx| {
            let mut files = vec![];
            change.parts.iter().try_for_each(|part| part.write(tx, &mut files))?;
            attachments::let_go(tx, files)?;
            also(tx)
        };
        if self.app.write_aside(write).transpose()?.is_none() {
            return Ok(false);
        }
        self.logged += change.bytes;
        if self.logged > LOG {
            self.app.store.tidy()?;
            self.logged = 0;
        }
        Ok(true)
    }
}

/// A part, and what is left of it.
struct Left {
    place: Place,
    /// Its light copy as it was read: something may become of it before this is written.
    before: String,
    head: String,
    body: Option<Vec<u8>>,
    /// What it takes to write this and to give back the room of what was there.
    bytes: usize,
}

/// What is left of some parts of a turn, and where the next ones are. One that cannot be read stays as it is.
fn parts(db: &Db, turn: TurnId, from: Place, age: Age) -> Result<(Vec<Left>, Option<Place>)> {
    let sql = r#"SELECT message, idx, head, coalesce(length(body), 0) FROM messages JOIN parts ON message = messages.seq
        WHERE turn = ?1 AND messages.seq >= ?2 AND (messages.seq > ?2 OR idx >= ?3) AND head NOT LIKE '{"type":"text"%'
        ORDER BY messages.seq, idx LIMIT ?4"#;
    let params = (turn, from.message, from.index as i64, PARTS as i64);
    let found = db.all(sql, params, |row| {
        let place = Place { message: row.get(0)?, index: row.get::<_, i64>(1)? as usize };
        Ok((place, row.get::<_, String>(2)?, row.get::<_, i64>(3)? as usize))
    })?;
    let last = found.last().filter(|_| found.len() == PARTS).map(|(place, ..)| *place);
    let next = last.map(|Place { message, index }| Place { message, index: index + 1 });
    let left = found.into_iter().filter_map(|(place, before, weight)| {
        let left = part(db, place, before, weight, age);
        left.unwrap_or_else(|error| {
            log!("messages: a part of {turn} stays as it is: {error:?}");
            None
        })
    });
    Ok((left.collect(), next))
}

fn part(db: &Db, place: Place, before: String, weight: usize, age: Age) -> Result<Option<Left>> {
    let Some(part) = left::left(unpack(&before, None)?, age, || super::kept(db, place))? else { return Ok(None) };
    let (head, body) = pack(&part, Role::Assistant, serde_json::to_string(&part)?)?;
    let bytes = weight + before.len() + head.len() + body.as_ref().map_or(0, Vec::len);
    Ok(Some(Left { place, before, head, body, bytes }))
}

/// What the next change writes.
#[derive(Default)]
struct Change {
    parts: Vec<Left>,
    bytes: usize,
}

impl Change {
    fn is_full(&self, next: &Left) -> bool {
        self.parts.len() == PARTS || !self.parts.is_empty() && self.bytes + next.bytes > BYTES
    }
}

impl Left {
    /// Writes it in the place of what was read. The file that it no longer shows is one of the `files` to let go of.
    fn write(&self, tx: &mut Tx, files: &mut Vec<String>) -> Result<()> {
        let Place { message, index } = self.place;
        let place = (message, index as i64);
        let sql = "UPDATE parts SET head = ?3, body = ?4 WHERE message = ?1 AND idx = ?2 AND head = ?5";
        if tx.execute(sql, (message, index as i64, &self.head, &self.body, &self.before))? == 0 {
            return Ok(());
        }
        files.extend(attachments::all_held(tx, "message = ?1 AND idx = ?2", place)?);
        tx.execute("DELETE FROM holds WHERE message = ?1 AND idx = ?2", place).map(drop)
    }
}
