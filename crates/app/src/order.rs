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
    /// The one project whose conversations are shown when they are listed without their projects.
    pub only: Option<ProjectId>,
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
    /// Something came since the person last looked.
    pub unread: bool,
    /// Since when, for what counts its time.
    pub since: Option<Time>,
    /// How many of its subagents are at work, and how many of them wait for the person.
    pub crew: usize,
    pub asking: usize,
}

/// A part of the list that one line folds, at its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// The conversations at work, when they are listed without their projects.
    Working,
    /// Those that were put off.
    Asleep,
    /// Those that were archived, when they are listed without their projects.
    Archived,
    /// The projects where nothing goes on.
    Idle,
    /// The projects that were archived.
    Shelf,
}

/// A project and its conversations, or what comes from all of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub project: Option<ProjectId>,
    /// The part of the list that it is, when it is no project.
    pub part: Option<Part>,
    /// Where another day begins among the rows, with a time of it, when they are listed by day.
    pub days: Vec<(usize, Time)>,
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
    /// The parts that are conversations of any project.
    pub parts: Vec<Card>,
    pub shelf: Vec<ProjectId>,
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

/// The one rule of what waits for the person, for every count of the window: what asks them something, and a failure
/// until they read it.
fn waits(state: State, unread: bool) -> bool {
    state == State::Waits || (state == State::Failed && unread)
}

/// The same for a conversation by itself.
pub fn needs(thread: &Thread) -> bool {
    waits(state(thread).0, thread.unread)
}

/// Whether the title of the window counts it: it waits for the person, or ended and nobody looked.
pub fn calls(thread: &Thread) -> bool {
    !thread.archived && (thread.unread || needs(thread))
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
        Self { thread: thread.id, state, unread: thread.unread, since, crew: at_work.len(), asking }
    }

    /// The same for a conversation alone, outside of the list.
    pub fn one(store: &Store, thread: &Thread) -> Self {
        let own = store.threads.iter().filter(|other| other.parent_thread_id == Some(thread.id) && !other.archived);
        Self::of(thread, &own.map(|other| Self::of(other, &[])).collect::<Vec<_>>())
    }

    /// Whether it waits for the person.
    pub fn needs(&self) -> bool {
        waits(self.state, self.unread)
    }

    /// Whether it is news of what ended, which goes once it is read.
    pub fn is_news(&self) -> bool {
        self.unread && matches!(self.state, State::Failed | State::Stopped | State::New)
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

    /// Whether it stands out from the rest, read or not.
    pub fn stands_out(self) -> bool {
        matches!(self, Self::Waits | Self::Failed)
    }
}

impl Display {
    /// The one project that alone is listed, unless it is gone.
    pub fn only(&self, store: &Store) -> Option<ProjectId> {
        self.only.filter(|id| store.project(*id).is_some())
    }
}

impl Listing {
    pub fn of(store: &Store, mut display: Display) -> Self {
        display.only = display.only(store);
        let crews = crews(store);
        let row = |thread: &Thread| Row::of(thread, crews.get(&thread.id).map_or(&[], |crew| crew));
        let now = Time::now();
        let mut threads: Vec<_> = store
            .threads
            .iter()
            .filter(|thread| {
                thread.parent_thread_id.is_none() && !thread.incognito && asleep_until(thread, now).is_none()
            })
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
        let asleep = Card { part: Some(Part::Asleep), rows: asleep(store, display, now), ..Card::default() };
        let shelf = shelf(store);
        if display.recent {
            let known = |thread: &Thread| is_known(store, display, thread);
            let mut card = Card { rows: listed(&known), ..Card::default() };
            let works = |row: &mut Row| display.group_working && row.state.is_busy();
            let working = card.rows.extract_if(.., works).collect();
            let away = |(thread, _): &&(&Thread, Row)| thread.archived && thread.done_at.is_none() && known(thread);
            let mut away: Vec<_> = threads.iter().filter(away).collect();
            away.sort_by_key(|(thread, _)| Reverse(thread.archived_at));
            let part = |part, rows| Card { part: Some(part), rows, ..Card::default() };
            let away = away.into_iter().map(|(_, row)| *row).collect();
            let parts = vec![part(Part::Working, working), asleep, part(Part::Archived, away)];
            return Self { cards: vec![card], idle: Vec::new(), parts, shelf, crews };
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
            let (done, archived) = (rows(done), rows(archived));
            Card { project: Some(project.id), category, rows: listed(&own), done, archived, ..Card::default() }
        });
        let is_idle = |card: &Card| card.rows.iter().all(|row| matches!(row.state, State::Rests));
        let (idle, cards) = cards.partition(|card| display.group_idle && is_idle(card));
        Self { cards, idle, parts: vec![asleep], shelf, crews }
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
        // A project that comes to rest waits for the pointer to go before it is folded.
        let was = |card: &mut Card| before.cards.iter().any(|known| known.project == card.project);
        let rests: Vec<_> = self.idle.extract_if(.., was).collect();
        self.cards.extend(rests);
        for (cards, old) in
            [(&mut self.cards, &before.cards), (&mut self.idle, &before.idle), (&mut self.parts, &before.parts)]
        {
            cards.sort_by_key(|card| place(&card.project));
            for card in cards {
                let same = |known: &&Card| (known.project, known.part) == (card.project, card.part);
                let Some(known) = old.iter().find(same) else { continue };
                for (rows, old) in [
                    (&mut card.rows, &known.rows),
                    (&mut card.done, &known.done),
                    (&mut card.archived, &known.archived),
                ] {
                    let place = |row: &Row| old.iter().position(|old| old.thread == row.thread);
                    rows.sort_by_key(|row| place(row).unwrap_or(old.len()));
                }
            }
        }
        self
    }
}

/// The subagents of each conversation: those of what the person last asked for, and those still at work.
fn crews(store: &Store) -> HashMap<ThreadId, Vec<Row>> {
    let mut crews = HashMap::<ThreadId, Vec<Row>>::new();
    for thread in store.threads.iter().filter(|thread| !thread.archived) {
        let Some(parent) = thread.parent_thread_id.and_then(|parent| store.thread(parent)) else {
            continue;
        };
        let row = Row::of(thread, &[]);
        if row.state.is_busy() || row.state.stands_out() || thread.created_at >= spoken(parent) {
            crews.entry(parent.id).or_default().push(row);
        }
    }
    crews.values_mut().for_each(|crew| crew.sort_by_key(|row| (row.state.rank() != 2, row.state.rank())));
    crews
}

/// When it comes back, for one that was put off until later than this.
pub fn asleep_until(thread: &Thread, now: Time) -> Option<Time> {
    thread.snoozed_until.filter(|until| until.0 > now.0 && !thread.archived)
}

/// Whether it is of a project that the list without projects shows.
fn is_known(store: &Store, display: Display, thread: &Thread) -> bool {
    let project = thread.project_id.filter(|id| display.only.is_none_or(|only| only == *id));
    project.is_some_and(|id| store.project(id).is_some())
}

/// The conversations that were put off, the first to come back first.
fn asleep(store: &Store, display: Display, now: Time) -> Vec<Row> {
    let is_one = |thread: &&Thread| {
        let shown = !display.recent || is_known(store, display, thread);
        thread.parent_thread_id.is_none() && !thread.incognito && asleep_until(thread, now).is_some() && shown
    };
    let mut asleep: Vec<_> = store.threads.iter().filter(is_one).collect();
    asleep.sort_by_key(|thread| thread.snoozed_until);
    asleep.into_iter().map(|thread| Row::of(thread, &[])).collect()
}

/// The projects that were archived, the last to be spoken in first.
fn shelf(store: &Store) -> Vec<ProjectId> {
    let mut shelf: Vec<_> = store.projects.iter().filter(|project| project.archived == Some(true)).collect();
    shelf.sort_by_key(|project| Reverse(project.archived_activity_at.unwrap_or(project.created_at)));
    shelf.into_iter().map(|project| project.id).collect()
}

/// When something last went on in a project, then when it was added.
fn lively(project: &Project, threads: &[(&Thread, Row)]) -> (Time, Time) {
    let own = threads.iter().filter(|(thread, _)| thread.project_id == Some(project.id) && !thread.archived);
    let last = own.map(|(thread, _)| spoken(thread)).chain(project.archived_activity_at).max();
    (last.unwrap_or_default(), project.created_at)
}
