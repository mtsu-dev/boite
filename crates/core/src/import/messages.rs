//! What was said in a conversation, on its way in.

use super::Old;
use crate::{
    attachments,
    error::Result,
    messages::{self, Place},
};
use anyhow::anyhow;
use api::{
    MessageId,
    artifacts::HEAVIEST,
    merge,
    messages::{Artifact, Attachment, File, Head, Image, Kind, Part},
};
use rusqlite::Row;
use serde_json::{Map, Value, json, value::RawValue};
use std::slice;

/// How much of the log of our journal is filled before it goes into the file.
const LOG: usize = 64 << 20;
/// Where the places of what comes in start: before those of all that is said here, for a search looks at the last
/// places first. There is room for a million parts in a message.
const FIRST: i64 = -1 << 60;
const PARTS: u32 = 20;

/// A message on its way in: its place there, and its parts as the journal has them, or as one of our files.
pub struct Said {
    place: i64,
    pub head: Head,
    pub parts: Vec<Kept>,
}

pub enum Kept {
    Packed(String, Option<Vec<u8>>),
    File(Box<Part>),
}

impl Old {
    pub(super) fn message(&self, row: &Row) -> Result<Said> {
        let head = serde_json::from_str::<Head>(row.get_ref(2)?.as_str()?)?;
        let parts = serde_json::from_str::<Vec<Box<RawValue>>>(row.get_ref(1)?.as_str()?)?;
        let parts = parts.into_iter().enumerate().map(|(index, part)| self.part(&head, index, part.get()));
        Ok(Said { place: row.get(0)?, parts: parts.collect::<Result<_>>()?, head })
    }

    /// A part as our journal has it. What this build has no field for stays in it.
    fn part(&self, head: &Head, index: usize, part: &str) -> Result<Kept> {
        let mut whole = self.whole(head.id, index, part)?;
        let mut part = serde_json::from_str::<Part>(&whole).unwrap_or(Part::Unknown);
        // The index of the words knows a text by the start of its JSON.
        if matches!(part, Part::Text(_)) && !whole.starts_with(r#"{"type":"text""#) {
            whole = serde_json::to_string(&part)?;
        }
        if self.settled(&mut part) {
            return Ok(Kept::File(part.into()));
        }
        if let Part::Tool(call) = &mut part {
            agents::describe(call);
            whole = merge(&whole, &json!({ "deed": call.deed, "lines": call.lines.unwrap_or_default() }).to_string());
        }
        let (copy, body) = messages::pack(&part, head.role, whole)?;
        Ok(Kept::Packed(copy, body))
    }

    /// The part with its long texts, which the old journal has in a table of their own.
    fn whole(&self, message: MessageId, index: usize, part: &str) -> Result<String> {
        const APART: &str = "$blob";
        if !part.contains(APART) {
            return Ok(part.into());
        }
        let mut fields = serde_json::from_str::<Map<String, Value>>(part)?;
        let Some(Value::Array(apart)) = fields.remove(APART) else { return Ok(part.into()) };
        let sql = "SELECT data, codec FROM part_blobs WHERE message_id = ?1 AND part_index = ?2 AND field = ?3";
        let mut texts = self.db.prepare_cached(sql)?;
        for name in apart.iter().filter_map(Value::as_str) {
            let text = texts.query_row((message, index as i64, name), |row| {
                Ok((row.get_ref(0)?.as_bytes()?.to_vec(), row.get::<_, i64>(1)? == 1))
            });
            let text = match text? {
                // That is of this text alone, though it comes as an error of a file.
                (data, true) => zstd::decode_all(&*data).map_err(|error| anyhow!("{error}"))?,
                (data, false) => data,
            };
            fields.insert(name.into(), String::from_utf8(text)?.into());
        }
        Ok(serde_json::to_string(&fields)?)
    }

    /// Puts the file of a part among ours. Says whether it did: a part may have none, or one we would not take.
    fn settled(&self, part: &mut Part) -> bool {
        let (kind, mime_type, data, name) = match part {
            Part::Image(Image { mime_type, data, alt, .. }) => (Kind::Image, mime_type, data, alt),
            Part::File(File { mime_type, data, name, .. }) => (Kind::File, mime_type, data, name),
            Part::Artifact(Artifact { id, mime_type, name, .. }) => {
                let file = self.folder.join("artifacts").join(&id);
                let kept = attachments::copy(self.app, &file, name, mime_type, HEAVIEST);
                return kept.map(|file| *id = file.id).is_ok();
            }
            _ => return false,
        };
        let mut file = Attachment { kind, mime_type: mime_type.clone(), data: data.clone(), name: name.clone() };
        let settled = attachments::settle(self.app, slice::from_mut(&mut file), &[]).is_ok();
        if settled {
            *data = file.data;
        }
        settled
    }

    pub(super) fn write(&self, step: &[Said], bytes: usize) -> Result<()> {
        self.app.write(|tx| {
            for Said { place, head, parts } in step {
                let message = tx.insert("INSERT INTO messages (data) VALUES (?1)", [serde_json::to_string(head)?])?;
                for (index, part) in parts.iter().enumerate() {
                    match part {
                        Kept::File(part) => drop(messages::put(tx, Place { message, index }, part)?),
                        Kept::Packed(head, body) => {
                            let sql = "INSERT INTO parts (seq, message, idx, head, body) VALUES (?1, ?2, ?3, ?4, ?5)";
                            let seq = FIRST + (place << PARTS) + index as i64;
                            tx.execute(sql, (seq, message, index as i64, head, body))?;
                        }
                    }
                }
            }
            Ok(())
        })?;
        self.said.set(self.said.get() + step.len());
        self.logged.set(self.logged.get() + bytes);
        if self.logged.get() > LOG {
            self.app.store.flush()?;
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
