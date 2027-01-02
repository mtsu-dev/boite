//! What the team of Boite has to say: one public file, the same for everybody, which is looked at now and then while a
//! client is there to show it. Nothing of this machine is sent for it.

mod check;
mod note;

use crate::{
    App,
    error::{Error, Result, log},
    keys, policy,
    providers::newest::compare,
    router::Routes,
    settings::experiments::{Build, build},
    store::{Db, Tx},
    timers::{self, Timer},
    web,
};
use anyhow::ensure;
use api::{
    Time,
    announcements::{Announcement, Blocked, Channel, List, Listed, MarkRead, MarkReadParams, State, Translate, Words},
    policy::Rule,
};
use hyper::StatusCode;
use note::Note;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    cmp::{Ordering, Reverse},
    collections::BTreeSet,
    env, fs,
    path::Path,
    time::Duration,
};

const SOURCE: &str = "https://raw.githubusercontent.com/mtsu-dev/boite/announcements/announcements.json";
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);
const LIMIT: Duration = Duration::from_secs(30);
const KEPT: &str = "announcements";
/// How many can be marked as read at once.
const MARKED: usize = 200;

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    versions: Vec<Note>,
    items: Vec<Announcement>,
    read: BTreeSet<String>,
    /// When it was last looked for, and when that last went well.
    looked: Time,
    fetched: Option<Time>,
    error: Option<String>,
}

pub fn routes(routes: &mut Routes) {
    routes.open::<List>(|app, _, _| app.write(arrive), |view, _| state(view.app, view));
    routes.write::<MarkRead>(mark_read);
    routes.call::<Translate, _>(note::translate);
}

/// What is known, with the note of this version.
fn known(db: &Db) -> Result<Kept> {
    let kept: Kept = db.document(KEPT)?;
    Ok(Kept { versions: note::with_ours(kept.versions), ..kept })
}

fn state(app: &App, db: &Db) -> Result<State> {
    let Kept { versions, items, read, fetched, error, .. } = known(db)?;
    let ours = items.into_iter().filter(|item| is_for_us(db, item));
    let mut items: Vec<_> = ours.chain(own(app, db)).collect();
    items.sort_by_cached_key(|item| (Reverse(db.moment(&item.at)), item.id.clone()));
    let items = items.into_iter().map(|item| Listed { read: read.contains(&item.id), item }).collect();
    let versions = (!versions.is_empty()).then(|| versions.iter().map(Note::listed).collect());
    Ok(State { versions, items, fetched_at: fetched, error, blocked: blocked() })
}

/// What it has to say now.
fn own(app: &App, db: &Db) -> Vec<Announcement> {
    app.coming.notice().into_iter().chain(db.notice()).chain(keys::notice()).collect()
}

/// What this core has to say itself, in English and in French. No name of the file of the team has a colon.
pub fn local(id: &str, at: Time, titles: [&str; 2], bodies: [String; 2]) -> Announcement {
    let words = titles.into_iter().zip(bodies).map(|(title, body)| Words { title: title.into(), body });
    Announcement {
        id: format!("local:{id}"),
        at: at.iso(),
        channels: None,
        min_version: None,
        max_version: None,
        expires: None,
        url: None,
        text: ["en".into(), "fr".into()].into_iter().zip(words).collect(),
    }
}

/// It is where the updates are, so who may not look for these does not look for it either.
fn blocked() -> Option<Blocked> {
    let rules = policy::read();
    let rule = [Rule::UpdatesApp, Rule::UpdatesServer].into_iter().find(|rule| rules.forbids(*rule))?;
    let message = rules.refusal_of("the announcements fetch", rule).problem().message;
    Some(Blocked { policy: rule, message })
}

fn is_for_us(db: &Db, item: &Announcement) -> bool {
    let ours = crate::update::VERSION.as_str();
    let hears = |channel: &Channel| match build(ours) {
        Build::Release => *channel == Channel::Stable,
        Build::Nightly => *channel == Channel::Nightly,
        Build::Dev => true,
    };
    item.channels.as_ref().is_none_or(|channels| channels.iter().any(hears))
        && item.min_version.as_ref().is_none_or(|least| compare(ours, least) != Ordering::Less)
        && item.max_version.as_ref().is_none_or(|most| compare(ours, most) != Ordering::Greater)
        && !is_over(db, item)
}

fn is_over(db: &Db, item: &Announcement) -> bool {
    item.expires.as_ref().is_some_and(|end| db.moment(end).is_none_or(|end| end <= Time::now()))
}

/// Somebody asks for the news: they are looked for when that is due, now and for as long as somebody is there.
fn arrive(tx: &mut Tx) -> Result<()> {
    let kept = known(tx)?;
    if kept.looked + EVERY <= Time::now() && blocked().is_none() { look(tx, kept) } else { wait(tx, &kept) }
}

/// The next look is due, or one of them is over. With nobody there, whoever comes next asks for it.
pub fn due(tx: &mut Tx) -> Result<()> {
    if !tx.app.hub.lock().has_clients() {
        return Ok(());
    }
    let mut kept = known(tx)?;
    let before = kept.items.len();
    kept.items.retain(|item| !is_over(tx, item));
    if kept.items.len() < before {
        tell(tx, &kept)?;
    }
    arrive(tx)
}

/// The administrator changed what this machine may look for.
pub fn ruled(tx: &mut Tx) -> Result<()> {
    if tx.app.hub.lock().has_clients() {
        changed(tx)?;
        arrive(tx)?;
    }
    Ok(())
}

/// What this core has to say itself is another thing now, or what it may look for.
pub fn changed(tx: &mut Tx) -> Result<()> {
    let state = state(tx.app, tx)?;
    tx.emit(&state);
    Ok(())
}

/// Wakes for the next look, or before it for the end of one that is shown.
fn wait(tx: &mut Tx, kept: &Kept) -> Result<()> {
    let ends = kept.items.iter().filter_map(|item| tx.moment(item.expires.as_ref()?));
    let look = blocked().is_none().then(|| kept.looked + EVERY);
    match ends.chain(look).filter(|at| *at > tx.now).min() {
        Some(at) => timers::set(tx, &Timer::Announcements, at),
        None => timers::unset(tx, &Timer::Announcements),
    }
}

fn look(tx: &mut Tx, kept: Kept) -> Result<()> {
    let kept = Kept { looked: tx.now, ..kept };
    tx.put_document(KEPT, &kept)?;
    wait(tx, &kept)?;
    tx.then(|app| {
        host::task::spawn(async move {
            let source = env::var("BOITE_ANNOUNCEMENTS_URL").ok().filter(|url| !url.is_empty());
            let source = source.unwrap_or_else(|| SOURCE.into());
            let found = fetch(&source).await;
            let kept = app.write(|tx| {
                let items = found.and_then(|text| text.map(|text| check::parse(tx, &text)).transpose());
                keep(tx, &source, items)
            });
            if let Err(error) = kept {
                log!("announcements: {error:?}");
            }
        });
    });
    Ok(())
}

/// `None` when there is no such file.
async fn fetch(source: &str) -> anyhow::Result<Option<String>> {
    let answer = web::whole(web::follow(source, LIMIT), LIMIT, check::LARGEST).await?;
    if answer.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    ensure!(answer.status() == StatusCode::OK, "HTTP {}", answer.status().as_u16());
    Ok(Some(String::from_utf8(answer.into_body().into())?))
}

fn keep(tx: &mut Tx, source: &str, found: anyhow::Result<Option<Vec<Announcement>>>) -> Result<()> {
    // It was forbidden meanwhile.
    if blocked().is_some() {
        return Ok(());
    }
    let mut kept = known(tx)?;
    match found {
        // Nothing was ever published there, which is no trouble. One that was, and is gone, is.
        Ok(None) if kept.fetched.is_none() => kept.error = None,
        Ok(None) => kept.error = Some(format!("Could not fetch {source}: HTTP 404")),
        Ok(Some(items)) => {
            let ours = own(tx.app, tx);
            kept.read.retain(|id| items.iter().chain(&ours).any(|item| item.id == *id));
            (kept.items, kept.fetched, kept.error) = (items, Some(kept.looked), None);
        }
        Err(error) => {
            let error = format!("Could not fetch {source}: {error:#}");
            log!("announcements: {error}");
            kept.error = Some(error);
        }
    }
    tell(tx, &kept)?;
    wait(tx, &kept)
}

fn tell(tx: &mut Tx, kept: &Kept) -> Result<State> {
    tx.put_document(KEPT, kept)?;
    let state = state(tx.app, tx)?;
    tx.emit(&state);
    Ok(state)
}

fn mark_read(tx: &mut Tx, MarkReadParams { ids, undo }: MarkReadParams) -> Result<State> {
    let wrong = |field: String, expected: String| {
        Err(Error::Wrong(format!("announcements.markRead: {field} must be {expected}"), json!({ "field": field })))
    };
    if ids.len() > MARKED {
        return wrong("ids".into(), format!("an array of at most {MARKED} announcement ids"));
    }
    if let Some(place) = ids.iter().position(|id| id.is_empty() || id.chars().count() > check::NAME) {
        return wrong(format!("ids[{place}]"), format!("an announcement id of 1 to {} characters", check::NAME));
    }
    let undo = undo == Some(true);
    let ours = own(tx.app, tx);
    let mut kept = known(tx)?;
    let mut changed = false;
    for id in ids {
        if let Some(note) = kept.versions.iter_mut().find(|note| note.is_called(&id)) {
            changed |= note.mark(!undo);
        } else if !undo && kept.items.iter().chain(&ours).any(|item| item.id == id) {
            changed |= kept.read.insert(id);
        }
    }
    if changed { tell(tx, &kept) } else { state(tx.app, tx) }
}

/// Brings in what the older Boite in this folder knew, and what was read there.
pub fn take_over(tx: &mut Tx, folder: &Path) -> Result<()> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", default)]
    #[derive(Default)]
    struct Old {
        versions: Vec<Value>,
        items: Vec<Value>,
        read: BTreeSet<String>,
        fetched_at: Option<Time>,
        attempted_at: Option<Time>,
    }
    let Ok(text) = fs::read(folder.join("announcements.json")) else { return Ok(()) };
    let old: Old = match serde_json::from_slice(&text) {
        Ok(old) => old,
        Err(error) => {
            log!("the announcements of the older Boite: {error}");
            return Ok(());
        }
    };
    let mut kept = known(tx)?;
    if kept.fetched.is_none() {
        kept.items = check::again(tx, old.items).unwrap_or_default();
        (kept.fetched, kept.looked) = (old.fetched_at, old.attempted_at.unwrap_or_default());
    }
    kept.read.extend(old.read);
    note::add(&mut kept.versions, old.versions.into_iter().filter_map(|note| api::from_value(&note).ok()).collect());
    tx.put_document(KEPT, &kept)
}
