//! A conversation is gone for good, and what its agents kept of it goes too.

use super::{Owned, Whose, on_disk, work};
use crate::{
    App,
    error::{Result, log},
    incognito::LEAVE,
    opencode,
    store::{Db, Tx},
};
use api::ThreadId;
use rusqlite::Params;
use std::collections::{HashMap, HashSet};
use tokio::{
    sync::Mutex,
    task::spawn_blocking,
    time::{Duration, Instant, sleep},
};

/// How long what an ended agent held may take to be free, before this core ends without it.
const LET_GO: Duration = Duration::from_secs(2);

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

/// What agents have of conversations that are gone, until it is erased.
pub struct Gone {
    /// Their agents have left by then.
    due: Instant,
    threads: Vec<ThreadId>,
    sessions: HashSet<Owned>,
}

impl Gone {
    /// Takes those whose agents have left by then, as one: a look at the disk does for all.
    fn take(gone: &mut Vec<Self>, by: Instant) -> Self {
        let mut all = Self { due: by, threads: vec![], sessions: HashSet::new() };
        for one in gone.extract_if(.., |one| one.due <= by) {
            all.threads.extend(one.threads);
            all.sessions.extend(one.sessions);
        }
        all
    }
}

/// These conversations are about to be forgotten. What no other one goes on from is taken away, once they are and their
/// agents left it: Windows erases nothing that one holds, and elsewhere one at work writes it again.
pub fn gone(tx: &mut Tx, threads: &[ThreadId]) -> Result<()> {
    let sessions = threads.iter().map(|thread| named(tx, "thread = ?1", [thread])).collect::<Result<Vec<_>>>()?;
    let (threads, sessions) = (threads.to_vec(), sessions.into_iter().flatten().collect());
    tx.then(move |app| {
        app.gone.lock().push(Gone { due: Instant::now() + LEAVE, threads, sessions });
        tokio::spawn(async move {
            sleep(LEAVE).await;
            erase_due(app, Instant::now(), true).await;
        });
    });
    Ok(())
}

pub fn leave(app: &'static App, sessions: HashSet<Owned>) {
    let now = Instant::now();
    app.gone.lock().push(Gone { due: now, threads: vec![], sessions });
    tokio::spawn(erase_due(app, now, true));
}

/// Erases all that waits for it, as this core ends and its agents with it: nobody knows of it afterwards. Windows lets go
/// of what a program held only a moment after the end of that program.
pub async fn erase(app: &'static App) {
    let start = Instant::now();
    while !erase_due(app, Instant::now() + LEAVE, start.elapsed() > LET_GO).await {
        sleep(Duration::from_millis(50)).await;
    }
}

/// What an agent holds even now waits for the next one, or for the end of this core. Says whether nothing more is to be
/// done: all of it is gone, or the rest `stays` and the log has it.
async fn erase_due(app: &'static App, by: Instant, stays: bool) -> bool {
    // Or the end would not hear of what another one could not erase.
    static ONE: Mutex<()> = Mutex::const_new(());
    let _turn = ONE.lock().await;
    let gone = Gone::take(&mut app.gone.lock(), by);
    if gone.threads.is_empty() && gone.sessions.is_empty() {
        return true;
    }
    let erased = spawn_blocking(move || {
        let (sessions, databases) = (remove(app, &gone.sessions), opencode::forget(app, &gone.threads));
        let Err(error) = sessions.and(databases) else { return true };
        if stays {
            log!("transcripts: what an agent kept of a conversation that is gone stays: {error:?}");
        }
        app.gone.lock().push(gone);
        stays
    });
    erased.await.unwrap_or(true)
}

fn remove(app: &'static App, sessions: &HashSet<Owned>) -> Result<()> {
    if sessions.is_empty() {
        return Ok(());
    }
    let mut disk = on_disk(app, Whose::Ours)?;
    // As late as this: another conversation may have taken one up.
    let still = app.read(|view| named(view, "true", []))?.into_iter().collect();
    // One that an agent holds keeps no other.
    let mut all = Ok(());
    for files in sessions.difference(&still).filter_map(|session| disk.remove(session)) {
        all = all.and(work::remove(&files).map(drop));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One that was deleted just now has an agent that may still write.
    #[test]
    fn each_waits_for_its_own_agents() {
        let now = Instant::now();
        let one = |due, session: &str| Gone { due, threads: vec![], sessions: [(None, session.into())].into() };
        let mut gone = vec![one(now, "left"), one(now + LEAVE, "leaves"), one(now, "left too")];
        assert_eq!((Gone::take(&mut gone, now).sessions.len(), gone.len()), (2, 1));
        assert_eq!(Gone::take(&mut gone, now + LEAVE).sessions, [(None, "leaves".into())].into());
    }
}
