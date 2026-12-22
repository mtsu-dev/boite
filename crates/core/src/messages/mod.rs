//! Messages: written part by part, read by the page.
//!
//! A part is kept twice when it is large: the [light copy](light) that a page shows, and the whole of it, compressed.

mod history;
mod light;
mod moves;

pub use history::so_far;
pub use moves::{copy_through, move_from, remove_all};

use crate::{
    attachments,
    error::{Error, Result},
    goals,
    hub::Live,
    letters, origin,
    router::Routes,
    steps,
    store::{Db, Tx, View},
};
use api::{
    Json, MessageId, ThreadId, Time, TurnId,
    activity::ActivityTurn,
    merge,
    messages::{
        Attachment, Completed, File, Head, Image, Kind, List, ListParams, Message, MessageState, Outline, Page, Part,
        PartChanged, PartParams, Role, Started, Text, ThinkingAnswer, ThinkingText, Tool, ToolAnswer, ToolOutput,
        ToolOutputAnswer, ToolParams, ToolPart,
    },
    threads::Thread,
    turns::{Handover, Turn},
};
use rusqlite::{Params, ToSql};
use serde::de::DeserializeOwned;

/// How many messages a page has when nobody says.
const PAGE: usize = 40;

pub fn routes(routes: &mut Routes) {
    routes.read::<List>(|view, asked| page(view, &view.live, &asked));
    routes.read::<ToolPart>(|view, asked| Ok(ToolAnswer { part: Json::new(&call(view, &asked)?) }));
    routes.read::<ToolOutput>(|view, asked| match call(view, &asked)? {
        Part::Tool(tool) => Ok(ToolOutputAnswer { output: tool.output }),
        _ => Ok(ToolOutputAnswer { output: None }),
    });
    routes.read::<ThinkingText>(|view, asked| match whole(view, asked.message_id, asked.part_index)? {
        Part::Thinking(thinking) => Ok(ThinkingAnswer { text: thinking.text }),
        _ => Err(Error::NotFound("There is no reasoning there.".into())),
    });
}

/// Where a part is: the place of its message in the journal, then its own in the message.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Place {
    pub message: i64,
    pub index: usize,
}

/// Adds a message at the end of its conversation. Gives its place in the journal.
pub fn add(tx: &mut Tx, head: Head, parts: &[Part]) -> Result<i64> {
    let message = tx.insert("INSERT INTO messages (data) VALUES (?1)", [serde_json::to_string(&head)?])?;
    let parts =
        parts.iter().enumerate().map(|(index, part)| put(tx, Place { message, index }, part)).collect::<Result<_>>()?;
    tx.emit(&Started(Message { head, parts }));
    Ok(message)
}

/// Adds a message that says all it has to at once, and gives it as a page shows it.
pub fn publish(tx: &mut Tx, head: Head, parts: &[Part]) -> Result<Message> {
    let message = add(tx, head, parts)?;
    tx.emit(&Completed { thread_id: head.thread_id, message_id: head.id, state: head.state });
    Ok(Message { head, parts: heads(tx, message)? })
}

/// The parts of a message as a page shows them.
pub fn heads(db: &Db, message: i64) -> Result<Vec<Json<Part>>> {
    let heads = db.all("SELECT head FROM parts WHERE message = ?1 ORDER BY idx", [message], |row| row.get(0))?;
    Ok(heads.into_iter().map(Json::trusted).collect())
}

/// Writes a part, new or not. Gives the copy that a page shows.
pub fn put(tx: &mut Tx, place: Place, part: &Part) -> Result<Json<Part>> {
    let held = attachments::hold(tx, place, part)?;
    let (part, Place { message, index }) = (held.as_ref().unwrap_or(part), place);
    let (head, body) = pack(part, serde_json::to_string(part)?)?;
    let sql = "INSERT INTO parts (message, idx, head, body) VALUES (?1, ?2, ?3, ?4)
               ON CONFLICT DO UPDATE SET head = excluded.head, body = excluded.body";
    tx.execute(sql, (message, index as i64, &head, body))?;
    Ok(Json::trusted(head))
}

/// The two columns of a part whose JSON is `whole`.
pub fn pack(part: &Part, whole: String) -> Result<(String, Option<Vec<u8>>)> {
    Ok(match light::copy(part) {
        Some(light) => (serde_json::to_string(&light)?, Some(zstd::encode_all(whole.as_bytes(), 3)?)),
        None => (whole, None),
    })
}

/// Changes a part that is there, and tells those who see it.
pub fn edit(tx: &mut Tx, place: Place, change: impl FnOnce(&mut Part)) -> Result<()> {
    let head = head(tx, place.message)?;
    let mut part = read(tx, "message = ?1 AND idx = ?2", (place.message, place.index as i64))?;
    change(&mut part);
    let shown = put(tx, place, &part)?;
    let Head { id: message_id, thread_id, turn_id, .. } = head;
    tx.emit(&PartChanged { thread_id, message_id, part_index: place.index, part: shown });
    steps::tell(tx, thread_id, turn_id, message_id, place.index, &part);
    Ok(())
}

/// Nothing more comes in the messages of a turn.
pub fn close(tx: &mut Tx, turn: TurnId, state: MessageState) -> Result<()> {
    let open = "SELECT seq, data FROM messages WHERE turn = ?1 AND data ->> 'state' = 'streaming'";
    for (seq, data) in tx.all(open, [turn], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))? {
        let head = Head { state, ..serde_json::from_str(&data)? };
        tx.execute("UPDATE messages SET data = ?2 WHERE seq = ?1", (seq, serde_json::to_string(&head)?))?;
        tx.emit(&Completed { thread_id: head.thread_id, message_id: head.id, state });
    }
    Ok(())
}

/// Says in a turn why it failed: at the end of its answer, or instead of one.
pub fn fail(tx: &mut Tx, turn: &Turn, why: &str) -> Result<()> {
    let part = Part::Error { message: why.into() };
    let open = "SELECT max(seq) FROM messages WHERE turn = ?1 AND data ->> 'state' = 'streaming'";
    let Some(message) = tx.one::<Option<i64>>(open, [turn.id])?.flatten() else {
        let (thread_id, role, state) = (turn.thread_id, Role::Assistant, MessageState::Streaming);
        let head = Head { id: MessageId::new(), thread_id, turn_id: turn.id, role, state, created_at: tx.now };
        return add(tx, head, &[part]).map(drop);
    };
    let index = tx.one::<u32>("SELECT count(*) FROM parts WHERE message = ?1", [message])?.unwrap_or_default() as usize;
    let Head { thread_id, id: message_id, .. } = head(tx, message)?;
    let part = put(tx, Place { message, index }, &part)?;
    tx.emit(&PartChanged { thread_id, message_id, part_index: index, part });
    Ok(())
}

/// Whether the agent said anything in a turn.
pub fn answered(db: &Db, turn: TurnId) -> Result<bool> {
    let sql = "SELECT 1 FROM messages JOIN parts ON message = messages.seq WHERE turn = ?1
        AND messages.data ->> 'role' = 'assistant' AND head ->> 'type' <> 'error' LIMIT 1";
    Ok(db.one::<i64>(sql, [turn])?.is_some())
}

/// What an agent answered in a turn: the last message that says something.
pub fn answer(db: &Db, turn: TurnId) -> Result<Option<String>> {
    let sql = "SELECT group_concat(head ->> 'text', char(10) ORDER BY idx) AS said
        FROM messages JOIN parts ON message = messages.seq
        WHERE turn = ?1 AND messages.data ->> 'role' = 'assistant' AND head ->> 'type' = 'text'
        GROUP BY message HAVING trim(said, char(9, 10, 13, 32)) <> '' ORDER BY message DESC LIMIT 1";
    Ok(db.one::<String>(sql, [turn])?.map(|said| said.trim().into()))
}

/// What a conversation was first asked, as whoever asked it wrote it.
pub fn first_asked(db: &Db, thread: ThreadId) -> Result<Option<String>> {
    let sql =
        "SELECT coalesce(head ->> 'displayText', head ->> 'text') FROM messages JOIN parts ON message = messages.seq
                WHERE thread = ?1 AND messages.data ->> 'role' = 'user' AND head ->> 'type' = 'text'
                ORDER BY messages.seq, idx LIMIT 1";
    db.one(sql, [thread])
}

/// How many times a person, or an agent in the place of one, wrote in a conversation.
pub fn prompts(db: &Db, thread: ThreadId) -> Result<u32> {
    let sql = "SELECT count(*) FROM messages WHERE thread = ?1 AND data ->> 'role' = 'user'";
    Ok(db.one(sql, [thread])?.unwrap_or_default())
}

/// What was added to a turn since it began: by a person, or in letters.
pub fn added(db: &Db, turn: TurnId) -> Result<Vec<i64>> {
    let sql = "SELECT messages.seq FROM messages JOIN parts ON message = messages.seq AND idx = 0
                WHERE turn = ?1 AND (messages.data ->> 'role' = 'user' OR head ->> 'displayText' = ?2)
                AND messages.seq > (SELECT min(seq) FROM messages WHERE turn = ?1) ORDER BY messages.seq";
    db.all(sql, (turn, letters::LABEL), |row| row.get(0))
}

/// Makes a message the prompt of another turn, and tells when it was said.
pub fn move_to(tx: &mut Tx, message: i64, turn_id: TurnId) -> Result<Time> {
    let head = Head { turn_id, ..head(tx, message)? };
    tx.execute("UPDATE messages SET data = ?2 WHERE seq = ?1", (message, serde_json::to_string(&head)?))?;
    let parts = heads(tx, message)?;
    let said = head.created_at;
    tx.emit(&Started(Message { head, parts }));
    Ok(said)
}

pub fn head(db: &Db, message: i64) -> Result<Head> {
    let data = db.one::<String>("SELECT data FROM messages WHERE seq = ?1", [message])?;
    Ok(serde_json::from_str(&data.ok_or_else(|| Error::missing("message", message))?)?)
}

/// The last messages of a conversation, or those on one side of a message, as many as fit.
pub fn page(db: &Db, live: &Live, asked: &ListParams) -> Result<Page> {
    let limit = asked.limit.unwrap_or(PAGE);
    let place = |id: Option<MessageId>| match id {
        Some(id) => db
            .one::<i64>("SELECT seq FROM messages WHERE id = ?1", [id])?
            .ok_or_else(|| Error::missing("message", id))
            .map(Some),
        None => Ok(None),
    };
    let (sql, from) = match (place(asked.after)?, place(asked.before)?) {
        (Some(after), _) => {
            ("SELECT seq, id, data FROM messages WHERE thread = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3", after)
        }
        (None, before) => (
            "SELECT seq, id, data FROM messages WHERE thread = ?1 AND seq < ?2 ORDER BY seq DESC LIMIT ?3",
            before.unwrap_or(i64::MAX),
        ),
    };
    let found =
        db.all(sql, (asked.thread_id, from, limit as i64 + 1), |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;

    let (mut messages, mut seqs, mut last, mut bytes, mut more) = (vec![], vec![], None, 0, false);
    for (seq, id, data) in found {
        let message = shown(db, live, asked.thread_id, seq, id, data)?;
        bytes += message.text().len();
        if messages.len() == limit || (!messages.is_empty() && bytes > asked.max_bytes.unwrap_or(usize::MAX)) {
            more = true;
            break;
        }
        messages.push(message);
        seqs.push(seq);
        last = Some(id);
    }
    let next = last.filter(|_| more);
    let is_last = asked.after.is_none() && asked.before.is_none();
    let turns = "WHERE thread = ?1 AND (?4 AND status IN ('queued', 'running') OR id IN (
                 SELECT turn FROM messages WHERE thread = ?1 AND seq BETWEEN ?2 AND ?3)) ORDER BY queued";
    let turns = db.rows::<Turn>(turns, (asked.thread_id, seqs.iter().min(), seqs.iter().max(), is_last))?;
    if asked.after.is_some() {
        return Ok(Page { messages, before: None, after: Some(next), turns });
    }
    messages.reverse();
    Ok(Page { messages, before: next, after: None, turns })
}

/// A message as a page shows it: what the journal has, under what is still being written.
fn shown(db: &Db, live: &Live, thread: ThreadId, seq: i64, id: MessageId, data: String) -> Result<Json<Message>> {
    let mut parts =
        db.all("SELECT head FROM parts WHERE message = ?1 ORDER BY idx", [seq], |row| row.get::<_, String>(0))?;
    for (index, part) in live.get(thread).into_iter().flat_map(|running| running.parts_of(id)) {
        let part = Json::new(part).text().to_string();
        match parts.get_mut(index) {
            Some(place) => *place = part,
            None => parts.push(part),
        }
    }
    Ok(Json::trusted(merge(&data, &format!(r#"{{"parts":[{}]}}"#, parts.join(",")))))
}

/// Where a part is that a client names, and the whole of it.
pub fn find(db: &Db, PartParams { thread_id, message_id, part_index }: PartParams) -> Result<(Place, Part)> {
    let message = seq(db, thread_id, message_id)?;
    Ok((Place { message, index: part_index }, whole(db, message_id, part_index)?))
}

/// The place of a message of a conversation in the journal.
pub fn seq(db: &Db, thread: ThreadId, id: MessageId) -> Result<i64> {
    let sql = "SELECT seq FROM messages WHERE id = ?1 AND thread = ?2";
    db.one(sql, (id, thread))?.ok_or_else(|| Error::missing("message", id))
}

/// The whole of a part, whatever its page copy leaves out.
fn whole(db: &Db, message: MessageId, index: usize) -> Result<Part> {
    read(db, "message = (SELECT seq FROM messages WHERE id = ?1) AND idx = ?2", (message, index as i64))
}

/// The whole of a call. While it runs, the clients know more of it than the journal.
fn call(view: &View, asked: &ToolParams) -> Result<Part> {
    let running = view.live.get(asked.thread_id);
    let mut live = running.into_iter().flat_map(|running| running.parts_of(asked.message_id)).map(|(_, part)| part);
    match live.find(|part| matches!(part, Part::Tool(tool) if tool.tool_id == asked.tool_id)) {
        Some(part) => Ok(part.clone()),
        None => read(
            view,
            "message = (SELECT seq FROM messages WHERE id = ?1) AND head ->> 'toolId' = ?2",
            (asked.message_id, &asked.tool_id),
        ),
    }
}

pub fn read(db: &Db, which: &str, params: impl Params) -> Result<Part> {
    let sql = format!("SELECT head, body FROM parts WHERE {which}");
    let found = db.all(&sql, params, |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<Vec<u8>>>(1)?)))?.pop();
    let (head, body) = found.ok_or_else(|| Error::NotFound("This part of the message is gone.".into()))?;
    unpack(&head, body)
}

fn unpack<T: DeserializeOwned>(head: &str, body: Option<Vec<u8>>) -> Result<T> {
    Ok(match body {
        Some(body) => serde_json::from_slice(&zstd::decode_all(&*body)?)?,
        None => serde_json::from_str(head)?,
    })
}

/// All of a message, whole.
pub fn parts(db: &Db, message: i64) -> Result<Vec<Part>> {
    let sql = "SELECT head, body FROM parts WHERE message = ?1 ORDER BY idx";
    let found = db.all(sql, [message], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<Vec<u8>>>(1)?)))?;
    found.into_iter().map(|(head, body)| unpack(&head, body)).collect()
}

/// The calls of a message and their places, whole for those that still run.
pub fn calls(db: &Db, message: i64) -> Result<Vec<(usize, Tool)>> {
    let sql = "SELECT idx, head FROM parts WHERE message = ?1 AND head ->> 'type' = 'tool'";
    let found = db.all(sql, [message], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))?;
    found.into_iter().map(|(index, head)| Ok((index as usize, serde_json::from_str(&head)?))).collect()
}

/// Every call of a conversation that did what it was for, whole.
pub fn done(db: &Db, thread: ThreadId) -> Result<Vec<Tool>> {
    whole_calls(db, "thread = ?1 AND head ->> 'status' = 'done'", thread)
}

/// The calls of a message that ran to their end, well or not.
pub fn ended(db: &Db, message: i64) -> Result<Vec<Tool>> {
    whole_calls(db, "messages.seq = ?1 AND head ->> 'status' IN ('done', 'error')", message)
}

fn whole_calls(db: &Db, which: &str, id: impl ToSql) -> Result<Vec<Tool>> {
    let sql = format!(
        "SELECT head, body FROM messages JOIN parts ON message = messages.seq
         WHERE {which} AND head ->> 'type' = 'tool' ORDER BY messages.seq, idx"
    );
    let found = db.all(&sql, [id], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)))?;
    found.into_iter().map(|(head, body)| unpack(&head, body)).collect()
}

/// What a person sent, as parts.
pub fn sent(text: String, attachments: Vec<Attachment>) -> Vec<Part> {
    let outline = Outline::default;
    let attached = attachments.into_iter().map(|Attachment { kind, mime_type, data, name }| match kind {
        Kind::Image => Part::Image(Image { mime_type, data, alt: name, outline: outline() }),
        Kind::File => Part::File(File { mime_type, data, name, source: None, outline: outline() }),
    });
    std::iter::once(Part::from(text)).chain(attached).collect()
}

/// What an agent is told for a turn: the prompt, after what was said before when it knows nothing of it.
pub fn prompt(tx: &Tx, turn: TurnId) -> Result<(String, Vec<Attachment>)> {
    let message = opening(tx, turn)?;
    let ((mut text, attachments), head) = (said(tx, message)?, head(tx, message)?);
    if let Some(own) = activity_of(tx, turn)?.filter(|_| head.role == Role::User) {
        text = goals::told(own, &text);
    }
    let is_new = tx.get::<Thread>(head.thread_id)?.session_id.is_none();
    // A command of the agent has to come first.
    if !text.starts_with('/') {
        text = origin::note(tx, message, is_new)? + &text;
    }
    if is_new {
        text = history::tell(tx, head.thread_id, message, text)?;
    }
    Ok((text, attachments))
}

/// What a turn has an agent told that knows nothing of its conversation.
pub fn handover(tx: &Tx, turn: TurnId) -> Result<Option<Handover>> {
    let message = opening(tx, turn)?;
    let thread = head(tx, message)?.thread_id;
    if tx.get::<Thread>(thread)?.session_id.is_some() {
        return Ok(None);
    }
    Ok(so_far(tx, thread, message)?.map(|(_, handover)| handover))
}

fn opening(db: &Db, turn: TurnId) -> Result<i64> {
    Ok(db.one("SELECT min(seq) FROM messages WHERE turn = ?1", [turn])?.unwrap_or_default())
}

/// What a person sent to start a turn.
pub fn prompt_of(db: &Db, turn: TurnId) -> Result<(String, Vec<Attachment>)> {
    said(db, opening(db, turn)?)
}

/// The goal or the loop a turn works for, itself or in the place of one that was cut.
pub fn activity_of(db: &Db, turn: TurnId) -> Result<Option<ActivityTurn>> {
    let own = "SELECT head -> 'activity' FROM parts WHERE message = ?1 AND idx = 0";
    let own = db.one::<Option<String>>(own, [opening(db, turn)?])?.flatten();
    Ok(own.map(|own| serde_json::from_str(&own)).transpose()?)
}

/// The words of the agent in a turn, without its calls.
pub fn texts(db: &Db, turn: TurnId) -> Result<Vec<String>> {
    let sql = "SELECT message, idx FROM parts JOIN messages ON message = messages.seq WHERE turn = ?1
               AND messages.data ->> 'role' = 'assistant' AND head ->> 'type' = 'text' ORDER BY message, idx";
    let places = db.all(sql, [turn], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))?;
    let texts = places.into_iter().map(|place| match read(db, "message = ?1 AND idx = ?2", place)? {
        Part::Text(Text { text, .. }) => Ok(text),
        _ => Ok(String::new()),
    });
    texts.filter(|text| !text.as_ref().is_ok_and(|text| text.trim().is_empty())).collect()
}

/// What a person sent, read back from the message at a place.
pub fn said(db: &Db, message: i64) -> Result<(String, Vec<Attachment>)> {
    let count = db.one::<i64>("SELECT count(*) FROM parts WHERE message = ?1", [message])?.unwrap_or_default();
    let (mut said, mut attachments) = (String::new(), vec![]);
    for index in 0..count {
        let (kind, mime_type, data, name) = match read(db, "message = ?1 AND idx = ?2", (message, index))? {
            Part::Image(Image { mime_type, data, alt, .. }) => (Kind::Image, mime_type, data, alt),
            Part::File(File { mime_type, data, name, .. }) => (Kind::File, mime_type, data, name),
            Part::Text(Text { text, .. }) => {
                said += &text;
                continue;
            }
            _ => continue,
        };
        let data = attachments::name(db, Place { message, index: index as usize })?.unwrap_or(data);
        attachments.push(Attachment { kind, mime_type, data, name });
    }
    Ok((said, attachments))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_added_to_a_turn_comes_after_what_began_it() {
        let db = Db::empty();
        let say = |turn: TurnId, role: &str, label: Option<&str>| {
            let row = "INSERT INTO messages (data)
                       VALUES (json_object('id', ?1, 'turnId', ?2, 'role', ?3)) RETURNING seq";
            let message = db.one::<i64>(row, (MessageId::new(), turn, role)).unwrap().unwrap();
            let part = "INSERT INTO parts (message, idx, head)
                        VALUES (?1, 0, json_object('type', 'text', 'text', '', 'displayText', ?2)) RETURNING seq";
            db.one::<i64>(part, (message, label)).unwrap();
            message
        };
        let (asked, resumed) = (TurnId::new(), TurnId::new());
        say(asked, "user", None);
        say(resumed, "system", Some("Resumed after a crash"));
        say(asked, "assistant", None);
        let more =
            [asked, resumed].map(|turn| vec![say(turn, "user", None), say(turn, "system", Some(letters::LABEL))]);
        say(asked, "system", None);
        assert_eq!([asked, resumed].map(|turn| added(&db, turn).unwrap()), more);
    }
}
