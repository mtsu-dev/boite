//! One conversation on the screen of a client: what it is given of it, and that it hears what happens there.

use super::{commands, mark_read, put_away, shown};
use crate::{
    App, Caller, asks, background, contacts,
    error::{Error, Result},
    hub::{ClientId, Live, Piece},
    memory,
    messages::{
        self,
        pages::{At, Reader, Size},
        proofs,
    },
    store::{Db, Row, Tx, View},
    tasks,
};
use api::{
    Audience::Watchers,
    Json, ThreadId, merge,
    messages::{Channel, Part, ToolStatus},
    threads::{GetParams, Open, Opened, Shown, Snapshot, SubscribeParams, Thread, ThreadParams},
};

/// A client hears a conversation from here on, on the channels it names. What is written there on one that it did not
/// hear before is told to it first, as it stands.
pub(super) fn watch(app: &'static App, client: ClientId, asked: &SubscribeParams) -> Result<()> {
    let thread = asked.thread_id;
    let (view, (new, slot)) = View::open(app, Caller::Core, |hub| {
        hub.watch(client, Watchers(thread));
        let new = hub.ear(client).map(|ear| ear.choose(thread, asked.channels.as_ref())).unwrap_or_default();
        (new, hub.reserve(client))
    })?;
    let mut pieces = vec![];
    if !new.is_empty() {
        let is_new = |part: &Part| match part {
            Part::Text(_) | Part::Thinking(_) => new.contains(&Channel::Text),
            Part::Tool(tool) if tool.status == ToolStatus::Running => {
                new.contains(&Channel::Tools) || new.contains(&Channel::LiveOutput)
            }
            _ => false,
        };
        let written = messages::written(&view, thread, view.live.get(thread))?;
        pieces.extend(
            written.into_iter().filter(|changed| is_new(&changed.part)).map(|changed| Piece::Part(changed.into())),
        );
    }
    let mut hub = app.hub.lock();
    let ear = hub.ear(client);
    slot.fill_all(ear.map(|ear| pieces.iter().filter_map(|piece| ear.hear(piece)).collect()).unwrap_or_default());
    Ok(())
}

pub(super) fn unwatch(app: &'static App, client: ClientId, asked: &ThreadParams) -> Result<()> {
    app.hub.lock().unwatch(client, Watchers(asked.thread_id));
    Ok(())
}

/// A person opens a conversation: it is read, and this client hears it from here on.
pub(super) fn open(app: &'static App, client: ClientId, asked: &GetParams) -> Result<()> {
    let Some(Open { previous, mark_read: is_read, .. }) = &asked.open else { return Ok(()) };
    if *is_read {
        app.write(|tx| {
            mark_read(tx, asked.thread_id)?;
            put_away(tx, asked.thread_id, |_| true)
        })?;
    }
    let mut hub = app.hub.lock();
    // One that is gone, or that never was, has no events to stop.
    if let Some(previous) = previous.as_ref().and_then(|previous| previous.0.parse().ok()) {
        hub.unwatch(client, Watchers(previous));
    }
    hub.watch(client, Watchers(asked.thread_id));
    if let Some(ear) = hub.ear(client) {
        ear.light = asked.light;
        // What it did not hear before is in the answer.
        ear.choose(asked.thread_id, asked.channels.as_ref());
    }
    Ok(())
}

pub(super) fn get(view: &View, asked: GetParams) -> Result<Json<Snapshot>> {
    snapshot((view.app, view), &view.live, asked)
}

/// A conversation nothing works in, as it is in the middle of a change.
pub(super) fn whole(tx: &Tx, thread_id: ThreadId) -> Result<Json<Snapshot>> {
    snapshot((tx.app, tx), &Live::default(), GetParams::page(thread_id))
}

fn snapshot((app, db): (&'static App, &Db), live: &Live, asked: GetParams) -> Result<Json<Snapshot>> {
    let thread = asked.thread_id;
    let row = db.one::<String>("SELECT data FROM threads WHERE id = ?1", [thread])?;
    let row = row.ok_or_else(|| Error::missing(Thread::NAME, thread))?;
    let is_there = "SELECT id FROM messages WHERE id = ?1 AND thread = ?2";
    let around = asked.around.map_or(Ok(None), |id| db.one(is_there, (id.0, thread)))?;
    let size = Size { messages: asked.limit, bytes: asked.max_bytes };
    let reader = Reader { app, db, running: live.get(thread), thread, light: asked.light };
    let at = around.map_or(At::End, At::Around);
    let page = proofs::open(&reader, at, size, asked.after.as_ref(), asked.sync.as_ref())?;
    let running = background::running(db, thread)?;
    let opened = Shown {
        // The client holds what comes before these, and asks for no page of it.
        messages_before: page.found.before().filter(|_| page.from.is_none()),
        messages_after: page.found.after(),
        messages_from: page.from,
        messages_sync: page.proof,
        messages_unchanged: page.is_known.then_some(true),
        message_offset: page.found.offset,
        turns: page.found.turns.clone(),
        messages: if page.is_known { vec![] } else { page.found.messages() },
        commands: commands(db, thread)?,
        background: running.iter().map(|record| record.task.clone()).collect(),
        background_history: [background::ended(db, thread)?, running].concat(),
        activity: tasks::activity(db, thread)?,
        suggestion: tasks::suggestion(db, thread)?,
        memory_events: memory::of(db, thread)?,
        opened: asked.open.map(|open| waiting(db, thread, &open)).transpose()?,
    };
    let hold = serde_json::to_string(&contacts::hold(db, thread)?)?;
    let row = merge(&shown(&row, live.get(thread)), &hold);
    Ok(Json::trusted(merge(&row, &serde_json::to_string(&opened)?)))
}

/// What its agent asks and nobody answered.
fn waiting(db: &Db, thread: ThreadId, open: &Open) -> Result<Opened> {
    if open.requests == Some(false) {
        return Ok(Opened::default());
    }
    let (permissions, questions) = (asks::permissions(db, Some(thread))?, asks::questions(db, Some(thread))?);
    Ok(Opened { permissions: Some(permissions), questions: Some(questions) })
}
