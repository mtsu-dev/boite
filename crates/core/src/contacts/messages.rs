//! What two owners write to each other. What an agent writes is a letter, and goes another way.
//!
//! A message leaves with the first link there is, in order and one at a time. Once it left, it stays the same message
//! until the other side has it, however often it is said again.

use super::{Known, ask, check, find, follow::Way, operations, operator, tell};
use crate::{
    App,
    error::{Error, Result, refuse},
    store::{Db, Tx, View},
    words,
};
use api::{
    DONE, Done,
    contacts::{
        CancelParams, Chat, Direction, Fate, HistoryParams, LONGEST, Latest, Message, PENDING, Page, ReadParams,
        SayParams, Status, Taken, UNREAD, Updated,
    },
};
use rusqlite::Params;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Duration;
use tokio::time::Instant;

const PAGE: usize = 40;
/// A row in the shape that clients receive.
const SHOWN: &str = "SELECT json_object('seq', seq, 'id', id, 'direction', direction, 'text', text, 'at', at, \
    'status', status, 'chat', chat) FROM contact_messages WHERE peer = ?1";
/// How long a message waits for a contact who has too many to read already: at first, and at most.
const FULL: Duration = Duration::from_secs(30);
const FULLEST: Duration = Duration::from_secs(300);

/// How many go to another machine of the group at once.
const AT_ONCE: usize = 5;

/// A message as it goes to another machine of the group, with the contact.
#[derive(Serialize, Deserialize)]
pub struct Moved {
    #[serde(flatten)]
    message: Message,
    #[serde(default)]
    unread: u8,
    /// What became of the work that it asked for.
    #[serde(default, skip_serializing_if = "api::none")]
    work: Option<operator::Worked>,
    /// The Operator has yet to hear of it.
    #[serde(default, skip_serializing_if = "api::is_false")]
    wake: bool,
}

/// A message that the other side had no room for.
#[derive(Clone, Copy)]
pub struct Full {
    seq: i64,
    delay: Duration,
    until: Instant,
}

/// A message on its way.
#[derive(Serialize, Deserialize)]
pub struct Carried {
    id: String,
    text: String,
    #[serde(default, skip_serializing_if = "api::none")]
    chat: Option<Chat>,
}

/// That it is there, or that nothing more fits.
#[derive(Default, Serialize, Deserialize)]
pub struct Receipt {
    #[serde(default, skip_serializing_if = "api::none")]
    id: Option<String>,
    #[serde(default, skip_serializing_if = "api::is_false")]
    busy: bool,
}

fn read_all(db: &Db, filter: &str, params: impl Params) -> Result<Vec<Message>> {
    let rows = db.all(&format!("{SHOWN} {filter}"), params, |row| row.get::<_, String>(0))?;
    rows.iter().map(|row| Ok(serde_json::from_str(row)?)).collect()
}

fn known(db: &Db, id: &str) -> Result<Known> {
    find(db, id)?.ok_or_else(|| Error::Invalid("coreId: expected a linked contact on this machine".into()))
}

/// The other side of a page may count in a language whose numbers are exact up to here only.
fn number(seq: i64) -> Result<i64> {
    if (1..1 << 53).contains(&seq) {
        Ok(seq)
    } else {
        Err(Error::Invalid("seq: expected a positive message number".into()))
    }
}

fn name(id: &str) -> Result<&str> {
    let is_plain = |letter: u8| letter.is_ascii_alphanumeric() || letter == b'_' || letter == b'-';
    if (1..=128).contains(&id.len()) && id.bytes().all(is_plain) {
        return Ok(id);
    }
    Err(Error::Invalid("requestId: expected 1 to 128 letters, digits, _ or -".into()))
}

/// A page back from `before`, or forward from `after` with what became of the messages that the client asks about.
pub fn history(view: &View, HistoryParams { core_id: id, before, after, pending }: HistoryParams) -> Result<Page> {
    known(view, &id)?;
    if after.is_some() && before.is_some() {
        return Err(Error::Invalid("after: expected either after or before".into()));
    }
    if pending.as_ref().is_some_and(|pending| after.is_none() || pending.len() > PENDING) {
        return Err(Error::Invalid(format!("pending: expected up to {PENDING} message numbers with after")));
    }
    let more = PAGE + 1;
    let mut messages = match after {
        Some(after) => {
            let after = if after == 0 { 0 } else { number(after)? };
            read_all(view, "AND seq > ?2 ORDER BY seq LIMIT ?3", (&id, after, more as i64))?
        }
        None => {
            let before = before.map_or(Ok(i64::MAX), number)?;
            read_all(view, "AND seq < ?2 ORDER BY seq DESC LIMIT ?3", (&id, before, more as i64))?
        }
    };
    let more = messages.len() > PAGE;
    messages.truncate(PAGE);
    if after.is_none() {
        messages.reverse();
    }
    let asked = pending.unwrap_or_default().into_iter().map(number).collect::<Result<Vec<_>>>()?;
    let filter = "AND direction = 'out' AND seq IN (SELECT value FROM json_each(?2))";
    let asked = read_all(view, filter, (&id, json!(asked).to_string()))?;
    let full = view.app.contacts.peers.lock().get(&id).and_then(|peer| Some(peer.full.as_ref()?.seq));
    let is_full = |seq, status| Some(seq) == full && matches!(status, Status::Pending | Status::Sending);
    for message in &mut messages {
        message.inbox_full = is_full(message.seq, message.status);
    }
    let fate = |Message { seq, status, .. }: Message| Fate { seq, status, inbox_full: is_full(seq, status) };
    Ok(Page { messages, more, updates: after.map(|_| asked.into_iter().map(fate).collect()) })
}

/// A page back of what the two let their mochis read, as far as the other side has it.
pub fn shared(db: &Db, id: &str, before: Option<i64>) -> Result<Page> {
    known(db, id)?;
    let before = before.map_or(Ok(i64::MAX), number)?;
    let filter = "AND chat IS NOT NULL AND status = 'delivered' AND seq < ?2 ORDER BY seq DESC LIMIT ?3";
    let mut messages = read_all(db, filter, (id, before, PAGE as i64 + 1))?;
    let more = messages.len() > PAGE;
    messages.truncate(PAGE);
    messages.reverse();
    Ok(Page { messages, more, updates: None })
}

/// The message of a contact that asks for the mochi of this side.
pub fn mention(db: &Db, id: &str, seq: i64) -> Result<Message> {
    let filter = "AND seq = ?2 AND direction = 'in' AND chat = 'mention'";
    let Some(message) = read_all(db, filter, (id, number(seq)?))?.pop() else {
        refuse!("mention: expected an incoming Operator mention from this contact");
    };
    Ok(message)
}

pub fn latest(db: &Db, id: &str) -> Result<Option<Latest>> {
    let last = read_all(db, "ORDER BY seq DESC LIMIT 1", [id])?.pop();
    let Some(Message { text, at, .. }) = last else { return Ok(None) };
    Ok(Some(Latest { text: words::start(&text, 100), at, unread: unread(db, id)? }))
}

fn unread(db: &Db, id: &str) -> Result<u32> {
    let sql = "SELECT count(*) FROM contact_messages WHERE peer = ?1 AND unread";
    Ok(db.one(sql, [id])?.unwrap_or_default())
}

/// The contact is reached at another machine. What this machine had of that one stays, and what both have is one.
pub fn follow(tx: &mut Tx, way: &Way) -> Result<()> {
    tx.execute("UPDATE OR IGNORE contact_messages SET peer = ?2 WHERE peer = ?1", (way.from, way.to))?;
    tx.execute("DELETE FROM contact_messages WHERE peer = ?1", [way.from]).map(drop)
}

/// The contact goes to another machine of the group. One that waits leaves with it, and cannot be taken back any more.
/// Gives how all of them stand.
pub fn part(tx: &mut Tx, peer: &str) -> Result<String> {
    tx.execute("UPDATE contact_messages SET status = 'sending' WHERE peer = ?1 AND status = 'pending'", [peer])?;
    all_stand(tx, peer)
}

pub fn all_stand(db: &Db, peer: &str) -> Result<String> {
    let sql = "SELECT json_group_array(json_array(seq, status, unread, outcome, seq IN contact_chat_wakes))
        FROM contact_messages LEFT JOIN contact_chat_work USING (seq) WHERE peer = ?1";
    Ok(db.one(sql, [peer])?.unwrap_or_default())
}

/// The next ones to go, and the number of the last of them.
pub fn batch(db: &Db, peer: &str, after: i64) -> Result<(Vec<Moved>, i64)> {
    let messages = read_all(db, "AND seq > ?2 ORDER BY seq LIMIT ?3", (peer, after, AT_ONCE as i64))?;
    let last = messages.last().map_or(after, |message| message.seq);
    let unread = "SELECT seq FROM contact_messages WHERE peer = ?1 AND unread AND seq > ?2 AND seq <= ?3";
    let unread: Vec<i64> = db.all(unread, (peer, after, last), |row| row.get(0))?;
    let moved = |message: Message| -> Result<Moved> {
        let work = operator::Worked::of(db, message.seq)?;
        let wake = db.one::<i64>("SELECT 1 FROM contact_chat_wakes WHERE seq = ?1", [message.seq])?.is_some();
        Ok(Moved { unread: unread.contains(&message.seq).into(), message, work, wake })
    };
    Ok((messages.into_iter().map(moved).collect::<Result<_>>()?, last))
}

/// Those of a contact that came from another machine of the group. One that is here already stays as it is.
pub fn adopt(tx: &mut Tx, peer: &str, messages: Vec<Moved>) -> Result<()> {
    if messages.is_empty() || messages.len() > AT_ONCE {
        return Err(Error::Invalid(format!("hand.messages: expected 1 to {AT_ONCE} messages")));
    }
    let sql = "INSERT INTO contact_messages (peer, direction, id, text, at, status, unread, chat)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) ON CONFLICT DO NOTHING";
    for Moved { message: Message { id, direction, text, at, status, chat, .. }, unread, work, wake } in messages {
        if direction == Direction::In && status != Status::Delivered {
            return Err(Error::Invalid("hand.messages: expected one that came to be delivered".into()));
        }
        let text = words::text("text", &text, LONGEST, true)?;
        let word = |value: serde_json::Value| value.as_str().map(str::to_string);
        let (direction, status) = (word(json!(direction)), word(json!(status)));
        let is_unread = direction.as_deref() == Some("in") && unread == 1;
        let chat = chat.and_then(|chat| word(json!(chat)));
        let is_new = tx.execute(sql, (peer, &direction, name(&id)?, &text, at, status, is_unread, chat))? > 0;
        if work.is_none() && !wake {
            continue;
        }
        let mention = "SELECT seq FROM contact_messages
            WHERE peer = ?1 AND direction = 'in' AND id = ?2 AND chat = 'mention' AND text = ?3";
        let Some(seq) = tx.one(mention, (peer, &id, &text))?.filter(|_| direction.as_deref() == Some("in")) else {
            return Err(Error::Invalid("hand.messages: expected a decision or wake for an incoming mention".into()));
        };
        match work {
            Some(work) => work.take(tx, seq)?,
            None if is_new => operator::mentioned(tx, peer, seq)?,
            None => {}
        }
    }
    tx.emit(&Updated {});
    let peer = peer.to_string();
    tx.then(move |app| tell::news(app, &peer));
    Ok(())
}

pub fn say(tx: &mut Tx, SayParams { core_id: id, request_id, text, chat }: SayParams) -> Result<Message> {
    if chat == Some(Chat::Operator) {
        return Err(Error::Invalid("chat: expected human or mention".into()));
    }
    write(tx, id, &request_id, &text, chat)
}

/// Writes one of the owner, or one of their mochi.
pub fn write(tx: &mut Tx, id: String, request_id: &str, text: &str, chat: Option<Chat>) -> Result<Message> {
    check(tx)?;
    let known = known(tx, &id)?;
    let can = |what: &str| known.capabilities.as_ref().is_some_and(|all| all.contains_key(what));
    if !can("directMessages") {
        refuse!("coreId: expected a contact with directMessages version 1");
    }
    if chat.is_some() && !can("operatorChat") {
        refuse!("coreId: expected a contact with operatorChat version 1");
    }
    if chat == Some(Chat::Mention) && known.bot.is_none() {
        refuse!("mention: this contact has no Operator");
    }
    let text = words::text("text", text, LONGEST, true)?;
    let message = add(tx, &id, false, name(request_id)?, &text, chat)?;
    tx.then(move |app| tell::news(app, &id));
    Ok(message)
}

/// One more, or the one that this request made already.
fn add(tx: &mut Tx, peer: &str, is_theirs: bool, id: &str, text: &str, chat: Option<Chat>) -> Result<Message> {
    let (direction, status) = if is_theirs { ("in", "delivered") } else { ("out", "pending") };
    let sql = "INSERT INTO contact_messages (peer, direction, id, text, at, status, unread, chat)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) ON CONFLICT DO NOTHING";
    let shared = chat.map(|chat| json!(chat).as_str().map(str::to_string));
    let made = tx.execute(sql, (peer, direction, id, text, tx.now, status, is_theirs, shared.flatten()))?;
    let message = read_all(tx, "AND direction = ?2 AND id = ?3", (peer, direction, id))?.pop();
    let message = message.filter(|message| message.text == text && message.chat == chat);
    let message = message.ok_or_else(|| Error::Invalid("requestId: already used for a different message".into()))?;
    if made > 0 {
        tx.emit(&Updated {});
        if is_theirs && chat == Some(Chat::Mention) {
            operator::mentioned(tx, peer, message.seq)?;
        }
    }
    Ok(message)
}

pub fn read(tx: &mut Tx, ReadParams { core_id: id, through }: ReadParams) -> Result<Done> {
    known(tx, &id)?;
    let sql = "UPDATE contact_messages SET unread = 0 WHERE peer = ?1 AND unread AND seq <= ?2";
    if tx.execute(sql, (&id, number(through)?))? > 0 {
        tx.emit(&Updated {});
    }
    Ok(DONE)
}

/// Only one that did not leave: the other side may have it even if nothing came back.
pub fn cancel(tx: &mut Tx, CancelParams { core_id: id, request_id }: CancelParams) -> Result<Taken> {
    known(tx, &id)?;
    let sql = "UPDATE contact_messages SET status = 'cancelled'
        WHERE peer = ?1 AND direction = 'out' AND id = ?2 AND status = 'pending'";
    let cancelled = tx.execute(sql, (&id, name(&request_id)?))? > 0;
    if cancelled {
        tx.emit(&Updated {});
    }
    Ok(Taken { cancelled })
}

pub fn forget(tx: &mut Tx, id: &str) -> Result<()> {
    tx.execute("DELETE FROM contact_messages WHERE peer = ?1", [id]).map(drop)
}

pub async fn receive(app: &'static App, from: Known, carried: Carried) -> Result<Receipt> {
    take(app, &from, Carried { chat: None, ..carried })
}

pub async fn receive_shared(app: &'static App, from: Known, carried: Carried) -> Result<Receipt> {
    if carried.chat.is_none() {
        return Err(Error::Invalid("chat: expected human, mention or operator".into()));
    }
    take(app, &from, carried)
}

fn take(app: &'static App, from: &Known, Carried { id, text, chat }: Carried) -> Result<Receipt> {
    let text = words::text("text", &text, LONGEST, true)?;
    name(&id)?;
    app.write(|tx| {
        let peer = &from.core_id;
        known(tx, peer)?;
        let sql = "SELECT 1 FROM contact_messages WHERE peer = ?1 AND direction = 'in' AND id = ?2";
        // The last one that fitted may be said again: its answer can get lost.
        if unread(tx, peer)? >= UNREAD && tx.one::<i64>(sql, (peer, &id))?.is_none() {
            return Ok(Receipt { id: None, busy: true });
        }
        add(tx, peer, true, &id, &text, chat)?;
        Ok(Receipt { id: Some(id), busy: false })
    })
}

/// Sends what waits. Gives when to go on, if something still waits then.
pub async fn send(app: &'static App, peer: &str) -> Result<Option<Duration>> {
    loop {
        let waiting = "AND direction = 'out' AND status IN ('pending', 'sending') ORDER BY seq LIMIT 1";
        let next = app.read(|view| Ok(find(view, peer)?.zip(read_all(view, waiting, [peer])?.pop())))?;
        let Some((known, message)) = next else {
            full(app, peer, None);
            return Ok(None);
        };
        let before = app.contacts.peers.lock().get(peer).and_then(|peer| peer.full).filter(|it| it.seq == message.seq);
        if let Some(wait) = before.and_then(|full| full.until.checked_duration_since(Instant::now())) {
            return Ok(Some(wait));
        }
        // It may have been taken back.
        if message.status == Status::Pending && !stands(app, message.seq, "sending", "AND status = 'pending'")? {
            continue;
        }
        let carried = Carried { id: message.id.clone(), text: message.text, chat: message.chat };
        let answered = match carried.chat {
            None => ask::ask::<operations::Private>(app, &known, &carried).await,
            Some(_) => ask::ask::<operations::Shared>(app, &known, &carried).await,
        };
        match answered {
            Ok(Receipt { busy: true, .. }) => {
                let delay = before.map_or(FULL, |full| (full.delay * 2).min(FULLEST));
                full(app, peer, Some(Full { seq: message.seq, delay, until: Instant::now() + delay }));
                stands(app, message.seq, "pending", "")?;
                return Ok(Some(delay));
            }
            Ok(Receipt { id, .. }) if id.as_ref() == Some(&message.id) => stands(app, message.seq, "delivered", "")?,
            Err(Error::Refused(_)) => stands(app, message.seq, "rejected", "")?,
            Ok(_) | Err(_) => return Ok(Some(tell::AGAIN)),
        };
    }
}

fn full(app: &App, peer: &str, full: Option<Full>) {
    app.contacts.peers.lock().entry(peer.into()).or_default().full = full;
}

/// How a message stands now. Whether it still was there.
fn stands(app: &'static App, seq: i64, status: &str, only: &str) -> Result<bool> {
    app.write(|tx| {
        let sql = format!("UPDATE contact_messages SET status = ?2 WHERE seq = ?1 {only}");
        let is_there = tx.execute(&sql, (seq, status))? > 0;
        if is_there {
            tx.emit(&Updated {});
        }
        Ok(is_there)
    })
}
