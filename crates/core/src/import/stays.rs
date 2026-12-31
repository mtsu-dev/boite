//! What stays in the old journal. Nothing does without a line in the log that says why.

use super::{Old, disk::is_full, marks, rows};
use crate::{
    error::{Result, log},
    store::Tx,
};
use api::ThreadId;
use rusqlite::ErrorCode;
use std::{collections::BTreeMap, fmt::Display, io};

impl Old {
    /// The conversations that are to come in, in the order in which they are likely to be wanted.
    pub(super) fn ids(&self) -> Result<Vec<ThreadId>> {
        let (mut ids, mut left) = (vec![], BTreeMap::<String, usize>::new());
        let mut all = self.db.prepare(&rows::threads(self.mode))?;
        for row in all.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))? {
            match row? {
                (id, None) => ids.push(id),
                (_, Some(why)) => *left.entry(why).or_default() += 1,
            }
        }
        for (why, count) in left {
            log!("import: {count} conversations stay there: {why}");
        }
        Ok(ids)
    }

    /// Brings in something that changed there. What is refused of it stays there, for the core has to start.
    pub(super) fn follows(&self, what: &str, bring: impl FnOnce(&mut Tx) -> Result<()>) -> Result<()> {
        self.app.write(bring).or_else(|error| self.stays(what, error.into_anyhow()))
    }

    /// Something cannot be read. An error that is not of that thing alone comes back.
    pub(super) fn stays(&self, what: impl Display, error: anyhow::Error) -> Result<()> {
        let is_its_own = match error.downcast_ref() {
            // The first is what SQLite says of a text that is not JSON.
            // A damaged page has a few rows, and the others are as good as ever.
            Some(rusqlite::Error::SqliteFailure(error, _)) => {
                matches!(error.code, ErrorCode::Unknown | ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
            }
            _ => !error.downcast_ref::<io::Error>().is_some_and(is_full),
        };
        if !is_its_own {
            return Err(error.into());
        }
        // An error may quote what a person wrote.
        let said = error.to_string();
        let (head, tail) = (said.split('"').next().unwrap_or_default(), said.rsplit('"').next().unwrap_or_default());
        log!("import: {what} stays there: {head}{}", if head.len() < said.len() { tail } else { "" });
        self.unread.set(self.unread.get() + 1);
        Ok(())
    }

    /// Notes how much could not be read since the last time, with a conversation that came in or at the end of all.
    pub(super) fn lacks_some(&self, tx: &mut Tx) -> Result<()> {
        let unread = self.unread.get();
        let more = unread - self.noted.replace(unread);
        if more > 0 { marks::lacks(tx, more) } else { Ok(()) }
    }
}
