//! The way back from what a person just did, offered for a few seconds once the core did it.

use crate::{
    app::{Order, Shown, View},
    ask::Ask,
    chords,
    mochis::sheet::routines::{MONTHS, WEEK},
    store::{Conversation, News},
    texts::{Text, UNDO},
    words::Words,
};
use api::{
    Json, ProjectId, ThreadId,
    activity::{ActivityKind, Control, ControlActivity, ControlParams, CourseStatus},
    projects::{self, Project},
    threads::{Archive, ArchiveParams, ArchivedParams, ListArchived, Remove, Thread, ThreadParams},
    todos::{self, Todo, TodoStatus},
    trash::Restore,
    turns::{Stop, StopParams},
};
use chrono::{Datelike, Days, Local};

/// How long it is offered, in seconds.
pub const LASTS: f64 = 8.0;

const HINT: Text = Text("{} (Ctrl+Z)", "{} (Ctrl+Z)");
const IS_DONE: Text = Text("Marked \"{}\" done", "«\u{a0}{}\u{a0}» marquée comme terminée");
const GOES_ON: Text = Text(". Deleted on {}", ". Supprimée le {}");
const IS_ARCHIVED: Text = Text("Archived \"{}\"", "«\u{a0}{}\u{a0}» archivée");
const ARE_ARCHIVED: Text = Text("Archived {} conversations", "{} conversations archivées");
const IS_DELETED: Text = Text(
    "Deleted \"{}\". Restore it from Deleted conversations, in Settings, General.",
    "«\u{a0}{}\u{a0}» supprimée. Restaurez-la depuis Conversations supprimées, dans Réglages, Général.",
);
const IS_BRIEF: Text =
    Text("\"{}\" deleted. Undo before cleanup.", "«\u{a0}{}\u{a0}» supprimée. Annulation possible avant le nettoyage.");
const TASK_GONE: Text = Text("Removed \"{}\"", "«\u{a0}{}\u{a0}» supprimée");
const GOAL_GONE: Text = Text("Removed goal \"{}\"", "Objectif «\u{a0}{}\u{a0}» retiré");
const LOOP_GONE: Text = Text("Removed the loop", "Boucle retirée");
const IS_ASIDE: Text = Text("Text stashed", "Texte mis de côté");
const BRINGS_BACK: Text = Text("{} in an empty box brings it back.", "{} dans une zone vide le remet.");
const TAKE_IT: Text = Text("Take it back", "Le reprendre");
const NOTHING_AWAY: Text = Text("No archived conversation to reopen.", "Aucune conversation archivée à rouvrir.");
const PROJECT_GONE: Text = Text("Archived {}", "{} archivé");

/// What undoes something, and what it says it did.
#[derive(Clone, Debug)]
pub struct Offer {
    said: String,
    back: Vec<Order>,
    /// The goal or the loop that goes for good once nobody took it back.
    leaves: Option<(ThreadId, ActivityKind)>,
    /// How many conversations it brings back, when they were archived: more of them in a row are one offer.
    archived: usize,
    /// It is a text that was set aside, and no change of the core.
    aside: bool,
}

impl Offer {
    fn new(said: String, back: Vec<Order>) -> Self {
        Self { said, back, leaves: None, archived: 0, aside: false }
    }

    /// A text left the box to come back there, with these keys if the command has any.
    pub fn aside(words: &Words, keys: Option<String>, shown: Shown) -> Self {
        let detail = keys.map(|keys| format!(". {}", words.fill(BRINGS_BACK, keys)));
        let said = words.say(IS_ASIDE).to_string() + &detail.unwrap_or_default();
        Self { aside: true, ..Self::new(said, vec![Order::Unstash(shown)]) }
    }

    pub const fn is_aside(&self) -> bool {
        self.aside
    }

    pub fn said(&self) -> &str {
        &self.said
    }

    pub fn word(&self, words: &'static Words) -> &'static str {
        words.say(if self.aside { TAKE_IT } else { UNDO })
    }

    pub fn hint(words: &Words, word: &str) -> String {
        words.fill(HINT, word).replace("Ctrl", &chords::here("Ctrl"))
    }

    /// What is out of sight until then.
    pub const fn leaves(&self) -> Option<(ThreadId, ActivityKind)> {
        self.leaves
    }

    pub fn back(self) -> Vec<Order> {
        self.back
    }

    /// Takes the place of the one that is offered, or joins it.
    pub fn follow(mut self, words: &Words, before: Option<Self>) -> Self {
        if let Some(before) = before.filter(|before| self.archived > 0 && before.archived > 0) {
            self.archived += before.archived;
            self.said = words.fill(ARE_ARCHIVED, self.archived);
            self.back.extend(before.back);
        }
        self
    }

    /// Asks the core for this, then offers the way back from it.
    fn after<M: api::Method<Params: Clone + Sync>>(self, params: M::Params) -> Order {
        Order::ask::<M>(params, move |_| News::Then(Order::Offer(self.clone()).into()))
    }
}

fn number(view: &View, key: &str, usual: u64) -> u64 {
    view.store.settings.get(key).and_then(serde_json::Value::as_u64).unwrap_or(usual)
}

/// The name of a day that is that far, as in "Saturday, January 3".
fn day(words: &Words, after: u64) -> Option<String> {
    let day = Local::now().checked_add_days(Days::new(after))?;
    let name = words.say(WEEK[day.weekday().num_days_from_sunday() as usize].0);
    let month = words.say(MONTHS[day.month0() as usize]);
    Some(words.either(format!("{name}, {month} {}", day.day()), format!("{name} {} {month}", day.day())))
}

pub const fn restored(thread_id: ThreadId) -> ArchiveParams {
    ArchiveParams { thread_id, archived: Some(false), only_if_idle: false }
}

/// Brings back the conversation that was archived last, and shows it. The list knows only of those it was asked for, so
/// the core says which. One that a plugin archived is none that a person closed.
pub fn reopen() -> Order {
    Order::Ask(Ask::of::<ListArchived>(ArchivedParams::default(), |answer| {
        News::read(answer, |away: Vec<Thread>| {
            let closed = away.iter().filter(|thread| {
                let is_own = thread.parent_thread_id.is_none() || thread.parent_is_bot && thread.project_id.is_some();
                thread.archived && !thread.incognito && thread.archive_reason.is_none() && is_own
            });
            let last = closed.max_by_key(|thread| thread.archived_at.unwrap_or(thread.updated_at));
            News::Then(Box::new(last.map_or(Order::Say(NOTHING_AWAY), |thread| {
                let shown = Shown::Thread(thread.id);
                Order::ask::<Archive>(restored(thread.id), move |_| News::Then(Order::Show(shown).into()))
            })))
        })
    }))
}

/// Has a conversation leave the list, because it is done or only for later.
pub fn put_away(view: &View, thread: &Thread, done: bool) -> Order {
    // The core erases one that is kept nowhere: there is no way back to offer.
    if thread.incognito {
        return delete(view, thread);
    }
    let (words, thread_id) = (view.set.words, thread.id);
    let said = if done {
        let date = Some(number(view, "threadDoneRetentionDays", 3)).filter(|days| *days > 0);
        let date = date.and_then(|days| day(words, days)).map(|date| words.fill(GOES_ON, date));
        words.fill(IS_DONE, &thread.title) + &date.unwrap_or_default()
    } else {
        words.fill(IS_ARCHIVED, &thread.title)
    };
    let mut offer = Offer::new(said, vec![Order::tell::<Archive>(restored(thread_id))]);
    offer.archived = usize::from(!done);
    let shown = Shown::Thread(thread_id);
    offer.back.extend((view.shown == shown).then_some(Order::Show(shown)));
    offer.after::<Archive>(ArchiveParams { thread_id, archived: None, only_if_idle: done })
}

/// Deletes a conversation. Brought back, it is the one on screen.
pub fn delete(view: &View, thread: &Thread) -> Order {
    let params = ThreadParams { thread_id: thread.id };
    // One that is kept nowhere is gone at once.
    if thread.incognito {
        return Order::tell::<Remove>(params);
    }
    let soon = number(view, "threadDeletionRetentionDays", 30) == 0;
    let said = view.set.words.fill(if soon { IS_BRIEF } else { IS_DELETED }, &thread.title);
    Offer::new(said, vec![Order::fork::<Restore>(params)]).after::<Remove>(params)
}

/// Takes a task off the list of its project. Brought back, it is a new one that says the same.
pub fn remove_task(words: &Words, thread_id: ThreadId, todo: &Todo) -> Order {
    let (text, status) = (todo.text.clone(), todo.status);
    let add = Order::ask::<todos::Add>(todos::AddParams { thread_id, text }, move |added: Todo| {
        let status = (status != TodoStatus::Open).then(|| Json::new(&status));
        let put = todos::UpdateParams { thread_id, todo_id: added.id, status, text: None };
        if put.status.is_none() { News::Done } else { News::Then(Order::tell::<todos::Update>(put).into()) }
    });
    let params = todos::RemoveParams { thread_id, todo_id: todo.id.clone() };
    Offer::new(words.fill(TASK_GONE, &todo.text), vec![add]).after::<todos::Remove>(params)
}

/// Has a goal or a loop leave: it stands still at once, and is only removed when the way back is over.
pub fn give_up(words: &Words, open: &Conversation, kind: ActivityKind) -> Option<Order> {
    let (thread_id, activity) = (open.thread, &open.doing.activity);
    let (said, course) = match kind {
        ActivityKind::Goal => {
            let goal = activity.goal.as_ref()?;
            (words.fill(GOAL_GONE, first_words(&goal.objective)), &goal.course)
        }
        ActivityKind::Loop => (words.say(LOOP_GONE).into(), &activity.r#loop.as_ref()?.course),
    };
    let runs = course.status == CourseStatus::Active;
    let resume = ControlParams { thread_id, kind, action: Control::Resume };
    let mut offer = Offer::new(said, runs.then(|| Order::tell::<ControlActivity>(resume)).into_iter().collect());
    offer.leaves = Some((thread_id, kind));
    Some(if runs { pause(open, kind, Some(Order::Offer(offer))) } else { Order::Offer(offer) })
}

/// Has a goal or a loop stand still, a loop with the turn it is at, before what comes `then`.
pub fn pause(open: &Conversation, kind: ActivityKind, then: Option<Order>) -> Order {
    let thread_id = open.thread;
    let next = |order: &Option<Order>| order.clone().map_or(News::Done, |order| News::Then(order.into()));
    let turn = open.running().filter(|_| kind == ActivityKind::Loop).map(|turn| turn.id);
    let then = match turn {
        Some(_) => {
            let stop = StopParams { thread_id, expected_turn_id: turn };
            Some(Order::ask::<Stop>(stop, move |_| next(&then)))
        }
        None => then,
    };
    let pause = ControlParams { thread_id, kind, action: Control::Pause };
    Order::ask::<ControlActivity>(pause, move |_| next(&then))
}

/// The first line of what was asked, cut at a word.
fn first_words(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or_default().trim();
    if line.chars().count() <= 60 {
        return line.into();
    }
    let cut: String = line.chars().take(60).collect();
    let at = cut.rfind(' ').filter(|at| *at > 30).unwrap_or(cut.len());
    format!("{}{}", cut[..at].trim_end(), ".".repeat(3))
}

/// Has a project leave the list.
pub fn archive_project(words: &Words, project: &Project) -> Order {
    let turn = |project_id: ProjectId, archived| projects::ArchiveParams { project_id, archived: Some(archived) };
    let back = Order::tell::<projects::Archive>(turn(project.id, false));
    Offer::new(words.fill(PROJECT_GONE, &project.name), vec![back]).after::<projects::Archive>(turn(project.id, true))
}
