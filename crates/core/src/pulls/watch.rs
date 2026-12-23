//! The pull requests an agent watches. Each is read on a [timer](Timer::Pull), once for all the conversations that
//! watch it, and not at all while none does. What is new waits until the conversation is at rest, and wakes its agent.
//!
//! The watches are in the row of the conversation. What its agent was told is in the document.

use super::{
    Pulls, active,
    address::Address,
    github::{self, Answer, Silence},
    learn, link,
    news::{self, Change, Memory, Reading, gather, news},
    settled,
};
use crate::{
    App,
    error::{Result, log, refuse},
    mochis::{self, triggers},
    router::Ctx,
    store::{Db, Document, Tx},
    threads,
    timers::{self, Timer},
    turns,
};
use api::{
    ThreadId,
    pulls::{LinkedPullRequest, PauseReason, Paused, PullRequestWatch, PullState, WatchParams},
    threads::Thread,
    triggers::Moment,
    turns::Operation,
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

const WATCHES: usize = 10;
/// Between two readings, and at most when GitHub gives no answer.
const PACE: Duration = Duration::from_secs(60);
const SLOWEST: Duration = Duration::from_secs(15 * 60);
const WATCHERS: &str = "WHERE watching > 0 AND data ->> 'snoozedUntil' IS NULL AND EXISTS \
                        (SELECT 1 FROM json_each(data, '$.pullRequestWatches') WHERE value ->> 'url' = ?1)";

/// What an agent was told of a pull request, and what it is still to be told.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Told {
    memory: Memory,
    waiting: Vec<Change>,
    /// Readings without an answer, since the last one with.
    failures: u32,
}

impl Told {
    pub fn new(memory: Memory, waiting: Vec<Change>) -> Self {
        Self { memory, waiting, failures: 0 }
    }
}

pub async fn watch(ctx: Ctx, WatchParams { thread_id, url }: WatchParams) -> Result<PullRequestWatch> {
    let pulls = ctx.app.read(|view| Pulls::of(view, thread_id))?;
    let address = target(&pulls.links, url.as_deref())?;
    let link = link(ctx, thread_id, &address).await?;
    let known = |db: &Db| {
        let thread = active(db, thread_id)?;
        let known = thread.pull_request_watches.iter().find(|watch| watch.url == link.url).cloned();
        if known.is_none() && thread.pull_request_watches.len() >= WATCHES {
            refuse!("a conversation can watch at most {WATCHES} pull requests");
        }
        Ok(known)
    };
    if let Some(watch) = ctx.app.read(|view| known(view))? {
        return Ok(watch);
    }
    let reading = github::read(&address, true).await?;
    if reading.link.state != PullState::Open {
        let state = if reading.link.state == PullState::Merged { "merged" } else { "closed" };
        refuse!("pull request #{} is {state}; there is nothing to watch", address.number);
    }
    ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        if let Some(watch) = known(tx)? {
            return Ok(watch);
        }
        let LinkedPullRequest { url, repository, number, .. } = link.clone();
        let watch =
            PullRequestWatch { url, repository, number, since: tx.now, seen: Some(reading.seen()), paused: None };
        let mut pulls = Pulls::of(tx, thread_id)?;
        let told = Told { memory: Memory::of(&reading), ..Told::default() };
        pulls.told.insert(watch.url.clone(), told);
        pulls.put(tx, thread_id)?;
        tx.edit(thread_id, |thread: &mut Thread| thread.pull_request_watches.push(watch.clone()))?;
        timers::set(tx, &Timer::Pull(watch.url.clone()), tx.now + PACE)?;
        Ok(watch)
    })
}

/// The pull request that is meant: an address, the number of a link, or the only one there can be.
fn target(links: &[LinkedPullRequest], named: Option<&str>) -> Result<Address> {
    let number = named.map(|named| named.trim_start_matches('#').parse::<u64>());
    let open = links.iter().filter(|link| link.state == PullState::Open);
    let found: Vec<_> = match number {
        Some(Err(_)) => return Address::given(named.unwrap_or_default()),
        Some(Ok(number)) => links.iter().filter(|link| link.number == number).collect(),
        None if links.len() == 1 => links.iter().collect(),
        None => open.collect(),
    };
    match (&found[..], number) {
        ([link], _) => Address::given(&link.url),
        ([], Some(Ok(number))) => refuse!("no linked pull request is #{number}; name its URL to link and watch it"),
        (_, Some(Ok(number))) => refuse!("several linked pull requests are #{number}; name it by URL"),
        _ if links.is_empty() => {
            refuse!("this conversation has no linked pull request: run boite pr link <url> first, or name its URL")
        }
        _ => {
            let list: Vec<_> = links.iter().map(|link| format!("#{} {}", link.number, link.url)).collect();
            refuse!("this conversation links several pull requests ({}); name the one to watch", list.join(", "))
        }
    }
}

/// Ends one watch, or all of them. Answers with those left.
pub fn unwatch(tx: &mut Tx, WatchParams { thread_id, url }: WatchParams) -> Result<Vec<PullRequestWatch>> {
    let watches = tx.get::<Thread>(thread_id)?.pull_request_watches;
    let Some(named) = url else {
        leave(tx, thread_id, |_| true)?;
        return Ok(vec![]);
    };
    let number = named.trim_start_matches('#').parse::<u64>().ok();
    let is_meant = |watch: &&PullRequestWatch| match number {
        Some(number) => watch.number == number,
        None => Address::of(&named).is_some_and(|address| address.url().eq_ignore_ascii_case(&watch.url)),
    };
    let found: Vec<_> = watches.iter().filter(is_meant).collect();
    match (&found[..], number) {
        ([watch], _) => leave(tx, thread_id, |url| url == watch.url)?,
        ([], Some(number)) => refuse!("this conversation does not watch #{number}"),
        (_, Some(number)) => refuse!("several watched pull requests are #{number}; name it by URL"),
        _ => refuse!("this conversation does not watch {named}"),
    };
    Ok(tx.get::<Thread>(thread_id)?.pull_request_watches)
}

/// Ends the watches that `which` picks, with what they had yet to say. Whether there were any.
pub fn leave(tx: &mut Tx, thread: ThreadId, which: impl Fn(&str) -> bool) -> Result<bool> {
    let mut pulls = Pulls::of(tx, thread)?;
    let known = pulls.told.len();
    pulls.told.retain(|url, _| !which(url));
    if pulls.told.len() == known {
        return Ok(false);
    }
    pulls.put(tx, thread)?;
    tx.edit(thread, |thread: &mut Thread| {
        thread.pull_request_watches.retain(|watch| !which(&watch.url));
        turns::rest(thread);
    })?;
    Ok(true)
}

/// Looks again at everything a conversation watches: it was put aside, and is back.
pub fn back(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    for watch in tx.get::<Thread>(thread)?.pull_request_watches {
        timers::set(tx, &Timer::Pull(watch.url), tx.now)?;
    }
    super::rested(tx, thread)
}

/// A pull request is to be read again, if somebody still watches it.
pub fn due(tx: &mut Tx, url: String) -> Result<()> {
    if tx.rows::<Thread>(WATCHERS, [&url])?.is_empty() {
        return Ok(());
    }
    // Set before it is read: a core that stops meanwhile reads it all the same.
    timers::set(tx, &Timer::Pull(url.clone()), tx.now + PACE)?;
    tx.then(move |app| {
        tokio::spawn(async move {
            if let Err(error) = read(app, &url).await {
                log!("watching {url}: {error:?}");
            }
        });
    });
    Ok(())
}

async fn read(app: &'static App, url: &str) -> Result<()> {
    let address = Address::of(url).expect("only an address is ever watched");
    let mut found = github::read(&address, false).await;
    // What people wrote is only asked for when somebody has not read it.
    let has_more = |reading: &Reading| {
        app.read(|view| {
            let watchers = view.rows::<Thread>(WATCHERS, [url])?;
            let known = watchers.iter().map(|thread| Pulls::of(view, thread.id)).collect::<Result<Vec<_>>>()?;
            Ok(known.iter().filter_map(|pulls| pulls.told.get(url)).any(|told| told.memory.stamp != reading.stamp))
        })
    };
    if let Ok(reading) = &found
        && has_more(reading)?
    {
        found = github::read(&address, true).await;
    }
    app.write(|tx| {
        let watchers = tx.rows::<Thread>(WATCHERS, [url])?;
        watchers.into_iter().try_for_each(|thread| take(tx, thread, url, &found))
    })
}

/// What a reading says to one conversation.
fn take(tx: &mut Tx, thread: Thread, url: &str, found: &Answer<Reading>) -> Result<()> {
    let id = thread.id;
    let mut pulls = Pulls::of(tx, id)?;
    let Some(told) = pulls.told.get_mut(url) else { return Ok(()) };
    let Some(watch) = thread.pull_request_watches.iter().find(|watch| watch.url == url) else { return Ok(()) };
    let before = (told.clone(), watch.clone());
    let mut watch = watch.clone();
    let (mut open, mut moments) = (true, vec![]);
    match found {
        Err(silence) => watch.paused = Some(pause(tx, url, told, silence)?),
        // It was read before this watch began.
        Ok(reading) if reading.link.checked_at < watch.since => return Ok(()),
        Ok(reading) => {
            let (new, memory) = news(&told.memory, reading);
            open = reading.link.state == PullState::Open;
            // A merge is news for a mochi, whoever did it.
            moments = match reading.link.state {
                PullState::Open => news::moments(&new, &told.memory, reading),
                PullState::Merged => vec![(Moment::Merged, reading.closed_at.clone().unwrap_or_default())],
                PullState::Closed => vec![],
            };
            gather(&mut told.waiting, new, &memory);
            (told.memory, told.failures) = (memory, 0);
            if !open {
                match reading.end(at_work(tx, id, reading.closed_at.as_deref())?) {
                    Some(end) => gather(&mut told.waiting, vec![end], &told.memory),
                    None => told.waiting.clear(),
                }
            }
            let mut seen = reading.seen();
            if let Some(last) = &watch.seen {
                // The moment alone is nothing to tell anybody.
                let at = std::mem::replace(&mut seen.checked_at, last.checked_at);
                if seen != *last {
                    seen.checked_at = at;
                }
            }
            (watch.seen, watch.paused) = (Some(seen), None);
        }
    }
    let after = (told.clone(), watch);
    if !open && after.0.waiting.is_empty() {
        pulls.told.remove(url);
    }
    if !open || after.0 != before.0 {
        pulls.put(tx, id)?;
    }
    if !open || after.1 != before.1 {
        tx.edit(id, |thread: &mut Thread| {
            thread.pull_request_watches.retain_mut(|watch| {
                if watch.url == url {
                    watch.clone_from(&after.1);
                }
                open || watch.url != url
            });
            turns::rest(thread);
        })?;
    }
    if let Ok(reading) = found {
        learn(tx, id, url, reading.link.checked_at, Ok(reading.link.clone()))?;
    }
    tell(tx, id)?;
    triggers::of_pull(tx, id, url, &moments)
}

/// Waits longer after each failure. When it is the pace that GitHub minds, everything waits.
fn pause(tx: &mut Tx, url: &str, told: &mut Told, silence: &Silence) -> Result<Paused> {
    told.failures += 1;
    let until = tx.now + SLOWEST.min(PACE * 2u32.pow(told.failures.min(8)));
    timers::set(tx, &Timer::Pull(url.into()), until)?;
    if silence.reason == PauseReason::RateLimit {
        tx.execute("UPDATE timers SET at = max(at, ?1) WHERE what LIKE '{\"Pull\":%'", [until])?;
    }
    Ok(Paused { reason: silence.reason, until, message: silence.message.clone() })
}

/// Whether the agent worked when a pull request was closed.
fn at_work(db: &Db, thread: ThreadId, closed: Option<&str>) -> Result<bool> {
    let sql = "SELECT count(*) FROM turns WHERE thread = ?1 AND data ->> 'startedAt' <= (unixepoch(?2) + 1) * 1000 \
               AND coalesce(data ->> 'finishedAt', 9e15) >= (unixepoch(?2) - 1) * 1000";
    let Some(closed) = closed else { return Ok(true) };
    Ok(db.one::<u32>(sql, (thread, closed))? > Some(0))
}

/// Wakes the agent of a conversation that is at rest with what its watches found.
pub fn tell(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let row = tx.get::<Thread>(thread)?;
    let mut pulls = Pulls::of(tx, thread)?;
    let is_away = row.archived || row.snoozed_until.is_some() || row.retry.is_some();
    if is_away || pulls.told.values().all(|told| told.waiting.is_empty()) || threads::is_busy(tx, thread)? {
        return Ok(());
    }
    if mochis::holds(tx, thread, mochis::Source::Pulls)? {
        return Ok(());
    }
    let mut updates = vec![];
    for (url, told) in &mut pulls.told {
        if !told.waiting.is_empty() {
            let number = Address::of(url).map_or(0, |address| address.number);
            updates.push((number, url.clone(), std::mem::take(&mut told.waiting)));
        }
    }
    let known = pulls.told.len();
    pulls.told.retain(|url, _| row.pull_request_watches.iter().any(|watch| watch.url == *url));
    let hint = if pulls.told.len() < known { settled::hint(tx, &row, &mut pulls)? } else { None };
    pulls.put(tx, thread)?;
    let (text, label) = news::message(&updates, hint.as_deref());
    turns::go_on(tx, thread, Operation::PullRequest, text, &label)
}
