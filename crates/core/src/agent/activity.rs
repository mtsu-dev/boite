//! What the page of activity lists, which the app derives from the same rows: what the user decides, a failure until it
//! is read, and what an agent put in Done. A turn that only ended is no news.

use crate::{asks, error::Result, projects, store::View};
use api::{
    ThreadId, Time,
    agent::InboxRow,
    threads::{BackgroundWait, Thread, ThreadStatus},
};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

/// How a conversation stands, those that come first in front.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum State {
    Asks,
    Failed,
    Works,
    Done,
    Rests,
}

/// For what it left running, which wakes it.
fn is_waiting(thread: &Thread) -> bool {
    matches!(thread.background_wait, Some(BackgroundWait::Waiting { .. }))
}

/// Whether the page has it at all: not a salon, which nobody works in, nor what is put off until later.
fn is_fed(thread: &Thread) -> bool {
    !thread.incognito && thread.council_id.is_none() && thread.snoozed_until.is_none()
}

/// What a conversation or its subagents hold for the user.
#[derive(Default)]
struct Feed {
    /// The first thing it asks for, and since when.
    asked: HashMap<ThreadId, (&'static str, Time)>,
    /// Those with a subagent that asks.
    helper_asks: HashSet<ThreadId>,
    /// Those with a subagent at work.
    helper_works: HashSet<ThreadId>,
}

impl Feed {
    fn read(view: &View, threads: &[Thread]) -> Result<Self> {
        let mut feed = Self::default();
        for asked in asks::questions(view, None)? {
            feed.asked.entry(asked.thread_id).or_insert(("question", asked.created_at));
        }
        for asked in asks::permissions(view, None)? {
            feed.asked.entry(asked.thread_id).or_insert(("permission", asked.created_at));
        }
        for thread in threads {
            let Some(parent) = thread.parent_thread_id else { continue };
            if thread.open_questions > 0 || thread.status == ThreadStatus::Waiting {
                feed.helper_asks.insert(parent);
            }
            let is_over = matches!(thread.status, ThreadStatus::Idle | ThreadStatus::Error);
            if !is_over || is_waiting(thread) {
                feed.helper_works.insert(parent);
            }
        }
        Ok(feed)
    }

    fn state(&self, thread: &Thread) -> State {
        let Thread { id, status, unread, .. } = thread;
        let helper_works = || {
            self.helper_works.contains(id) || thread.remote_subagents.as_ref().is_some_and(|working| working.count > 0)
        };
        let was_cut = matches!(thread.background_wait, Some(BackgroundWait::Interrupted { .. }));
        let waits = || {
            is_waiting(thread)
                || thread.background_work.as_ref().is_some_and(|work| !work.kinds.is_empty())
                || !thread.pull_request_watches.is_empty()
        };
        match status {
            _ if thread.open_questions > 0 => State::Asks,
            ThreadStatus::Waiting => State::Asks,
            ThreadStatus::Error => State::Failed,
            _ if self.asked.contains_key(id) || self.helper_asks.contains(id) => State::Asks,
            ThreadStatus::Running | ThreadStatus::Queued => State::Works,
            ThreadStatus::Idle if helper_works() => State::Works,
            // Its own row says that it was stopped.
            ThreadStatus::Idle if *unread && was_cut => State::Rests,
            ThreadStatus::Idle if waits() => State::Works,
            ThreadStatus::Idle if *unread => State::Done,
            ThreadStatus::Idle => State::Rests,
        }
    }

    /// Its state, if that is for the user to see.
    fn listed(&self, thread: &Thread) -> Option<State> {
        Some(self.state(thread)).filter(|state| match state {
            State::Asks => true,
            State::Failed => thread.unread,
            State::Done => thread.agent_done_at.is_some(),
            State::Works | State::Rests => false,
        })
    }

    fn kind(&self, thread: &Thread, state: State) -> &'static str {
        match state {
            State::Asks => self.asked.get(&thread.id).map_or("question", |(kind, _)| kind),
            State::Failed => "failed",
            State::Works | State::Done | State::Rests => "done",
        }
    }
}

/// One event: the conversation that leads it, and the subagents that share it.
struct Event<'a> {
    lead: &'a Thread,
    helpers: Vec<&'a Thread>,
    kind: &'static str,
    state: State,
}

pub fn inbox(view: &View) -> Result<Vec<InboxRow>> {
    let threads = view.rows::<Thread>("WHERE NOT archived ORDER BY updated DESC", [])?;
    let feed = Feed::read(view, &threads)?;
    let mut rows = vec![];
    for Event { lead, helpers, kind, state } in events(&feed, &threads) {
        for (thread, nested) in [(lead, false)].into_iter().chain(helpers.into_iter().map(|helper| (helper, true))) {
            let asked = feed.asked.get(&thread.id).filter(|_| state == State::Asks);
            rows.push(InboxRow {
                thread_id: thread.id,
                title: thread.title.clone(),
                project: projects::of(view, thread)?.map(|project| project.name),
                kind: kind.into(),
                section: if state <= State::Failed { "needs" } else { "updates" }.into(),
                nested,
                at: asked.map_or(thread.updated_at, |(_, since)| *since),
            });
        }
    }
    Ok(rows)
}

fn events<'a>(feed: &Feed, threads: &'a [Thread]) -> Vec<Event<'a>> {
    let fed: HashMap<_, _> = threads.iter().filter(|thread| is_fed(thread)).map(|thread| (thread.id, thread)).collect();
    // A mochi is there for what it asks itself, never for how its last turn went.
    let is_in = |thread: &Thread| thread.agent_session_id.is_none() || feed.asked.contains_key(&thread.id);
    let mut tops: Vec<&Thread> = vec![];
    let mut helpers: HashMap<ThreadId, Vec<&Thread>> = HashMap::new();
    for thread in threads.iter().filter(|thread| is_fed(thread) && is_in(thread)) {
        let Some(listed) = feed.listed(thread) else { continue };
        let above = thread.parent_thread_id.map(|id| fed.get(&id).copied());
        let top = match above {
            // The failure of a subagent is for its parent to deal with, and went with it.
            Some(None) if listed == State::Failed => continue,
            Some(Some(parent)) if is_in(parent) => {
                if listed == State::Failed && feed.state(parent) == State::Works {
                    continue;
                }
                helpers.entry(parent.id).or_default().push(thread);
                parent
            }
            _ => thread,
        };
        if !tops.iter().any(|known| known.id == top.id) {
            tops.push(top);
        }
    }
    let mut events: Vec<_> =
        tops.into_iter().flat_map(|top| shared(feed, top, helpers.remove(&top.id).unwrap_or_default())).collect();
    events.sort_by_key(|event| (event.state, Reverse(event.lead.updated_at)));
    events
}

/// The events of a conversation and its subagents, one for each kind. It leads its own, or the first of theirs.
fn shared<'a>(feed: &Feed, top: &'a Thread, helpers: Vec<&'a Thread>) -> Vec<Event<'a>> {
    let own = feed.listed(top).map(|_| top);
    let mut events: Vec<Event> = vec![];
    for thread in own.into_iter().chain(helpers) {
        let Some(state) = feed.listed(thread) else { continue };
        let kind = feed.kind(thread, state);
        if let Some(event) = events.iter_mut().find(|event| event.kind == kind) {
            event.helpers.push(thread);
        } else if events.is_empty() && own.is_none() {
            events.push(Event { lead: top, helpers: vec![thread], kind, state });
        } else {
            events.push(Event { lead: thread, helpers: vec![], kind, state });
        }
    }
    events
}
