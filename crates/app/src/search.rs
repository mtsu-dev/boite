//! What a person looks for by its name: a conversation, or what was said in one, a project, a file, a machine, a
//! command, and the project of a new conversation.

mod names;
mod places;

use crate::{
    app::{Order, View},
    ask::Ask,
    home,
    order::State,
    palette::{Line, Palette},
    store::News,
    texts::Text,
};
use api::{
    ProjectId,
    projects::{FilesParams, ListFiles},
    rules::Whole,
    search::{Found, Match, Search as Messages, SearchParams},
};
use egui::{Key, Modifiers};
use names::Names;

const SEARCH_ALL: Text = Text(
    "Search conversations, messages, projects, files or commands",
    "Conversations, messages, projets, fichiers, commandes",
);
const SEARCH_PROJECTS: Text = Text("Search projects", "Rechercher un projet");
const SEARCH_WITHIN: Text = Text("Search its conversations", "Chercher dans ses conversations");
const MENTIONS: Text = Text("Mentions in messages", "Mentions dans les messages");

/// How many messages.
const FOUND: Whole<1, 50> = Whole(20);
const FILES: usize = 6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sought {
    #[default]
    Conversation,
    /// One of this project.
    Within(ProjectId),
    /// Where a new conversation goes.
    Project,
}

/// What the core found for some words.
pub enum Heard {
    Messages(Found),
    Files(String, Vec<String>),
}

#[derive(Default)]
pub struct Search {
    of: Sought,
    palette: Palette,
    /// The words the core was asked for, and where it found them.
    asked: String,
    found: Vec<Match>,
    /// The files of the project in view that answer to them, the best first.
    files: Vec<String>,
    names: Names,
    /// What was written before the person went in a project.
    before: String,
}

impl Search {
    pub fn of(of: Sought) -> Self {
        Self { of, ..Self::default() }
    }

    /// What the core found. The answer to what was written before is nothing.
    pub fn hear(&mut self, heard: Heard) {
        match heard {
            Heard::Messages(found) if self.asked == found.query => self.found = found.matches,
            Heard::Files(query, files) if self.asked == query => self.files = files,
            Heard::Messages(_) | Heard::Files(..) => {}
        }
    }

    /// Draws it over the window. Says whether it stays.
    pub fn show(&mut self, ui: &egui::Ui, view: &View, orders: &mut Vec<Order>) -> bool {
        // Out of the project first, then out of the search.
        let is_within = matches!(self.of, Sought::Within(_));
        if is_within && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            self.turn(view, Sought::Conversation);
        }
        self.ask(view, orders);
        let words = view.set.words;
        let from = orders.len();
        let (names, found, files) = (&mut self.names, &self.found, &self.files);
        let palette = &mut self.palette;
        let stays = match self.of {
            Sought::Project => {
                let lines = |written: &str| home::places(view, places::homes(view, written), written);
                palette.show(ui, view.set, words.say(SEARCH_PROJECTS), lines, orders)
            }
            Sought::Within(project) => {
                let lines = |written: &str| {
                    let new = places::another(view, project, written);
                    new.into_iter().chain(names.lines(view, written, Some(project))).collect()
                };
                palette.show(ui, view.set, words.say(SEARCH_WITHIN), lines, orders)
            }
            Sought::Conversation => {
                let lines = |written: &str| {
                    let mut lines = names.lines(view, written, None);
                    if !written.is_empty() {
                        lines.extend(places::projects(view, written));
                        lines.extend(places::machines(view, written));
                        lines.extend(places::commands(view, written));
                        lines.extend(places::themes(view, written));
                        // They come after the rest is drawn, and move nothing from under the pointer.
                        lines.extend(places::files(view, files));
                        lines.extend(found.iter().filter_map(|found| said(view, found)));
                    }
                    lines
                };
                palette.show(ui, view.set, words.say(SEARCH_ALL), lines, orders)
            }
        };
        // It goes from one of its places to another without closing.
        if let Some(Order::Seek(to)) = orders.get(from) {
            let to = *to;
            orders.truncate(from);
            self.turn(view, to);
            ui.ctx().request_repaint();
            return true;
        }
        stays
    }

    fn turn(&mut self, view: &View, to: Sought) {
        let written = match to {
            Sought::Within(_) => {
                self.before = std::mem::take(&mut self.palette.written);
                String::new()
            }
            _ => std::mem::take(&mut self.before),
        };
        let project = if let Sought::Within(project) = to { view.store.project(project) } else { None };
        self.palette.within = project.map(|project| project.name.clone());
        self.palette.begin(written);
        self.of = to;
    }

    /// Has the core look for what is written, in the messages and among the files of the project in view.
    fn ask(&mut self, view: &View, orders: &mut Vec<Order>) {
        let written = self.palette.written.trim();
        if matches!(self.of, Sought::Project | Sought::Within(_)) || self.asked == written {
            return;
        }
        self.asked = written.into();
        if written.is_empty() {
            self.found.clear();
        } else {
            let params = SearchParams { query: written.into(), limit: Some(FOUND), include_archived: Some(true) };
            orders.push(Order::ask::<Messages>(params, |found| News::Found(Heard::Messages(found))));
        }
        let project = view.thread().and_then(|thread| thread.project_id).filter(|_| self.of == Sought::Conversation);
        let Some(project_id) = project.filter(|_| written.chars().count() > 1) else {
            return self.files.clear();
        };
        let params = FilesParams { project_id, query: written.into(), limit: Some(FILES) };
        let query = self.asked.clone();
        // A project that went away has no files, and the rest of the list stands.
        orders.push(Order::Ask(Ask::of::<ListFiles>(params, move |answer| {
            answer.map_or(News::Done, |found| News::Found(Heard::Files(query.clone(), found.files)))
        })));
    }
}

/// A place where the words were said.
fn said<'a>(view: &View<'a>, found: &Match) -> Option<Line<'a>> {
    let words = view.set.words;
    let thread = view.store.thread(view.store.root(found.thread_id))?;
    let about = words.said_by(found.role, &found.snippet.replace('\n', " "));
    let order = Order::Read(found.thread_id, found.message_id);
    Some(Line { about, order, ..names::line(view, thread, words.say(MENTIONS), State::Rests) })
}
