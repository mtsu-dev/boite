//! What the chat apps of this computer show of the work here, on the profile of the person: made of what the store
//! knows, told to the core when a word of it changes, and shown the same on the page of the settings.

mod card;
mod said;

pub use card::card;

use crate::{
    link::Link,
    order::{self, Row},
    pages::usage::sums::{self, edges},
    store::{News, Store},
};
use api::{
    Time,
    presence::{Activity, Set, SetParams, Status},
    usage::{History, HistoryParams, Past},
    whips::{Stats, StatsParams, Tally},
};
use egui::Context;
use said::{Counts, Work};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// Turns that end together are asked about once.
const SETTLES: Duration = Duration::from_millis(1500);

/// What a person lets their friends see beside how many agents work.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shares {
    pub projects: bool,
    pub whips: bool,
}

/// What the core answered.
pub enum Heard {
    /// Which chat apps show it from now on.
    Shown(Status),
    /// The same, as it was when this window asked, or that it shows from this window to none.
    Asked(Option<Status>),
    /// What was spent today, and how many times the Whip cracked, asked under this number.
    Tokens(u64, Option<u64>),
    Whips(u64, Option<u64>),
}

#[derive(Default)]
pub struct Presence {
    /// What they were told last, as they show it.
    pub told: Option<Activity>,
    /// Nothing before the first answer.
    pub status: Option<Option<Status>>,
    /// The core said which apps show it since it was asked: that is newer than the answer, which can come after it.
    is_newer: bool,
    counts: Counts,
    shares: Shares,
    work: Vec<Work>,
    /// What of the store of each machine the work was read from.
    seen: Option<Vec<(u64, usize)>>,
    /// Something it is made of changed since it was told.
    is_old: bool,
    /// The timer begins with the work, and no sooner than this window did.
    opened: Option<Time>,
    reads: Option<Instant>,
    /// The last question about the counts, what the machines answered to it so far, and when their day is over.
    asked: u64,
    tokens: Sum,
    whips: Sum,
    ends: Option<Time>,
}

/// A count of all the machines, once each of them answered. Nothing when none of them knows.
#[derive(Default)]
struct Sum {
    left: usize,
    total: Option<u64>,
}

impl Sum {
    const fn of(machines: usize) -> Self {
        Self { left: machines, total: None }
    }

    /// The count, when this was the last answer.
    fn add(&mut self, count: Option<u64>) -> Option<Option<u64>> {
        self.left = self.left.saturating_sub(1);
        self.total = count.map(|count| self.total.unwrap_or_default() + count).or(self.total);
        (self.left == 0).then_some(self.total)
    }
}

/// The conversations at work as the foot of the list counts them, then their subagents. A private one, or one that
/// works for it, is none of them.
fn work(store: &Store) -> Vec<Work> {
    let crews = order::crews(store);
    let crew = |id| crews.get(&id).map_or(&[][..], |crew| crew);
    let project = |thread: &api::threads::Thread| thread.project_id.and_then(|id| store.project(id));
    let mochis = |id| store.mochis.iter().any(|mochi| mochi.thread == Some(id) && mochi.state.is_busy());
    let is_shown = |thread: &&api::threads::Thread| {
        !thread.archived && !thread.is_private() && project(thread).is_none_or(|project| project.archived != Some(true))
    };
    let works = |thread: &api::threads::Thread| match thread.parent_thread_id {
        Some(_) => !thread.parent_is_bot && order::state(thread).0.is_busy(),
        None => mochis(thread.id) || Row::of(thread, crew(thread.id)).state.is_busy(),
    };
    let all = store.threads.iter().filter(is_shown).filter(|thread| works(thread));
    all.map(|thread| Work {
        project: project(thread).map(|project| project.name.clone()),
        is_child: thread.parent_thread_id.is_some(),
        at: thread.running_since.or(thread.request_since).unwrap_or(thread.updated_at),
    })
    .collect()
}

/// What was spent, without the conversations that nobody is told of.
fn spent(past: &Past) -> u64 {
    let all: u64 = past.rows.iter().map(|row| sums::tokens(&row.usage)).sum();
    all.saturating_sub(sums::tokens(&past.incognito))
}

impl Presence {
    /// The core of this computer is another one, or was away: what it was told went with the window's way to it.
    pub fn again(&mut self) {
        (self.told, self.seen) = (None, None);
    }

    pub fn hear(&mut self, heard: Heard) {
        self.is_old = true;
        match heard {
            Heard::Shown(status) => (self.status, self.is_newer) = (self.told.as_ref().map(|_| Some(status)), true),
            Heard::Asked(Some(_)) if self.is_newer => {}
            Heard::Asked(status) => self.status = self.told.as_ref().map(|_| status),
            Heard::Tokens(asked, tokens) if asked == self.asked => {
                self.counts.tokens = self.tokens.add(tokens).unwrap_or(self.counts.tokens);
            }
            Heard::Whips(asked, whips) if asked == self.asked => {
                self.counts.whips = self.whips.add(whips).unwrap_or(self.counts.whips);
            }
            Heard::Tokens(..) | Heard::Whips(..) => {}
        }
    }

    /// The Whip cracked here. It counts at once, and what the core has of it is read a little later.
    pub fn cracks(&mut self) {
        self.counts.whips = Some(self.counts.whips.unwrap_or_default() + 1);
        self.asked += 1;
        self.is_old = true;
        self.reads = Some(Instant::now() + SETTLES);
    }

    /// Tells the core of this computer what changed on all the machines that answer, while it is on.
    pub fn tend(
        &mut self,
        ctx: &Context,
        (link, is_there): (&Link, bool),
        all: &[(&Link, &Store)],
        shares: Option<&Shares>,
    ) {
        let Some(shares) = shares.filter(|_| is_there) else {
            if self.told.take().is_some() && is_there {
                link.try_ask::<Set>(SetParams { activity: None }, |_| News::Done);
            }
            (self.status, self.seen, self.counts.since) = (None, None, None);
            return;
        };
        self.work(all);
        self.read(ctx, all);
        if self.shares != *shares {
            (self.shares, self.is_old) = (shares.clone(), true);
        }
        if !std::mem::take(&mut self.is_old) {
            return;
        }
        let activity = said::activity(&self.work, shares, &self.counts);
        if self.told.as_ref() != Some(&activity) {
            (self.told, self.is_newer) = (Some(activity.clone()), false);
            let status = |answer: Result<Status, _>| News::Presence(Heard::Asked(answer.ok()));
            link.try_ask::<Set>(SetParams { activity: Some(activity) }, status);
        }
    }

    /// Reads what works when a list of a store changed, or a machine came or went.
    fn work(&mut self, all: &[(&Link, &Store)]) {
        let opened = *self.opened.get_or_insert_with(Time::now);
        let busy = |store: &Store| store.mochis.iter().filter(|mochi| mochi.state.is_busy()).count();
        let is_same =
            |seen: &Vec<_>| seen.iter().copied().eq(all.iter().map(|(_, store)| (store.version, busy(store))));
        if self.seen.as_ref().is_some_and(is_same) {
            return;
        }
        let before = self.seen.replace(all.iter().map(|(_, store)| (store.version, busy(store))).collect());
        let work: Vec<_> = all.iter().flat_map(|(_, store)| work(store)).collect();
        if before.as_ref().map(Vec::len) != Some(all.len()) || work != self.work {
            let settles = if before.is_some() { SETTLES } else { Duration::ZERO };
            (self.reads, self.is_old) = (Some(Instant::now() + settles), true);
        }
        let began = work.iter().map(|one| one.at).min().map(|at| at.max(opened));
        // One that ended does not turn back the timer of those that go on.
        self.counts.since = began.map(|began| self.counts.since.unwrap_or(began));
        self.work = work;
    }

    /// Asks for the counts of the day once some work began or ended, and when the day did.
    fn read(&mut self, ctx: &Context, all: &[(&Link, &Store)]) {
        if self.ends.is_some_and(|ends| ends <= Time::now()) {
            (self.reads, self.ends) = (Some(Instant::now()), None);
        }
        if let Some(at) = self.reads {
            let left = at.saturating_duration_since(Instant::now());
            if !left.is_zero() {
                return ctx.request_repaint_after(left);
            }
            self.reads = None;
            self.asked += 1;
            let (asked, edges) = (self.asked, edges(1));
            self.ends = edges.last().copied();
            (self.tokens, self.whips) = (Sum::of(all.len()), Sum::of(all.len()));
            for (link, _) in all {
                let params = HistoryParams { edges: edges.clone(), provider_id: None, project_id: None };
                link.try_ask::<History>(params, move |past: Result<Past, _>| {
                    News::Presence(Heard::Tokens(asked, past.ok().as_ref().map(spent)))
                });
                link.try_ask::<Stats>(StatsParams { edges: edges.clone() }, move |tally: Result<Tally, _>| {
                    News::Presence(Heard::Whips(asked, tally.ok().map(|tally| tally.total)))
                });
            }
        }
        self.ends.into_iter().for_each(|ends| ctx.request_repaint_after(ends.from_now()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::presence::Target;

    #[test]
    fn an_app_that_answers_first_is_not_forgotten() {
        let activity = said::activity(&[], &Shares::default(), &Counts::default());
        let mut presence = Presence { told: Some(activity), ..Presence::default() };
        let robin = Target { socket: "discord-ipc-0".into(), user: Some("robin".into()) };
        let shown = Status { active: true, targets: vec![robin] };
        presence.hear(Heard::Shown(shown.clone()));
        presence.hear(Heard::Asked(Some(Status { active: true, targets: vec![] })));
        assert_eq!(presence.status, Some(Some(shown)));
        presence.hear(Heard::Asked(None));
        assert_eq!(presence.status, Some(None), "it shows from this window to none");
    }
}
