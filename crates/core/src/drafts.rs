//! What a person has written and not sent. It is here rather than on their device, so that they go on with it on another.
//!
//! A record is the box of a conversation, or a conversation that does not exist yet. Two devices may write in it: the one
//! that had not seen the last revision is given that instead, and puts the two together.

mod launch;
mod queue;

pub use launch::start;
pub use queue::{is_due, join, next, pause, waits};

use crate::{
    attachments::{by_id, give_back, hold_all, in_background, receive},
    error::{Error, Result, refuse},
    moves, origin,
    router::Routes,
    store::{Db, Tx, View},
    turns::{self, REPEATED},
};
use api::{
    Json, ThreadId, Time,
    composer::{
        Asset, AssetGet, AssetPut, Enqueue, Get, Key, List, ListPage, Named, Page, PageParams, Put, PutAnswer,
        PutParams, Record, Section, Updated, Value,
    },
    messages::Attachment,
};
use serde_json::json;
use std::collections::HashSet;

/// How much of them travels at once.
const PAGE: usize = 4 << 20;

pub fn routes(routes: &mut Routes) {
    routes.read::<List>(|view, _| Ok(Json::list(after(view, "")?)));
    routes.read::<ListPage>(page);
    routes.read::<Get>(|view, key| find(view, key));
    routes.write::<Put>(put);
    routes.write::<Enqueue>(queue::add);
    routes.call::<AssetPut, _>(|ctx, asked| {
        in_background(move || {
            public(asked.incognito)?;
            Ok(Asset { asset_id: receive(ctx.app, &asked.attachment)? })
        })
    });
    routes.call::<AssetGet, _>(|ctx, asked| in_background(move || ctx.app.read(|view| file(view, &asked.asset_id))));
}

fn name(key: &Key) -> String {
    let section = match key.section {
        Section::Inputs => "inputs",
        Section::Drafts => "drafts",
    };
    format!("{section}/{}", key.id)
}

/// The box of a conversation.
fn key_of(thread: ThreadId) -> Key {
    Key { section: Section::Inputs, id: thread.to_string() }
}

fn after(db: &Db, name: &str) -> Result<Vec<String>> {
    db.all("SELECT data FROM drafts WHERE id > ?1 ORDER BY id", [name], |row| row.get(0))
}

fn page(view: &View, PageParams { after: from }: PageParams) -> Result<Page> {
    let mut records = after(view, &from.as_ref().map(name).unwrap_or_default())?;
    let mut size = 0;
    let fit = records.iter().take_while(|record| {
        size += record.len() + 1;
        size < PAGE
    });
    // One that is larger than a page has it alone.
    let count = fit.count().max(1);
    let last = |_| serde_json::from_str::<Record>(&records[count - 1]).map(|last| last.key);
    let next = records.get(count).map(last).transpose()?;
    records.truncate(count);
    Ok(Page { records: Json::list(records), next })
}

/// The record, which nobody may have written yet.
fn find(db: &Db, key: Key) -> Result<Record> {
    let text = db.one::<String>("SELECT data FROM drafts WHERE id = ?1", [name(&key)])?;
    let new = Record { key, revision: 0, updated_at: Time(0), value: None };
    text.map_or(Ok(new), |text| Ok(serde_json::from_str(&text)?))
}

fn put(tx: &mut Tx, asked: PutParams) -> Result<PutAnswer> {
    let PutParams { key, mut value, expected_revision, send_now, send_now_for } = asked;
    if let Some(value) = &mut value {
        check(tx, &key, value)?;
        queue::drop_sent(tx, &key, &mut value.input)?;
    }
    let mut record = find(tx, key.clone())?;
    if record.revision != expected_revision {
        return Ok(PutAnswer { accepted: false, record });
    }
    if value.is_none() && record.value.is_none() {
        return Ok(PutAnswer { accepted: true, record });
    }
    if let Some(value) = &mut value {
        origin::mark(tx, record.value.as_ref(), value);
    }
    let now = send_now && value.as_mut().is_some_and(|value| queue::insist(value, send_now_for.as_deref()));
    let before = std::mem::replace(&mut record.value, value);
    save(tx, &mut record)?;
    let head = queue::head(record.value.as_ref()).map(|first| &first.id);
    match (key.section, key.id.parse()) {
        (Section::Inputs, Ok(thread)) if head.is_some() => {
            let ids = |value: &Option<Value>| -> Vec<_> {
                value.iter().flat_map(|value| &value.input.queued).map(|item| item.id.clone()).collect()
            };
            let known = ids(&before);
            if ids(&record.value).iter().any(|id| !known.contains(id)) {
                moves::queued(tx, thread)?;
            }
            if now {
                turns::make_way(tx, thread)?;
            }
            if turns::is_free(tx, thread)? {
                queue::leave(tx, thread)?;
            }
        }
        // One that is on its way already has nothing to be told.
        (Section::Drafts, _) if head != queue::head(before.as_ref()).map(|first| &first.id) => {
            head.into_iter().for_each(|sent| launch::launch(tx, key.clone(), sent.clone()));
        }
        _ => {}
    }
    Ok(PutAnswer { accepted: true, record: find(tx, key)? })
}

/// Refuses what could not be kept, or not be sent later.
fn check(tx: &Tx, key: &Key, value: &Value) -> Result<()> {
    if key.section == Section::Inputs {
        let there = "SELECT 1 FROM threads WHERE id = ?1 UNION ALL SELECT 1 FROM trash WHERE id = ?1
                     UNION ALL SELECT 1 FROM shelved WHERE id = ?1";
        if tx.one::<i64>(there, [&key.id])?.is_none() {
            let why = json!({ "field": "composer.id", "reason": "thread-deleted", "threadId": key.id });
            return Err(Error::Gone("This conversation was deleted.".into(), why));
        }
    }
    public(value.draft.as_ref().and_then(|draft| draft.incognito).unwrap_or_default())?;
    let queued = &value.input.queued;
    if queued.iter().map(|item| &item.id).collect::<HashSet<_>>().len() < queued.len() {
        return Err(Error::Invalid("composer.value.input.queued: expected unique item ids".into()));
    }
    for files in named(value) {
        by_id(tx.app, tx, files).map_err(|error| match error {
            Error::Refused(why) => Error::Invalid(format!("composer.attachments: {why}")),
            error => error,
        })?;
    }
    Ok(())
}

/// What a person wants no trace of cannot be written here.
fn public(incognito: bool) -> Result<()> {
    if incognito {
        refuse!("A private draft stays on the device it is written on.");
    }
    Ok(())
}

/// The files of the box, then those of each prompt that waits.
fn named(value: &Value) -> impl Iterator<Item = &[Named]> {
    let queued = value.input.queued.iter().map(|item| &*item.attachments);
    std::iter::once(&*value.input.attachments).chain(queued)
}

/// The same, to change what they are called.
pub fn files(value: &mut Value) -> impl Iterator<Item = &mut Vec<Named>> {
    let queued = value.input.queued.iter_mut().map(|item| &mut item.attachments);
    std::iter::once(&mut value.input.attachments).chain(queued)
}

/// Takes over a record of the core before this one. Unless it `goes_on`, what it would send by itself waits for a person.
pub fn take_over(tx: &mut Tx, mut record: Record, goes_on: bool) -> Result<()> {
    if let Some(Value { input, .. }) = &mut record.value {
        input.paused |= !goes_on && !input.queued.is_empty();
    }
    write(tx, &record)
}

fn write(tx: &mut Tx, record: &Record) -> Result<()> {
    let name = name(&record.key);
    let sql = "INSERT INTO drafts (id, data) VALUES (?1, ?2) ON CONFLICT (id) DO UPDATE SET data = ?2";
    tx.execute(sql, (&name, serde_json::to_string(record)?))?;
    let files = record.value.iter().flat_map(named).flatten().map(|file| &*file.asset_id).collect();
    hold_all(tx, &name, &files)
}

/// Writes a record, and tells every device.
fn save(tx: &mut Tx, record: &mut Record) -> Result<()> {
    (record.revision, record.updated_at) = (record.revision + 1, tx.now);
    write(tx, record)?;
    if record.value.is_none() {
        // Those of the conversations go with them.
        let old = "DELETE FROM drafts WHERE id < 'inputs/' AND data ->> 'value' IS NULL AND data ->> 'updatedAt' <= ?1";
        tx.execute(old, [tx.now - REPEATED])?;
    }
    tx.emit(&Updated(record.clone()));
    Ok(())
}

/// A file as the record that names it does.
fn file(view: &View, id: &str) -> Result<Attachment> {
    let holder = "SELECT data FROM drafts JOIN holds ON name = drafts.id WHERE file = ?1 LIMIT 1";
    let record = view.one::<String>(holder, [id])?.map(|text| serde_json::from_str::<Record>(&text)).transpose()?;
    let value = record.and_then(|record| record.value);
    let Some(file) = value.iter().flat_map(named).flatten().find(|file| file.asset_id == id) else {
        return Err(Error::NotFound("There is no such file in what is being written.".into()));
    };
    let whole = give_back(view.app, view, by_id(view.app, view, std::slice::from_ref(file))?)?.pop();
    Ok(whole.expect("one was given"))
}
