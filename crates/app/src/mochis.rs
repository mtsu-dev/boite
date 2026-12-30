//! The mochis: how each stands, and what can be done with it. `sidebar/mochis.rs` lists them above the projects.

pub mod afresh;
pub mod approval;
mod builtin;
pub mod card;
pub mod chats;
pub mod face;
pub mod first;
pub mod hand;
pub mod head;
pub mod merge;
pub mod moves;
pub mod sheet;
pub mod step;

pub use sheet::{Sheet, What, runs};

use crate::{
    app::{Order, Shown, View},
    asks,
    order::State,
    portraits::Portrait,
    store::{News, Store},
    texts::Text,
};
use api::{
    MochiId, ThreadId, Time,
    mochis::{Get, MochiParams, NextWake, Open, Profile, Snapshot, Standing, State as Stands, Status},
};

pub const MOCHIS: Text = Text("Mochis", "Mochis");

#[derive(Clone)]
pub struct Mochi {
    pub id: MochiId,
    pub name: String,
    pub thread: Option<ThreadId>,
    pub state: State,
    /// Nothing wakes it.
    asleep: bool,
    /// What it does, or why it cannot.
    doing: Option<String>,
    wake: Option<NextWake>,
    pub unread: u32,
    /// When it last spoke, and the beginning of that.
    last: Option<(Time, String)>,
    pub portrait: Portrait,
    /// It comes with Boite.
    builtin: bool,
    pub pinned: bool,
    pub since: Time,
}

/// The mochi whose conversation is in view, with what is known of all of them.
#[derive(Clone, Copy)]
pub struct Here<'a> {
    pub known: &'a Snapshot,
    pub profile: &'a Profile,
    pub status: Option<&'a Status>,
    pub thread: ThreadId,
}

impl<'a> View<'a> {
    pub fn mochi(&self) -> Option<Here<'a>> {
        let Shown::Thread(thread) = self.shown else {
            return None;
        };
        Here::of(self.store, thread)
    }
}

impl<'a> Here<'a> {
    pub fn of(store: &'a Store, thread: ThreadId) -> Option<Self> {
        let known = store.facts.known::<Get>()?;
        let session = known.sessions.iter().find(|session| session.thread_id == thread)?;
        let profile = known.profiles.iter().find(|profile| profile.id == session.agent_id)?;
        let status = known.status.iter().find(|status| status.agent_id == profile.id);
        Some(Self { known, profile, status, thread })
    }

    /// The step that its turn is on, in a few words.
    pub fn step(&self, view: &View) -> Option<String> {
        let progress = view.store.thread(self.thread).and_then(|thread| thread.progress.as_ref());
        step::said(view.set.words, progress, self.status.and_then(|status| status.activity.as_deref()))
    }

    /// It wakes by itself.
    pub fn is_up(&self) -> bool {
        self.profile.own.status == Standing::Active
    }
}

/// Those that are not put away: the ones with a pin, then the oldest.
pub fn of(known: &Snapshot) -> Vec<Mochi> {
    all(known, false)
}

/// Those that are, or the others.
fn all(known: &Snapshot, away: bool) -> Vec<Mochi> {
    let mut profiles: Vec<_> = known.profiles.iter().collect();
    profiles.retain(|profile| (profile.own.status == Standing::Archived) == away);
    profiles.sort_by_key(|profile| (profile.own.pinned != Some(true), profile.created_at));
    let mochi = |profile: &Profile| {
        let status = known.status.iter().find(|status| status.agent_id == profile.id);
        let state = status.map_or(State::Rests, |status| match status.state {
            Stands::Working => State::Works,
            Stands::Queued => State::Queued,
            Stands::Waiting => State::Waits,
            Stands::Error => State::Failed,
            Stands::Idle | Stands::Paused | Stands::Archived if status.unread > 0 => State::New,
            Stands::Idle | Stands::Paused | Stands::Archived => State::Rests,
        });
        Mochi {
            id: profile.id,
            thread: status.and_then(|status| status.thread_id),
            state,
            asleep: status.is_some_and(|status| status.state == Stands::Paused),
            portrait: Portrait::of(profile.id, &profile.own.name, &profile.own.avatar),
            name: profile.own.name.clone(),
            doing: status.and_then(|status| {
                let problem = status.problem.clone().filter(|_| state != State::Works);
                problem.or_else(|| status.activity.clone())
            }),
            // One that is paused has its routines, and none of them wakes it.
            wake: status.filter(|_| profile.own.status == Standing::Active).and_then(|status| status.next_wake.clone()),
            unread: status.map_or(0, |status| status.unread),
            last: status.and_then(|status| status.last.as_ref()).map(|last| (last.at, chats::preview(&last.text))),
            builtin: profile.builtin.is_some(),
            pinned: profile.own.pinned == Some(true),
            since: profile.created_at,
        }
    };
    profiles.into_iter().map(mochi).collect()
}

/// Goes to its conversation, which the core finds or makes.
pub fn meet(agent_id: MochiId) -> Order {
    Order::ask::<Open>(MochiParams { agent_id }, |opened| News::Met(opened.thread_id, None))
}

/// Its name, how it stands, what it does or asks, when it wakes, and what it said that nobody read.
fn said(view: &View, mochi: &Mochi) -> Vec<String> {
    let words = view.set.words;
    let asked = mochi.thread.and_then(|thread| view.store.request(thread)).map(|asked| asks::about(words, asked));
    let wake = mochi.wake.as_ref().map(|wake| words.next_wake(wake.at, &wake.label));
    let unread = (mochi.unread > 0).then(|| words.new_replies(mochi.unread));
    let parts = [
        words.state(mochi.state).map(Into::into),
        asked.or_else(|| mochi.doing.as_ref().map(|doing| words.kept(doing))),
        wake,
        unread,
    ];
    let machine = view.machines.tells(view.seat).then(|| view.machines.name(view.seat).to_string());
    [Some(mochi.name.clone())].into_iter().chain(parts).chain([machine]).flatten().collect()
}
