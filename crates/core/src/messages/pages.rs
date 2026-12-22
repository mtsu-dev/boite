//! The pages of a conversation: a run of its messages, as many as fit.

use super::seq;
use crate::{
    error::Result,
    hub::{Live, Running},
    store::Db,
};
use api::{
    Json, MessageId, ThreadId, merge,
    messages::{ListParams, Message, Page},
    turns::Turn,
};

/// How many messages a page has when nobody says, and the most it ever has.
const PAGE: usize = 120;
const MOST: usize = 200;
/// How much a page weighs at most, but for a message that is alone in it.
const MOST_BYTES: usize = 12 << 20;

const OLDER: &str = "SELECT seq, id, data FROM messages WHERE thread = ?1 AND seq < ?2 ORDER BY seq DESC LIMIT ?3";
const NEWER: &str = "SELECT seq, id, data FROM messages WHERE thread = ?1 AND seq >= ?2 ORDER BY seq LIMIT ?3";

/// Where in its conversation a page is.
#[derive(Clone, Copy, Debug)]
pub enum At {
    End,
    Before(MessageId),
    After(MessageId),
    /// From a message on, counted from the first.
    From(usize),
    /// On both sides of a message, which is always in it.
    Around(MessageId),
}

/// How much of a conversation a page takes.
#[derive(Clone, Copy, Debug)]
pub struct Size {
    pub messages: Option<usize>,
    pub bytes: Option<usize>,
}

struct Row {
    seq: i64,
    id: MessageId,
    message: Json<Message>,
}

pub fn asked(db: &Db, live: &Live, asked: &ListParams) -> Result<Page> {
    let at = match (asked.after, asked.before, asked.from) {
        (Some(id), ..) => At::After(id),
        (_, Some(id), _) => At::Before(id),
        (.., Some(count)) => At::From(count),
        _ => At::End,
    };
    page(db, live, asked.thread_id, at, Size { messages: asked.limit, bytes: asked.max_bytes })
}

pub fn page(db: &Db, live: &Live, thread: ThreadId, at: At, size: Size) -> Result<Page> {
    let most = size.messages.unwrap_or(PAGE).clamp(1, MOST);
    let bytes = size.bytes.unwrap_or(MOST_BYTES).min(MOST_BYTES);
    let running = live.get(thread);
    let read = |sql, from: i64| run(db, running, sql, (thread, from, most), bytes);
    let rows = match at {
        At::End => reversed(read(OLDER, i64::MAX)?),
        At::Before(id) => reversed(read(OLDER, seq(db, thread, id)?)?),
        At::After(id) => read(NEWER, seq(db, thread, id)? + 1)?,
        At::From(count) => {
            let sql = "SELECT seq FROM messages WHERE thread = ?1 ORDER BY seq LIMIT 1 OFFSET ?2";
            db.one::<i64>(sql, (thread, count as i64))?.map_or(Ok(vec![]), |first| read(NEWER, first))?
        }
        At::Around(id) => {
            let from = seq(db, thread, id)?;
            around(reversed(read(OLDER, from)?), read(NEWER, from)?, most, bytes)
        }
    };
    let (first, last) = (rows.first().map(|row| row.seq), rows.last().map(|row| row.seq));
    let count = "SELECT count(*) FROM messages WHERE thread = ?1 AND seq < ?2";
    let offset = match (first, at) {
        (Some(first), _) => db.one::<i64>(count, (thread, first))?.unwrap_or(0) as usize,
        (None, At::From(count)) => count,
        (None, _) => 0,
    };
    let goes_on = "SELECT 1 FROM messages WHERE thread = ?1 AND seq > ?2 LIMIT 1";
    let goes_on = last.map_or(Ok(None), |last| db.one::<i64>(goes_on, (thread, last)))?.is_some();
    let turns = "WHERE thread = ?1 AND (status IN ('queued', 'running') OR id IN (
                 SELECT turn FROM messages WHERE thread = ?1 AND seq BETWEEN ?2 AND ?3)) ORDER BY queued";
    Ok(Page {
        before: rows.first().map(|row| row.id).filter(|_| offset > 0),
        after: rows.last().map(|row| row.id).filter(|_| goes_on),
        messages: rows.into_iter().map(|row| row.message).collect(),
        turns: db.rows::<Turn>(turns, (thread, first, last))?,
        offset,
    })
}

/// Messages one after the other, until there are enough.
fn run(
    db: &Db,
    running: Option<&Running>,
    sql: &str,
    (thread, from, most): (ThreadId, i64, usize),
    bytes: usize,
) -> Result<Vec<Row>> {
    let found = db.all(sql, (thread, from, most as i64), |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
    let (mut rows, mut weight) = (vec![], 0);
    for (seq, id, data) in found {
        let message = shown(db, running, seq, id, data)?;
        weight += message.text().len();
        if weight > bytes && !rows.is_empty() {
            break;
        }
        rows.push(Row { seq, id, message });
    }
    Ok(rows)
}

fn reversed(mut rows: Vec<Row>) -> Vec<Row> {
    rows.reverse();
    rows
}

/// What fits of both sides of the first of `newer`: the longer side gives way.
fn around(mut older: Vec<Row>, mut newer: Vec<Row>, most: usize, bytes: usize) -> Vec<Row> {
    let mut weight = older.iter().chain(&newer).map(|row| row.message.text().len()).sum::<usize>();
    let mut skipped = 0;
    while (weight > bytes || older.len() - skipped + newer.len() > most) && older.len() - skipped + newer.len() > 1 {
        let gone = if older.len() - skipped >= newer.len() {
            skipped += 1;
            &older[skipped - 1]
        } else {
            &newer.pop().expect("the longer side has some")
        };
        weight -= gone.message.text().len();
    }
    older.drain(..skipped);
    older.append(&mut newer);
    older
}

/// A message as a page shows it: what the journal has, under what is still being written.
fn shown(db: &Db, running: Option<&Running>, seq: i64, id: MessageId, data: String) -> Result<Json<Message>> {
    let mut parts =
        db.all("SELECT head FROM parts WHERE message = ?1 ORDER BY idx", [seq], |row| row.get::<_, String>(0))?;
    for (index, part) in running.into_iter().flat_map(|running| running.parts_of(id)) {
        let part = Json::new(part).text().to_string();
        match parts.get_mut(index) {
            Some(place) => *place = part,
            None => parts.push(part),
        }
    }
    Ok(Json::trusted(merge(&data, &format!(r#"{{"parts":[{}]}}"#, parts.join(",")))))
}
