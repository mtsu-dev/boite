//! A journal that is damaged. Nothing here repairs it, and nothing takes its place: it stays to the byte as it was found,
//! and a person is told where it is and what to do.

use super::Row;
use crate::error::{Result, log};
use anyhow::anyhow;
use rusqlite::ErrorCode;
use std::{
    error::Error,
    fmt::{self, Display, Formatter},
    fs,
    path::Path,
};

/// SQLite takes an empty file for a new journal, and erases the log beside it, which may have all that was said.
pub(super) fn refuse_lone_log(path: &Path) -> Result<()> {
    let length = |path: &Path| fs::metadata(path).map_or(0, |file| file.len());
    let log = super::log_of(path);
    if length(path) == 0 && length(&log) > 0 { Err(say(path).into()) } else { Ok(()) }
}

/// Why the core cannot start with the journal at `path`. When that is for what the file has, it is said to a person, and
/// the log has the rest.
pub fn told(path: &Path, error: anyhow::Error) -> anyhow::Error {
    if !is_damaged(&error) {
        return error;
    }
    log!(Error, "{error:#}");
    say(path)
}

/// Both apps know this sentence by its words, and say it in the language of the person.
fn say(path: &Path) -> anyhow::Error {
    anyhow!(
        "{} is damaged, so Boite cannot open your conversations. It was left as it is. Move it to another folder, with boite.db-wal and boite.db-shm if they are there, and keep them: part of it can sometimes be recovered. Then put a copy you saved in its place, or Boite starts without your conversations.",
        path.display()
    )
}

fn is_damaged(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        let code = cause.downcast_ref::<rusqlite::Error>().and_then(rusqlite::Error::sqlite_error_code);
        matches!(code, Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)) || cause.is::<Unread>()
    })
}

/// A row that does not read, with its table.
#[derive(Debug)]
pub(super) struct Unread(&'static str, serde_json::Error);

impl Unread {
    pub fn of<R: Row>(why: serde_json::Error) -> Self {
        Self(R::TABLE, why)
    }
}

impl Display for Unread {
    fn fmt(&self, to: &mut Formatter) -> fmt::Result {
        write!(to, "a row of {} cannot be read: {}", self.0, self.1)
    }
}

impl Error for Unread {}
