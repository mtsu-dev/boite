//! What a person has written and not sent. It is here rather than on their device, so that they go on with it on another.
//!
//! A record is the box of a conversation, or a conversation that does not exist yet. Two devices may write in it: the one
//! that had not seen the last revision is given that instead, and puts the two together.

mod given;
mod launch;
mod private;
mod queue;
pub mod ready;
mod terminal;

pub use given::{let_go_of, taken, untell};
pub use launch::{back, start};
pub use queue::{is_due, join, may_join, next, pause, waits};

use crate::{
    App,
    attachments::{self, by_id, give_back, hold_all, in_background, receive},
    error::{Error, Result},
    hub::{ClientId, To},
    moves, origin, references,
    router::Routes,
    store::{Tx, View},
    team,
    turns::{self, REPEATED},
};
use api::{
    Event, Json, ThreadId, Time,
    composer::{
        Asset, AssetGet, AssetPut, Enqueue, Expect, Get, Key, List, ListPage, Named, Page, PageParams, Prepare, Put,
        PutAnswer, PutParams, Record, Release, Revised, Section, Updated, Value,
    },
    messages::Attachment,
};
use serde_json::json;
use std::collections::HashSet;

/// How much of them travels at once.
const PAGE: usize = 4 << 20;
/// A record from this size on is not sent again to every client for each word that is typed in it.
const LONG: usize = 64 << 10;

pub fn routes(routes: &mut Routes) {
    // The private ones are where the journal is written, and nowhere else.
    routes.write::<List>(|tx, _| Ok(Json::list(private::records(tx, "")?)));
    routes.write::<ListPage>(page);
    routes.write::<Get>(|tx, key| {
        private::refuse_foreign(tx, &key)?;
        find(tx, key)
    });
    routes.write::<Put>(put);
    routes.write::<Enqueue>(terminal::say);
    routes.call::<Expect, _>(ready::expect);
    routes.call::<Prepare, _>(ready::prepare);
    routes.call::<Release, _>(ready::release);
    routes.call::<AssetPut, _>(|ctx, asked| {
        in_background(move || {
            let file = &asked.attachment;
            let asset_id = if asked.incognito { private::receive(ctx, file) } else { receive(ctx.app, file) }?;
            Ok(Asset { asset_id })
        })
    });
    routes.call::<AssetGet, _>(|ctx, asked| {
        in_background(move || {
            let find = |tx: &mut Tx| private_file(tx, &asked.asset_id);
            match ctx.app.write_for(ctx.caller, Some(ctx.client), find)? {
                Some(file) => Ok(file),
                None => ctx.app.read(|view| file(view, &asked.asset_id)),
            }
        })
    });
}

/// A connection is over: what only it could send goes with it.
pub fn forget(app: &'static App, client: ClientId) {
    private::forget(app, client);
    ready::forget(app, client);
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

fn page(tx: &mut Tx, PageParams { after }: PageParams) -> Result<Page> {
    let mut records = private::records(tx, &after.as_ref().map(name).unwrap_or_default())?;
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
fn find(tx: &Tx, key: Key) -> Result<Record> {
    let either = "SELECT data FROM drafts WHERE id = ?1 UNION ALL SELECT data FROM private WHERE id = ?1";
    let text = tx.one::<String>(either, [name(&key)])?;
    let new = Record { key, revision: 0, updated_at: Time(0), value: None, private_mode: None };
    text.map_or(Ok(new), |text| Ok(serde_json::from_str(&text)?))
}

fn put(tx: &mut Tx, asked: PutParams) -> Result<PutAnswer> {
    let PutParams { key, mut value, expected_revision, send_now, send_now_for, unheard } = asked;
    if value.is_some() {
        refuse_deleted(tx, &key)?;
    }
    private::refuse_foreign(tx, &key)?;
    let mut record = find(tx, key.clone())?;
    if record.revision != expected_revision {
        return Ok(PutAnswer { accepted: false, record });
    }
    if value.is_none() && record.value.is_none() {
        return Ok(PutAnswer { accepted: true, record });
    }
    if let (Section::Inputs, Ok(thread)) = (key.section, key.id.parse()) {
        let queued = value.as_ref().map_or(&[][..], |value| &value.input.queued);
        given::may_be(tx, thread, queued)?;
    }
    if let Some(value) = &mut value {
        if record.private_mode.is_none() && private::is_wanted(tx, &key, value)? {
            if record.revision > 0 {
                let why = "composer: a persisted composer cannot become incognito; use a new draft";
                return Err(Error::Invalid(why.into()));
            }
            record.private_mode = Some(true);
        }
        check(tx, &record, value)?;
        queue::drop_sent(tx, &key, &mut value.input)?;
        queue::drop_taken_out(tx, record.value.as_ref(), &unheard, &mut value.input)?;
        origin::mark(tx, record.value.as_ref(), value);
        queue::choose(tx, &key, value)?;
        if is_longer(record.value.as_ref(), value) {
            stay(tx, &key)?;
        }
    }
    let now = send_now && value.as_mut().is_some_and(|value| queue::insist(value, send_now_for.as_deref()));
    queue::take_out(tx, record.value.as_ref(), value.as_ref())?;
    let before = std::mem::replace(&mut record.value, value);
    // The one that writes has its answer.
    let size = keep(tx, &mut record)?;
    tell(tx, &record, tx.client, size >= LONG && is_only_typed(before.as_ref(), &record))?;

    let head = queue::head(record.value.as_ref()).map(|first| &first.id);
    match (key.section, key.id.parse()) {
        (Section::Inputs, Ok(thread)) if head.is_some() => {
            if now {
                turns::make_way(tx, thread)?;
            }
            if turns::is_free(tx, thread)? {
                queue::leave(tx, thread)?;
            } else if !now {
                queue::catch_up(tx, thread)?;
                turns::review(tx, thread);
            }
        }
        (Section::Inputs, Ok(thread)) if before.as_ref().is_some_and(|before| !before.input.queued.is_empty()) => {
            if !waits(tx, thread)? {
                team::unfollowed(tx, thread)?;
            }
            turns::review(tx, thread);
        }
        // One that is on its way already has nothing to be told.
        (Section::Drafts, _) if head != queue::head(before.as_ref()).map(|first| &first.id) => {
            head.into_iter().for_each(|sent| launch::launch(tx, key.clone(), sent.clone()));
        }
        _ => {}
    }
    Ok(PutAnswer { accepted: true, record: find(tx, key)? })
}

fn refuse_deleted(tx: &Tx, key: &Key) -> Result<()> {
    let there = "SELECT 1 FROM threads WHERE id = ?1 UNION ALL SELECT 1 FROM trash WHERE id = ?1
                 UNION ALL SELECT 1 FROM shelved WHERE id = ?1";
    if key.section == Section::Inputs && tx.one::<i64>(there, [&key.id])?.is_none() {
        let why = json!({
            "says": "draft-thread-gone", "field": "composer.id", "reason": "thread-deleted", "threadId": key.id
        });
        return Err(Error::Gone("This conversation was deleted.".into(), why));
    }
    Ok(())
}

/// Somebody asks for more in a conversation: it does not leave for another machine.
fn stay(tx: &mut Tx, key: &Key) -> Result<()> {
    match (key.section, key.id.parse()) {
        (Section::Inputs, Ok(thread)) => moves::queued(tx, thread),
        _ => Ok(()),
    }
}

/// Whether a prompt waits that did not before.
fn is_longer(before: Option<&Value>, value: &Value) -> bool {
    let known = |id: &str| before.is_some_and(|before| before.input.queued.iter().any(|item| item.id == id));
    value.input.queued.iter().any(|item| !known(&item.id))
}

/// Refuses what could not be kept, or not be sent later.
fn check(tx: &Tx, record: &Record, value: &Value) -> Result<()> {
    let queued = &value.input.queued;
    if queued.iter().map(|item| &item.id).collect::<HashSet<_>>().len() < queued.len() {
        return Err(Error::Invalid("composer.value.input.queued: expected unique item ids".into()));
    }
    // They are checked here as well: one that waits is sent with nobody there.
    let box_ = [(&value.input.more, &value.input.text)];
    for (more, text) in box_.into_iter().chain(queued.iter().map(|item| (&item.more, &item.text))) {
        if let Err(why) = references::checked(references::kept(more), text) {
            return Err(Error::Invalid(format!("composer.value.previewReferences: {why}")));
        }
    }
    for (at, files) in named(value).enumerate() {
        let mut private = files.iter().filter(|file| private::is_file(&file.asset_id));
        private.try_for_each(|file| private::check_file(tx, record, &file.asset_id))?;
        // What is still being written is kept however much goes with it: a person would lose their words with it. What is
        // only in memory is read once for it, since each pause of who writes comes here.
        let checked = if at == 0 {
            let before = record.value.as_ref().map_or(&[][..], |value| &value.input.attachments);
            let is_read = |file: &&Named| private::is_file(&file.asset_id) && before.contains(file);
            let new: Vec<_> = files.iter().filter(|file| !is_read(file)).cloned().collect();
            whole(tx, &new).and_then(|files| attachments::check_each(&files).map(drop))
        } else {
            attached(tx, files).map(drop)
        };
        checked.map_err(|error| match error {
            Error::Refused(why) => Error::Invalid(format!("composer.attachments: {why}")),
            error => error,
        })?;
    }
    Ok(())
}

/// The files of a prompt that goes.
fn attached(tx: &Tx, files: &[Named]) -> Result<Vec<Attachment>> {
    let files = whole(tx, files)?;
    attachments::check(&files)?;
    Ok(files)
}

/// These files, those that are only in memory whole.
fn whole(tx: &Tx, files: &[Named]) -> Result<Vec<Attachment>> {
    let one = |file: &Named| match private::is_file(&file.asset_id) {
        true => private::file(tx, file),
        false => Ok(by_id(tx.app, tx, std::slice::from_ref(file))?.remove(0)),
    };
    files.iter().map(one).collect()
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
    write(tx, &record).map(drop)
}

fn write(tx: &mut Tx, record: &Record) -> Result<usize> {
    let (name, text) = (name(&record.key), serde_json::to_string(record)?);
    let sql = "INSERT INTO drafts (id, data) VALUES (?1, ?2) ON CONFLICT (id) DO UPDATE SET data = ?2";
    tx.execute(sql, (&name, &text))?;
    let files = record.value.iter().flat_map(named).flatten().map(|file| &*file.asset_id).collect();
    hold_all(tx, &name, &files)?;
    Ok(text.len())
}

/// Writes a record that nobody asked for right now, and tells every device.
fn save(tx: &mut Tx, record: &mut Record) -> Result<()> {
    keep(tx, record)?;
    tell(tx, record, None, false)
}

/// Writes a record under its next revision, and says how large it is.
fn keep(tx: &mut Tx, record: &mut Record) -> Result<usize> {
    (record.revision, record.updated_at) = (record.revision + 1, tx.now);
    if record.private_mode.is_some() {
        return private::write(tx, record).map(|()| 0);
    }
    let size = write(tx, record)?;
    if record.value.is_none() {
        // Those of the conversations go with them.
        let old = "DELETE FROM drafts WHERE id < 'inputs/' AND data ->> 'value' IS NULL AND data ->> 'updatedAt' <= ?1";
        tx.execute(old, [tx.now - REPEATED])?;
    }
    Ok(size)
}

/// Tells the clients of a record, `but` the one that knows. A `long` one is not sent to those that can ask for it.
fn tell(tx: &mut Tx, record: &Record, but: Option<ClientId>, long: bool) -> Result<()> {
    let updated = Updated(record.clone());
    if record.private_mode.is_some() {
        if let Some(owner) = private::owner(tx, &record.key)?.filter(|owner| but != Some(*owner)) {
            tx.emit_to(To::Client(owner), &updated);
        }
        return Ok(());
    }
    let to = |accepts| To::Others {
        audience: record.key.audience(),
        but,
        accepts,
        hearers: Updated::HEARERS,
        event: Updated::NAME,
    };
    if long {
        let Record { key, revision, updated_at, .. } = record.clone();
        tx.emit_to(to(Some((Revised::NAME, true))), &Revised { key, revision, updated_at });
    }
    tx.emit_to(to(long.then_some((Revised::NAME, false))), &updated);
    Ok(())
}

/// Whether a person did nothing but write, as `composerRevision` in `packages/contracts/src/composer.ts` has it.
fn is_only_typed(before: Option<&Value>, record: &Record) -> bool {
    let (Some(before), Some(value)) = (before, &record.value) else { return false };
    let rest = |value: &Value| (value.draft.clone(), value.choice.clone(), value.more.get("parked").cloned());
    before.input.queued.is_empty() && value.input.queued.is_empty() && rest(before) == rest(value)
}

/// A file that is only in memory, for the client that names it in a record.
fn private_file(tx: &Tx, id: &str) -> Result<Option<Attachment>> {
    let record = private::holder(tx, id)?;
    let Some(value) = record.and_then(|record| record.value) else { return Ok(None) };
    let named = named(&value).flatten().find(|file| file.asset_id == id).expect("the record names it");
    match private::is_file(id) {
        true => Ok(Some(private::file(tx, named)?)),
        false => Ok(give_back(tx.app, tx, by_id(tx.app, tx, std::slice::from_ref(named))?)?.pop()),
    }
}

/// A file as the record that names it does.
fn file(view: &View, id: &str) -> Result<Attachment> {
    let holder = "SELECT data FROM drafts JOIN holds ON name = drafts.id WHERE file = ?1 LIMIT 1";
    let record = view.one::<String>(holder, [id])?.map(|text| serde_json::from_str::<Record>(&text)).transpose()?;
    let value = record.and_then(|record| record.value);
    let Some(file) = value.iter().flat_map(named).flatten().find(|file| file.asset_id == id) else {
        let missing = "composer.assetId: expected an attachment referenced by a composer record";
        return Err(Error::NotFound(missing.into()));
    };
    let whole = give_back(view.app, view, by_id(view.app, view, std::slice::from_ref(file))?)?.pop();
    Ok(whole.expect("one was given"))
}
