//! Looks for rows of the journal that do not fit together. It only reads.

use crate::{
    error::{Error, Result},
    router::Routes,
    store::{Db, View},
    threads, usage,
};
use api::{
    TurnId,
    journal::{Cursor, Fault, Finding, Inspect, InspectParams, Inspection, Table},
    letters::{HERE, Letter},
    messages::{Head, MessageState},
    threads::Thread,
    turns::{Turn, TurnStatus},
};
use serde::de::DeserializeOwned;
use std::fmt::Display;

const TABLES: [Table; 6] = [
    Table::Threads,
    Table::Turns,
    Table::Messages,
    Table::TurnRequests,
    Table::BackgroundObservations,
    Table::CoordinationLetters,
];
const PAGE: u32 = 100;
const MOST: u32 = 500;

pub fn routes(routes: &mut Routes) {
    routes.read::<Inspect>(inspect);
}

fn inspect(view: &View, InspectParams { cursor, limit }: InspectParams) -> Result<Inspection> {
    let limit = limit.unwrap_or(PAGE);
    if !(1..=MOST).contains(&limit) {
        return Err(Error::Invalid(format!("limit: expected an integer from 1 to {MOST}")));
    }
    let start = cursor.unwrap_or(Cursor { table: Table::Threads, after_rowid: 0 });
    let mut seen = Inspection { issues: vec![], checked: 0, cursor: None, truncated: false };
    for table in TABLES.into_iter().filter(|table| *table >= start.table) {
        let Some(name) = stored(table) else { continue };
        let mut after = if table == start.table { start.after_rowid } else { 0 };
        let sql = format!("SELECT rowid, data FROM {name} WHERE rowid > ?1 ORDER BY rowid LIMIT ?2");
        let rows = view.all(&sql, (after, limit - seen.checked + 1), |row| Ok((row.get::<_, u32>(0)?, row.get(1)?)))?;
        for (row, data) in rows {
            if seen.checked == limit {
                return Ok(Inspection { cursor: Some(Cursor { table, after_rowid: after }), truncated: true, ..seen });
            }
            check(view, &mut Page { table, row, found: &mut seen.issues }, data)?;
            seen.checked += 1;
            after = row;
        }
    }
    Ok(seen)
}

/// What the journal calls it. Of the others it keeps no row: who asked for a turn is in the turn, and what an agent
/// left at work is known to its process alone.
fn stored(table: Table) -> Option<&'static str> {
    match table {
        Table::Threads => Some("threads"),
        Table::Turns => Some("turns"),
        Table::Messages => Some("messages"),
        Table::CoordinationLetters => Some("letters"),
        Table::TurnRequests | Table::BackgroundObservations => None,
    }
}

/// The row that is looked at, and what was found so far.
struct Page<'a> {
    table: Table,
    row: u32,
    found: &'a mut Vec<Finding>,
}

impl Page<'_> {
    fn add(&mut self, code: Fault, field: &str, expected: &str) {
        let (table, row_id) = (self.table, self.row);
        self.found.push(Finding { table, row_id, code, field: field.into(), expected: expected.into() });
    }

    fn read<T: DeserializeOwned>(&mut self, data: &str) -> Option<T> {
        let read = serde_json::from_str(data).ok();
        if read.is_none() {
            self.add(Fault::MalformedJson, "data", "a JSON object that this version reads");
        }
        read
    }

    fn thread(&mut self, db: &Db, id: impl Display) -> Result<()> {
        if home(db, id)?.is_none() {
            self.add(Fault::MissingThread, "thread_id", "an existing owning thread");
        }
        Ok(())
    }
}

/// The conversation that has what stands under this name: one that is on the list, in the trash or in a project that was
/// removed. What a rewind took out has a name of its own for as long as it can be put back.
fn home(db: &Db, name: impl Display) -> Result<Option<String>> {
    let sql = "SELECT id FROM threads WHERE id = ?1 UNION ALL SELECT id FROM trash WHERE id = ?1
               UNION ALL SELECT id FROM shelved WHERE id = ?1
               UNION ALL SELECT substr(id, 9) FROM documents WHERE id GLOB 'rewound/*' AND json_valid(data)
                 AND data ->> 'under' = ?1";
    db.one(sql, [name.to_string()])
}

fn check(db: &Db, page: &mut Page, data: String) -> Result<()> {
    match page.table {
        Table::Threads => page.read::<Thread>(&data).map_or(Ok(()), |thread| check_thread(db, page, &thread)),
        Table::Turns if usage::is_sum(&data) => Ok(()),
        Table::Turns => page.read::<Turn>(&data).map_or(Ok(()), |turn| check_turn(db, page, &turn)),
        Table::Messages => page.read::<Head>(&data).map_or(Ok(()), |head| check_message(db, page, &head)),
        Table::CoordinationLetters => page.read::<Letter>(&data).map_or(Ok(()), |it| check_letter(db, page, &it)),
        Table::TurnRequests | Table::BackgroundObservations => Ok(()),
    }
}

/// What it was forked from may be gone since. What is still there is of that conversation.
fn check_thread(db: &Db, page: &mut Page, thread: &Thread) -> Result<()> {
    let Some(origin) = &thread.fork_origin else { return Ok(()) };
    if origin.thread_id == thread.id {
        page.add(Fault::InvalidForkOrigin, "fork_origin", "a source that is another conversation");
        return Ok(());
    }
    let points = [
        ("messageId", "messages", origin.message_id.map(|id| id.to_string())),
        ("turnId", "turns", origin.turn_id.map(|id| id.to_string())),
    ];
    for (field, table, id) in points.into_iter().filter_map(|(field, table, id)| Some((field, table, id?))) {
        let owner = db.one::<Option<String>>(&format!("SELECT thread FROM {table} WHERE id = ?1"), [id])?.flatten();
        let owner = owner.map(|name| home(db, name)).transpose()?.flatten();
        if owner.is_some_and(|owner| owner != origin.thread_id.to_string()) {
            let field = format!("fork_origin.{field}");
            page.add(Fault::ForkOriginOwnerMismatch, &field, "a point owned by the recorded source");
        }
    }
    Ok(())
}

/// Nothing is found in one that goes for good: its turns are sums before its last words are gone.
fn check_turn(db: &Db, page: &mut Page, turn: &Turn) -> Result<()> {
    if threads::is_leaving(db, turn.thread_id)? {
        return Ok(());
    }
    page.thread(db, turn.thread_id)?;
    if turn.queue_hold.is_some() && (turn.status != TurnStatus::Queued || turn.started_at.is_some()) {
        let expected = "an unstarted queued turn held after core restart";
        page.add(Fault::InvalidQueueHold, "queue_hold", expected);
    }
    Ok(())
}

fn check_message(db: &Db, page: &mut Page, head: &Head) -> Result<()> {
    if threads::is_leaving(db, head.thread_id)? {
        return Ok(());
    }
    page.thread(db, head.thread_id)?;
    let Some(turn) = turn_of(db, head.turn_id)? else {
        page.add(Fault::MissingTurn, "turn_id", "an existing turn");
        return Ok(());
    };
    if turn.thread_id != head.thread_id && home(db, turn.thread_id)? != home(db, head.thread_id)? {
        page.add(Fault::TurnThreadMismatch, "turn_id", "a turn of the owning thread");
    }
    if head.state == MessageState::Streaming && !matches!(turn.status, TurnStatus::Queued | TurnStatus::Running) {
        page.add(Fault::TerminalStreamingMessage, "state", "a non-streaming message on a terminal turn");
    }
    Ok(())
}

/// One that does not read is told where it is looked at itself.
fn turn_of(db: &Db, id: TurnId) -> Result<Option<Turn>> {
    let data = db.one::<String>("SELECT data FROM turns WHERE id = ?1", [id])?;
    Ok(data.and_then(|data| serde_json::from_str(&data).ok()))
}

fn check_letter(db: &Db, page: &mut Page, letter: &Letter) -> Result<()> {
    let ends = [(&letter.from.core_id, &letter.from.thread_id), (&letter.to.core_id, &letter.to.thread_id)];
    let mut ours = ends.iter().filter(|(core, _)| *core == HERE).peekable();
    if ours.peek().is_none() {
        page.add(Fault::InvalidLetterOwner, "data", "a receipt matching its direction and owning thread");
    }
    ours.filter_map(|(_, thread)| thread.thread()).try_for_each(|thread| page.thread(db, thread))
}
