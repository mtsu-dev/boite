//! Which conversations the list shows, in which card and in what order: the rules of the Svelte interface.

pub mod held;
mod idle;
mod merge;
mod row;

pub use merge::{categories, is_same, key, slots};
pub use row::Row;

use crate::{app::Seat, store::Store};
use api::{
    ProjectId, ThreadId, Time,
    projects::{Category, Project},
    threads::{BackgroundKind, BackgroundWait, Thread, ThreadStatus},
};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

/// What a person chose to see.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

/// A part of the list that one line folds, at its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// The conversations at work, when they are listed without their projects.
    Working,
    /// Those that were put off.
    Asleep,
    /// Those that were archived, when they are listed without their projects.
    Archived,
    /// The projects where all is at work.
    Busy,
    /// The projects where nothing goes on, then those without a conversation.
    Idle,
    Bare,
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
    /// The name of the category it is in, among those there are, as [`key`] writes it.
    pub category: Option<String>,
    pub rows: Vec<Row>,
    /// How many it has that were not archived, those put off with them.
    pub total: usize,
    /// Those a person put away, the ones that were done first.
    pub done: Vec<Row>,
    pub archived: Vec<Row>,
    /// The machine it is on, and whether a project of another one has the same name.
    pub seat: Seat,
    pub twin: bool,
    /// When something last went on in the project, then when it was added.
    last: (Time, Time),
}

#[derive(Default)]
pub struct Listing {
    pub cards: Vec<Card>,
    /// Those where nothing goes on, when they are one line.
    pub idle: Vec<Card>,
    /// The parts that are conversations of any project.
    pub parts: Vec<Card>,
    pub shelf: Vec<(Seat, ProjectId)>,
    /// The subagents of each conversation, those at work first.
    pub crews: HashMap<ThreadId, Vec<Row>>,
    /// The cards are those at rest, as nothing else would show.
    pub woken: bool,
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
        ThreadStatus::Running => {
            (State::Works, [thread.request_since, thread.running_since].into_iter().flatten().min())
        }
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
        let asked = thread.request_since.filter(|_| what == Awaited::Monitor);
        let since = asked.or(thread.background_work.as_ref().map(|work| work.since)).or(wait);
        return (State::Awaits(what), since);
    }
    // Once its checks said how they went, only a person can move it: its agent did what it had to.
    match thread.pull_request_watches.iter().filter(|watch| watch.waits()).map(|watch| watch.since).min() {
        Some(since) => (State::Awaits(Awaited::Checks), thread.request_since.or(Some(since))),
        None if thread.unread => (State::New, None),
        None => (State::Rests, None),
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

    /// Whether a subagent has not ended: one that waits for a command or for the person has not. This is the one rule
    /// of every count of subagents in the window.
    pub fn goes_on(self) -> bool {
        self.is_busy() || self == Self::Waits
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
    /// What the list shows of this machine. `stay` are the projects that are in it whatever goes on there.
    pub fn of(store: &Store, mut display: Display, stay: &HashSet<ProjectId>) -> Self {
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
            return Self { cards: vec![card], parts, shelf, crews, ..Self::default() };
        }
        let projects = store.projects.iter().filter(|project| project.archived != Some(true));
        let mut totals = HashMap::<_, usize>::new();
        let mut lively = HashMap::<_, Time>::new();
        for thread in store.threads.iter().filter(|thread| thread.parent_thread_id.is_none() && !thread.incognito) {
            // One that is done, archived or put off counts here: its project stays where it was.
            let last = lively.entry(thread.project_id).or_default();
            *last = (*last).max(spoken(thread));
            *totals.entry(thread.project_id).or_default() += usize::from(!thread.archived);
        }
        // When something last went on in a project, then when it was added.
        let last = |project: &Project| {
            let known = lively.get(&Some(project.id)).copied();
            (known.max(project.archived_activity_at).unwrap_or_default(), project.created_at)
        };
        let mut projects: Vec<_> = projects.map(|project| (last(project), project)).collect();
        projects.sort_by_key(|(last, _)| Reverse(*last));
        let cards = projects.into_iter().map(|(last, project)| {
            let own = |thread: &Thread| thread.project_id == Some(project.id);
            let mut away: Vec<_> = threads.iter().filter(|(thread, _)| thread.archived && own(thread)).collect();
            away.sort_by_key(|(thread, _)| Reverse(thread.done_at.or(thread.archived_at)));
            let (done, archived): (Vec<_>, Vec<_>) = away.into_iter().partition(|(thread, _)| thread.done_at.is_some());
            let rows = |list: Vec<&(&Thread, Row)>| list.into_iter().map(|(_, row)| *row).collect();
            let is_own = |category: &&Category| display.categories && Some(&category.id) == project.category.as_ref();
            let category = store.categories.iter().find(is_own).map(|category| key(&category.name));
            let (done, archived) = (rows(done), rows(archived));
            let (project, total) = (Some(project.id), totals.get(&Some(project.id)).copied().unwrap_or_default());
            Card { project, category, rows: listed(&own), total, done, archived, last, ..Card::default() }
        });
        let (cards, idle) = idle::part(cards.collect(), store, (display, stay));
        Self { cards, idle, parts: vec![asleep], shelf, crews, woken: false }
    }

    /// The projects in this order, by category when they are in some. One that is not in it comes last.
    pub fn sort(&mut self, order: &[ProjectId], categories: &[&Category]) {
        let names: Vec<_> = categories.iter().map(|category| key(&category.name)).collect();
        let place = |card: &Card| {
            let category = names.iter().position(|name| Some(name) == card.category.as_ref());
            let project = order.iter().position(|id| Some(*id) == card.project);
            (category.unwrap_or(usize::MAX), project.unwrap_or(order.len()))
        };
        self.cards.sort_by_key(place);
        self.idle.sort_by_key(place);
    }
}

/// The subagents of each conversation: those of what the person last asked for, and those still at work.
pub fn crews(store: &Store) -> HashMap<ThreadId, Vec<Row>> {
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
fn shelf(store: &Store) -> Vec<(Seat, ProjectId)> {
    let mut shelf: Vec<_> = store.projects.iter().filter(|project| project.archived == Some(true)).collect();
    shelf.sort_by_key(|project| Reverse(shelved(project)));
    shelf.into_iter().map(|project| (Seat::default(), project.id)).collect()
}

fn shelved(project: &Project) -> Time {
    project.archived_activity_at.unwrap_or(project.created_at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::AccountId;
    use serde_json::json;

    #[test]
    fn a_conversation_is_over_once_its_pull_request_waits_for_a_person_alone() {
        let stands = |unread: bool, seen: serde_json::Value| {
            let watch =
                json!({ "url": "u", "repository": "o/r", "number": 2, "since": 1, "seen": seen, "paused": null });
            let thread = json!({
                "id": ThreadId::new(), "projectId": ProjectId::new(), "title": "One", "titleSource": "user",
                "providerId": "echo", "accountId": AccountId::new(), "permissionMode": "default", "cwd": "/",
                "status": "idle", "unread": unread, "archived": false, "pinned": false, "createdAt": 0, "updatedAt": 0,
                "pullRequestWatches": [watch],
            });
            state(&serde_json::from_value(thread).unwrap()).0
        };
        let seen = |running: usize, failed: usize, queue: serde_json::Value| {
            json!({
                "checkedAt": 1, "head": "1969d3c", "base": "main", "conflicting": false, "queue": queue,
                "checks": { "total": 3, "running": running, "failed": failed },
            })
        };
        let checks = State::Awaits(Awaited::Checks);
        assert_eq!(stands(false, json!(null)), checks, "nobody looked at them yet");
        assert_eq!(stands(false, seen(1, 0, json!(null))), checks);
        assert_eq!(stands(false, seen(0, 0, json!({ "position": 2 }))), checks, "the queue has checks of its own");
        for failed in [0, 1] {
            assert_eq!(stands(true, seen(0, failed, json!(null))), State::New);
            assert_eq!(stands(false, seen(0, failed, json!(null))), State::Rests);
        }
    }

    #[test]
    fn a_subagent_without_a_row_that_asks_is_counted_beside_the_others() {
        let thread = |more: serde_json::Value| -> Thread {
            let mut thread = json!({
                "id": ThreadId::new(), "title": "One", "titleSource": "user", "providerId": "echo",
                "accountId": AccountId::new(), "permissionMode": "default", "cwd": "/", "status": "idle", "unread": false,
                "archived": false, "pinned": false, "createdAt": 0, "updatedAt": 0,
            });
            thread.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            serde_json::from_value(thread).unwrap()
        };
        let counts = |crew: &[Row], asking: &[ThreadId]| {
            let asking: Vec<_> = asking.iter().map(|id| json!({ "threadId": id, "title": "One" })).collect();
            let row = Row::of(&thread(json!({ "subagentQuestions": asking })), crew);
            (row.crew, row.asking)
        };
        let works = Row::of(&thread(json!({ "status": "running" })), &[]);
        assert!(works.state.is_busy());
        let asks = Row { thread: ThreadId::new(), state: State::Waits, ..works };
        let elsewhere = ThreadId::new();
        assert_eq!(counts(&[works, asks], &[asks.thread]), (2, 1), "the one that asks has a row");
        assert_eq!(counts(&[works], &[elsewhere]), (2, 1));
        assert_eq!(counts(&[works, asks], &[asks.thread, elsewhere]), (3, 2));
        assert_eq!(
            counts(&[works], &[works.thread]),
            (1, 0),
            "it was answered, and its parent hears of it a little later"
        );
    }

    #[test]
    fn a_project_stays_where_it_was_when_a_conversation_of_it_is_put_away() {
        let (garden, shop) = (ProjectId::new(), ProjectId::new());
        let project = |id: ProjectId, name: &str| -> Project {
            serde_json::from_value(json!({ "id": id, "name": name, "path": format!("/{name}"), "createdAt": 0 }))
                .unwrap()
        };
        let thread = |project: ProjectId, at: i64, more: serde_json::Value| -> Thread {
            let mut thread = json!({
                "id": ThreadId::new(), "projectId": project, "title": "One", "titleSource": "user", "providerId": "echo",
                "accountId": AccountId::new(), "permissionMode": "default", "cwd": "/", "status": "idle", "unread": false,
                "archived": false, "pinned": false, "createdAt": at, "updatedAt": at,
            });
            thread.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            serde_json::from_value(thread).unwrap()
        };
        let later = Time::now().0 + 1_000_000;
        // The core counts what was put away in its project, and says so a little later.
        for more in [
            json!({}),
            json!({ "archived": true, "archivedAt": 40, "doneAt": 40 }),
            json!({ "archived": true, "archivedAt": 40 }),
            json!({ "snoozedUntil": later }),
        ] {
            let threads =
                vec![thread(garden, 30, more.clone()), thread(shop, 20, json!({})), thread(garden, 10, json!({}))];
            let store = Store {
                projects: vec![project(shop, "shop"), project(garden, "garden")],
                threads: threads.into(),
                ..Store::default()
            };
            let listing = Listing::of(&store, Display { group_idle: false, ..Display::default() }, &HashSet::new());
            let order: Vec<_> = listing.cards.iter().filter_map(|card| card.project).collect();
            assert_eq!(order, [garden, shop], "{more}");
            assert_eq!(listing.cards[0].total, if more["archived"] == true { 1 } else { 2 });
        }
    }
}
