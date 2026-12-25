//! What an agent is told of the pull requests it watches: all that a burst brought, in one message, once the burst is
//! over and the conversation is at rest.

use super::{
    Pulls,
    address::Address,
    github::Answer,
    links::learn,
    news::{self, Change, Memory, gather, news},
    reading::Reading,
    settled,
    silence::pause,
};
use crate::{
    error::Result,
    mochis::{self, triggers},
    store::{Db, Document, Tx},
    threads,
    timers::{self, Timer},
    turns,
};
use api::{
    ThreadId, Time,
    pulls::{PullRequestWatch, PullState},
    threads::Thread,
    triggers::Moment,
    turns::Operation,
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// How long what is new waits for more of it.
pub const BURST: Duration = Duration::from_secs(20);

/// What an agent was told of a pull request, and what it is still to be told.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Told {
    pub memory: Memory,
    waiting: Vec<Change>,
    /// When the first of it came.
    since: Option<Time>,
    /// When the last reading began, and the last one with what people wrote.
    read_at: Option<Time>,
    pub remarks_at: Option<Time>,
    /// Readings without an answer, since the last one with.
    pub failures: u32,
    /// The pull request is merged or closed. The watch ends when that is told.
    pub over: bool,
}

impl Told {
    /// What an agent knows that has just been shown `reading`.
    pub fn of(reading: &Reading) -> Self {
        let at = Some(reading.link.checked_at);
        Self { memory: Memory::of(reading), read_at: at, remarks_at: at, ..Self::default() }
    }

    /// What it knew in the Boite before this one, and had not been told.
    pub fn before(memory: Memory, waiting: Vec<Change>) -> Self {
        Self { memory, waiting, ..Self::default() }
    }

    /// What it knows when GitHub did not answer: whatever comes from now on is new.
    pub fn since(at: Time) -> Self {
        Self { memory: Memory::since(at), ..Self::default() }
    }

    /// Whether it is told at `now`: the burst is over, and what it left is still so.
    fn is_ready(&self, now: Time) -> bool {
        let is_past = |at: Time| self.since.is_none_or(|since| at >= since + BURST);
        !self.waiting.is_empty() && is_past(now) && (self.over || self.read_at.is_none_or(is_past))
    }

    /// When it has to be looked at for the end of a burst.
    fn looks_at(&self) -> Option<Time> {
        let at = self.since? + BURST;
        (self.over || self.read_at.is_some_and(|read| read < at)).then_some(at)
    }

    /// Takes in what a reading brings. What of it may wake a mochi.
    fn take(&mut self, reading: &Reading, now: Time, at_work: bool) -> Vec<(Moment, String)> {
        let (new, memory) = news(&self.memory, reading);
        // A merge is news for a mochi, whoever did it.
        let moments = match reading.link.state {
            PullState::Open => news::moments(&new, &self.memory, reading),
            PullState::Merged => vec![(Moment::Merged, reading.closed_at.clone().unwrap_or_default())],
            PullState::Closed => vec![],
        };
        gather(&mut self.waiting, new, &memory);
        (self.memory, self.failures) = (memory, 0);
        self.read_at = Some(reading.link.checked_at);
        if reading.remarks.is_some() {
            self.remarks_at = self.read_at;
        }
        if reading.link.state != PullState::Open {
            self.over = true;
            match reading.end(at_work) {
                Some(end) => gather(&mut self.waiting, vec![end], &self.memory),
                None => self.waiting.clear(),
            }
        }
        self.since = if self.waiting.is_empty() { None } else { self.since.or(Some(now)) };
        moments
    }
}

/// What a reading says to one conversation.
pub fn take(tx: &mut Tx, thread: Thread, url: &str, found: &Answer<Reading>) -> Result<()> {
    let id = thread.id;
    let mut pulls = Pulls::of(tx, id)?;
    let Some(told) = pulls.told.get_mut(url).filter(|told| !told.over) else { return Ok(()) };
    let Some(watch) = thread.pull_request_watches.into_iter().find(|watch| watch.url == url) else { return Ok(()) };
    let (before, mut after) = (told.clone(), watch.clone());
    let mut moments = vec![];
    match found {
        Err(silence) => after.paused = Some(pause(tx, url, told, silence)?),
        // It was read before this watch began.
        Ok(reading) if reading.link.checked_at < watch.since => return Ok(()),
        Ok(reading) => {
            let at_work = at_work(tx, id, reading.closed_at.as_deref())?;
            moments = told.take(reading, tx.now, at_work);
            (after.seen, after.paused) = (Some(seen(&watch, reading)), None);
        }
    }
    let ends = told.over && told.waiting.is_empty();
    if let Some(at) = told.looks_at() {
        timers::hasten(tx, &Timer::Pull(url.into()), at)?;
    }
    if ends {
        super::watch::leave(tx, id, |watched| watched == url)?;
    } else {
        if *told != before {
            pulls.put(tx, id)?;
        }
        if after != watch {
            put(tx, id, after)?;
        }
    }
    if let Ok(reading) = found {
        learn(tx, id, url, reading.link.checked_at, Ok(reading.link.clone()))?;
    }
    tell(tx, id)?;
    triggers::of_pull(tx, id, url, &moments)
}

/// What a watch shows. The moment alone is nothing to tell anybody.
fn seen(watch: &PullRequestWatch, reading: &Reading) -> api::pulls::Seen {
    let seen = reading.seen();
    match &watch.seen {
        Some(last) if api::pulls::Seen { checked_at: last.checked_at, ..seen.clone() } == *last => last.clone(),
        _ => seen,
    }
}

pub fn put(tx: &mut Tx, id: ThreadId, watch: PullRequestWatch) -> Result<()> {
    let checks = |watch: &PullRequestWatch| watch.seen.as_ref().map(|seen| seen.checks);
    let mut has_moved = false;
    let change = |thread: &mut Thread| {
        for known in thread.pull_request_watches.iter_mut().filter(|known| known.url == watch.url) {
            has_moved |= checks(known) != checks(&watch);
            known.clone_from(&watch);
        }
    };
    tx.edit(id, change)?;
    // Its link says nothing of its checks.
    if has_moved { mochis::pull_moved(tx, id) } else { Ok(()) }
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
    let now = tx.now;
    let has_some = pulls.told.values().any(|told| told.is_ready(now));
    if !has_some || row.archived || row.retry.is_some() || threads::is_busy(tx, thread)? {
        return Ok(());
    }
    if mochis::holds(tx, thread, mochis::Source::Pulls)? {
        return Ok(());
    }
    let mut updates = vec![];
    for (url, told) in pulls.told.iter_mut().filter(|(_, told)| told.is_ready(now)) {
        let number = Address::of(url).map_or(0, |address| address.number);
        updates.push((number, url.clone(), std::mem::take(&mut told.waiting)));
        told.since = None;
    }
    // An older Boite took the watch off the row as soon as it was over.
    let is_over = |url: &str, told: &Told| {
        told.waiting.is_empty() && (told.over || !row.pull_request_watches.iter().any(|watch| watch.url == url))
    };
    let over: Vec<_> = pulls.told.iter().filter(|(url, told)| is_over(url, told)).map(|(url, _)| url.clone()).collect();
    pulls.told.retain(|url, _| !over.contains(url));
    let hint = if over.is_empty() { None } else { settled::hint(tx, &row, &mut pulls)? };
    pulls.put(tx, thread)?;
    if row.pull_request_watches.iter().any(|watch| over.contains(&watch.url)) {
        tx.edit(thread, |thread: &mut Thread| {
            thread.pull_request_watches.retain(|watch| !over.contains(&watch.url));
            turns::rest(thread);
        })?;
    }
    let (text, label) = news::message(&updates, hint.as_deref(), row.parent_thread_id.is_some());
    turns::go_on(tx, thread, Operation::PullRequest, text, &label)
}
