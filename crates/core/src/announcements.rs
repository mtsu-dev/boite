//! What the team of Boite has to say: one public file, the same for everybody, which is looked at now and then while a
//! client is there to show it. Nothing of this machine is sent for it.

use crate::{
    error::{Result, log},
    policy,
    providers::newest::compare,
    router::Routes,
    settings::experiments::{Build, build},
    store::{Db, Tx},
    timers::{self, Timer},
    web,
};
use anyhow::{Context, ensure};
use api::{
    Time,
    announcements::{Announcement, Blocked, Channel, List, Listed, MarkRead, MarkReadParams, State},
    policy::{Block, UpdateRule},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    cmp::{Ordering, Reverse},
    collections::BTreeSet,
    time::Duration,
};

const SOURCE: &str = "https://raw.githubusercontent.com/mtsu-dev/boite/announcements/announcements.json";
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);
const KEPT: &str = "announcements";
/// Bytes of the file, announcements in it, and characters of a title and of a text.
const LARGEST: usize = 256 << 10;
const MOST: usize = 100;
const LONGEST: (usize, usize) = (120, 4000);

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    items: Vec<Announcement>,
    read: BTreeSet<String>,
    /// When it was last looked for, and when that last went well.
    looked: Time,
    fetched: Option<Time>,
    error: Option<String>,
}

pub fn routes(routes: &mut Routes) {
    routes.open::<List>(
        |app, _, _| if is_due(&app.read(|view| view.document(KEPT))?) { app.write(look) } else { Ok(()) },
        |view, _| state(view),
    );
    routes.write::<MarkRead>(mark_read);
}

fn state(db: &Db) -> Result<State> {
    let Kept { items, read, fetched, error, .. } = db.document(KEPT)?;
    let mut items: Vec<_> = items.into_iter().filter(|item| is_for_us(db, item)).collect();
    items.sort_by_cached_key(|item| (Reverse(db.moment(&item.at)), item.id.clone()));
    let items = items.into_iter().map(|item| Listed { read: read.contains(&item.id), item }).collect();
    Ok(State { items, fetched_at: fetched, error, blocked: blocked() })
}

/// It is where the updates are, so who may not look for these does not look for it either.
fn blocked() -> Option<Blocked> {
    let policy = policy::read();
    let updates = &policy.values.updates;
    let rules = [("updates.app", updates.app), ("updates.server", updates.server)];
    let (rule, _) = rules.into_iter().find(|(_, rule)| *rule == Some(UpdateRule::Off))?;
    let block = Block { policy: rule.into(), file: policy.file };
    let message = policy::refusal("Looking for announcements", block.clone()).problem().message;
    Some(Blocked { block, message })
}

fn is_for_us(db: &Db, item: &Announcement) -> bool {
    let ours = crate::update::VERSION.as_str();
    let hears = |channel: &Channel| match build(ours) {
        Build::Release => *channel == Channel::Stable,
        Build::Nightly => *channel == Channel::Nightly,
        Build::Dev => true,
    };
    let is_over = |date: &String| db.moment(date).is_none_or(|end| end <= Time::now());
    item.channels.as_ref().is_none_or(|channels| channels.iter().any(hears))
        && item.min_version.as_ref().is_none_or(|least| compare(ours, least) != Ordering::Less)
        && item.max_version.as_ref().is_none_or(|most| compare(ours, most) != Ordering::Greater)
        && !item.expires.as_ref().is_some_and(is_over)
}

fn is_due(kept: &Kept) -> bool {
    kept.looked + EVERY <= Time::now()
}

/// The next look is due. With nobody there, whoever comes next asks for it.
pub fn due(tx: &mut Tx) -> Result<()> {
    if tx.app.hub.lock().has_clients() { look(tx) } else { Ok(()) }
}

fn look(tx: &mut Tx) -> Result<()> {
    let kept: Kept = tx.document(KEPT)?;
    if !is_due(&kept) || blocked().is_some() {
        return Ok(());
    }
    tx.put_document(KEPT, &Kept { looked: tx.now, ..kept })?;
    timers::set(tx, &Timer::Announcements, tx.now + EVERY)?;
    tx.then(|app| {
        tokio::spawn(async move {
            let found = web::text(SOURCE).await;
            if let Err(error) = app.write(|tx| keep(tx, found.and_then(|text| parse(tx, &text)))) {
                log!("announcements: {error:?}");
            }
        });
    });
    Ok(())
}

fn keep(tx: &mut Tx, found: anyhow::Result<Vec<Announcement>>) -> Result<()> {
    let mut kept: Kept = tx.document(KEPT)?;
    match found {
        Ok(items) => {
            kept.read.retain(|id| items.iter().any(|item| item.id == *id));
            (kept.items, kept.fetched, kept.error) = (items, Some(tx.now), None);
        }
        Err(error) => kept.error = Some(format!("Could not fetch {SOURCE}: {error:#}")),
    }
    tell(tx, &kept).map(drop)
}

fn tell(tx: &mut Tx, kept: &Kept) -> Result<State> {
    tx.put_document(KEPT, kept)?;
    let state = state(tx)?;
    tx.emit(&state);
    Ok(state)
}

/// Those that make sense: one that does not leaves the others.
fn parse(db: &Db, text: &str) -> anyhow::Result<Vec<Announcement>> {
    #[derive(Deserialize)]
    struct File {
        version: u32,
        items: Vec<Value>,
    }
    ensure!(text.len() <= LARGEST, "it has {} bytes, more than {LARGEST}", text.len());
    let File { version, items } = serde_json::from_str(text)?;
    ensure!(version == 1, "it has version {version}, and this Boite reads version 1");
    ensure!(items.len() <= MOST, "it has {} announcements, more than {MOST}", items.len());
    let read = |item: Value| {
        let named = item["id"].to_string();
        check(db, item).inspect_err(|error| log!("announcement {named} is left out: {error:#}")).ok()
    };
    Ok(items.into_iter().filter_map(read).collect())
}

fn check(db: &Db, item: Value) -> anyhow::Result<Announcement> {
    let item: Announcement = serde_json::from_value(item)?;
    ensure!(item.text.contains_key("en"), "it has no English");
    for words in item.text.values() {
        let (title, body) = (words.title.chars().count(), words.body.chars().count());
        ensure!((1..=LONGEST.0).contains(&title) && (1..=LONGEST.1).contains(&body), "a text is empty or too long");
    }
    for date in [&item.at].into_iter().chain(&item.expires) {
        db.moment(date).with_context(|| format!("{date} is no date"))?;
    }
    Ok(item)
}

fn mark_read(tx: &mut Tx, MarkReadParams { ids, undo }: MarkReadParams) -> Result<State> {
    let mut kept: Kept = tx.document(KEPT)?;
    for id in ids {
        if undo == Some(true) {
            kept.read.remove(&id);
        } else if kept.items.iter().any(|item| item.id == id) {
            kept.read.insert(id);
        }
    }
    tell(tx, &kept)
}
