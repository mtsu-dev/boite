//! What the words of somebody else are allowed to do here. Letting a contact in lets nobody use the tools of the owner:
//! an agent that read a letter of one works on in its project, and gets no secret, no window and no browser of the
//! owner before the owner says that what it read is fine. The Operator never gets them, nor what it starts: contacts
//! asked for what is done there.
//!
//! A letter waits for the owner unless the contact is trusted, the two conversations were put in touch, or the owner let
//! that one in. An agent that has no tools at all reads it all the same, and nobody goes on in that conversation then.

use super::{
    changed, copies, flags,
    follow::Way,
    get, mail, notice, operator,
    shared::{self, Side},
};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    letters, mochis, protected,
    store::{Db, Document, Tx},
    threads, turns,
};
use api::{
    DONE, Done, Json, ThreadId, Time,
    contacts::{DecideMailParams, HELD, HeldLetter},
    is_false,
    letters::{Letter, LetterStatus, Origin},
    merge,
    threads::{PermissionMode, Thread, ThreadParams, Updated},
};
use serde::{Deserialize, Serialize};

/// The start of what an agent calls to use what is the owner's.
const TOOLS: [&str; 5] = ["windows.", "desktop.", "browser.", "devices.", "secrets."];
/// What the agent of a conversation that is [shut](Read::from) may still call.
const LEFT: [&str; 4] = ["collaboration.get", "collaboration.wait", "collaboration.send", "threads.capabilities"];
const TASKS: &str = "threads.tasks.";
const SHUT: &str = "shared file policy: this tool has no enforceable shared execution boundary";

/// What a conversation read of contacts that the owner said nothing about since.
#[derive(Default, Serialize, Deserialize)]
pub struct Read {
    /// It read some, so the tools of the owner are not for its agent.
    #[serde(default)]
    pub any: bool,
    /// Those whose letters nobody let in. Nothing goes on with them there.
    #[serde(default)]
    pub from: Vec<String>,
    /// Those it works for since it read a letter of an association, in a closed room. The owner does not end that.
    #[serde(default)]
    pub shared: Vec<Side>,
    /// A contact asked for what it does. The owner does not end that either.
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_for_one: bool,
}

impl Document for Read {
    const NAME: &str = "contact-mail";
    type Id = ThreadId;
}

/// What a client shows of it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hold {
    contact_hold: Option<Whose>,
    contact_tools_held: bool,
}

#[derive(Serialize)]
struct Whose {
    /// The contacts, by name.
    contacts: Vec<String>,
}

/// A conversation, and those whose story it continues. That of a job knows nothing of the one it was made from.
fn story(db: &Db, thread: ThreadId) -> Result<Vec<ThreadId>> {
    let (mut all, mut next) = (vec![], Some(thread));
    while let Some(id) = next.filter(|id| !all.contains(id)) {
        all.push(id);
        if shared::job_of(db, id)?.is_none() {
            next = db.find::<Thread>(id)?.and_then(|thread| thread.parent_thread_id);
        }
    }
    Ok(all)
}

fn read_in(db: &Db, thread: ThreadId) -> Result<Read> {
    let mut all = Read::default();
    for id in story(db, thread)? {
        let Read { any, from, shared: sides, is_for_one } = Read::of(db, id)?;
        all.any |= any;
        all.is_for_one |= is_for_one;
        all.from.extend(from);
        for side in sides.into_iter().chain(shared::job_of(db, id)?) {
            if !all.shared.iter().any(|known| known.shared == side.shared) {
                all.shared.push(side);
            }
        }
    }
    all.from.sort();
    all.from.dedup();
    Ok(all)
}

/// Those a conversation works for, in a closed room.
pub fn sides(db: &Db, thread: ThreadId) -> Result<Vec<Side>> {
    Ok(read_in(db, thread)?.shared)
}

pub fn hold(db: &Db, thread: ThreadId) -> Result<Hold> {
    let Read { any, from, .. } = read_in(db, thread)?;
    let known = copies::everybody(db)?;
    let name = |id: &String| {
        let known = known.iter().find(|known| known.core_id == *id);
        known.map_or_else(|| id.chars().take(8).collect(), |known| known.name.clone())
    };
    let contact_hold = (!from.is_empty()).then(|| Whose { contacts: from.iter().map(name).collect() });
    Ok(Hold { contact_hold, contact_tools_held: any })
}

/// Tells every client how these stand now, and those that continue them.
fn tell(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    for id in threads::family(tx, thread)? {
        let row = serde_json::to_string(&tx.get::<Thread>(id)?)?;
        let Updated(shown) = threads::updated(&row, tx.app.hub.lock().live().get(id));
        tx.emit(&Updated(Json::trusted(merge(shown.text(), &serde_json::to_string(&hold(tx, id)?)?))));
    }
    Ok(())
}

/// Whether an agent does nothing but answer, whatever it reads.
fn has_no_tools(thread: &Thread) -> bool {
    thread.provider_id.as_str() == "echo" && thread.permission_mode == PermissionMode::Default
}

/// Whether nobody has to look at a letter before it is read. One of an association never needs the owner: a closed room
/// is what it takes.
fn is_cleared(db: &Db, letter: &Letter, to: &Thread) -> Result<bool> {
    let from = &letter.from;
    if flags::holds(db, &letter.id)? {
        return Ok(false);
    }
    let known = copies::met(db, &from.core_id)?;
    let is_open = |known: &super::Known| known.trusted || copies::joins(known, to.id, &from.thread_id);
    if letter.contact.is_none()
        || letter.shared_project_id.is_some()
        || letter.is_let_in
        || known.as_ref().is_some_and(is_open)
    {
        return Ok(true);
    }
    if letter.origin == Origin::Contact {
        return notice::made(db, letter);
    }
    operator::joins(db, &from.core_id, &to.id.into(), &from.thread_id)
}

/// Whether a letter waits for the owner.
pub fn waits(db: &Db, letter: &Letter, to: &Thread) -> Result<bool> {
    Ok(!is_cleared(db, letter, to)? && (flags::holds(db, &letter.id)? || !has_no_tools(to)))
}

/// Whether an agent can read a letter now. One of an association is read in a closed room only, so it waits for the end
/// of a turn that has none, and for an agent that such a room holds.
pub fn may_enter(db: &Db, app: &App, letter: &Letter, to: &Thread) -> Result<bool> {
    let Some(id) = &letter.shared_project_id else { return Ok(true) };
    if has_no_tools(to) || read_in(db, to.id)?.shared.iter().any(|side| side.shared == *id) {
        return Ok(true);
    }
    Ok(protected::can_hold(app, to)? && turns::active(db, to.id)?.is_empty())
}

/// The agent of a conversation reads these letters.
pub fn read(tx: &mut Tx, reader: &Thread, letters: &[Letter]) -> Result<()> {
    let mut read = Read::of(tx, reader.id)?;
    let before = (read.any, read.from.len(), read.shared.len());
    for letter in letters {
        let Some(contact) = &letter.contact else { continue };
        read.any = true;
        if let Some(side) = Side::of(letter) {
            if !read.shared.iter().any(|known| known.shared == side.shared) {
                read.shared.push(side);
            }
            continue;
        }
        if !is_cleared(tx, letter, reader)? && !read.from.contains(&contact.core_id) {
            read.from.push(contact.core_id.clone());
        }
    }
    if before == (read.any, read.from.len(), read.shared.len()) {
        return Ok(());
    }
    read.put(tx, reader.id)?;
    tell(tx, reader.id)
}

/// The agent of a conversation starts another one. What works for a contact starts what does too.
pub fn started(tx: &mut Tx, by: ThreadId, id: ThreadId) -> Result<()> {
    if !is_operator(tx, by)? && !Read::of(tx, by)?.is_for_one {
        return Ok(());
    }
    Read { is_for_one: true, ..Read::of(tx, id)? }.put(tx, id)
}

/// A conversation goes on in a copy, whose agent knows all that this one read.
pub fn copied(tx: &mut Tx, from: ThreadId, copy: ThreadId) -> Result<()> {
    read_in(tx, from)?.put(tx, copy)
}

fn is_operator(db: &Db, thread: ThreadId) -> Result<bool> {
    Ok(mochis::operator(db)?.is_some_and(|mochi| mochi.thread() == thread))
}

/// What an agent may not call, because of what it read or for whom it works.
pub fn refuse_tool(app: &'static App, thread: ThreadId, method: &str) -> Result<()> {
    let is_owners = method == "collaboration.unarchive" || TOOLS.iter().any(|of| method.starts_with(of));
    let (Read { from, shared: sides, .. }, holder) = app.read(|view| {
        let holder = if is_owners { holder(view, thread)? } else { None };
        Ok((read_in(view, thread)?, holder))
    })?;
    if let Some((by, why)) = holder {
        log!("{thread}: contacts.tool-refused: {method}, for {by} {why}");
        refuse!(
            "{method}: this conversation is handling contact instructions; this tool is reserved for the owner's requests"
        );
    }
    let is_shut = !from.is_empty() && !LEFT.contains(&method) && !method.starts_with(TASKS);
    if is_shut || !sides.is_empty() && !shared::may_call(method) {
        shared::strayed(app, thread)?;
        refuse!("{SHUT}");
    }
    Ok(())
}

/// Refuses, to whoever asks, what reaches the files of a conversation around its closed room.
pub fn refuse_around(app: &'static App, thread: ThreadId) -> Result<()> {
    let Read { from, shared: sides, .. } = app.read(|view| read_in(view, thread))?;
    if from.is_empty() && sides.is_empty() {
        return Ok(());
    }
    shared::strayed(app, thread)?;
    refuse!("{SHUT}")
}

/// Which conversation keeps the tools of the owner from this one, itself or one whose story it continues, and why.
fn holder(db: &Db, thread: ThreadId) -> Result<Option<(ThreadId, String)>> {
    let last = "SELECT id FROM letters WHERE reader = ?1 AND status IN ('delivered', 'uncertain')
                AND data -> '$.contact' IS NOT NULL ORDER BY seq DESC LIMIT 1";
    // One that waits is there for an agent that looks at what was written to it, until a turn went by without it.
    let new = "SELECT id FROM letters WHERE reader = ?1 AND status = 'received' AND data -> '$.contact' IS NOT NULL
                 AND data ->> 'expiresAt' > ?2 AND data ->> 'createdAt' >=
                   (SELECT coalesce(max(data ->> 'finishedAt'), 0) FROM turns WHERE thread = ?1) LIMIT 1";
    for id in story(db, thread)? {
        let read = Read::of(db, id)?;
        if is_operator(db, id)? {
            return Ok(Some((id, "settles what contacts ask".into())));
        }
        if read.is_for_one {
            return Ok(Some((id, "works for a contact".into())));
        }
        if read.any {
            let letter: Option<String> = db.one(last, [id])?;
            return Ok(Some((id, format!("read {}", letter.as_deref().unwrap_or("a letter that is gone")))));
        }
        if let Some(letter) = db.one::<String>(new, (id, Time::now()))? {
            return Ok(Some((id, format!("was sent {letter} since its last turn"))));
        }
    }
    Ok(None)
}

/// Its agent writes to those whose letters it read or whose work it does, and to nobody else.
pub fn refuse_letter(db: &Db, thread: ThreadId, to: &str) -> Result<()> {
    let Read { from, shared: sides, .. } = read_in(db, thread)?;
    let is_free = from.is_empty() && sides.is_empty();
    let is_theirs = from.iter().chain(sides.iter().map(|side| &side.contact)).any(|contact| contact == to);
    if is_free || is_theirs { Ok(()) } else { refuse!("{SHUT}") }
}

/// Nothing goes on where letters were read that nobody let in, or that take a closed room its agent cannot be held in.
/// An agent that can do no harm goes on.
pub fn refuse_turn(tx: &Tx, thread: &Thread) -> Result<()> {
    if has_no_tools(thread) {
        return Ok(());
    }
    let Read { from, shared: sides, .. } = read_in(tx, thread.id)?;
    let is_held = sides.is_empty() || protected::can_hold(tx.app, thread)?;
    if from.is_empty() && is_held { Ok(()) } else { refuse!("{SHUT}") }
}

/// The owner says that all a conversation read of contacts is fine. What comes later is looked at again.
pub fn trust(tx: &mut Tx, ThreadParams { thread_id: thread }: ThreadParams) -> Result<Done> {
    tx.get::<Thread>(thread)?;
    let story = story(tx, thread)?;
    for id in &story {
        let Read { any, from, shared, is_for_one } = Read::of(tx, *id)?;
        if !any && from.is_empty() {
            continue;
        }
        Read { shared, is_for_one, ..Read::default() }.put(tx, *id)?;
        for letter in waiting(tx, "reader = ?1", id.to_string())? {
            if from.contains(&letter.from.core_id) && !flags::holds(tx, &letter.id)? {
                let_in(tx, &letter)?;
            }
        }
    }
    if let Some(eldest) = story.last() {
        tell(tx, *eldest)?;
    }
    story.into_iter().try_for_each(|id| turns::read_letters(tx, id))?;
    Ok(DONE)
}

/// The letters of contacts that no agent read yet, the oldest first.
fn waiting(db: &Db, of: &str, one: String) -> Result<Vec<Letter>> {
    let sql = "WHERE status IN ('queued', 'received', 'uncertain') AND status = 'received'
        AND data ->> '$.to.coreId' = 'local' AND data ->> '$.contact.coreId' IS NOT NULL";
    let mut all = letters::all(db, &format!("{sql} AND {of} ORDER BY seq"), [one])?;
    let now = Time::now();
    all.retain(|letter| letter.expires_at > now);
    Ok(all)
}

/// The letters that wait for the owner.
pub fn letters(db: &Db) -> Result<Vec<HeldLetter>> {
    let mut held = vec![];
    for letter in waiting(db, "?1 = ''", String::new())? {
        let Some(thread) = reader(db, &letter)?.filter(|thread| !thread.archived) else { continue };
        let Some(contact) = letter.contact.clone() else { continue };
        if !waits(db, &letter, &thread)? || flags::is_judged(db, &letter.id)? {
            continue;
        }
        let known = copies::met(db, &contact.core_id)?;
        held.push(HeldLetter {
            id: letter.id,
            contact: known.map_or(contact.name, |known| known.shown.name),
            core_id: contact.core_id,
            from: letter.from.title,
            thread_id: thread.id,
            thread: thread.title,
            text: letter.text,
            created_at: letter.created_at,
            expires_at: letter.expires_at,
        });
        if held.len() == HELD {
            break;
        }
    }
    Ok(held)
}

fn reader(db: &Db, letter: &Letter) -> Result<Option<Thread>> {
    letter.to.thread_id.thread().map_or(Ok(None), |id| db.find::<Thread>(id))
}

fn let_in(tx: &mut Tx, letter: &Letter) -> Result<()> {
    letters::take_over(tx, &Letter { is_let_in: true, ..letter.clone() })
}

/// The owner lets one in, or sends it back.
pub fn decide(tx: &mut Tx, DecideMailParams { id, accept }: DecideMailParams) -> Result<Done> {
    if accept {
        super::check(tx)?;
    }
    let letter = letters::find(tx, &id)?;
    let letter =
        letter.filter(|it| mail::is_outside(it) && it.status == LetterStatus::Received && it.expires_at > tx.now);
    let thread = letter.as_ref().map(|letter| reader(tx, letter)).transpose()?.flatten();
    let (Some(letter), Some(thread)) = (letter, thread) else { return Err(Error::Invalid(NOT_HELD.into())) };
    if !waits(tx, &letter, &thread)? {
        return Err(Error::Invalid(NOT_HELD.into()));
    }
    flags::decided(tx, &id, accept)?;
    if !accept {
        letters::reject(tx, &letter, "Refused by the owner")?;
        return Ok(DONE);
    }
    let_in(tx, &letter)?;
    changed(tx);
    turns::read_letters(tx, thread.id)?;
    Ok(DONE)
}

const NOT_HELD: &str = "id: expected a contact letter waiting for the owner";

/// The owner trusts a contact now: what it wrote that waited is read.
pub fn release(tx: &mut Tx, contact: &str) -> Result<()> {
    get(tx, contact)?;
    let mut readers = vec![];
    for letter in waiting(tx, "data ->> '$.from.coreId' = ?1", contact.into())? {
        readers.extend(letter.to.thread_id.thread().filter(|reader| !readers.contains(reader)));
    }
    readers.into_iter().try_for_each(|reader| turns::read_letters(tx, reader))
}

/// The contact is reached at another machine: what is held back for it is for that one.
pub fn follow(tx: &mut Tx, way: &Way) -> Result<()> {
    for thread in Read::ids(tx)? {
        let mut read = Read::of(tx, thread)?;
        if let Some(from) = read.from.iter_mut().find(|from| **from == way.from) {
            *from = way.to.into();
            read.put(tx, thread)?;
        }
    }
    Ok(())
}
