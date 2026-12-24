//! A conversation is gone for good, and what its agents kept of it goes too.

use super::{Owned, Whose, on_disk, work};
use crate::{
    App,
    error::{Result, log},
    opencode,
    store::{Db, Tx},
};
use api::ThreadId;
use rusqlite::Params;
use std::collections::{HashMap, HashSet};

/// Which sessions a conversation names, in the trash or not: its own, those its turns had before its account changed or
/// it began anew, and those it can come back to.
const NAMED: &str = "SELECT id AS thread, data ->> 'accountId' AS account, data ->> 'sessionId' AS session FROM threads
    UNION SELECT id, data ->> 'accountId', data ->> 'sessionId' FROM trash
    UNION SELECT thread, data ->> '$.execution.accountId', data ->> '$.execution.sessionId' FROM turns
    UNION SELECT thread, data ->> '$.execution.accountId', data ->> '$.checkpoint.sessionId' FROM turns
    UNION SELECT substr(documents.id, 6), saved.key, saved.value ->> 'session'
        FROM documents, json_each(documents.data, '$.saved') AS saved WHERE documents.id GLOB 'left/*'";

/// An account that is gone may have been the usual login, and counts as that.
pub fn named(db: &Db, which: &str, params: impl Params) -> Result<Vec<Owned>> {
    let sql = format!(
        "SELECT DISTINCT data ->> 'isolationDir', session FROM ({NAMED}) LEFT JOIN accounts ON id = account
         WHERE session IS NOT NULL AND {which}"
    );
    db.all(&sql, params, |row| Ok((row.get(0)?, row.get(1)?)))
}

/// What each conversation has for itself. A copy of one goes on from what the first has until it has its own.
pub fn owned(db: &Db) -> Result<HashMap<ThreadId, Vec<Owned>>> {
    let sql = format!(
        "SELECT min(thread), data ->> 'isolationDir' AS folder, session FROM ({NAMED})
         LEFT JOIN accounts ON id = account WHERE session IS NOT NULL
         GROUP BY folder, session HAVING count(DISTINCT thread) = 1"
    );
    let mut owned = HashMap::<_, Vec<_>>::new();
    for (thread, own) in db.all(&sql, [], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))))? {
        owned.entry(thread).or_default().push(own);
    }
    Ok(owned)
}

/// These conversations are about to be forgotten. What no other one goes on from is taken away, once they are.
pub fn gone(tx: &mut Tx, threads: &[ThreadId]) -> Result<()> {
    let sessions = threads.iter().map(|thread| named(tx, "thread = ?1", [thread])).collect::<Result<Vec<_>>>()?;
    let sessions = sessions.into_iter().flatten().collect();
    tx.then(move |app| leave(app, sessions));
    let threads = threads.to_vec();
    tx.then(move |app| {
        tokio::task::spawn_blocking(move || {
            if let Err(error) = opencode::forget(app, &threads) {
                log!("transcripts: a database of a conversation that is gone stays: {error:?}");
            }
        });
    });
    Ok(())
}

pub fn leave(app: &'static App, sessions: HashSet<Owned>) {
    if sessions.is_empty() {
        return;
    }
    tokio::task::spawn_blocking(move || {
        if let Err(error) = remove(app, &sessions) {
            log!("transcripts: what an agent kept of a conversation that is gone stays: {error:?}");
        }
    });
}

fn remove(app: &'static App, sessions: &HashSet<Owned>) -> Result<()> {
    let mut disk = on_disk(app, Whose::Ours)?;
    // As late as this: another conversation may have taken one up.
    let still = app.read(|view| named(view, "true", []))?.into_iter().collect();
    for files in sessions.difference(&still).filter_map(|session| disk.remove(session)) {
        work::remove(&files)?;
    }
    Ok(())
}
