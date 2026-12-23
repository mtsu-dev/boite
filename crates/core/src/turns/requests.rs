//! What a request already made, for a client that lost the answer and repeats it.

use crate::{
    error::Result,
    store::{Db, Tx},
    timers::{self, Timer},
};
use api::{ThreadId, Time, TurnId};
use rusqlite::types::{FromSql, ToSql};
use std::{fmt::Display, time::Duration};

/// How long a client may repeat a request whose answer it lost: a phone may be put away for days.
pub const REPEATED: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// What a request is remembered by when a client names it for one conversation. Another may have one of the same name.
pub fn request_in(thread: impl Display, request: &str) -> String {
    format!("{thread}/{request}")
}

/// The turn a request already made, when a client that lost the answer repeats it.
pub fn made<T: FromSql>(db: &Db, request: Option<&str>) -> Result<Option<T>> {
    db.one("SELECT made FROM requests WHERE id = ?1", [request])
}

pub fn remember(tx: &mut Tx, request: Option<&str>, made: impl ToSql) -> Result<()> {
    let Some(request) = request else { return Ok(()) };
    let now = tx.now;
    if tx.one::<i64>("SELECT 1 FROM requests LIMIT 1", [])?.is_none() {
        timers::set(tx, &Timer::Requests, now + REPEATED)?;
    }
    tx.execute("INSERT INTO requests (id, made, at) VALUES (?1, ?2, ?3)", (request, made, now)).map(drop)
}

/// The same for what the Boite before this one made in a conversation, once.
pub fn remember_in(tx: &mut Tx, thread: ThreadId, request: &str, turn: TurnId) -> Result<()> {
    let request = request_in(thread, request);
    let is_known = made::<TurnId>(tx, Some(&request))?.is_some();
    if is_known { Ok(()) } else { remember(tx, Some(&request), turn) }
}

/// Forgets the requests nobody will repeat any more.
pub fn forget_requests(tx: &mut Tx) -> Result<()> {
    let old = tx.now - REPEATED;
    tx.execute("DELETE FROM requests WHERE at <= ?1", [old])?;
    match tx.one::<Time>("SELECT at FROM requests ORDER BY at LIMIT 1", [])? {
        Some(oldest) => timers::set(tx, &Timer::Requests, oldest + REPEATED),
        None => Ok(()),
    }
}
