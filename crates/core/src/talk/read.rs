//! A conversation as the agent of another reads it: words and names of tools, a page at a time.

use super::directory::readable;
use crate::{
    error::{Result, refuse},
    messages,
    store::{Db, View},
};
use api::{
    ThreadId, Time,
    letters::End,
    messages::{Head, Part, Tool},
    talk::{Contact, ENTRIES, ENTRY, ENTRY_PAGE, Entry, Page, Transcript},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// How many names of tools an entry has.
const TOOLS: usize = 50;
/// What a page may weigh, as an agent takes it in one answer of a tool.
const PAGE: usize = 16_384;

/// What one machine reads of a conversation of another.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Query {
    pub thread_id: End,
    #[serde(flatten)]
    pub page: Page,
}

/// Refuses what cannot be asked. Only a conversation itself sees what its tools gave.
pub fn check(Page { limit, entry, offset, tool, .. }: &Page, is_own: bool) -> Result<()> {
    if limit.is_some_and(|limit| !(1..=100).contains(&limit)) {
        refuse!("limit: expected 1 to 100");
    }
    if entry.is_none() && (offset.is_some() || tool.is_some()) {
        refuse!("offset: expected a nonnegative integer beside entry");
    }
    if tool.is_some() && !is_own {
        refuse!("tool: another thread shows the names of its tools only");
    }
    Ok(())
}

pub fn read(view: &View, own: ThreadId, target: ThreadId, asked: &Page) -> Result<Transcript> {
    check(asked, own == target)?;
    transcript(view, readable(view, own, target)?, asked, |text| text)
}

/// A page of one of this machine. `veil` has each text whole, before anything of it is cut.
pub fn transcript(db: &Db, contact: Contact, asked: &Page, veil: fn(String) -> String) -> Result<Transcript> {
    let Page { limit, before, entry, offset, tool } = asked;
    let Some(target) = contact.thread_id.thread() else { refuse!("target: no reachable thread has this address") };
    if let Some(entry) = entry {
        let found = one(db, target, entry, offset.unwrap_or(0), tool.as_deref(), veil)?;
        return Ok(Transcript { contact, entries: vec![found], more: false });
    }
    let (entries, more) = page(db, target, limit.unwrap_or(ENTRIES) as usize, *before, veil)?;
    let mut page = Transcript { contact, entries, more };
    while page.entries.len() > 1 && serde_json::to_string(&page)?.encode_utf16().count() > PAGE {
        page.entries.remove(0);
        page.more = true;
    }
    Ok(page)
}

/// The last messages before a moment that say something, the oldest first, and whether there are others.
fn page(
    db: &Db,
    thread: ThreadId,
    limit: usize,
    before: Option<Time>,
    veil: fn(String) -> String,
) -> Result<(Vec<Entry>, bool)> {
    let sql = "SELECT seq, data FROM messages WHERE thread = ?1 AND (?2 IS NULL OR data ->> 'createdAt' < ?2)
                ORDER BY seq DESC LIMIT ?3";
    // Some say nothing that shows.
    let rows =
        db.all(sql, (thread, before, 4 * limit as i64 + 1), |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?;
    let (mut entries, read) = (vec![], rows.len());
    for (at, (message, head)) in rows.into_iter().enumerate() {
        let (text, tools) = said(db, message, veil)?;
        if text.is_empty() && tools.is_empty() {
            continue;
        }
        let head = serde_json::from_str::<Head>(&head)?;
        entries.push(cut(&head, &text, tools, None, ENTRY)?);
        if entries.len() == limit {
            entries.reverse();
            return Ok((entries, at + 1 < read));
        }
    }
    entries.reverse();
    Ok((entries, read > 4 * limit))
}

fn one(
    db: &Db,
    thread: ThreadId,
    id: &str,
    offset: usize,
    tool: Option<&str>,
    veil: fn(String) -> String,
) -> Result<Entry> {
    let sql = "SELECT seq, data FROM messages WHERE id = ?1 AND thread = ?2";
    let found = db.all(sql, (id, thread), |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?.pop();
    let Some((message, head)) = found else { refuse!("entry: {id} is not an entry of this thread") };
    let head = serde_json::from_str::<Head>(&head)?;
    let (text, tools) = said(db, message, veil)?;
    let Some(tool) = tool else { return cut(&head, &text, tools, Some(offset), ENTRY_PAGE) };
    let call = messages::parts(db, message)?.into_iter().find_map(|part| match part {
        Part::Tool(call) if call.tool_id == tool => Some(call),
        _ => None,
    });
    let Some(Tool { name, input, output, .. }) = call else { refuse!("tool: this message made no such call") };
    let shown = format!("{name} {}\n{}", serde_json::to_string(&input)?, output.unwrap_or_default());
    cut(&head, &shown, vec![], Some(offset), ENTRY_PAGE)
}

/// What a message says and the tools it names.
fn said(db: &Db, message: i64, veil: fn(String) -> String) -> Result<(String, Vec<String>)> {
    let (mut texts, mut tools) = (vec![], vec![]);
    for part in messages::parts(db, message)? {
        match part {
            Part::Text(text) => texts.push(text.text),
            Part::Error { message, .. } => texts.push(format!("[error] {message}")),
            Part::Tool(tool) => tools.push(veil(tool.name)),
            _ => {}
        }
    }
    let early = tools.len().saturating_sub(TOOLS);
    if early > 0 {
        tools.splice(..early, [format!("+{early} earlier")]);
    }
    Ok((veil(texts.join("\n").trim().into()), tools))
}

/// As much of a text as fits from a place on, counted as JavaScript counts it.
fn cut(head: &Head, text: &str, tools: Vec<String>, offset: Option<usize>, room: usize) -> Result<Entry> {
    let length = text.encode_utf16().count();
    let start = offset.unwrap_or(0);
    if start > length {
        refuse!("offset: expected 0 to {length}, the length of entry {}", head.id);
    }
    let (mut at, mut shown) = (0, String::new());
    for letter in text.chars() {
        if at >= start && at + letter.len_utf16() <= start + room {
            shown.push(letter);
        } else if at >= start {
            break;
        }
        at += letter.len_utf16();
    }
    let partial = offset.is_some() || at < length;
    Ok(Entry {
        id: head.id.to_string(),
        role: json!(head.role).as_str().unwrap_or_default().into(),
        at: head.created_at,
        text: shown,
        tools,
        length: partial.then_some(length),
        offset,
        next: (at < length).then_some(at),
    })
}

#[cfg(test)]
mod tests {
    use super::cut;
    use api::{
        MessageId, ThreadId, Time, TurnId,
        messages::{Head, MessageState, Role},
    };

    #[test]
    fn a_text_is_cut_between_letters() {
        let head = Head {
            id: MessageId::new(),
            thread_id: ThreadId::new(),
            turn_id: TurnId::new(),
            role: Role::User,
            state: MessageState::Complete,
            created_at: Time(0),
        };
        for (text, offset, room, shown, length, next) in [
            ("abc", None, 5, "abc", None, None),
            ("abcdef", None, 4, "abcd", Some(6), Some(4)),
            ("abcdef", Some(4), 4, "ef", Some(6), None),
            // A letter of two units is never cut in its middle.
            ("ab\u{1F600}c", None, 3, "ab", Some(5), Some(2)),
            ("ab\u{1F600}c", Some(2), 3, "\u{1F600}c", Some(5), None),
        ] {
            let entry = cut(&head, text, vec![], offset, room).unwrap();
            assert_eq!((&*entry.text, entry.length, entry.next), (shown, length, next), "{text} from {offset:?}");
        }
        assert!(cut(&head, "abc", vec![], Some(4), 4).is_err());
    }
}
