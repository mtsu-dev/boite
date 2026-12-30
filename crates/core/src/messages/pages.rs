//! The pages of a conversation: a run of its messages, as many as fit, each as its reader wants it.

use super::{
    Place, kept,
    light::{self, Look, Marks},
    seq, stored,
};
use crate::{
    App, attachments,
    error::{Error, Result, refuse},
    hub::Running,
    store::{Db, View},
    words,
};
use api::{
    Json, MessageId, ThreadId, TurnId, merge,
    messages::{Head, Light, ListParams, Message, MessageState, Page, Part, Prompt},
    turns::Turn,
};
use sha2::{Digest, Sha256};

/// How many messages a page has when nobody says, and the most it ever has.
pub const PAGE: usize = 120;
pub const MOST: usize = 200;
/// How many letters of a message tell it from the others of its conversation.
const HINT: usize = 160;
/// How much a page weighs at most, but for a message that is alone in it.
const MOST_BYTES: usize = 12 << 20;
/// The same for one message, when its reader can fetch what it leaves out.
const HEAVY: usize = 8 << 20;

const OLDER: &str = "SELECT seq, data FROM messages WHERE thread = ?1 AND seq < ?2 ORDER BY seq DESC LIMIT ?3";
const NEWER: &str = "SELECT seq, data FROM messages WHERE thread = ?1 AND seq >= ?2 ORDER BY seq LIMIT ?3";
/// The turns of a page: those whose messages it has, then those that wait or run. A conversation has thousands of others.
const TURNS: &str = "SELECT turns.rowid FROM messages JOIN turns ON turns.id = turn
     WHERE messages.thread = ?1 AND messages.seq BETWEEN ?2 AND ?3 AND +turns.thread = ?1
    UNION ALL SELECT rowid FROM turns WHERE (status = 'queued' OR status = 'running') AND +thread = ?1";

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
#[derive(Clone, Copy, Debug, Default)]
pub struct Size {
    pub messages: Option<usize>,
    pub bytes: Option<usize>,
}

/// Whoever reads a conversation, and as what.
#[derive(Clone, Copy)]
pub struct Reader<'a> {
    pub app: &'static App,
    pub db: &'a Db,
    /// What is known only while the core runs.
    pub running: Option<&'a Running>,
    pub thread: ThreadId,
    pub light: Light,
}

/// Messages of a conversation, and what is around them.
pub struct Found {
    pub rows: Vec<Row>,
    /// Theirs, and whatever still waits.
    pub turns: Vec<Turn>,
    pub offset: usize,
    /// There are newer ones.
    pub goes_on: bool,
}

pub struct Row {
    pub seq: i64,
    pub head: Head,
    /// The row it was read from.
    data: String,
    message: Json<Message>,
}

pub fn asked(view: &View, asked: &ListParams) -> Result<Page> {
    let at = match (asked.after, asked.before, asked.from) {
        (Some(id), None, None) => At::After(id),
        (None, Some(id), None) => At::Before(id),
        (None, None, Some(count)) => At::From(count),
        (None, None, None) => At::End,
        _ => refuse!(
            { "threadId": asked.thread_id, "field": "before", "expected": "one of before, after or from" },
            "messages.list takes one of before, for older messages, after, for newer ones, or from, a position"
        ),
    };
    let (thread, light) = (asked.thread_id, asked.light);
    let reader = Reader { app: view.app, db: view, running: view.live.get(thread), thread, light };
    let found = reader.page(at, Size { messages: asked.limit, bytes: asked.max_bytes })?;
    Ok(Page {
        // Whoever goes down has what comes before these.
        before: found.before().filter(|_| asked.after.is_none()),
        after: found.after(),
        offset: found.offset,
        messages: found.rows.into_iter().map(|row| row.message).collect(),
        turns: found.turns,
    })
}

/// The start of all that a person said in a conversation, whatever part of it is on their screen: not the work that
/// another conversation gave, nor each round of a goal or of a loop, nor what asked for a compaction in an older Boite.
pub fn starts(db: &Db, thread: ThreadId) -> Result<Vec<Prompt>> {
    let sql = "SELECT messages.id, substr(coalesce(head ->> 'displayText', head ->> 'text', ''), 1, ?2) FROM messages
        LEFT JOIN parts ON message = messages.seq AND head ->> 'type' = 'text'
        LEFT JOIN turns ON turns.id = messages.turn
        WHERE messages.thread = ?1 AND messages.data ->> 'role' = 'user' AND head ->> 'startedBy' IS NULL
        AND coalesce(head ->> '$.activity.iteration', 1) <= 1
        AND coalesce(turns.data ->> '$.execution.operation', '') <> 'compact'
        AND (messages.seq > (SELECT min(seq) FROM messages WHERE thread = ?1)
            OR NOT EXISTS (SELECT 1 FROM threads WHERE id = ?1 AND parent IS NOT NULL))
        ORDER BY messages.seq, idx";
    let said = db.all(sql, (thread, 2 * HINT as i64), |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?;
    let mut prompts: Vec<Prompt> = Vec::with_capacity(said.len());
    for (id, text) in said {
        // Its first words are enough, and a message of several texts is there once for each.
        if prompts.last().is_none_or(|last| last.id != id) {
            let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
            prompts.push(Prompt { id, text: words::start(&words, HINT) });
        }
    }
    Ok(prompts)
}

impl Found {
    pub fn before(&self) -> Option<MessageId> {
        self.rows.first().map(|row| row.head.id).filter(|_| self.offset > 0)
    }

    pub fn after(&self) -> Option<MessageId> {
        self.rows.last().map(|row| row.head.id).filter(|_| self.goes_on)
    }

    pub fn messages(self) -> Vec<Json<Message>> {
        self.rows.into_iter().map(|row| row.message).collect()
    }

    /// Whether a turn of these messages is over.
    pub fn is_over(&self, turn: TurnId) -> bool {
        self.turns.iter().any(|known| known.id == turn && known.finished_at.is_some())
    }
}

impl Reader<'_> {
    pub fn page(&self, at: At, size: Size) -> Result<Found> {
        let most = size.messages.unwrap_or(PAGE).clamp(1, MOST);
        let bytes = size.bytes.unwrap_or(MOST_BYTES).min(MOST_BYTES);
        let seq = |id| seq(self.db, self.thread, id);
        let rows = match at {
            At::End => reversed(self.run(OLDER, i64::MAX, most, bytes)?),
            At::Before(id) => reversed(self.run(OLDER, seq(id)?, most, bytes)?),
            At::After(id) => self.run(NEWER, seq(id)? + 1, most, bytes)?,
            At::From(count) => {
                let sql = "SELECT seq FROM messages WHERE thread = ?1 ORDER BY seq LIMIT 1 OFFSET ?2";
                let first = self.db.one::<i64>(sql, (self.thread, count as i64))?;
                first.map_or(Ok(vec![]), |first| self.run(NEWER, first, most, bytes))?
            }
            At::Around(id) => {
                let from = seq(id)?;
                let older = reversed(self.run(OLDER, from, most, bytes)?);
                around(older, self.run(NEWER, from, most, bytes)?, most, bytes)
            }
        };
        let nowhere = if let At::From(count) = at { count } else { 0 };
        self.found(rows, nowhere)
    }

    /// All that was said from the message at `seq` on, when that is one page.
    pub fn tail(&self, seq: i64, most: usize) -> Result<Option<Found>> {
        let found = self.found(self.run(NEWER, seq, most, MOST_BYTES)?, 0)?;
        let weight = found.rows.iter().map(|row| row.message.text().len()).sum::<usize>();
        Ok(Some(found).filter(|found| !found.goes_on && weight <= MOST_BYTES))
    }

    fn found(&self, rows: Vec<Row>, nowhere: usize) -> Result<Found> {
        let (thread, first, last) = (self.thread, rows.first().map(|row| row.seq), rows.last().map(|row| row.seq));
        let count = "SELECT count(*) FROM messages WHERE thread = ?1 AND seq < ?2";
        let offset = match first {
            Some(first) => self.db.one::<i64>(count, (thread, first))?.unwrap_or(0) as usize,
            None => nowhere,
        };
        let goes_on = "SELECT 1 FROM messages WHERE thread = ?1 AND seq > ?2 LIMIT 1";
        let goes_on = last.map_or(Ok(None), |last| self.db.one::<i64>(goes_on, (thread, last)))?.is_some();
        let turns = format!("WHERE rowid IN ({TURNS}) ORDER BY queued");
        Ok(Found { turns: self.db.rows::<Turn>(&turns, (thread, first, last))?, rows, offset, goes_on })
    }

    /// Messages one after the other, until there are enough.
    fn run(&self, sql: &str, from: i64, most: usize, bytes: usize) -> Result<Vec<Row>> {
        let found = self.db.all(sql, (self.thread, from, most as i64), |row| Ok((row.get(0)?, row.get(1)?)))?;
        let (mut rows, mut weight) = (vec![], 0);
        for (seq, data) in found {
            let row = self.message(seq, data)?;
            weight += row.message.text().len();
            if weight > bytes && !rows.is_empty() {
                break;
            }
            rows.push(row);
        }
        Ok(rows)
    }

    /// A message as this reader gets it: what the journal has, under what is still being written.
    fn message(&self, seq: i64, data: String) -> Result<Row> {
        let head = serde_json::from_str::<Head>(&data)?;
        let look = Look::page(self.light, &head);
        let mut parts = stored(self.db, seq)?.into_iter().enumerate();
        let mut parts = parts.try_fold(vec![], |mut parts, (index, (copy, is_light))| {
            parts.push(self.part(Place { message: seq, index }, copy, is_light, look)?);
            Ok::<_, Error>(parts)
        })?;
        for (index, part) in self.running.into_iter().flat_map(|running| running.parts_of(head.id)) {
            let part = serde_json::to_string(light::copy(part, look).as_ref().unwrap_or(part))?;
            match parts.get_mut(index) {
                Some(place) => *place = part,
                None => parts.push(part),
            }
        }
        if self.light.compact_tool_parts && parts.iter().map(String::len).sum::<usize>() >= HEAVY {
            parts = self.lighter(seq, parts, look)?;
        }
        parts.retain(|part| !light::is_left_out(part, self.light.omit_tools));
        let message = Json::trusted(merge(&data, &format!(r#"{{"parts":[{}]}}"#, parts.join(","))));
        Ok(Row { seq, head, data, message })
    }

    /// A part from the copy that the journal keeps beside it, which is mostly what is wanted.
    fn part(&self, place: Place, copy: String, is_light: bool, look: Look) -> Result<String> {
        let is_apart = is_light || copy.contains(r#""dataDeferred":true"#);
        if !is_apart && !look.takes_out(&copy) || is_apart && serde_json::from_str::<Marks>(&copy)?.suit(look) {
            return Ok(copy);
        }
        let mut part = kept(self.db, place)?;
        attachments::fill(self.app, self.db, place, &mut part)?;
        Ok(serde_json::to_string(&light::copy(&part, look).unwrap_or(part))?)
    }

    /// The parts of a message that is too heavy to be sent, without all that can be fetched, then without the end of
    /// its longest texts.
    fn lighter(&self, message: i64, parts: Vec<String>, look: Look) -> Result<Vec<String>> {
        let parts = parts.into_iter().enumerate().map(|(index, part)| {
            let whole =
                kept(self.db, Place { message, index }).or_else(|_| Ok::<Part, Error>(serde_json::from_str(&part)?))?;
            Ok(light::copy(&whole, look.strict()).unwrap_or(whole))
        });
        let mut parts = parts.collect::<Result<Vec<_>>>()?;
        let written = |parts: &[Part]| parts.iter().map(serde_json::to_string).collect::<Result<Vec<_>, _>>();
        let texts = written(&parts)?;
        let weight = texts.iter().map(String::len).sum::<usize>();
        if weight < HEAVY || self.light.full_text {
            return Ok(texts);
        }
        light::cut_texts(&mut parts, weight - HEAVY + (64 << 10));
        Ok(written(&parts)?)
    }

    /// What tells whether something changed in a message, wherever it is: also in what its copies leave out.
    pub fn digest(&self, row: &Row) -> Result<[u8; 32]> {
        self.hash_of(row.seq, row.head.id, &row.data)
    }

    /// The same of the `count` messages before a place, from the first.
    pub fn digests(&self, before: i64, count: usize) -> Result<Vec<(MessageId, [u8; 32])>> {
        let read = |row: &rusqlite::Row| Ok((row.get(0)?, row.get::<_, String>(1)?));
        let mut found = self.db.all(OLDER, (self.thread, before, count as i64), read)?;
        found.reverse();
        let one = |(seq, data): (i64, String)| {
            let id = serde_json::from_str::<Head>(&data)?.id;
            Ok((id, self.hash_of(seq, id, &data)?))
        };
        found.into_iter().map(one).collect()
    }

    fn hash_of(&self, seq: i64, id: MessageId, data: &str) -> Result<[u8; 32]> {
        let mut hash = Sha256::new();
        hash.update(data);
        self.db.all("SELECT head, body FROM parts WHERE message = ?1 ORDER BY idx", [seq], |row| {
            hash.update(row.get_ref(0)?.as_bytes()?);
            hash.update(row.get_ref(1)?.as_blob_or_null()?.unwrap_or_default());
            hash.update([0]);
            Ok(())
        })?;
        for (index, part) in self.running.into_iter().flat_map(|running| running.parts_of(id)) {
            hash.update(index.to_le_bytes());
            hash.update(serde_json::to_vec(part)?);
        }
        Ok(hash.finalize().into())
    }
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

/// Whether a message still changes.
pub fn is_open(head: &Head) -> bool {
    head.state == MessageState::Streaming
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_reads_no_turn_of_another() {
        let plan = Db::empty().plan(TURNS);
        assert!(!plan.contains("turns_thread") && !plan.contains("SCAN messages"), "{plan}");
    }
}
