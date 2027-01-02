//! Messages: written part by part, read by the page.
//!
//! A part is kept twice when it is large: the [light copy](light) that a page shows, and the whole of it, compressed.

mod diffs;
mod fade;
mod finds;
mod history;
mod light;
mod moves;
pub mod pages;
pub mod proofs;
mod shown;
mod stopped;
mod told;

pub use diffs::edited;
pub use fade::{came_late, fade, is_old, left_of, left_of_file};
pub use history::{Since, beside, excerpt, fits, tell_the_rest};
pub use moves::{copy_through, move_from, remove_all, remove_former, remove_some};
pub use shown::{live, show, written};
pub use stopped::is_command;
pub use told::{expanded, handover, prompt, request};

use crate::{
    attachments,
    error::{Error, Result},
    letters, references,
    router::Routes,
    steps,
    store::{Db, Tx},
};
use api::{
    Json, MessageId, ThreadId, Time, TurnId,
    activity::ActivityTurn,
    messages::{
        Attachment, Completed, File, Find, Head, Image, Kind, List, Message, MessageState, Outline, Part, PartParams,
        Prompts, PromptsAnswer, Role, Started, Text, ThinkingAnswer, ThinkingText, Tool, ToolAnswer, ToolOutput,
        ToolOutputAnswer, ToolPart,
    },
    turns::{Operation, Turn},
};
use rusqlite::{Params, ToSql};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

pub fn routes(routes: &mut Routes) {
    routes.read::<List>(|view, asked| pages::asked(view, &asked));
    routes.read::<Find>(|view, asked| finds::find(view, &asked));
    routes.read::<Prompts>(|view, asked| Ok(PromptsAnswer { prompts: pages::starts(view, asked.thread_id)? }));
    routes.read::<ToolPart>(|view, asked| {
        let part = match shown::call(view, &asked)? {
            Part::Tool(tool) if asked.diffs_only => Part::Tool(diffs::only(tool)),
            part => part,
        };
        Ok(ToolAnswer { part: Json::new(&part) })
    });
    routes.read::<ToolOutput>(|view, asked| match shown::call(view, &asked)? {
        Part::Tool(tool) => Ok(ToolOutputAnswer { output: tool.output }),
        _ => Ok(ToolOutputAnswer { output: None }),
    });
    routes.read::<ThinkingText>(|view, asked| match whole(view, asked.message_id, asked.part_index)? {
        Part::Thinking(thinking) => Ok(ThinkingAnswer { text: thinking.text }),
        _ => Err(Error::Gone("There is no reasoning there.".into(), json!({ "says": "part-reasoning" }))),
    });
}

/// What an agent reads in the place of what a call gave, once it is [gone](api::messages::Gone).
pub const GONE: &str = "[Boite no longer keeps the details of this step.]";

/// Where a part is: the place of its message in the journal, then its own in the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct Place {
    pub message: i64,
    pub index: usize,
}

/// Adds a card: a message of the agent that is one part, and changes at its place.
pub fn card(tx: &mut Tx, thread_id: ThreadId, turn_id: TurnId, part: Part) -> Result<Place> {
    let (role, state) = (Role::Assistant, MessageState::Complete);
    let head = Head { id: MessageId::new(), thread_id, turn_id, role, state, created_at: tx.now };
    Ok(Place { message: add(tx, head, &[part])?, index: 0 })
}

/// Adds a message at the end of its conversation. Gives its place in the journal.
pub fn add(tx: &mut Tx, head: Head, parts: &[Part]) -> Result<i64> {
    let message = moves::place(tx, &head)?;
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
    Ok(stored(db, message)?.into_iter().map(|(head, _)| Json::trusted(head)).collect())
}

/// The same, each as the text it is stored as, and whether there is more of it.
fn stored(db: &Db, message: i64) -> Result<Vec<(String, bool)>> {
    let sql = "SELECT head, body IS NOT NULL FROM parts WHERE message = ?1 ORDER BY idx";
    db.all(sql, [message], |row| Ok((row.get(0)?, row.get(1)?)))
}

/// The whole of a part.
fn kept(db: &Db, Place { message, index }: Place) -> Result<Part> {
    read(db, "message = ?1 AND idx = ?2", (message, index as i64))
}

/// Writes a part, new or not. Gives the copy that a page shows.
pub fn put(tx: &mut Tx, place: Place, part: &Part) -> Result<Json<Part>> {
    let held = attachments::hold(tx, place, part)?;
    let (part, Place { message, index }) = (held.as_ref().unwrap_or(part), place);
    let (head, body) = pack(part, Role::Assistant, serde_json::to_string(part)?)?;
    let sql = "INSERT INTO parts (message, idx, head, body) VALUES (?1, ?2, ?3, ?4)
               ON CONFLICT DO UPDATE SET head = excluded.head, body = excluded.body";
    tx.execute(sql, (message, index as i64, &head, body))?;
    Ok(Json::trusted(head))
}

/// The two columns of a part of a message with this role, whose JSON is `whole`.
pub fn pack(part: &Part, role: Role, whole: String) -> Result<(String, Option<Vec<u8>>)> {
    Ok(match light::copy(part, light::Look::kept(role)) {
        Some(light) => (serde_json::to_string(&light)?, Some(zstd::encode_all(whole.as_bytes(), 3)?)),
        None => (whole, None),
    })
}

/// Changes a part that is there, and tells those who see it.
pub fn edit(tx: &mut Tx, place: Place, change: impl FnOnce(&mut Part)) -> Result<()> {
    let head = head(tx, place.message)?;
    let mut part = kept(tx, place)?;
    change(&mut part);
    let copy = put(tx, place, &part)?;
    let Head { id: message_id, thread_id, turn_id, .. } = head;
    show(tx, (thread_id, message_id), place.index, &part, &copy)?;
    steps::tell(tx, thread_id, turn_id, message_id, place.index, &part);
    Ok(())
}

/// Nothing more comes in the messages of a turn.
pub fn close(tx: &mut Tx, turn: TurnId, state: MessageState) -> Result<()> {
    let open = "SELECT seq, data FROM messages WHERE turn = ?1 AND data ->> 'state' = 'streaming'";
    for (seq, data) in tx.all(open, [turn], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))? {
        let head = Head { state, ..serde_json::from_str(&data)? };
        write(tx, seq, &head)?;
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
    let copy = put(tx, Place { message, index }, &part)?;
    show(tx, (thread_id, message_id), index, &part, &copy)
}

/// Whether the agent said anything in a turn.
pub fn answered(db: &Db, turn: TurnId) -> Result<bool> {
    let sql = "SELECT 1 FROM messages JOIN parts ON message = messages.seq WHERE turn = ?1
        AND messages.data ->> 'role' = 'assistant' AND head ->> 'type' <> 'error' LIMIT 1";
    Ok(db.one::<i64>(sql, [turn])?.is_some())
}

/// Whether the last thing its agent did in a turn was to compact, with no answer after it. A person can ask for just
/// that too.
pub fn ends_on_a_compaction(db: &Db, turn: &Turn) -> Result<bool> {
    let sql = "SELECT head ->> 'type' FROM messages JOIN parts ON message = messages.seq
        WHERE turn = ?1 AND messages.data ->> 'role' = 'assistant' AND head ->> 'type' <> 'thinking'
        ORDER BY message DESC, idx DESC LIMIT 1";
    let is_last = db.one::<String>(sql, [turn.id])?.is_some_and(|last| last == "compaction");
    Ok(is_last && turn.execution.operation != Some(Operation::Compact) && !is_command(&prompt_of(db, turn.id)?.0))
}

/// What an agent answered in a turn: the last message that says something.
pub fn answer(db: &Db, turn: TurnId) -> Result<Option<String>> {
    Ok(answering(db, turn)?.map(|(_, _, said)| said))
}

/// The same, after the place and the id of that message.
pub fn answering(db: &Db, turn: TurnId) -> Result<Option<(i64, MessageId, String)>> {
    let sql = "SELECT message, messages.id, group_concat(head ->> 'text', char(10) ORDER BY idx) AS said
        FROM messages JOIN parts ON message = messages.seq
        WHERE turn = ?1 AND messages.data ->> 'role' = 'assistant' AND head ->> 'type' = 'text'
        GROUP BY message HAVING trim(said, char(9, 10, 13, 32)) <> '' ORDER BY message DESC LIMIT 1";
    let found = db.all(sql, [turn], |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, String>(2)?)))?.pop();
    Ok(found.map(|(message, id, said)| (message, id, said.trim().into())))
}

/// All of its messages in a turn.
pub fn whole_answer(db: &Db, turn: TurnId) -> Result<String> {
    let sql = "SELECT group_concat(head ->> 'text', char(10) ORDER BY message, idx)
        FROM messages JOIN parts ON message = messages.seq
        WHERE turn = ?1 AND messages.data ->> 'role' = 'assistant' AND head ->> 'type' = 'text'";
    Ok(db.one::<Option<String>>(sql, [turn])?.flatten().unwrap_or_default())
}

/// How often the context was summed up in a turn.
pub fn compactions(db: &Db, turn: TurnId) -> Result<u32> {
    let sql = "SELECT count(*) FROM messages JOIN parts ON message = messages.seq
        WHERE turn = ?1 AND head ->> 'type' = 'compaction'";
    Ok(db.one::<u32>(sql, [turn])?.unwrap_or_default())
}

/// Whether an agent said nothing more in its turn after a message.
pub fn is_last_word(db: &Db, message: MessageId) -> Result<bool> {
    let sql = "SELECT 1 FROM messages AS own JOIN messages AS later ON later.turn = own.turn AND later.seq > own.seq
        JOIN parts ON message = later.seq
        WHERE own.id = ?1 AND later.data ->> 'role' = 'assistant' AND head ->> 'type' = 'text'
        AND trim(head ->> 'text', char(9, 10, 13, 32)) <> '' LIMIT 1";
    Ok(db.one::<i64>(sql, [message])?.is_none())
}

/// The first message its agent wrote in a turn.
pub fn first_reply(db: &Db, turn: TurnId) -> Result<Option<MessageId>> {
    let sql = "SELECT id FROM messages WHERE turn = ?1 AND data ->> 'role' = 'assistant' ORDER BY seq LIMIT 1";
    db.one(sql, [turn])
}

/// What a conversation was first asked, as whoever asked it wrote it.
pub fn first_asked(db: &Db, thread: ThreadId) -> Result<Option<String>> {
    let sql =
        "SELECT coalesce(head ->> 'displayText', head ->> 'text') FROM messages JOIN parts ON message = messages.seq
                WHERE thread = ?1 AND messages.data ->> 'role' = 'user' AND head ->> 'type' = 'text'
                ORDER BY messages.seq, idx LIMIT 1";
    db.one(sql, [thread])
}

/// How many times a person, or an agent in the place of one, wrote in a conversation. A goal and a loop repeat what was
/// written once, and an older Boite wrote as a person's what asked for a compaction.
pub fn prompts(db: &Db, thread: ThreadId) -> Result<u32> {
    let sql = "SELECT count(*) FROM messages WHERE thread = ?1 AND data ->> 'role' = 'user'
                AND NOT EXISTS (SELECT 1 FROM parts INDEXED BY parts_counted
                    WHERE message = messages.seq AND idx = 0 AND head ->> '$.activity.iteration' > 1)
                AND NOT EXISTS (SELECT 1 FROM turns INDEXED BY turns_compact
                    WHERE thread = ?1 AND id = messages.turn AND data ->> '$.execution.operation' = 'compact')";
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
    write(tx, message, &head)?;
    let parts = heads(tx, message)?;
    let said = head.created_at;
    tx.emit(&Started(Message { head, parts }));
    Ok(said)
}

fn write(tx: &mut Tx, message: i64, head: &Head) -> Result<()> {
    tx.execute("UPDATE messages SET data = ?2 WHERE seq = ?1", (message, serde_json::to_string(head)?)).map(drop)
}

pub fn head(db: &Db, message: i64) -> Result<Head> {
    let data = db.one::<String>("SELECT data FROM messages WHERE seq = ?1", [message])?;
    Ok(serde_json::from_str(&data.ok_or_else(|| Error::missing("message", message))?)?)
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

pub fn read(db: &Db, which: &str, params: impl Params) -> Result<Part> {
    let sql = format!("SELECT head, body FROM parts WHERE {which}");
    let found = db.all(&sql, params, |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<Vec<u8>>>(1)?)))?.pop();
    let (head, body) =
        found.ok_or_else(|| Error::Gone("This part of the message is gone.".into(), json!({ "says": "part-gone" })))?;
    unpack(&head, body)
}

pub fn unpack<T: DeserializeOwned>(head: &str, body: Option<Vec<u8>>) -> Result<T> {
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

/// The last call of a turn that has yet to end.
pub fn at_work(db: &Db, turn: TurnId) -> Result<Option<Tool>> {
    Ok(whole_calls(db, "turn = ?1 AND head ->> 'status' = 'running'", turn)?.pop())
}

/// Every call of a conversation that did what it was for, whole.
pub fn done(db: &Db, thread: ThreadId) -> Result<Vec<Tool>> {
    whole_calls(db, "thread = ?1 AND head ->> 'status' = 'done'", thread)
}

/// The calls of a message that ran to their end, well or not.
pub fn ended(db: &Db, message: i64) -> Result<Vec<Tool>> {
    whole_calls(db, "messages.seq = ?1 AND head ->> 'status' IN ('done', 'error')", message)
}

/// A call that gives work to an agent inside its agent or tells of one, as the index `parts_native` says it.
const NATIVE: &str = "head ->> 'type' = 'tool'
    AND (lower(head ->> 'name') IN ('agent', 'task', 'subagent') OR head ->> 'nativeAgents' IS NOT NULL)";

/// Whether this is one.
pub fn is_native(call: &Tool) -> bool {
    call.native_agents.is_some() || ["agent", "task", "subagent"].contains(&&*call.name.to_lowercase())
}

/// Those of a conversation, whole, and their turns.
pub fn native_calls(db: &Db, thread: ThreadId) -> Result<Vec<(TurnId, Tool)>> {
    let sql = format!(
        "SELECT turn, head, body FROM parts INDEXED BY parts_native JOIN messages ON message = messages.seq
          WHERE thread = ?1 AND {NATIVE} ORDER BY messages.seq, idx"
    );
    let found = db.all(&sql, [thread], |row| Ok((row.get(0)?, row.get::<_, String>(1)?, row.get(2)?)))?;
    found.into_iter().map(|(turn, head, body)| Ok((turn, unpack(&head, body)?))).collect()
}

/// Whether a turn has some.
pub fn has_native_calls(db: &Db, turn: TurnId) -> Result<bool> {
    let sql =
        format!("SELECT 1 FROM parts JOIN messages ON message = messages.seq WHERE turn = ?1 AND {NATIVE} LIMIT 1");
    Ok(db.one::<i64>(&sql, [turn])?.is_some())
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

/// The message a turn begins with.
pub fn opening(db: &Db, turn: TurnId) -> Result<i64> {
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

/// What a person sent, read back from the message at a place, as its agent is told of it.
pub fn said(db: &Db, message: i64) -> Result<(String, Vec<Attachment>)> {
    let (texts, attachments) = sent_in(db, message)?;
    Ok((texts.into_iter().map(|part| part.text).collect(), attachments))
}

/// The words of a person, and what these point at.
pub type Written = (String, Vec<Value>);

/// The same as the person wrote it.
pub fn as_written(db: &Db, message: i64) -> Result<(Written, Vec<Attachment>)> {
    let (texts, attachments) = sent_in(db, message)?;
    let mut written = (String::new(), vec![]);
    for (text, references) in texts.into_iter().map(references::written) {
        written.0 += &text;
        written.1.extend(references);
    }
    Ok((written, attachments))
}

fn sent_in(db: &Db, message: i64) -> Result<(Vec<Text>, Vec<Attachment>)> {
    let count = db.one::<i64>("SELECT count(*) FROM parts WHERE message = ?1", [message])?.unwrap_or_default();
    let (mut said, mut attachments) = (vec![], vec![]);
    for index in 0..count {
        let (kind, mime_type, data, name) = match read(db, "message = ?1 AND idx = ?2", (message, index))? {
            // Nobody can be given what is gone.
            Part::Image(Image { outline: Outline { gone: Some(true), .. }, .. })
            | Part::File(File { outline: Outline { gone: Some(true), .. }, .. }) => continue,
            Part::Image(Image { mime_type, data, alt, .. }) => (Kind::Image, mime_type, data, alt),
            Part::File(File { mime_type, data, name, .. }) => (Kind::File, mime_type, data, name),
            Part::Text(text) => {
                said.push(text);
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
mod tests;
