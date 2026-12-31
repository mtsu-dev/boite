//! How far each thing is that comes in, in a document of its own. That outlives the thing: what a person removed here
//! does not come back.

use crate::{
    error::Result,
    store::{Db, Tx},
};
use api::{ThreadId, Time, threads::Thread};
use serde_json::Value;
use std::{collections::HashSet, fmt::Display};

/// The document that says which old journal is here whole, and [how much](READS) of it the core could read.
pub const DONE: &str = "imported";
/// One more, whenever this core can read what it had to leave there before: it then looks at that journal again, for
/// what never came in. What is here whole needs a rule of its own to be read anew.
pub const READS: i64 = 1;
/// The mark of a conversation that is on the list, or in the trash, without what was said in it.
pub const OUTLINE: Time = Time(0);
/// The same of one from the trash whose turns are here: the rest comes [when somebody asks](super::trash).
pub const ASLEEP: Time = Time(1);
/// The same of one whose words are here, and that nobody had on the list when they came: what was kept beside it comes
/// [with its row](super::trash::wake).
pub const WORDS: Time = Time(2);
/// Whether a mark is one of these three, in a statement: what was kept beside the conversation is not here.
pub const IN_PARTS: &str = "data IN ('0', '1', '2')";

/// The document that says how many things of the conversations that came in could not be read there.
const UNREAD: &str = "imported:unread";

/// The document that says up to when something came in.
pub fn mark(what: impl Display) -> String {
    format!("imported:{what}")
}

/// Whether this never came in, for what does so once. From here on it has.
pub fn is_new(tx: &mut Tx, what: impl Display) -> Result<bool> {
    let (mark, now) = (mark(what), tx.now);
    let is_new = tx.document::<Option<Time>>(&mark)?.is_none();
    if is_new {
        tx.put_document(&mark, &now)?;
    }
    Ok(is_new)
}

pub fn came(db: &Db, what: impl Display) -> Result<Option<Time>> {
    db.document(&mark(what))
}

/// How much could not be read there since the first start, in what came in.
pub fn unread(db: &Db) -> Result<usize> {
    db.document(UNREAD)
}

pub fn lacks(tx: &mut Tx, more: usize) -> Result<()> {
    let count = unread(tx)? + more;
    tx.put_document(UNREAD, &count)
}

/// These have their words, and go on for good without what was kept beside them. Gives those that do.
pub fn settle(tx: &mut Tx, ids: Vec<ThreadId>) -> Result<Vec<ThreadId>> {
    let mut settled = vec![];
    for id in ids {
        if came(tx, id)? == Some(WORDS) {
            let now = tx.now;
            tx.put_document(&mark(id), &now)?;
            settled.push(id);
        }
    }
    Ok(settled)
}

/// Whether the machine is here, for a person who works here since.
pub fn is_here(db: &Db) -> Result<bool> {
    Ok(came(db, "settings")?.is_some())
}

/// Whether that Boite may still be at work beside this one: its machine is here, and never all of what it had.
pub fn is_beside(db: &Db) -> Result<bool> {
    Ok(is_here(db)? && db.document::<Value>(DONE)?.is_null())
}

/// When a conversation that is here last changed.
pub fn moved(db: &Db, id: ThreadId) -> Result<Option<Time>> {
    Ok(db.find::<Thread>(id)?.map(|here| here.updated_at))
}

/// Whether there is something to bring in: it never came, or it went on there and not here.
pub fn is_due(db: &Db, what: impl Display, here: Option<Time>, there: Time) -> Result<bool> {
    let came = came(db, what)?;
    Ok(came == here && came < Some(there))
}

/// The conversations that are not here whole: those where the rest is to come, those asleep, and those off the list
/// whose words are here.
pub fn in_parts(db: &Db) -> Result<[HashSet<ThreadId>; 3]> {
    let sql = "WITH here AS (SELECT id, 0 AS is_away FROM threads UNION ALL SELECT id, 1 FROM trash
          UNION ALL SELECT id, 1 FROM shelved)
        SELECT here.id, is_away * documents.data FROM documents JOIN here ON here.id = substr(documents.id, 10)
        WHERE documents.id >= 'imported:thr_' AND documents.id < 'imported:thr`' AND documents.data IN (?1, ?2, ?3)";
    let marks = [OUTLINE, ASLEEP, WORDS];
    let found: Vec<(ThreadId, Time)> =
        db.all(sql, marks.map(|mark| mark.0.to_string()), |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(marks.map(|mark| found.iter().filter(|(_, it)| *it == mark).map(|(id, _)| *id).collect()))
}
