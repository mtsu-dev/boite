//! Which conversations the list shows, in which card and in what order: the rules of the Svelte interface.

use crate::store::Store;
use api::{
    ProjectId, ThreadId, Time,
    projects::Project,
    threads::{BackgroundKind, BackgroundWait, Thread, ThreadStatus},
};
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, collections::HashMap};

/// What a person chose to see.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Display {
    /// The latest conversations of all projects, without the projects.
    pub recent: bool,
    /// The conversations at work are one line of their project.
    pub group_working: bool,
    /// The projects where nothing goes on are one line at the end.
    pub group_idle: bool,
    /// The conversations that are done are shown too.
    pub done: bool,
    /// The projects stand as the person ordered them, not by what goes on in them.
    pub own_order: bool,
    /// They stand in the categories the person put them in. The list says so: this is not what a person chose.
    #[serde(skip)]
    pub categories: bool,
}

/// How a conversation stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// On the person.
    Waits,
    Failed,
    /// What was to wake its agent ended without a word.
    Stopped,
    Works,
    /// Its turn is over, and something it goes on from is not.
    Awaits(Awaited),
    Queued,
    /// It ended, and nobody looked.
    New,
    Rests,
}

/// What a conversation whose turn is over goes on from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Awaited {
    Crew,
    Monitor,
    Checks,
    Shell,
    Agent,
    Workflow,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub thread: ThreadId,
    pub state: State,
    /// Since when, for what counts its time.
    pub since: Option<Time>,
    /// How many of its subagents are at work, and how many of them wait for the person.
    pub crew: usize,
    pub asking: usize,
}

/// A project and its conversations, or what comes from all of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub project: Option<ProjectId>,
    /// The category it is in, among those there are.
    pub category: Option<String>,
    pub rows: Vec<Row>,
    /// Those a person put away, the ones that were done first.
    pub done: Vec<Row>,
    pub archived: Vec<Row>,
}

#[derive(Default)]
pub struct Listing {
    pub cards: Vec<Card>,
    /// Those where nothing goes on, when they are one line.
    pub idle: Vec<Card>,
    /// The subagents of each conversation, those at work first.
    pub crews: HashMap<ThreadId, Vec<Row>>,
}

/// When the person last spoke in a conversation. `updated_at` moves with every event: rows would jump.
pub fn spoken(thread: &Thread) -> Time {
    thread.last_user_message_at.unwrap_or(thread.created_at)
}

/// How a conversation stands by itself, and since when: its subagents are not counted.
pub fn state(thread: &Thread) -> (State, Option<Time>) {
    let asks = thread.open_questions > 0;
    match thread.status {
        ThreadStatus::Waiting => (State::Waits, None),
        ThreadStatus::Idle | ThreadStatus::Queued | ThreadStatus::Running | ThreadStatus::Error if asks => {
            (State::Waits, None)
        }
        ThreadStatus::Running => (State::Works, thread.running_since),
        ThreadStatus::Queued => (State::Queued, None),
        ThreadStatus::Error => (State::Failed, None),
        ThreadStatus::Idle => idle(thread),
    }
}

fn idle(thread: &Thread) -> (State, Option<Time>) {
    let wait = match &thread.background_wait {
        Some(BackgroundWait::Interrupted { .. }) => return (State::Stopped, None),
        Some(BackgroundWait::Waiting { since, .. }) => Some(*since),
        None => None,
    };
    let kinds = thread.background_work.as_ref().map_or(&[][..], |work| &work.kinds);
    let has = |kind| kinds.contains(&kind);
    let what = match kinds {
        [] => wait.map(|_| Awaited::Other),
        _ if kinds.iter().all(|kind| *kind == BackgroundKind::Monitor) => Some(Awaited::Monitor),
        _ if has(BackgroundKind::Workflow) => Some(Awaited::Workflow),
        _ if has(BackgroundKind::Agent) => Some(Awaited::Agent),
        _ if has(BackgroundKind::Shell) => Some(Awaited::Shell),
        _ => Some(Awaited::Other),
    };
    if let Some(what) = what {
        let since = thread.background_work.as_ref().map(|work| work.since).or(wait);
        return (State::Awaits(what), since);
    }
    match thread.pull_request_watches.iter().map(|watch| watch.since).min() {
        Some(since) => (State::Awaits(Awaited::Checks), Some(since)),
        None if thread.unread => (State::New, None),
        None => (State::Rests, None),
    }
}

impl Row {
    /// How a conversation stands, with what its subagents make of it.
    fn of(thread: &Thread, crew: &[Self]) -> Self {
        let at_work: Vec<_> = crew.iter().filter(|row| row.state.is_busy()).collect();
        let asking = crew.iter().filter(|row| row.state == State::Waits).count().max(thread.subagent_questions.len());
        let (state, since) = match state(thread) {
            _ if thread.archived => (State::Rests, None),
            (state, _) if asking > 0 && state != State::Failed => (State::Waits, None),
            (State::Awaits(_) | State::Stopped | State::New | State::Rests, _) if !at_work.is_empty() => {
                (State::Awaits(Awaited::Crew), at_work.iter().filter_map(|row| row.since).min())
            }
            own => own,
        };
        Self { thread: thread.id, state, since, crew: at_work.len(), asking }
    }

    /// The same for a conversation alone, outside of the list.
    pub fn one(store: &Store, thread: &Thread) -> Self {
        let own = store.threads.iter().filter(|other| other.parent_thread_id == Some(thread.id) && !other.archived);
        Self::of(thread, &own.map(|other| Self::of(other, &[])).collect::<Vec<_>>())
    }

    /// Whether it says more than its name and how it stands, on a second line.
    pub fn is_tall(&self, store: &Store) -> bool {
        self.crew > 0 || self.asking > 0 || store.pull(self.thread).is_some()
    }
}

impl State {
    /// What needs the person is above what works, which is above the rest.
    fn rank(self) -> u8 {
        match self {
            Self::Waits => 0,
            Self::Failed | Self::Stopped => 1,
            Self::Works | Self::Awaits(_) | Self::Queued => 2,
            Self::New | Self::Rests => 3,
        }
    }

    pub fn is_busy(self) -> bool {
        self.rank() == 2
    }

    /// Whether the person is to look at it before anything else goes on.
    pub fn needs(self) -> bool {
        matches!(self, Self::Waits | Self::Failed)
    }
}

impl Listing {
    pub fn of(store: &Store, display: Display) -> Self {
        let crews = crews(store);
        let row = |thread: &Thread| Row::of(thread, crews.get(&thread.id).map_or(&[], |crew| crew));
        let now = Time::now();
        let mut threads: Vec<_> = store
            .threads
            .iter()
            .filter(|thread| thread.parent_thread_id.is_none() && !thread.incognito && !is_asleep(thread, now))
            .map(|thread| (thread, row(thread)))
            .collect();
        threads.sort_by_cached_key(|(thread, row)| {
            let rank = if display.recent { 0 } else { row.state.rank() };
            (!thread.pinned, rank, Reverse(spoken(thread)))
        });
        // Those that are done come after all others.
        let listed = |within: &dyn Fn(&Thread) -> bool| -> Vec<Row> {
            let known = threads.iter().filter(|(thread, _)| within(thread));
            let (away, mut rows): (Vec<&(&Thread, Row)>, Vec<_>) = known.partition(|(thread, _)| thread.archived);
            rows.extend(away.into_iter().filter(|(thread, _)| display.done && thread.done_at.is_some()));
            rows.into_iter().map(|(_, row)| *row).collect()
        };
        if display.recent {
            let known = |thread: &Thread| thread.project_id.is_some_and(|id| store.project(id).is_some());
            let cards = vec![Card { rows: listed(&known), ..Card::default() }];
            return Self { cards, idle: Vec::new(), crews };
        }
        let mut projects: Vec<_> = store.projects.iter().filter(|project| project.archived != Some(true)).collect();
        projects.sort_by_cached_key(|project| Reverse(lively(project, &threads)));
        let cards = projects.into_iter().map(|project| {
            let own = |thread: &Thread| thread.project_id == Some(project.id);
            let mut away: Vec<_> = threads.iter().filter(|(thread, _)| thread.archived && own(thread)).collect();
            away.sort_by_key(|(thread, _)| Reverse(thread.done_at.or(thread.archived_at)));
            let (done, archived): (Vec<_>, Vec<_>) = away.into_iter().partition(|(thread, _)| thread.done_at.is_some());
            let rows = |list: Vec<&(&Thread, Row)>| list.into_iter().map(|(_, row)| *row).collect();
            let known = |id: &String| store.categories.iter().any(|category| category.id == *id);
            let category = project.category.clone().filter(|id| display.categories && known(id));
            Card { project: Some(project.id), category, rows: listed(&own), done: rows(done), archived: rows(archived) }
        });
        let is_idle = |card: &Card| card.rows.iter().all(|row| matches!(row.state, State::Rests));
        let (idle, cards) = cards.partition(|card| display.group_idle && is_idle(card));
        Self { cards, idle, crews }
    }

    /// The projects in this order, by category when they are in some. One that is not in it comes last.
    pub fn sort(&mut self, order: &[ProjectId], store: &Store) {
        let place = |card: &Card| {
            let category = store.categories.iter().position(|category| Some(&category.id) == card.category.as_ref());
            let project = order.iter().position(|id| Some(*id) == card.project);
            (category.unwrap_or(usize::MAX), project.unwrap_or(order.len()))
        };
        self.cards.sort_by_key(place);
        self.idle.sort_by_key(place);
    }

    /// The same news in the places of `before`: a row does not move from under the pointer. What is new comes last.
    pub fn held(mut self, before: &Self) -> Self {
        let cards = |list: &Self| list.cards.iter().chain(&list.idle).map(|card| card.project).collect::<Vec<_>>();
        let places = cards(before);
        let place = |id: &Option<ProjectId>| places.iter().position(|known| known == id).unwrap_or(places.len());
        self.cards.sort_by_key(|card| place(&card.project));
        for card in &mut self.cards {
            let Some(known) = before.cards.iter().find(|known| known.project == card.project) else {
                continue;
            };
            let place = |row: &Row| known.rows.iter().position(|old| old.thread == row.thread);
            card.rows.sort_by_key(|row| place(row).unwrap_or(known.rows.len()));
        }
        self
    }
}

/// The subagents of each conversation: those of what the person last asked for, and those still at work.
fn crews(store: &Store) -> HashMap<ThreadId, Vec<Row>> {
    let known: HashMap<_, _> = store.threads.iter().map(|thread| (thread.id, thread)).collect();
    let mut crews = HashMap::<ThreadId, Vec<Row>>::new();
    for thread in store.threads.iter().filter(|thread| !thread.archived) {
        let Some(parent) = thread.parent_thread_id.and_then(|parent| known.get(&parent)) else {
            continue;
        };
        let row = Row::of(thread, &[]);
        if row.state.is_busy() || row.state.needs() || thread.created_at >= spoken(parent) {
            crews.entry(parent.id).or_default().push(row);
        }
    }
    crews.values_mut().for_each(|crew| crew.sort_by_key(|row| (row.state.rank() != 2, row.state.rank())));
    crews
}

fn is_asleep(thread: &Thread, now: Time) -> bool {
    thread.snoozed_until.is_some_and(|until| until.0 > now.0)
}

/// When something last went on in a project, then when it was added.
fn lively(project: &Project, threads: &[(&Thread, Row)]) -> (Time, Time) {
    let own = threads.iter().filter(|(thread, _)| thread.project_id == Some(project.id) && !thread.archived);
    let last = own.map(|(thread, _)| spoken(thread)).chain(project.archived_activity_at).max();
    (last.unwrap_or_default(), project.created_at)
}
