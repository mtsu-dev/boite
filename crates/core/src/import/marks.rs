//! How far each thing is that comes in, in a document of its own. That outlives the thing: what a person removed here
//! does not come back.

use crate::{
    error::Result,
    store::{Db, Tx},
};
use api::{ThreadId, Time, threads::Thread};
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

/// Whether the machine is here, for a person who works here since.
pub fn is_here(db: &Db) -> Result<bool> {
    Ok(came(db, "settings")?.is_some())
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

/// The conversations that are here without what was said in them: those where that is to come, and those asleep.
pub fn without_words(db: &Db) -> Result<(HashSet<ThreadId>, HashSet<ThreadId>)> {
    let sql = "WITH here AS (SELECT id, 0 AS is_deleted FROM threads UNION ALL SELECT id, 1 FROM trash)
        SELECT here.id, is_deleted AND documents.data = ?2 FROM documents JOIN here ON here.id = substr(documents.id, 10)
        WHERE documents.id >= 'imported:thr_' AND documents.id < 'imported:thr`' AND documents.data IN (?1, ?2)";
    let found: Vec<(ThreadId, bool)> =
        db.all(sql, [OUTLINE, ASLEEP].map(|time| time.0.to_string()), |row| Ok((row.get(0)?, row.get(1)?)))?;
    let those = |asleep: bool| found.iter().filter(|(_, is_asleep)| *is_asleep == asleep).map(|(id, _)| *id).collect();
    Ok((those(false), those(true)))
}
