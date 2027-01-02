//! Conversations: the rows of the sidebar, and one of them opened.
//!
//! A row leaves the journal as the text it is stored as, with what is known only while it runs [added](shown) on the
//! way out.

mod away;
mod branch;
mod capabilities;
mod from_prompt;
mod listed;
mod new;
mod opened;
mod place;
mod request;
pub mod selection;
mod shelf;
mod tidy;
mod update;

pub use away::{archive, erase_incognito, finish, refuse_at_work, take_over, take_over_deleted};
pub use branch::{forget as forget_rewound, fork_aside};
pub use from_prompt::project;
pub use new::{as_asked, blank, check, create, open_new};
pub use place::{Place, erase as erase_folder, sweep, waiting};
pub use shelf::{shelve, unshelve};
pub use tidy::{due, hasten, is_leaving, tidy, watch};
pub use update::{hand_over, refuse_accountless, update};

use crate::{
    agent, contacts,
    error::{Error, Result, refuse},
    hub::Running,
    incognito, messages, mochis, moves, push,
    router::Routes,
    snooze,
    store::{Db, Document, Kept, Row, Tx, View},
    stub, team, titles, turns, windows,
};
use api::{
    DONE, Json, ThreadId, Time,
    branches::{Fork, Rewind, Unrewind},
    capabilities::Get as Capabilities,
    merge,
    threads::{
        Archive, ArchivedParams, BackgroundWait, Command, CommandsChanged, Create, CreateFromPrompt, Get, List,
        ListArchived, ListChanges, ListParams, MarkRead, MarkReadParams, Pin, PinParams, PreviewAccountSwitch, Remove,
        Retitle, Snooze, Stats, StatsAnswer, Subscribe, Thread, ThreadParams, ThreadStatus, Unsubscribe, Update,
        Updated,
    },
    trash::{Deleted, Restore},
};
use rusqlite::Params;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Until somebody or something names it.
pub const UNTITLED: &str = "New thread";

impl Row for Thread {
    const TABLE: &'static str = "threads";
    const NAME: &'static str = "conversation";
    type Id = ThreadId;

    fn id(&self) -> ThreadId {
        self.id
    }

    fn kept(id: &ThreadId, by: &Kept) -> Option<Self> {
        by.find(*id)
    }

    fn keep(&self, by: &Kept) {
        by.put(self);
    }

    fn written(&self, json: String, tx: &mut Tx) {
        incognito::note(tx, self);
        tx.thread_changed(self.id, json);
        mochis::thread_changed(self, tx);
        contacts::thread_changed(tx, self);
        turns::changed(tx, self);
    }
}

pub fn routes(routes: &mut Routes) {
    routes.read::<List>(list);
    routes.read::<ListArchived>(|view, ArchivedParams { project_id }| rows(view, ARCHIVED, [project_id]));
    routes.read::<ListChanges>(listed::changes);
    routes.open::<Get>(opened::open, opened::get);
    routes.open::<Subscribe>(opened::watch, |_, _| Ok(DONE));
    routes.open::<Unsubscribe>(opened::unwatch, |_, _| Ok(DONE));
    routes.call_then::<Create, _>(new::create_for);
    routes.write_after::<Update>(update::learn, |tx, asked| {
        mochis::check_pick(tx, &asked)?;
        update(tx, asked)
    });
    routes.read::<PreviewAccountSwitch>(|view, asked| update::preview(view, asked));
    routes.call::<Archive, _>(away::put_away);
    routes.write::<Snooze>(|tx, asked| {
        moves::refuse_leaving(&tx.get(asked.thread_id)?)?;
        let thread = snooze::snooze(tx, asked)?;
        row(tx, &thread)
    });
    routes.write::<Pin>(|tx, PinParams { thread_id, pinned }| {
        moves::refuse_leaving(&tx.get(thread_id)?)?;
        edit(tx, thread_id, |thread| thread.pinned = pinned.unwrap_or(true))
    });
    routes.write::<MarkRead>(|tx, MarkReadParams { thread_id, interruption_at }| {
        match interruption_at {
            Some(at) => put_away(tx, thread_id, |stopped| stopped == at)?,
            None => {
                mark_read(tx, thread_id)?;
                push::read(tx, thread_id)?;
            }
        }
        Ok(DONE)
    });
    routes.call::<Retitle, _>(titles::retitle);
    routes.read::<Stats>(stats);
    routes.call::<CreateFromPrompt, _>(from_prompt::create);
    routes.call::<Remove, _>(away::remove);
    routes.read::<Deleted>(away::deleted);
    routes.write::<Restore>(away::restore);
    routes.call::<Rewind, _>(branch::rewind);
    routes.call::<Unrewind, _>(branch::unrewind);
    routes.call::<Fork, _>(branch::fork);
    routes.read::<Capabilities>(capabilities::of);
}

/// A row as the clients receive it.
fn shown(row: &str, running: Option<&Running>) -> String {
    let known = running.map(|running| json!({ "load": running.load, "progress": running.progress }).to_string());
    merge(&merge(stub::THREAD, row), known.as_deref().unwrap_or(r#"{"load":null,"progress":null}"#))
}

pub fn updated(row: &str, running: Option<&Running>) -> Updated {
    Updated(Json::trusted(shown(row, running)))
}

fn rows(view: &View, filter: &str, params: impl Params) -> Result<Json<Vec<Thread>>> {
    let found = view.all(&format!("SELECT id, data FROM threads {filter}"), params, |row| {
        let id = row.get(0)?;
        let text = row.get_ref(1)?.as_str()?;
        Ok((!view.hides(id)).then(|| shown(text, view.live.get(id))))
    })?;
    Ok(Json::list(found.into_iter().flatten()))
}

const OF_ALL: &str = "ORDER BY updated DESC, rowid DESC";
/// No archived one is opened.
const OPEN: &str = "INDEXED BY threads_shown WHERE NOT archived ORDER BY updated DESC, rowid DESC";
/// No conversation of another project is opened.
const OF_ONE: &str = "WHERE project = ?1 AND (?2 OR NOT archived) ORDER BY updated DESC, rowid DESC";

/// Those alone are opened.
const ARCHIVED: &str = "INDEXED BY threads_placed WHERE archived AND (?1 IS NULL OR project = ?1)
                        ORDER BY updated DESC, rowid DESC";

fn list(view: &View, ListParams { project_id, include_archived }: ListParams) -> Result<Json<Vec<Thread>>> {
    match project_id {
        Some(project) => rows(view, OF_ONE, (project, include_archived)),
        None => rows(view, if include_archived { OF_ALL } else { OPEN }, ()),
    }
}

/// The slash commands an agent said it has.
#[derive(Default, Serialize, Deserialize)]
pub struct Slash(Vec<Command>);

impl Document for Slash {
    const NAME: &'static str = "commands";
    type Id = ThreadId;
}

pub fn commands(db: &Db, thread: ThreadId) -> Result<Vec<Command>> {
    Ok(Slash::of(db, thread)?.0)
}

/// The agent says what it has now. Whoever has the conversation open hears only of a change.
pub fn offers(tx: &mut Tx, thread_id: ThreadId, told: Vec<Command>) -> Result<()> {
    // One that has none said so all the same, the first time.
    if commands(tx, thread_id)? != told || !Slash::is_there(tx, thread_id)? {
        let slash = Slash(told);
        slash.put(tx, thread_id)?;
        tx.emit(&CommandsChanged { thread_id, commands: slash.0 });
    }
    Ok(())
}

/// A row as the clients receive it.
pub fn one(view: &View, id: ThreadId) -> Result<Json<Thread>> {
    let row = view.one::<String>("SELECT data FROM threads WHERE id = ?1", [id])?;
    let row = row.ok_or_else(|| Error::missing(Thread::NAME, id))?;
    Ok(Json::trusted(shown(&row, view.live.get(id))))
}

/// The same, of one that is being changed.
pub fn row(tx: &Tx, thread: &Thread) -> Result<Json<Thread>> {
    Ok(Json::trusted(shown(&serde_json::to_string(thread)?, tx.app.hub.lock().live().get(thread.id))))
}

pub fn edit(tx: &mut Tx, id: ThreadId, change: impl FnOnce(&mut Thread)) -> Result<Json<Thread>> {
    let thread = tx.edit(id, change)?;
    row(tx, &thread)
}

fn mark_read(tx: &mut Tx, id: ThreadId) -> Result<()> {
    if tx.get::<Thread>(id)?.unread {
        tx.edit(id, |thread: &mut Thread| (thread.unread, thread.first_unread_message_id) = (false, None))?;
    }
    agent::read(tx, id)
}

/// A person was told that what it had left running ended without waking it.
fn put_away(tx: &mut Tx, id: ThreadId, is_it: impl FnOnce(Time) -> bool) -> Result<()> {
    let thread = tx.get::<Thread>(id)?;
    let Some(BackgroundWait::Interrupted { at, .. }) = thread.background_wait else { return Ok(()) };
    if thread.interruption_read_at != Some(at) && is_it(at) {
        tx.edit(id, |thread: &mut Thread| thread.interruption_read_at = Some(at))?;
    }
    Ok(())
}

/// A conversation, then those it started and those that they did.
pub fn family(db: &Db, thread: ThreadId) -> Result<Vec<ThreadId>> {
    let sql = "WITH RECURSIVE family (id) AS (
                 SELECT id FROM threads WHERE id = ?1 UNION SELECT threads.id FROM threads JOIN family ON parent = family.id
               ) SELECT id FROM family";
    match db.all(sql, [thread], |row| row.get(0))? {
        found if found.is_empty() => Err(Error::missing(Thread::NAME, thread)),
        found => Ok(found),
    }
}

/// A conversation and those that were put away with it: they come back as they were. One that was done before stays so.
fn left_with(db: &Db, thread: &Thread) -> Result<Vec<ThreadId>> {
    let mut all = vec![thread.id];
    for id in family(db, thread.id)?.into_iter().filter(|id| *id != thread.id) {
        let child = db.get::<Thread>(id)?;
        if child.archived_at == thread.archived_at {
            all.push(id);
        }
    }
    Ok(all)
}

fn refuse_busy(db: &Db, thread: &Thread) -> Result<()> {
    if is_busy(db, thread.id)? {
        refuse!(
            { "says": "thread-running", "name": thread.title, "threadId": thread.id, "reason": "turn-in-flight", "status": thread.status, "expected": "an idle thread" },
            "{} is running. Stop it first.",
            thread.title
        );
    }
    Ok(())
}

fn stats(view: &View, ThreadParams { thread_id }: ThreadParams) -> Result<StatsAnswer> {
    let compactions = "SELECT count(*) FROM messages
                        JOIN parts INDEXED BY parts_counted ON message = messages.seq
                        WHERE thread = ?1 AND head LIKE '{\"type\":\"compaction\"%'";
    Ok(StatsAnswer {
        thread_id,
        compactions: view.one(compactions, [thread_id])?.unwrap_or_default(),
        prompts: messages::prompts(view, thread_id)?,
    })
}

pub fn is_busy(db: &Db, thread: ThreadId) -> Result<bool> {
    Ok(!turns::is_free(db, thread)?)
}

/// A conversation waits on a person for as long as its agent does.
pub fn count_asks(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let count = |table| tx.one::<u32>(&format!("SELECT count(*) FROM {table} WHERE thread = ?1"), [thread]);
    let (questions, permissions) = (count("questions")?.unwrap_or(0), count("permissions")?.unwrap_or(0));
    // Those an agent does not wait for.
    let aside = tx.one::<u32>("SELECT count(*) FROM questions WHERE thread = ?1 AND data ->> 'async'", [thread])?;
    let cards = "SELECT count(*) FROM secret_requests WHERE thread = ?1 AND data ->> 'status' = 'pending'";
    let cards = tx.one::<u32>(cards, [thread])?.unwrap_or(0);
    // One that a program in the background asks for stops nobody.
    let windows = if is_busy(tx, thread)? { windows::waiting(tx, thread)? } else { 0 };
    let waits = questions + permissions + cards > aside.unwrap_or(0) || windows > 0;
    let now = tx.now;
    let mut old = ThreadStatus::Idle;
    let thread = tx.edit(thread, |thread: &mut Thread| {
        thread.open_questions = questions;
        old = thread.status;
        if waits {
            thread.status = ThreadStatus::Waiting;
        } else if old == ThreadStatus::Waiting {
            thread.status = ThreadStatus::Running;
        }
        if thread.status != old {
            thread.updated_at = now;
        }
        turns::stand(thread, waits, now);
    })?;
    if thread.status != old {
        turns::review(tx, thread.id);
    }
    thread.parent_thread_id.map_or(Ok(()), |parent| team::count(tx, parent))
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_what_is_listed_is_opened() {
        let db = crate::store::Db::empty();
        let plan = db.plan(&format!("SELECT data FROM threads {}", super::OF_ONE));
        assert!(plan.contains("SEARCH threads USING INDEX threads_placed (project=?"), "{plan}");
        assert!(!db.opens(&format!("SELECT id FROM threads {}", super::ARCHIVED), "threads"));
    }
}
