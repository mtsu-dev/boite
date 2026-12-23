//! One conversation on the screen of a client: what it is given of it, and that it hears what happens there.

use super::{commands, mark_read, shown};
use crate::{
    App, asks, background, contacts,
    error::{Error, Result},
    hub::{ClientId, Live},
    messages::pages::{self, At, Size},
    store::{Db, Row, Tx, View},
    stub, tasks,
};
use api::{
    Audience::Watchers,
    Json, ThreadId, merge,
    threads::{GetParams, Opened, Shown, Snapshot, Thread, ThreadParams},
};

pub(super) fn watch(app: &'static App, client: ClientId, asked: &ThreadParams) -> Result<()> {
    app.hub.lock().watch(client, Watchers(asked.thread_id));
    Ok(())
}

pub(super) fn unwatch(app: &'static App, client: ClientId, asked: &ThreadParams) -> Result<()> {
    app.hub.lock().unwatch(client, Watchers(asked.thread_id));
    Ok(())
}

/// A person opens a conversation: it is read, and this client hears it from here on.
pub(super) fn open(app: &'static App, client: ClientId, asked: &GetParams) -> Result<()> {
    let Some(open) = asked.open else { return Ok(()) };
    if open.mark_read {
        app.write(|tx| mark_read(tx, asked.thread_id))?;
    }
    let mut hub = app.hub.lock();
    if let Some(previous) = open.previous {
        hub.unwatch(client, Watchers(previous));
    }
    hub.watch(client, Watchers(asked.thread_id));
    Ok(())
}

pub(super) fn get(view: &View, asked: GetParams) -> Result<Json<Snapshot>> {
    snapshot(view, &view.live, asked)
}

/// A conversation nothing works in, as it is in the middle of a change.
pub(super) fn whole(tx: &Tx, thread_id: ThreadId) -> Result<Json<Snapshot>> {
    let asked = GetParams { thread_id, around: None, limit: None, max_bytes: None, open: None };
    snapshot(tx, &Live::default(), asked)
}

fn snapshot(db: &Db, live: &Live, asked: GetParams) -> Result<Json<Snapshot>> {
    let thread = asked.thread_id;
    let row = db.one::<String>("SELECT data FROM threads WHERE id = ?1", [thread])?;
    let row = row.ok_or_else(|| Error::missing(Thread::NAME, thread))?;
    let is_there = "SELECT id FROM messages WHERE id = ?1 AND thread = ?2";
    let around = asked.around.map_or(Ok(None), |id| db.one(is_there, (id, thread)))?;
    let size = Size { messages: asked.limit, bytes: asked.max_bytes };
    let page = pages::page(db, live, thread, around.map_or(At::End, At::Around), size)?;
    let running = background::running(db, thread)?;
    let opened = Shown {
        messages: page.messages,
        messages_before: page.before,
        messages_after: page.after,
        message_offset: page.offset,
        turns: page.turns,
        commands: commands(db, thread)?,
        background: running.iter().map(|record| record.task.clone()).collect(),
        background_history: [background::ended(db, thread)?, running].concat(),
        activity: tasks::activity(db, thread)?,
        suggestion: tasks::suggestion(db, thread)?,
        opened: asked.open.map(|_| waiting(db, thread)).transpose()?,
    };
    let hold = serde_json::to_string(&contacts::hold(db, thread)?)?;
    let row = merge(&shown(&row, live.get(thread)), &hold);
    Ok(Json::trusted(merge(&merge(stub::SNAPSHOT, &row), &serde_json::to_string(&opened)?)))
}

/// What its agent asks and nobody answered.
fn waiting(db: &Db, thread: ThreadId) -> Result<Opened> {
    Ok(Opened { permissions: asks::permissions(db, Some(thread))?, questions: asks::questions(db, Some(thread))? })
}
