//! What a request already made, for a client that lost the answer and repeats it.

use crate::{
    error::{Error, Result},
    store::{Db, Tx},
    timers::{self, Timer},
    token,
};
use api::{ThreadId, Time, TurnId, messages::Attachment};
use rusqlite::types::{FromSql, ToSql};
use serde_json::{Value, json};
use std::{fmt::Display, time::Duration};

/// How long a client may repeat a request whose answer it lost: a phone may be put away for days.
pub const REPEATED: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// The field that names a request.
const REQUEST_ID: &str = "clientRequestId";

/// What a request is remembered by when a client names it for one conversation. Another may have one of the same name.
pub fn request_in(thread: impl Display, request: &str) -> String {
    format!("{thread}/{request}")
}

/// The turn a request already made, when a client that lost the answer repeats it.
pub fn made<T: FromSql>(db: &Db, request: Option<&str>) -> Result<Option<T>> {
    db.one("SELECT made FROM requests WHERE id = ?1", [request])
}

/// The same, for a request that says this now. One that said something else is another, and gets nothing.
pub fn made_saying<T: FromSql>(db: &Db, request: Option<&str>, said: &str) -> Result<Option<T>> {
    let before = db.one::<Option<String>>("SELECT said FROM requests WHERE id = ?1", [request])?.flatten();
    if before.is_some_and(|before| before != said) {
        return Err(reused("clientRequestId was already used for different content"));
    }
    made(db, request)
}

pub fn reused(why: &str) -> Error {
    Error::Because(why.into(), json!({ "field": REQUEST_ID, "expected": "a new id for something else" }))
}

/// What stands for a prompt with its files and what it points at.
pub fn content(prompt: &str, attachments: &[Attachment], references: &[Value]) -> String {
    let files = attachments.iter().map(|file| (file.kind, &file.name, &file.mime_type, &file.data)).collect::<Vec<_>>();
    match (files.is_empty(), references.is_empty()) {
        (true, true) => token::hash(prompt),
        (_, true) => token::hash(json!([prompt, files]).to_string()),
        _ => token::hash(json!([prompt, files, references]).to_string()),
    }
}

/// Refuses a name that a client gave a request, unless it is one.
pub fn check_request(request: &str) -> Result<()> {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-';
    if (1..=128).contains(&request.len()) && request.bytes().all(is_plain) {
        return Ok(());
    }
    let expected = "1 to 128 URL-safe characters";
    Err(Error::Because(
        format!("{REQUEST_ID} must contain {expected}"),
        json!({ "field": REQUEST_ID, "expected": expected }),
    ))
}

pub fn remember(tx: &mut Tx, request: Option<&str>, made: impl ToSql) -> Result<()> {
    remember_saying(tx, request, made, None)
}

/// The same, with what the request [said](content).
pub fn remember_saying(tx: &mut Tx, request: Option<&str>, made: impl ToSql, said: Option<&str>) -> Result<()> {
    let Some(request) = request else { return Ok(()) };
    let now = tx.now;
    if tx.one::<i64>("SELECT 1 FROM requests LIMIT 1", [])?.is_none() {
        timers::set(tx, &Timer::Requests, now + REPEATED)?;
    }
    let sql = "INSERT INTO requests (id, made, at, said) VALUES (?1, ?2, ?3, ?4)";
    tx.execute(sql, (request, made, now, said)).map(drop)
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
