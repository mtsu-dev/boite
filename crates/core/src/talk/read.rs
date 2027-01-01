//! A conversation as the agent of another reads it: words and names of tools, a page at a time.

use super::directory::readable;
use crate::{
    error::{Result, refuse},
    messages, origin,
    store::{Db, View},
};
use api::{
    ThreadId, Time,
    letters::End,
    messages::{Gone, Head, Part, Tool},
    talk::{Contact, ENTRIES, ENTRY, ENTRY_PAGE, Entry, NOT_HERE, Page, Transcript},
    turns::Turn,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// How many entries a page has at most.
const MOST: usize = 100;
/// How many names of tools an entry has.
const TOOLS: usize = 50;
/// What a page may weigh, as an agent takes it in one answer of a tool.
const PAGE: usize = 16_384;
/// How much of the last answer is shown beside what a conversation is.
const ANSWER: usize = 4_000;
/// The largest place that JavaScript counts to.
const LONGEST: u64 = 9_007_199_254_740_991;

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
    if limit.is_some_and(|limit| !(1..=MOST as u32).contains(&limit)) {
        refuse!("limit: expected 1 to {MOST}");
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
    let Some(target) = contact.thread_id.thread() else { refuse!("{NOT_HERE}") };
    if let Some(entry) = entry {
        let found = one(db, target, entry, offset.unwrap_or(0), tool.as_deref(), veil)?;
        return Ok(Transcript { contact, entries: vec![found], more: false });
    }
    let (entries, more) = page(db, target, limit.unwrap_or(ENTRIES) as usize, *before, veil)?;
    fit(Transcript { contact, entries, more })
}

/// What another machine answered, checked and no longer than a page of this one: it may have another version of Boite.
pub fn given(contact: Contact, found: Transcript, asked: &Page) -> Result<Transcript> {
    let Transcript { mut entries, more, .. } = found;
    if let Some(wanted) = &asked.entry {
        let offset = asked.offset.unwrap_or(0);
        let is_it = matches!(&entries[..], [one] if one.id == *wanted && one.offset == Some(offset));
        if !is_it || entries[0].text.encode_utf16().count() > ENTRY_PAGE {
            refuse!(
                "transcript: expected entry {wanted} from offset {offset}; that machine may run an older Boite that \
                 reads pages only"
            );
        }
        return Ok(Transcript { contact, entries, more: false });
    }
    entries.drain(..entries.len().saturating_sub(MOST));
    for entry in &mut entries {
        let (text, end) = stretch(&entry.text, 0, ENTRY);
        let length = entry.text.encode_utf16().count();
        if end < length {
            (entry.text, entry.length, entry.next) = (text, entry.length.or(Some(length)), Some(end));
        }
        newest(&mut entry.tools, TOOLS);
    }
    fit(Transcript { contact, entries, more })
}

/// Takes the oldest entries away until the page has its weight, then the oldest names of the only one that is left.
fn fit(mut page: Transcript) -> Result<Transcript> {
    while page.entries.len() > 1 && is_too_long(&page)? {
        page.entries.remove(0);
        page.more = true;
    }
    while let [one] = &page.entries[..]
        && let named = one.tools.len() - usize::from(earlier(&one.tools).is_some())
        && named > 0
        && is_too_long(&page)?
    {
        newest(&mut page.entries[0].tools, named - 1);
    }
    Ok(page)
}

fn is_too_long(page: &Transcript) -> Result<bool> {
    Ok(serde_json::to_string(page)?.encode_utf16().count() > PAGE)
}

/// How many names were left out before these.
fn earlier(tools: &[String]) -> Option<usize> {
    tools.first()?.strip_prefix('+')?.strip_suffix(" earlier")?.parse().ok()
}

/// Leaves the last names, after how many there were before them.
fn newest(tools: &mut Vec<String>, most: usize) {
    let before = earlier(tools);
    let out = (tools.len() - usize::from(before.is_some())).saturating_sub(most);
    if out > 0 {
        let all = out + before.unwrap_or(0);
        tools.splice(..out + usize::from(before.is_some()), [format!("+{all} earlier")]);
    }
}

/// What an agent answered in a turn, or why it did not: as much as fits, and how to [read on](one).
pub fn answer(db: &Db, turn: &Turn) -> Result<Option<String>> {
    let Some((message, id, text)) = messages::answering(db, turn.id)? else { return Ok(turn.error.clone()) };
    if text.encode_utf16().count() <= ANSWER {
        return Ok(Some(text));
    }
    let note = |at: u64| {
        let read = format!("boite threads read {} --entry {id} --offset {at}", turn.thread_id);
        format!("\n[Cut at character {at} of this message. The rest: {read}]")
    };
    // Places are counted in the message as it is read there, which shows its errors too.
    let (whole, _) = said(db, message, |text| text)?;
    let room = ANSWER.saturating_sub(note(LONGEST).len());
    let (shown, at) = stretch(&whole, 0, room);
    Ok(Some(shown + &note(at as u64)))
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
                AND seq < ?3 ORDER BY seq DESC LIMIT ?4";
    let (mut entries, mut last) = (vec![], i64::MAX);
    // Some say nothing that shows, so that it can take more than one look.
    let more = loop {
        let values = (thread, before, last, limit as i64 + 1);
        let rows = db.all(sql, values, |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))?;
        let is_end = rows.len() <= limit;
        for (message, head) in rows {
            if entries.len() == limit {
                entries.reverse();
                return Ok((entries, true));
            }
            last = message;
            let (text, tools) = said(db, message, veil)?;
            if !text.is_empty() || !tools.is_empty() {
                let entry = cut(&serde_json::from_str(&head)?, &text, tools, None, ENTRY)?;
                entries.push(signed(db, message, entry)?);
            }
        }
        if is_end {
            break false;
        }
    };
    entries.reverse();
    Ok((entries, more))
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
    let Some(tool) = tool else {
        return signed(db, message, cut(&head, &text, tools, Some(offset), ENTRY_PAGE)?);
    };
    let call = messages::parts(db, message)?.into_iter().find_map(|part| match part {
        Part::Tool(call) if call.tool_id == tool => Some(call),
        _ => None,
    });
    let Some(Tool { name, input, output, gone, .. }) = call else { refuse!("tool: this message made no such call") };
    let mut shown = format!("{name} {}\n{}", serde_json::to_string(&input)?, output.unwrap_or_default());
    if gone == Some(Gone::Details) {
        shown += messages::GONE;
    }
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
    newest(&mut tools, TOOLS);
    Ok((veil(texts.join("\n").trim().into()), tools))
}

/// What a script sent is not said by the person.
fn signed(db: &Db, message: i64, mut entry: Entry) -> Result<Entry> {
    entry.role = origin::script_of(db, message)?.map_or(entry.role, |from| from.client);
    Ok(entry)
}

/// As much of a text as fits from a place on, counted as JavaScript counts it.
fn cut(head: &Head, text: &str, tools: Vec<String>, offset: Option<usize>, room: usize) -> Result<Entry> {
    let length = text.encode_utf16().count();
    let start = offset.unwrap_or(0);
    if start > length {
        refuse!("offset: expected 0 to {length}, the length of entry {}", head.id);
    }
    let (shown, at) = stretch(text, start, room);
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

/// What fits of a text from a place on, and where that ends.
fn stretch(text: &str, start: usize, room: usize) -> (String, usize) {
    let (mut at, mut shown) = (0, String::new());
    for letter in text.chars() {
        if at >= start && at + letter.len_utf16() <= start + room {
            shown.push(letter);
        } else if at >= start {
            break;
        }
        at += letter.len_utf16();
    }
    (shown, at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{
        MessageId, TurnId,
        messages::{MessageState, Role},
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

    fn entry(id: &str, text: String, tools: Vec<String>, offset: Option<usize>) -> Entry {
        Entry { id: id.into(), role: "assistant".into(), at: Time(1), text, tools, length: None, offset, next: None }
    }

    fn contact() -> Contact {
        let contact = json!({
            "coreId": "core_far", "threadId": "thr_far", "title": "far", "machine": "far", "resources": "",
            "status": "idle", "mode": "brief", "agent": "echo", "activeAt": 1,
        });
        serde_json::from_value(contact).unwrap()
    }

    fn from_far(entries: Vec<Entry>, asked: &Page) -> Result<Transcript> {
        given(contact(), Transcript { contact: contact(), entries, more: false }, asked)
    }

    #[test]
    fn a_page_of_another_machine_is_no_longer_than_ours() {
        let names = |count: usize| (0..count).map(|i| format!("tool-{i}")).collect::<Vec<_>>();
        let page = from_far(vec![entry("one", "a".repeat(3000), names(80), None)], &Page::default()).unwrap();
        let one = &page.entries[0];
        assert_eq!((one.text.len(), one.length, one.next), (ENTRY, Some(3000), Some(ENTRY)));
        assert_eq!((one.tools.len(), &*one.tools[0], &*one.tools[1]), (51, "+30 earlier", "tool-30"));
        let again = from_far(page.entries.clone(), &Page::default()).unwrap();
        assert_eq!(again.entries[0].tools, one.tools, "what is counted already stays as it is");
        assert_eq!((again.entries[0].length, again.entries[0].next), (Some(3000), Some(ENTRY)));

        let many = (0..150).map(|i| entry(&i.to_string(), "a".repeat(400), vec![], None)).collect();
        let page = from_far(many, &Page::default()).unwrap();
        assert!(page.more && page.entries.len() > 20 && serde_json::to_string(&page).unwrap().len() <= PAGE);
        assert_eq!(page.entries.last().unwrap().id, "149");

        // Names that double once they are written make even one entry too long.
        let quoted = (0..50).map(|i| format!("{i}{}", "\"".repeat(198))).collect();
        let page = from_far(vec![entry("one", String::new(), quoted, None)], &Page::default()).unwrap();
        let tools = &page.entries[0].tools;
        assert!(serde_json::to_string(&page).unwrap().len() <= PAGE && tools.last().unwrap().starts_with("49\""));
        assert_eq!(earlier(tools), Some(51 - tools.len()));
    }

    #[test]
    fn one_entry_of_another_machine_is_the_one_that_was_asked() {
        let asked = Page { entry: Some("one".into()), offset: Some(5), ..Page::default() };
        assert!(from_far(vec![entry("one", "rest".into(), vec![], Some(5))], &asked).is_ok());
        for wrong in [
            vec![entry("one", "start".into(), vec![], None)],
            vec![entry("two", "rest".into(), vec![], Some(5))],
            vec![entry("one", "a".repeat(ENTRY_PAGE + 1), vec![], Some(5))],
            vec![],
        ] {
            let error = from_far(wrong, &asked).unwrap_err();
            assert!(format!("{error:?}").contains("older Boite"), "{error:?}");
        }
    }
}
