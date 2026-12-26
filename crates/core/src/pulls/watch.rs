//! The pull requests an agent watches. Each is read on a [timer](Timer::Pull), once for all the conversations that
//! watch it, and not at all while none does. What is new waits until the conversation is at rest, and wakes its agent.
//!
//! The watches are in the row of the conversation. What its agent was told is in the document.

use super::{
    Pulls,
    address::Address,
    github,
    links::link,
    reading::Reading,
    silence::{PACE, answered, pause},
    told::{Told, put, take, tell},
};
use crate::{
    App,
    error::{Result, log, refuse},
    policy,
    router::Ctx,
    store::{Db, Document, Tx},
    team,
    timers::{self, Timer},
    turns,
};
use api::{
    ThreadId,
    policy::Rule,
    pulls::{LinkedPullRequest, PullRequestWatch, PullState, WatchParams},
    threads::Thread,
};
use std::time::Duration;

const WATCHES: usize = 10;
/// What people wrote is read again after this, whatever GitHub says of when that last moved.
const REREAD: Duration = Duration::from_secs(30 * 60);
const WATCHERS: &str = "WHERE watching > 0 AND EXISTS \
                        (SELECT 1 FROM json_each(data, '$.pullRequestWatches') WHERE value ->> 'url' = ?1)";

pub async fn watch(ctx: Ctx, WatchParams { thread_id, url }: WatchParams) -> Result<PullRequestWatch> {
    policy::check(Rule::PullRequests)?;
    let pulls = ctx.app.read(|view| {
        may_watch(view, thread_id)?;
        Pulls::of(view, thread_id)
    })?;
    let address = target(&pulls.links, url.as_deref())?;
    let link = link(ctx, thread_id, &address).await?;
    let known = |db: &Db| {
        may_watch(db, thread_id)?;
        let watches = db.get::<Thread>(thread_id)?.pull_request_watches;
        let told = Pulls::of(db, thread_id)?.told;
        let goes_on =
            |watch: &&PullRequestWatch| watch.url == link.url && told.get(&watch.url).is_some_and(|it| !it.over);
        let known = watches.iter().find(goes_on).cloned();
        if known.is_none() && watches.len() >= WATCHES {
            refuse!(
                { "says": "watches-full", "watches": WATCHES },
                "a conversation can watch at most {WATCHES} pull requests"
            );
        }
        Ok(known)
    };
    if let Some(watch) = ctx.app.read(|view| known(view))? {
        return Ok(watch);
    }
    let found = github::read(&address, true).await;
    if let Ok(reading) = &found {
        answered(ctx.app, reading.link.checked_at)?;
        if reading.link.state != PullState::Open {
            let state = if reading.link.state == PullState::Merged { "merged" } else { "closed" };
            refuse!(
                { "says": "pull-over", "number": address.number, "state": state },
                "pull request #{} is {state}; there is nothing to watch",
                address.number
            );
        }
    }
    ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        if let Some(watch) = known(tx)? {
            return Ok(watch);
        }
        let LinkedPullRequest { url, repository, number, .. } = link.clone();
        let mut watch = PullRequestWatch { url, repository, number, since: tx.now, seen: None, paused: None };
        // Its first answer comes later when GitHub gives none now.
        let mut told = Told::since(tx.now);
        let next = tx.now + PACE;
        timers::hasten(tx, &Timer::Pull(watch.url.clone()), next)?;
        tx.edit(thread_id, |thread: &mut Thread| {
            thread.pull_request_watches.retain(|known| known.url != watch.url);
            thread.pull_request_watches.push(watch.clone());
        })?;
        match &found {
            Ok(reading) => (told, watch.seen) = (Told::of(reading), Some(reading.seen())),
            Err(silence) => watch.paused = Some(pause(tx, &watch.url, &mut told, silence)?),
        }
        put(tx, thread_id, watch.clone())?;
        let mut pulls = Pulls::of(tx, thread_id)?;
        pulls.told.insert(watch.url.clone(), told);
        pulls.put(tx, thread_id)?;
        Ok(watch)
    })
}

/// Whether what a watch finds has somebody to tell.
fn may_watch(db: &Db, thread: ThreadId) -> Result<()> {
    if db.get::<Thread>(thread)?.archived {
        refuse!("watching a pull request needs an active conversation");
    }
    if team::answers_once(db, thread)? {
        refuse!("a workflow step or a reviewer cannot watch a pull request: its run reads its one answer");
    }
    Ok(())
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

/// Ends the watches that `which` picks, for a conversation that goes on without them.
pub fn leave(tx: &mut Tx, thread: ThreadId, which: impl Fn(&str) -> bool) -> Result<()> {
    if end(tx, thread, which)? { team::unwatched(tx, thread) } else { Ok(()) }
}

/// Ends the watches that `which` picks, with what they had yet to say. Whether there were any.
pub fn end(tx: &mut Tx, thread: ThreadId, which: impl Fn(&str) -> bool) -> Result<bool> {
    let mut pulls = Pulls::of(tx, thread)?;
    let known = pulls.told.len();
    pulls.told.retain(|url, _| !which(url));
    let is_shown = tx.get::<Thread>(thread)?.pull_request_watches.iter().any(|watch| which(&watch.url));
    if pulls.told.len() == known && !is_shown {
        return Ok(false);
    }
    pulls.put(tx, thread)?;
    tx.edit(thread, |thread: &mut Thread| {
        thread.pull_request_watches.retain(|watch| !which(&watch.url));
        turns::rest(thread);
    })?;
    Ok(true)
}

/// Looks at everything a conversation watches that has just come to this core.
pub fn back(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    for watch in tx.get::<Thread>(thread)?.pull_request_watches {
        timers::hasten(tx, &Timer::Pull(watch.url), tx.now)?;
    }
    super::rested(tx, thread)
}

/// A pull request is to be read again, if somebody still watches it, or somebody can be told of its end.
pub fn due(tx: &mut Tx, url: String) -> Result<()> {
    let mut goes_on = false;
    for thread in tx.rows::<Thread>(WATCHERS, [&url])? {
        match Pulls::of(tx, thread.id)?.told.get(&url) {
            Some(told) if !told.over => goes_on = true,
            Some(_) => tell(tx, thread.id)?,
            None => {}
        }
    }
    if !goes_on {
        return Ok(());
    }
    // Set before it is read: a core that stops meanwhile reads it all the same.
    let next = tx.now + PACE;
    timers::set(tx, &Timer::Pull(url.clone()), next)?;
    tx.then(move |app| {
        host::task::spawn(async move {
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
        let is_new = |told: &Told| {
            told.memory.stamp != reading.stamp
                || told.remarks_at.is_none_or(|at| at + REREAD <= reading.link.checked_at)
        };
        app.read(|view| {
            let watchers = view.rows::<Thread>(WATCHERS, [url])?;
            let known = watchers.iter().map(|thread| Pulls::of(view, thread.id)).collect::<Result<Vec<_>>>()?;
            Ok(known.iter().filter_map(|pulls| pulls.told.get(url)).any(|told| !told.over && is_new(told)))
        })
    };
    if let Ok(reading) = &found
        && has_more(reading)?
    {
        found = github::read(&address, true).await;
    }
    if let Ok(reading) = &found {
        answered(app, reading.link.checked_at)?;
    }
    app.write(|tx| {
        let watchers = tx.rows::<Thread>(WATCHERS, [url])?;
        watchers.into_iter().try_for_each(|thread| take(tx, thread, url, &found))
    })
}
