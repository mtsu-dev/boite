//! Who holds a file: a part of a message by its place, or something by a name of its own. One that nobody holds leaves the
//! disk, a day later when a prompt may be about to name it.

use super::{Stored, folder, is_named};
use crate::{
    App,
    error::{Result, log},
    messages::Place,
    store::{Db, Tx},
    timers::{self, Timer},
};
use api::{
    ThreadId, Time,
    attachments::LARGEST,
    messages::{Artifact, File, Image, Part},
};
use std::{collections::HashSet, fs, time::Duration};

/// How long a file waits for the prompt it was sent for.
const KEPT: Duration = Duration::from_secs(24 * 60 * 60);

/// How long one that was given back still waits: the same bytes have one name, and another prompt may be about to say it.
const GIVEN_BACK: Duration = Duration::from_secs(10 * 60);

/// The part that a message keeps of a file a prompt names. The message holds the file from here on.
pub fn hold(tx: &mut Tx, Place { message, index }: Place, part: &Part) -> Result<Option<Part>> {
    let file = match part {
        Part::Image(Image { data, .. }) | Part::File(File { data, .. }) if is_named(data) => Stored::named(tx, data)?,
        // One of an old journal may be gone.
        Part::Artifact(Artifact { id, .. }) => match Stored::find(tx, id)? {
            Some(file) => file,
            None => return Ok(None),
        },
        _ => return Ok(None),
    };
    let sql = "INSERT OR REPLACE INTO holds (file, message, idx) VALUES (?1, ?2, ?3)";
    tx.execute(sql, (&file.id, message, index as i64))?;
    tx.execute("UPDATE files SET until = NULL WHERE id = ?1", [&file.id])?;
    let mut part = part.clone();
    if let Part::Image(Image { data, outline, .. }) | Part::File(File { data, outline, .. }) = &mut part {
        // One that is too large to travel stays named, and says how much it weighs.
        if file.bytes() <= LARGEST {
            (*data, *outline) = (String::new(), file.outline);
        } else {
            outline.bytes = file.outline.bytes;
        }
    }
    Ok(Some(part))
}

/// What has this name holds these files from here on, by their ids, and no other. It lets one go when its prompt is sent,
/// which may name the file a moment later. One that was given back before waits no longer for it.
pub fn hold_all(tx: &mut Tx, name: &str, files: &HashSet<&str>) -> Result<()> {
    let before = all_held(tx, "name = ?1", [name])?;
    for id in files.iter().filter(|id| !before.iter().any(|held| held == *id)) {
        tx.execute("INSERT INTO holds (file, name) VALUES (?1, ?2)", (id, name))?;
        tx.execute("UPDATE files SET until = NULL WHERE id = ?1", [id])?;
    }
    for id in before.iter().filter(|id| !files.contains(&***id)) {
        tx.execute("DELETE FROM holds WHERE name = ?1 AND file = ?2", (name, id))?;
        if tx.one::<i64>("SELECT 1 FROM files WHERE id = ?1 AND until IS NOT NULL", [id])?.is_none() {
            await_prompt(tx, id)?;
        }
    }
    Ok(())
}

/// A conversation is gone for good, and what was named after it.
pub fn forget_thread(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    // Most rows are of a message and have no name: from the first one that has, along the index of names.
    let named = "name > '' AND name LIKE '%/' || ?1";
    let files = tx.all(&format!("SELECT file FROM holds WHERE {named}"), [thread], |row| row.get(0))?;
    tx.execute(&format!("DELETE FROM holds WHERE {named}"), [thread])?;
    let_go(tx, files)
}

/// The file a part of a message holds, if it does.
pub(super) fn held(db: &Db, Place { message, index }: Place) -> Result<Option<Stored>> {
    let id = db.one::<String>("SELECT file FROM holds WHERE message = ?1 AND idx = ?2", (message, index as i64))?;
    id.map_or(Ok(None), |id| Stored::find(db, &id))
}

/// The same, as a prompt names it.
pub fn name(db: &Db, place: Place) -> Result<Option<String>> {
    Ok(held(db, place)?.map(|file| file.name()))
}

/// The same, as an agent opens it.
pub fn path(tx: &Tx, place: Place) -> Result<Option<String>> {
    Ok(held(tx, place)?.map(|file| file.path(tx.app).to_string_lossy().into()))
}

/// A copy of a message holds what the message does.
pub fn hold_too(tx: &mut Tx, message: i64, copy: i64) -> Result<()> {
    let sql = "INSERT INTO holds (file, message, idx) SELECT file, ?2, idx FROM holds WHERE message = ?1";
    tx.execute(sql, (message, copy)).map(drop)
}

/// The files that `what` holds, a condition on the rows of `holds`.
pub fn all_held(db: &Db, what: &str, params: impl rusqlite::Params) -> Result<Vec<String>> {
    db.all(&format!("SELECT DISTINCT file FROM holds WHERE {what}"), params, |row| row.get(0))
}

/// Gives a file that nobody holds a day more, for the prompt that is about to name it.
pub(super) fn await_prompt(tx: &mut Tx, id: &str) -> Result<()> {
    let until = tx.now + KEPT;
    tx.execute("UPDATE files SET until = ?2 WHERE id = ?1", (id, until))?;
    if tx.one::<i64>("SELECT 1 FROM timers WHERE what = ?1", [serde_json::to_string(&Timer::Files)?])?.is_none() {
        timers::set(tx, &Timer::Files, until)?;
    }
    Ok(())
}

/// The prompt that these were sent for will not name them. Those that nobody holds leave soon, not a day later. The record
/// of that prompt may say so a moment after: until then it holds them.
pub(super) fn give_back(tx: &mut Tx, ids: &[String]) -> Result<()> {
    let until = tx.now + GIVEN_BACK;
    for id in ids {
        let unsaid = "UPDATE files SET until = ?2 WHERE id = ?1 AND (until > ?2 OR until IS NULL
                      AND NOT EXISTS (SELECT 1 FROM holds WHERE file = ?1 AND message IS NOT NULL))";
        if tx.execute(unsaid, (id, until))? > 0 {
            timers::hasten(tx, &Timer::Files, until)?;
        }
    }
    Ok(())
}

/// Something no longer holds these files. Those that nothing else does leave, once a power cut cannot bring back what
/// named them.
pub fn let_go(tx: &mut Tx, files: Vec<String>) -> Result<()> {
    let unused = "DELETE FROM files WHERE id = ?1 AND until IS NULL
                  AND NOT EXISTS (SELECT 1 FROM holds WHERE file = files.id)";
    let mut left = vec![];
    for id in files {
        if tx.execute(unused, [&id])? > 0 {
            left.push(id);
        }
    }
    if !left.is_empty() {
        tx.then(move |app| match app.store.make_sure() {
            Ok(()) => left.iter().for_each(|id| erase(app, id)),
            Err(error) => log!("files: {} stay on the disk: {error:?}", left.len()),
        });
    }
    Ok(())
}

/// No prompt will name this one after all.
pub(super) fn discard(tx: &mut Tx, id: String) -> Result<()> {
    tx.execute("UPDATE files SET until = NULL WHERE id = ?1", [&id])?;
    let_go(tx, vec![id])
}

/// Looks again at the files that were sent long ago.
pub fn review(tx: &mut Tx) -> Result<()> {
    let old = tx.all("SELECT id FROM files WHERE until <= ?1", [tx.now], |row| row.get(0))?;
    tx.execute("UPDATE files SET until = NULL WHERE until <= ?1", [tx.now])?;
    let_go(tx, old)?;
    match tx.one::<Time>("SELECT until FROM files WHERE until IS NOT NULL ORDER BY until LIMIT 1", [])? {
        Some(next) => timers::set(tx, &Timer::Files, next),
        None => Ok(()),
    }
}

/// Removes a file from the disk, unless it came back in the meantime.
pub(super) fn erase(app: &'static App, id: &str) {
    let erased = app.write(|tx| {
        if Stored::find(tx, id)?.is_none() {
            fs::remove_dir_all(folder(app, id))?;
        }
        Ok(())
    });
    if let Err(error) = erased {
        log!("files: {id} could not be removed: {error:?}");
    }
}
