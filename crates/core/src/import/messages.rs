//! What was said in a conversation, on its way in.

use super::{Old, disk::is_full, rows, trash::is_known};
use crate::{
    attachments::{self, Stored},
    error::{Error, Result},
    messages::{self, Place},
    store::Tx,
};
use anyhow::anyhow;
use api::{
    MessageId, ThreadId, Time, TurnId,
    artifacts::HEAVIEST,
    merge,
    messages::{Artifact, Attachment, File, Head, Image, Kind, Part, Role},
    turns::Turn,
};
use rusqlite::Row;
use serde_json::{Map, Value, json, value::RawValue};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    slice,
};

/// How much of the log of our journal is filled before it goes into the file.
const LOG: usize = 4 << 20;
/// A message comes in before all that is said here, in the place it had there.
const BEFORE: i64 = -1 << 40;
/// Where the places of what comes in start: before those of all that is said here, for a search looks at the last
/// places first. There is room for a million parts in a message.
const FIRST: i64 = -1 << 60;
const PARTS: u32 = 20;
/// Whether something of here is in the place that a message had there, or in that of one of its parts.
const TAKEN: &str = "SELECT 1 FROM messages WHERE seq = ?1 UNION ALL SELECT 1 FROM parts WHERE seq BETWEEN ?2 AND ?3";
/// Whether a message is here.
const SAID: &str = "SELECT 1 FROM messages WHERE id = ?1";
/// The last of those places that something is in.
const LAST: &str = "SELECT max(coalesce((SELECT max(seq) FROM messages WHERE seq < 0) - ?1, 0),
    coalesce((SELECT max(seq) FROM parts WHERE seq < 0) - ?2 >> ?3, 0))";
/// One change writes this many messages at most, or bytes: every other change waits for it.
const MESSAGES: usize = 200;
const BYTES: usize = 4 << 20;
/// The same where nobody waits for what it writes: this many parts, or bytes.
const PARTS_ASIDE: usize = 64;
const BYTES_ASIDE: usize = 256 << 10;
/// How a file is named that was sent in pieces.
const UPLOAD: &str = "upload:";
/// Which fields of a part are in a table of their own there.
const APART: &str = "$blob";
/// How the picture of a document is named there, before its place among those of its call.
const PICTURE: &str = "documents.";

/// A message on its way in: its place there unless it comes behind all that is here, and its parts as the journal has
/// them, or as one of our files.
pub struct Said {
    place: Option<i64>,
    pub head: Head,
    pub parts: Vec<Kept>,
}

pub enum Kept {
    Packed(String, Option<Vec<u8>>),
    File(Box<Part>),
}

impl Old {
    /// Writes all that was said in a conversation, or behind it what was `since`, and says when its person last spoke. Of
    /// its `turns` that ended long ago comes what our journal would still have of them.
    pub(super) fn all_said(&self, id: ThreadId, since: Option<Time>, turns: &[Turn]) -> Result<Option<Time>> {
        let old = turns.iter().filter(|turn| messages::is_old(turn)).map(|turn| turn.id).collect::<HashSet<_>>();
        let places =
            self.db.prepare_cached(rows::PLACES)?.query_map((id, since), |row| row.get(0))?.collect::<Vec<_>>();
        let further =
            self.further(&places.iter().filter_map(|place| place.as_ref().ok().copied()).collect::<Vec<_>>())?;
        let (mut step, mut parts, mut bytes, mut last) = (vec![], 0, 0, None);
        for place in places {
            let said = place.map_err(Error::from).and_then(|place: i64| {
                self.db.prepare_cached(rows::MESSAGE)?.query_row([place], |row| Ok(self.message(row, &old)))?
            });
            let said = match said {
                Ok(said) if since.is_some() => {
                    if self.app.read(|view| view.one::<i64>(SAID, [said.head.id]))?.is_some() {
                        continue;
                    }
                    Said { place: None, ..said }
                }
                Ok(said) => Said { place: said.place.map(|place| place + further), ..said },
                Err(error) => {
                    self.stays(format!("a message of {id}"), error.into_anyhow())?;
                    continue;
                }
            };
            if said.head.role == Role::User {
                last = Some(said.head.created_at);
            }
            bytes += said.parts.iter().map(Kept::len).sum::<usize>();
            parts += said.parts.len();
            step.push(said);
            let is_much = self.is_aside.get() && (parts >= PARTS_ASIDE || bytes > BYTES_ASIDE);
            if is_much || step.len() == MESSAGES || bytes > BYTES {
                self.write(id, &step, bytes)?;
                (step, parts, bytes) = (vec![], 0, 0);
                self.give_way()?;
            }
        }
        self.write(id, &step, bytes)?;
        Ok(last)
    }

    /// How much further than there a conversation comes in, whose messages have these places. That Boite gives the place
    /// of what was taken back to whatever is said next, and the conversation that it was taken back in may be here with it.
    fn further(&self, places: &[i64]) -> Result<i64> {
        let (Some(first), Some(last)) = (places.first(), places.last()) else { return Ok(0) };
        let parts = |place: i64| FIRST + (place << PARTS);
        let is_free = self.app.read(|view| {
            for place in places {
                if view.one::<i64>(TAKEN, (BEFORE + place, parts(*place), parts(place + 1) - 1))?.is_some() {
                    return Ok(false);
                }
            }
            Ok(true)
        })?;
        if is_free {
            return Ok(0);
        }
        let there: i64 = self.db.query_row("SELECT max(rowid) FROM messages", [], |row| row.get(0))?;
        let here = self.app.read(|view| view.one::<i64>(LAST, (BEFORE, FIRST, PARTS)))?.unwrap_or_default();
        // Another one may come in between two steps of this one.
        let free = there.max(here).max(self.moved.get()) + 1;
        self.moved.set(free + last - first);
        Ok(free - first)
    }

    fn message(&self, row: &Row, old: &HashSet<TurnId>) -> Result<Said> {
        let head = api::json::read::<Head>(row.get_ref(2)?.as_str()?)?;
        let mut parts = api::json::read::<Vec<Box<RawValue>>>(row.get_ref(1)?.as_str()?)?;
        if row.get(3)? {
            let mut newer = self.db.prepare_cached(rows::STREAMING)?;
            let newer = newer.query_map([head.id], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))?;
            for (index, part) in newer.collect::<Result<Vec<_>, _>>()? {
                let part = api::json::read::<Box<RawValue>>(part)?;
                if let Some(old) = parts.get_mut(index as usize) {
                    *old = part;
                } else {
                    parts.push(part);
                }
            }
        }
        let is_old = old.contains(&head.turn_id);
        let parts = parts.into_iter().enumerate().map(|(index, part)| self.part(&head, index, part.get(), is_old));
        Ok(Said { place: row.get(0)?, parts: parts.collect::<Result<_>>()?, head })
    }

    /// A part as our journal has it, or would still have it when its turn `is_old`. What this build has no field for
    /// stays in it.
    fn part(&self, head: &Head, index: usize, part: &str, is_old: bool) -> Result<Kept> {
        let mut whole = self.unpacked(head.id, index, part)?;
        let mut part = serde_json::from_str::<Part>(&whole).unwrap_or(Part::Unknown);
        // The index of the words knows a text by the start of its JSON.
        if matches!(part, Part::Text(_)) && !whole.starts_with(r#"{"type":"text""#) {
            whole = serde_json::to_string(&part)?;
        }
        // Before its file is kept, which nobody would show.
        if is_old && let Some(left) = messages::left_of_file(&part)? {
            let (copy, body) = messages::pack(&left, head.role, serde_json::to_string(&left)?)?;
            return Ok(Kept::Packed(copy, body));
        }
        if self.settled(&mut part)? {
            return Ok(Kept::File(part.into()));
        }
        if let Part::Tool(call) = &mut part {
            agents::describe(call);
            whole = merge(&whole, &json!({ "deed": call.deed, "lines": call.lines.unwrap_or_default() }).to_string());
        }
        let packed = messages::pack(&part, head.role, whole)?;
        // One that this build does not know stays as it is.
        let fades = is_old && !matches!(part, Part::Unknown);
        let (copy, body) = if fades { messages::left_of(packed)? } else { packed };
        Ok(Kept::Packed(copy, body))
    }

    /// The part with its long texts, which the old journal has in a table of their own.
    fn unpacked(&self, message: MessageId, index: usize, part: &str) -> Result<String> {
        if !part.contains(APART) && !part.contains(r#""documents."#) {
            return Ok(part.into());
        }
        let mut fields = serde_json::from_str::<Map<String, Value>>(part)?;
        // A Boite that knew no better left them beside the documents.
        let beside = fields.keys().filter(|name| name.starts_with(PICTURE)).cloned().collect::<Vec<_>>();
        for name in beside {
            let picture = fields.remove(&name).unwrap_or_default();
            put_back(&mut fields, &name, picture);
        }
        let apart = fields.remove(APART).unwrap_or_default();
        let sql = "SELECT data, codec FROM part_blobs WHERE message_id = ?1 AND part_index = ?2 AND field = ?3";
        let mut texts = self.db.prepare_cached(sql)?;
        for name in apart.as_array().into_iter().flatten().filter_map(Value::as_str) {
            let text = texts.query_row((message, index as i64, name), |row| {
                Ok((row.get_ref(0)?.as_bytes()?.to_vec(), row.get::<_, i64>(1)? == 1))
            });
            let text = match text? {
                // That is of this text alone, though it comes as an error of a file.
                (data, true) => zstd::decode_all(&*data).map_err(|error| anyhow!("{error}"))?,
                (data, false) => data,
            };
            put_back(&mut fields, name, String::from_utf8(text)?.into());
        }
        Ok(serde_json::to_string(&fields)?)
    }

    /// Puts the file of a part among ours. Says whether it did: a part may have none, or one we would not take.
    fn settled(&self, part: &mut Part) -> Result<bool> {
        let done = |done: Result<()>| match done.map_err(Error::into_anyhow) {
            Err(error) if error.downcast_ref().is_some_and(is_full) => Err(error.into()),
            done => Ok(done.is_ok()),
        };
        let (kind, mime_type, data, name) = match part {
            Part::Image(Image { mime_type, data, alt, .. }) => (Kind::Image, mime_type, data, alt),
            Part::File(File { mime_type, data, name, .. }) => (Kind::File, mime_type, data, name),
            Part::Artifact(Artifact { id, mime_type, name, .. }) => {
                let file = self.folder.join("artifacts").join(&id);
                return done(self.kept_file(&file, name, mime_type).map(|file| *id = file.id));
            }
            _ => return Ok(false),
        };
        let mut file = Attachment { kind, mime_type: mime_type.clone(), data: data.clone(), name: name.clone() };
        done(self.settle(&mut file).map(|()| *data = file.data))
    }

    /// Has our core keep a file that a person sent, whole or in pieces.
    pub(super) fn settle(&self, file: &mut Attachment) -> Result<()> {
        let Some(sent) = self.uploaded(&file.data) else {
            return attachments::settle(self.app, slice::from_mut(file), &[]);
        };
        file.data = self.kept_file(&sent, file.name.as_deref().unwrap_or_default(), &file.mime_type)?.name();
        Ok(())
    }

    /// A file of that Boite among ours. In the same folder both have it, and it takes its room once.
    fn kept_file(&self, file: &Path, name: &str, mime_type: &str) -> Result<Stored> {
        let keep = if self.goes_on() { attachments::share } else { attachments::copy };
        keep(self.app, file, name, mime_type, HEAVIEST)
    }

    /// Where a file is that was sent in pieces: alone in the only folder of its own.
    fn uploaded(&self, data: &str) -> Option<PathBuf> {
        let id = data.strip_prefix(UPLOAD)?.split(':').next()?;
        let only = |folder: &Path| Some(fs::read_dir(folder).ok()?.next()?.ok()?.path());
        only(&only(&self.folder.join("attachments").join("large").join(id))?)
    }

    /// One of many changes that bring in a conversation.
    pub(super) fn step<T>(&self, change: impl FnOnce(&mut Tx) -> Result<T>) -> Result<T> {
        if !self.is_aside.get() {
            return self.app.write(change);
        }
        self.app.write_aside(change).unwrap_or_else(|| Err(Error::Unavailable("Boite ended.".into())))
    }

    /// The same change for as long as it says that there is more to do.
    pub(super) fn steps(&self, mut change: impl FnMut(&mut Tx) -> Result<bool>) -> Result<()> {
        while self.step(&mut change)? {
            self.give_way()?;
        }
        Ok(())
    }

    fn write(&self, id: ThreadId, step: &[Said], bytes: usize) -> Result<()> {
        let change = |tx: &mut Tx| {
            if self.goes_on() && !is_known(tx, id)? {
                return Ok(());
            }
            for Said { place, head, parts } in step {
                let before = place.filter(|_| self.goes_on()).map(|place| BEFORE + place);
                let sql = "INSERT INTO messages (seq, data) VALUES (?1, ?2)";
                let message = tx.insert(sql, (before, serde_json::to_string(head)?))?;
                for (index, part) in parts.iter().enumerate() {
                    match part {
                        Kept::File(part) => drop(messages::put(tx, Place { message, index }, part)?),
                        Kept::Packed(head, body) => {
                            let sql = "INSERT INTO parts (seq, message, idx, head, body) VALUES (?1, ?2, ?3, ?4, ?5)";
                            let seq = place.map(|place| FIRST + (place << PARTS) + index as i64);
                            tx.execute(sql, (seq, message, index as i64, head, body))?;
                        }
                    }
                }
            }
            Ok(())
        };
        self.step(change)?;
        self.said.set(self.said.get() + step.len());
        self.logged.set(self.logged.get() + bytes);
        if self.logged.get() > LOG {
            self.app.store.flush()?;
            self.file.iter().for_each(host::read_once);
            self.logged.set(0);
        }
        Ok(())
    }
}

impl Kept {
    pub fn len(&self) -> usize {
        match self {
            Self::Packed(head, body) => head.len() + body.as_ref().map_or(0, Vec::len),
            Self::File(_) => 0,
        }
    }
}

/// Puts a value back into the part that it was taken out of.
fn put_back(part: &mut Map<String, Value>, name: &str, value: Value) {
    let Some(place) = name.strip_prefix(PICTURE) else {
        part.insert(name.into(), value);
        return;
    };
    let document = place.parse::<usize>().ok().and_then(|place| part.get_mut("documents")?.get_mut(place));
    if let Some(document) = document.filter(|document| document["kind"] == "image" && document["data"] == "") {
        document["data"] = value;
    }
}
