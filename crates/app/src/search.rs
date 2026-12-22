//! What a person looks for by its name: a conversation, or what was said in one, and the project of a new conversation.

use crate::{
    app::{Order, Shown, View},
    asks,
    order::{State, spoken, state},
    palette::{Line, Palette, answers},
};
use api::{
    search::{Found, Match},
    threads::Thread,
};
use std::cmp::Reverse;

/// How many are shown by their name.
const NAMES: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sought {
    #[default]
    Conversation,
    /// Where a new conversation goes.
    Project,
}

#[derive(Default)]
pub struct Search {
    of: Sought,
    palette: Palette,
    /// The words the core was asked for, and where it found them.
    asked: String,
    found: Vec<Match>,
}

impl Search {
    pub fn of(of: Sought) -> Self {
        Self { of, ..Self::default() }
    }

    /// What the core found. The answer to what was written before is nothing.
    pub fn hear(&mut self, found: Found) {
        if self.asked == found.query {
            self.found = found.matches;
            self.palette.begin();
        }
    }

    /// Draws it over the window. Says whether it stays.
    pub fn show(&mut self, ui: &egui::Ui, view: &View, orders: &mut Vec<Order>) -> bool {
        let words = view.set.words;
        let written = self.palette.written.trim();
        if self.of == Sought::Conversation && self.asked != written {
            self.asked = written.into();
            if written.is_empty() {
                self.found.clear();
            } else {
                orders.push(Order::Search(written.into()));
            }
        }
        match self.of {
            Sought::Project => {
                self.palette.show(ui, view.set, words.search_projects, |written| projects(view, written), orders)
            }
            Sought::Conversation => {
                let found = &self.found;
                let lines = |written: &str| match written {
                    "" => standing(view),
                    written => {
                        let mut lines = named(view, written);
                        let projects = projects(view, written).into_iter().filter(|line| line.project.is_some());
                        lines.extend(projects.map(|line| Line { group: words.projects, on: false, ..line }));
                        lines.extend(found.iter().filter_map(|found| said(view, found)));
                        lines
                    }
                };
                self.palette.show(ui, view.set, words.search_all, lines, orders)
            }
        }
    }
}

fn projects<'a>(view: &View<'a>, written: &str) -> Vec<Line<'a>> {
    let words = view.set.words;
    let shown = view.store.projects.iter().filter(|project| project.archived != Some(true));
    let found = shown.filter(|project| answers(&format!("{} {}", project.name, project.path), written));
    let line = |project: &'a api::projects::Project| Line {
        group: "",
        project: Some(&project.name),
        title: &project.name,
        beside: &project.path,
        about: String::new(),
        end: "",
        state: State::Rests,
        on: view.project() == Some(project.id),
        order: Order::Show(Shown::Draft(project.id)),
    };
    let new = Line {
        group: "",
        project: None,
        title: words.add_project,
        beside: "",
        about: String::new(),
        end: "",
        state: State::Rests,
        on: false,
        order: Order::Browse(None),
    };
    found.map(line).chain([new]).collect()
}

fn line<'a>(view: &View<'a>, thread: &'a Thread, group: &'a str, state: State) -> Line<'a> {
    let project = thread.project_id.and_then(|project| view.store.project(project)).map_or("", |project| &project.name);
    Line {
        group,
        project: Some(project),
        title: &thread.title,
        beside: "",
        about: String::new(),
        end: project,
        state,
        on: false,
        order: Order::Show(Shown::Thread(thread.id)),
    }
}

/// The conversations of the projects, the last a person spoke in first.
fn all<'a>(view: &View<'a>) -> Vec<(&'a Thread, State)> {
    let mut all: Vec<_> = view
        .store
        .threads
        .iter()
        .filter(|thread| thread.parent_thread_id.is_none() && !thread.archived && thread.agent_session_id.is_none())
        .map(|thread| {
            let asks = view.store.request(thread.id).is_some();
            (thread, if asks { State::Waits } else { state(thread).0 })
        })
        .collect();
    all.sort_by_key(|(thread, _)| Reverse(spoken(thread)));
    all
}

/// Before anything is written: those the foot of the list counts, with what for, those at work, then the last ones.
fn standing<'a>(view: &View<'a>) -> Vec<Line<'a>> {
    let words = view.set.words;
    let (mut waiting, mut working, mut recent) = (Vec::new(), Vec::new(), Vec::new());
    for (thread, state) in all(view) {
        if state.needs() {
            let about = view.store.request(thread.id).map(|asked| asks::about(words, asked)).unwrap_or_default();
            waiting.push(Line { about, ..line(view, thread, words.needs_you, state) });
        } else if state.is_busy() {
            working.push(line(view, thread, words.working_word, state));
        } else if recent.len() < NAMES {
            recent.push(line(view, thread, words.recent, state));
        }
    }
    waiting.into_iter().chain(working).chain(recent).collect()
}

/// Those found by their title first, then by their project, their branch or the number of their pull request.
fn named<'a>(view: &View<'a>, written: &str) -> Vec<Line<'a>> {
    let known = |thread: &Thread| {
        let project = thread.project_id.and_then(|project| view.store.project(project));
        let project = project.map_or("", |project| project.name.as_str());
        let pull = view.store.pull(thread.id).map(|pull| format!("#{}", pull.number)).unwrap_or_default();
        format!("{} {project} {} {pull}", thread.title, thread.branch.as_deref().unwrap_or_default())
    };
    let mut named = all(view);
    named.retain(|(thread, _)| answers(&known(thread), written));
    named.sort_by_key(|(thread, _)| !answers(&thread.title, written));
    let named = named.into_iter().take(NAMES);
    named.map(|(thread, state)| line(view, thread, view.set.words.conversations, state)).collect()
}

/// A place where the words were said.
fn said<'a>(view: &View<'a>, found: &Match) -> Option<Line<'a>> {
    let words = view.set.words;
    let thread = view.store.thread(view.store.root(found.thread_id))?;
    let about = words.said_by(found.role, &found.snippet.replace('\n', " "));
    Some(Line { about, ..line(view, thread, words.mentions, State::Rests) })
}
