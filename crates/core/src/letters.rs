//! Letters: what agents write to each other, and what the core tells one of another.
//!
//! A letter is a row, written in the change that makes it needed. It waits until [`take`] finds that its agent may have
//! it, and is [given](give) or [delivered](deliver) in the change that has the journal say so: no stop of the core loses
//! one, or has it read twice.

use crate::{
    contacts, council,
    error::{Error, Result},
    projects,
    store::{Db, Tx},
    talk, team,
    timers::{self, Timer},
    token, turns,
};
use api::{
    ThreadId, Time, TurnId,
    letters::{Address, Correspondent, End, HERE, Letter, LetterStatus, Mode, NEVER, Origin},
    threads::{Thread, ThreadStatus},
    turns::{Operation, Turn, TurnStatus},
};
use rusqlite::Params;
use std::{collections::HashSet, time::Duration};

mod hold;
mod mail;

pub use mail::{Mail, take};

/// What a conversation shows in place of the letters its agent reads.
pub const LABEL: &str = "Agent coordination";
/// How many letters of a kind an agent is told at once.
pub const AT_ONCE: usize = 4;
/// How long one that was read, or never will be, can still be looked at.
const KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// What is said of a letter in a turn that is about to begin, and in one that did not end well.
const ABOUT_TO: &str = "Queued for provider delivery";
const UNSURE: &str = "Provider turn did not complete; not retried automatically";

/// Those of a `filter`. One that is only for letters under way begins with the condition of the index `letters_open`, for
/// thousands were read.
pub fn all(db: &Db, filter: &str, params: impl Params) -> Result<Vec<Letter>> {
    let found = db.all(&format!("SELECT data FROM letters {filter}"), params, |row| row.get::<_, String>(0))?;
    Ok(found.iter().map(|letter| serde_json::from_str(letter)).collect::<serde_json::Result<_>>()?)
}

pub fn find(db: &Db, id: &str) -> Result<Option<Letter>> {
    Ok(all(db, "WHERE id = ?1", [id])?.pop())
}

/// Between a parent and its child. Such a letter never goes stale, unlike any other.
pub fn is_family(letter: &Letter) -> bool {
    letter.expires_at == NEVER
}

/// A letter as a client reads it: what a parent and its child wrote themselves names a time like any other letter,
/// though it waits for longer.
pub fn dated(letter: Letter) -> Letter {
    let is_theirs = is_family(&letter) && matches!(letter.origin, Origin::Agent | Origin::User);
    if is_theirs { Letter { expires_at: letter.created_at + talk::FRESH, ..letter } } else { letter }
}

/// What a turn does that opens on these: it works with its parent and its children, or hears from others.
pub fn operation(letters: &[Letter]) -> Operation {
    if letters.iter().any(is_family) { Operation::Delegation } else { Operation::Coordination }
}

pub fn name() -> String {
    token::id::<24>("ltr_")
}

/// A letter between a parent and one of its team, which both know by their projects.
pub fn of_team(tx: &Tx, id: String, origin: Origin, from: &Thread, to: &Thread, text: String) -> Result<Letter> {
    let project = |thread| Ok::<_, Error>(projects::of(tx, thread)?.map(|project| project.name));
    let letter = new(tx, id, origin, from, to, text);
    let from = Correspondent { project: project(from)?, ..letter.from };
    Ok(Letter { from, to_project: project(to)?, ..letter })
}

/// A letter from one conversation to another. Whoever sends it can still change what it says of itself.
pub fn new(db: &Tx, id: String, origin: Origin, from: &Thread, to: &Thread, text: String) -> Letter {
    let (core_id, machine) = (HERE.to_string(), "Boite".to_string());
    Letter {
        id,
        origin,
        checkpoint: None,
        quiet: None,
        from: Correspondent {
            core_id: core_id.clone(),
            thread_id: from.id.into(),
            title: from.title.clone(),
            machine: machine.clone(),
            resources: String::new(),
            status: from.status,
            mode: Mode::Team,
            project: None,
            agent: None,
            branch: None,
            shared_thread: None,
        },
        to: Address { core_id, thread_id: to.id.into() },
        to_title: to.title.clone(),
        to_project: None,
        to_machine: machine,
        text,
        reply_to: None,
        created_at: db.now,
        expires_at: NEVER,
        status: LetterStatus::Received,
        error: None,
        answered: None,
        contact: None,
        is_let_in: false,
        shared_project_id: None,
    }
}

/// Writes a letter, unless there is one of that name already.
pub fn write(tx: &mut Tx, letter: &Letter) -> Result<()> {
    let sql = "INSERT INTO letters (data) VALUES (?1) ON CONFLICT DO NOTHING";
    tx.execute(sql, [serde_json::to_string(letter)?])?;
    keep_tidy(tx, letter)
}

/// Writes a letter of the core before this one, as it is there now.
pub fn take_over(tx: &mut Tx, letter: &Letter) -> Result<()> {
    let sql = "INSERT INTO letters (data) VALUES (?1) ON CONFLICT (id) DO UPDATE SET data = ?1";
    tx.execute(sql, [serde_json::to_string(letter)?])?;
    keep_tidy(tx, letter)
}

/// The first of them says when the next is old enough to go.
fn keep_tidy(tx: &mut Tx, letter: &Letter) -> Result<()> {
    if is_family(letter) || timers::is_set(tx, &Timer::OldLetters)? {
        return Ok(());
    }
    timers::set(tx, &Timer::OldLetters, letter.created_at + KEPT)
}

/// Forgets the letters that were done with long ago. Those of a family stay: they say what a parent was told.
pub fn tidy(tx: &mut Tx) -> Result<()> {
    let is_old = "status NOT IN ('queued', 'received') AND data ->> 'expiresAt' != ?1 AND data ->> 'createdAt' <= ?2";
    let since = tx.now - KEPT;
    tx.execute(&format!("DELETE FROM letters WHERE {is_old}"), (NEVER, since))?;
    let next = "SELECT min(data ->> 'createdAt') FROM letters WHERE data ->> 'expiresAt' != ?1";
    let Some(oldest) = tx.one::<Option<Time>>(next, [NEVER])?.flatten() else { return Ok(()) };
    // One that still waits is no reason to look at every moment.
    let soon = tx.now + Duration::from_secs(24 * 60 * 60);
    timers::set(tx, &Timer::OldLetters, soon.max(oldest + KEPT))
}

/// What a conversation wrote to one of another machine that has yet to hear of it, the oldest first.
pub fn for_machine(db: &Db, writer: ThreadId, machine: &str) -> Result<Vec<Letter>> {
    let filter = "WHERE sender = ?1 AND status = 'queued' AND data ->> '$.to.coreId' = ?2 ORDER BY seq";
    all(db, filter, (writer, machine))
}

/// Whoever a letter is for has it.
pub fn delivered(tx: &mut Tx, id: &str) -> Result<()> {
    tx.execute("UPDATE letters SET data = json_set(data, '$.status', 'delivered') WHERE id = ?1", [id])?;
    talk::mail::tell(tx, id)
}

/// What a letter tells of is over: nobody has to read it any more.
pub fn withdraw(tx: &mut Tx, id: &str, why: &str) -> Result<()> {
    let sql = "UPDATE letters SET data = json_set(data, '$.status', 'expired', '$.error', ?2)
                WHERE id = ?1 AND status IN ('queued', 'received')";
    tx.execute(sql, (id, why)).map(drop)
}

/// Those that nobody read yet.
pub fn waiting(db: &Db, reader: ThreadId) -> Result<Vec<Letter>> {
    all(db, "WHERE reader = ?1 AND status = 'received'", [reader])
}

/// Puts `now` where a letter says `before`, unless its reader has it already.
pub fn reword(tx: &mut Tx, id: &str, before: &str, now: &str) -> Result<()> {
    let sql = "UPDATE letters SET data = json_set(data, '$.text', replace(data ->> '$.text', ?2, ?3))
                WHERE id = ?1 AND status = 'received'";
    tx.execute(sql, (id, before, now)).map(drop)
}

pub fn waits(db: &Db, reader: ThreadId) -> Result<bool> {
    Ok(db.one::<i64>("SELECT 1 FROM letters WHERE reader = ?1 AND status = 'received' LIMIT 1", [reader])?.is_some())
}

/// Whether a letter that a conversation wrote (`sender`) or gets (`reader`) is not read yet, as far as one can say. That
/// it was at work is no result: who wrote that does not stay for it.
pub fn is_awaited(db: &Db, end: &str, thread: ThreadId) -> Result<bool> {
    let open = format!(
        "SELECT 1 FROM letters WHERE {end} = ?1 AND status IN ('received', 'uncertain')
                                 AND NOT (sender = ?1 AND id LIKE 'progress:%') LIMIT 1"
    );
    Ok(db.one::<i64>(&open, [thread])?.is_some())
}

/// Nobody read it in time.
pub fn expire(tx: &mut Tx, id: &str) -> Result<()> {
    match find(tx, id)? {
        Some(letter) if matches!(letter.status, LetterStatus::Queued | LetterStatus::Received) => {
            let is_here = letter.to.core_id == HERE;
            let why = if is_here {
                "Message expired before delivery"
            } else {
                "Its machine did not say in time that it was read"
            };
            withdraw(tx, id, why)?;
            told(tx, &letter);
            talk::mail::tell(tx, id)
        }
        _ => Ok(()),
    }
}

/// Its reader no longer hears from whoever wrote it.
pub fn reject(tx: &mut Tx, letter: &Letter, why: &str) -> Result<()> {
    let sql = "UPDATE letters SET data = json_set(data, '$.status', 'rejected', '$.error', ?2) WHERE id = ?1";
    tx.execute(sql, (&letter.id, why))?;
    told(tx, letter);
    talk::mail::tell(tx, &letter.id)
}

/// Tells both ends of a letter that it is not what it was.
fn told(tx: &mut Tx, letter: &Letter) {
    if !is_family(letter) {
        return stirred(tx, letter);
    }
    for end in [&letter.from.thread_id, &letter.to.thread_id].into_iter().filter_map(End::thread) {
        tx.look_at(end);
    }
    let Some(reader) = letter.to.thread_id.thread() else { return };
    let parent = tx.find::<Thread>(reader).ok().flatten().and_then(|reader| reader.parent_thread_id);
    team::changed(tx, parent.unwrap_or(reader));
}

/// The same of one that is between conversations of their own. The owner sees those of others apart.
pub fn stirred(tx: &mut Tx, letter: &Letter) {
    [&letter.from.thread_id, &letter.to.thread_id]
        .into_iter()
        .filter_map(End::thread)
        .for_each(|end| talk::changed(tx, end));
    if letter.contact.is_some() {
        contacts::changed(tx);
    }
}

/// The letters that wait for an agent and that it may have now, the oldest first.
pub fn ready(tx: &Tx, reader: &Thread) -> Result<Vec<Letter>> {
    if reader.archived || !waits(tx, reader.id)? {
        return Ok(vec![]);
    }
    let (is_held, has_failed) = (team::is_held(tx, reader)?, has_failed(tx, reader)?);
    // A council meets where subagents are off.
    let is_off = is_held && !team::is_on(tx, reader.id)?;
    let hears = |letter: &Letter| !has_failed && (!is_held || is_off && letter.id.starts_with(council::LETTER));
    // Those of a conversation to itself have [a turn of their own](crate::wakes).
    let waiting = "WHERE reader = ?1 AND sender <> reader AND status = 'received' ORDER BY seq";
    let mut ready = vec![];
    for letter in all(tx, waiting, [reader.id])? {
        let is_ready = if is_family(&letter) {
            hears(&letter)
        } else {
            letter.expires_at > tx.now && talk::is_open(tx, tx.app, &letter)?
        };
        if is_ready {
            ready.push(letter);
        }
    }
    Ok(ready)
}

/// Whether somebody who is not of its family has something to say to an agent.
pub fn calls(tx: &Tx, reader: &Thread) -> Result<bool> {
    Ok(ready(tx, reader)?.iter().any(|letter| !is_family(letter) && !talk::is_awaited(tx.app, letter)))
}

/// Nothing of its team starts again an agent that failed: a person sees to it first, and what they ask of it takes the
/// letters along. A child has nobody but its parent for that.
fn has_failed(db: &Db, reader: &Thread) -> Result<bool> {
    let is_child = reader.parent_thread_id.is_some() || team::far::guest(db, reader.id)?.is_some();
    Ok(reader.status == ThreadStatus::Error && !is_child)
}

/// Those that a turn began with, read or not.
pub fn read_in(db: &Db, turn: &Turn) -> Result<Vec<Letter>> {
    all(db, "WHERE message IN (SELECT seq FROM messages WHERE turn = ?1) ORDER BY seq", [turn.id])
}

/// The agent they are for has these letters.
pub fn deliver(tx: &mut Tx, reader: &Thread, letters: &[Letter]) -> Result<()> {
    letters.iter().try_for_each(|letter| delivered(tx, &letter.id))?;
    left(tx, reader, letters)
}

/// These letters are the message that a turn begins with.
pub fn give(tx: &mut Tx, reader: &Thread, letters: &[Letter], message: i64) -> Result<()> {
    let sql = "UPDATE letters SET data = json_set(data, '$.status', 'uncertain', '$.error', ?2), message = ?3
                WHERE id = ?1";
    letters.iter().try_for_each(|letter| tx.execute(sql, (&letter.id, ABOUT_TO, message)).map(drop))?;
    left(tx, reader, letters)
}

/// These letters are what is added to a turn that goes on.
pub fn slip(tx: &mut Tx, reader: &Thread, letters: &[Letter], message: i64) -> Result<()> {
    deliver(tx, reader, letters)?;
    let sql = "UPDATE letters SET message = ?2 WHERE id = ?1";
    letters.iter().try_for_each(|letter| tx.execute(sql, (&letter.id, message)).map(drop))
}

/// Their agent gave back what was added to its turn: another one is to begin with these letters. Says what it does.
pub fn back(tx: &mut Tx, message: i64) -> Result<Operation> {
    let letters = all(tx, "WHERE message = ?1 ORDER BY seq", [message])?;
    let operation = operation(&letters);
    stand(tx, letters, LetterStatus::Uncertain, Some(ABOUT_TO))?;
    Ok(operation)
}

/// A letter as whoever sent it hears of it, also when it asks once more. It arrived, also where a turn has begun with
/// it: one that reads "uncertain" sends it again.
pub fn sent(db: &Db, letter: Letter) -> Result<Letter> {
    let now = find(db, &letter.id)?.unwrap_or(letter);
    let reading = "SELECT 1 FROM letters JOIN messages ON messages.seq = message JOIN turns ON turns.id = messages.turn
                    WHERE letters.id = ?1 AND letters.status = 'uncertain' AND turns.status IN ('queued', 'running')";
    let is_begun = db.one::<i64>(reading, [&now.id])?.is_some();
    Ok(dated(if is_begun { Letter { status: LetterStatus::Received, error: None, ..now } } else { now }))
}

/// These letters wait for their reader no more.
fn left(tx: &mut Tx, reader: &Thread, letters: &[Letter]) -> Result<()> {
    let mut roots = HashSet::new();
    for letter in letters {
        if let Some(council) = council::of_letter(tx, letter)? {
            council::delivered(tx, council)?;
        }
        if is_family(letter) {
            letter.from.thread_id.thread().into_iter().for_each(|writer| tx.look_at(writer));
            roots.insert(reader.parent_thread_id.unwrap_or(reader.id));
        } else {
            stirred(tx, letter);
        }
    }
    contacts::read(tx, reader, letters)?;
    roots.into_iter().for_each(|root| team::changed(tx, root));
    talk::restore_project(tx, reader)
}

/// The letters that a turn was given.
pub fn of_turn(db: &Db, turn: TurnId) -> Result<Vec<Letter>> {
    all(db, "WHERE message IN (SELECT seq FROM messages WHERE turn = ?1) AND status = 'uncertain' ORDER BY seq", [turn])
}

/// They stand otherwise, for who wrote them and for who reads them.
fn stand(tx: &mut Tx, letters: Vec<Letter>, status: LetterStatus, error: Option<&str>) -> Result<()> {
    for letter in letters {
        let letter = Letter { status, error: error.map(Into::into), ..letter };
        take_over(tx, &letter)?;
        told(tx, &letter);
        talk::mail::tell(tx, &letter.id)?;
    }
    Ok(())
}

/// A turn begins, with the letters it was given.
pub fn begun(tx: &mut Tx, turn: TurnId) -> Result<()> {
    let letters = of_turn(tx, turn)?;
    stand(tx, letters, LetterStatus::Uncertain, Some(&format!("Awaiting provider turn {turn}")))
}

/// A turn is over: its letters were read if it is done, and nobody can say so if it was cut.
pub fn ended(tx: &mut Tx, turn: &Turn) -> Result<()> {
    if turn.started_at.is_none() {
        return put_back(tx, turn.id);
    }
    let (family, others): (Vec<_>, Vec<_>) = of_turn(tx, turn.id)?.into_iter().partition(is_family);
    if turn.status == TurnStatus::Done {
        stand(tx, family, LetterStatus::Delivered, None)?;
        return stand(tx, others, LetterStatus::Delivered, None);
    }
    stand(tx, family, LetterStatus::Uncertain, Some(UNSURE))
}

/// The letters of a turn that never began wait again.
fn put_back(tx: &mut Tx, turn: TurnId) -> Result<()> {
    let letters = of_turn(tx, turn)?;
    tx.execute(
        "UPDATE letters SET message = NULL WHERE message IN (SELECT seq FROM messages WHERE turn = ?1)",
        [turn],
    )?;
    stand(tx, letters, LetterStatus::Received, None)
}

/// The turns of a conversation that were to begin with letters do not. Says whether there was one.
pub fn recall(tx: &mut Tx, reader: ThreadId) -> Result<()> {
    let waiting = "SELECT DISTINCT turn FROM messages JOIN turns ON turns.id = turn
                    WHERE turns.thread = ?1 AND turns.status = 'queued'
                      AND messages.seq IN (SELECT message FROM letters WHERE reader = ?1 AND status = 'uncertain')";
    let waiting: Vec<TurnId> = tx.all(waiting, [reader], |row| row.get(0))?;
    waiting.into_iter().try_for_each(|turn| turns::drop_queued(tx, turn))
}
