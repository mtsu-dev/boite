//! What can be done with a conversation, in one menu wherever it shows.

use super::{away, copies, goes, item, rule};
use crate::{
    app::{Order, Shown, View},
    export, habits,
    naming::Named,
    panel::{Surface, Wish},
    phone,
    store::Store,
    tabs,
    texts::{COPY_PATH, CREW_OF, FIND_HERE, FORK_HERE, FORK_WORKTREE, OPEN, RENAME, Text},
    theme::icon,
};
use api::{
    activity::{ActivityKind, Control, ControlActivity, ControlParams, CourseStatus},
    branches::{Fork, ForkParams, PointParams},
    threads::{Retitle, Thread, ThreadParams},
};
use egui::Ui;

const COPY_START: Text = Text("Copy starting commit · {}", "Copier le commit de départ · {}");
const COPY_BRANCH: Text = Text("Copy branch", "Copier la branche");
const RETITLE: Text = Text("Regenerate title", "Régénérer le titre");
const COPY_ID: Text = Text("Copy conversation ID", "Copier l'identifiant de la conversation");
pub const COPY_LINK: Text = Text("Copy conversation link", "Copier le lien de la conversation");
const PAUSE_GOAL: Text = Text("Pause goal", "Suspendre l'objectif");
const RESUME_GOAL: Text = Text("Resume goal", "Reprendre l'objectif");
const PAUSE_LOOP: Text = Text("Pause loop", "Suspendre la boucle");
const RESUME_LOOP: Text = Text("Resume loop", "Reprendre la boucle");

/// Its last message is known when it is open: a copy goes on from there.
pub fn conversation(ui: &mut Ui, view: &View, thread: &Thread, named: Named, orders: &mut Vec<Order>) {
    let (set, words, thread_id) = (view.set, view.set.words, thread.id);
    let in_list = named == Named::Row(thread_id);
    if in_list {
        opens(ui, view, thread, orders);
    }
    tools(ui, view, (thread, in_list), orders);
    if item(ui, set, icon::PENCIL_LINE, words.say(RENAME)) {
        orders.push(Order::Name(named, thread.title.clone()));
    }
    if item(ui, set, icon::SPARKLES, words.say(RETITLE)) {
        orders.push(Order::tell::<Retitle>(ThreadParams { thread_id }));
    }
    away::pin(ui, set, thread, orders);
    copies(ui, set, (icon::COPY, words.say(COPY_ID)), &thread_id.to_string(), orders);
    if let Some(link) = link(view.store, thread) {
        copies(ui, set, (icon::LINK, words.say(COPY_LINK)), &link, orders);
    }
    rule(ui, set);
    for (mark, does, order) in courses(thread) {
        if item(ui, set, mark, words.say(does)) {
            orders.push(order);
        }
    }
    away::put_away(ui, view, (thread, in_list), orders);
    rule(ui, set);
    goes::elsewhere(ui, view, thread, orders, |ui, orders| {
        // The list names the branch elsewhere too: only over the conversation can it be put away.
        place(ui, view, thread, in_list || view.store.shows(habits::Control::Branch), orders);
        if in_list {
            export::choose(ui, set, thread_id, orders);
        }
    });
    rule(ui, set);
    away::delete(ui, view, (thread, in_list), orders);
}

/// The ways to have it on the screen, or in the message that is written.
fn opens(ui: &mut Ui, view: &View, thread: &Thread, orders: &mut Vec<Order>) {
    let (set, words) = (view.set, view.set.words);
    let apart = view.shown != Shown::Thread(thread.id);
    ui.add_enabled_ui(apart, |ui| {
        if item(ui, set, icon::LETTER, words.say(OPEN)) {
            orders.push(Order::Show(Shown::Thread(thread.id)));
        }
    });
    if tabs::can(thread) {
        ui.add_enabled_ui(apart && !view.machines.tabs.contains(&(view.seat, thread.id)), |ui| {
            if item(ui, set, icon::APP_WINDOW, words.say(tabs::OPEN_IN_TAB)) {
                orders.push(Order::Tab(tabs::Wish::Open(view.seat, thread.id)));
            }
        });
    }
    crate::composer::offer(ui, view, thread, orders);
    rule(ui, set);
}

/// What there is to do inside it, once it is open.
fn tools(ui: &mut Ui, view: &View, (thread, in_list): (&Thread, bool), orders: &mut Vec<Order>) {
    let (set, words, thread_id) = (view.set, view.set.words, thread.id);
    let last = view.store.open.as_ref().filter(|open| open.thread == thread_id).and_then(|open| open.messages.last());
    if last.is_some() && item(ui, set, icon::SEARCH, words.say(FIND_HERE)) {
        orders.push(Order::FindHere);
    }
    if let Some(last) = last {
        let point = || PointParams { thread_id, message_id: last.head.id };
        if item(ui, set, icon::FORK, words.say(FORK_HERE)) {
            orders.push(Order::fork::<Fork>(ForkParams { point: point(), worktree: false }));
        }
        // The last answer has no button for it on a phone.
        if phone::is_on(set.ctx) && item(ui, set, icon::BRANCH, words.say(FORK_WORKTREE)) {
            orders.push(Order::fork::<Fork>(ForkParams { point: point(), worktree: true }));
        }
    }
    let has_crew = view.store.threads.iter().any(|other| other.parent_thread_id == Some(thread_id));
    if has_crew && item(ui, set, icon::BOT, words.say(CREW_OF)) {
        orders.push(Order::Show(Shown::Thread(thread_id)));
        orders.push(Order::Panel(Wish::Show(Surface::Agents)));
    }
    if !in_list {
        export::choose(ui, set, thread_id, orders);
    }
    if last.is_some() || has_crew || !in_list {
        rule(ui, set);
    }
}

/// What pauses its goal and its loop, or has them go on.
pub fn courses(thread: &Thread) -> impl Iterator<Item = (char, Text, Order)> {
    let controls = thread.activity_controls;
    let of = |kind, status: Option<CourseStatus>, [pause, resume]: [Text; 2]| {
        let (mark, does, action) = match status? {
            CourseStatus::Active => (icon::PAUSE, pause, Control::Pause),
            CourseStatus::Paused => (icon::PLAY, resume, Control::Resume),
            CourseStatus::Complete => return None,
        };
        let params = ControlParams { thread_id: thread.id, kind, action };
        Some((mark, does, Order::tell::<ControlActivity>(params)))
    };
    let goal = of(ActivityKind::Goal, controls.and_then(|on| on.goal), [PAUSE_GOAL, RESUME_GOAL]);
    goal.into_iter().chain(of(ActivityKind::Loop, controls.and_then(|on| on.r#loop), [PAUSE_LOOP, RESUME_LOOP]))
}

/// Its address, which opens it on every machine that knows this one. One that leaves nothing behind has none.
pub fn link(store: &Store, thread: &Thread) -> Option<String> {
    (!store.core.is_empty() && !thread.is_private()).then(|| format!("{}/{}", store.core, thread.id))
}

/// Where it works: its folder, its branch and its pull request, by their names.
fn place(ui: &mut Ui, view: &View, thread: &Thread, names: bool, orders: &mut Vec<Order>) {
    let (set, words) = (view.set, view.set.words);
    copies(ui, set, (icon::FOLDER, words.say(COPY_PATH)), &thread.cwd, orders);
    if let Some(branch) = thread.branch.as_ref().filter(|_| names) {
        copies(ui, set, (icon::BRANCH, &format!("{} {branch}", words.say(COPY_BRANCH))), branch, orders);
    }
    if let Some(start) = &thread.worktree_start {
        let short = start.commit.get(..8).unwrap_or(&start.commit);
        copies(ui, set, (icon::BRANCH, &words.fill(COPY_START, short)), &start.commit, orders);
    }
    if let Some(pull) = view.store.pull(thread.id)
        && item(ui, set, icon::PULL_OPEN, &format!("Pull request #{}", pull.number))
    {
        orders.push(Order::Visit(pull.url.clone()));
    }
}
