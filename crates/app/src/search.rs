//! What a person looks for by its name, on every machine: a conversation, or what was said in one, a project, a file, a
//! machine, a command, and the project of a new conversation.

mod commands;
mod messages;
mod names;
mod places;

use crate::{
    app::{Order, Seat, View},
    ask::Ask,
    pages::roster::sign_of,
    palette::{Line, Palette},
    spelling::plain,
    store::News,
    texts::Text,
};
use api::{
    ProjectId,
    projects::{FilesParams, ListFiles},
    search::Found,
};
use egui::{Key, Modifiers};
use messages::Messages;
use names::Names;

const SEARCH_ALL: Text = Text(
    "Search conversations, messages, projects, files or commands",
    "Conversations, messages, projets, fichiers, commandes",
);
const SEARCH_PROJECTS: Text = Text("Search projects", "Rechercher un projet");
const SEARCH_WITHIN: Text = Text("Search its conversations", "Chercher dans ses conversations");
const FILES: usize = 6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sought {
    #[default]
    Conversation,
    /// One of this project, on its machine.
    Within(Seat, ProjectId),
    /// Where a new conversation goes.
    Project,
}

/// What a core found for some words.
pub enum Heard {
    /// Nothing when it could not look.
    Messages(String, Option<Found>),
    Files(String, Vec<String>),
}

#[derive(Default)]
pub struct Search {
    of: Sought,
    palette: Palette,
    /// The words that were asked for, and where the machines found them.
    asked: String,
    messages: Messages,
    /// The files of the project in view that answer to them, the best first.
    files: Vec<String>,
    names: Names,
    /// What was written before the person went in a project.
    before: String,
    /// The projects as the list had them when this opened.
    listed: Vec<(Seat, ProjectId)>,
    /// There is a conversation for the commands that are about one.
    here: bool,
}

impl Search {
    pub fn of(of: Sought, listed: Vec<(Seat, ProjectId)>, here: bool) -> Self {
        Self { of, listed, here, ..Self::default() }
    }

    /// Whether it is where a new conversation goes that is looked for.
    pub fn is_of_homes(&self) -> bool {
        self.of == Sought::Project
    }

    /// What this machine found. The answer to what was written before is nothing.
    pub fn hear(&mut self, seat: Seat, heard: Heard) {
        match heard {
            Heard::Messages(query, found) if self.asked == query => self.messages.hear(seat, found),
            Heard::Files(query, files) if self.asked == query => self.files = files,
            Heard::Messages(..) | Heard::Files(..) => {}
        }
    }

    /// Draws it over the window. Says whether it stays.
    pub fn show(&mut self, ui: &egui::Ui, view: &View, orders: &mut Vec<Order>) -> bool {
        // Out of the project first, then out of the search.
        let is_within = matches!(self.of, Sought::Within(..));
        if is_within && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            self.turn(view, Sought::Conversation);
        }
        // Here the first one takes away what is written.
        if self.is_of_homes()
            && !self.palette.written.is_empty()
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.palette.begin(String::new());
        }
        self.ask(view, orders);
        let words = view.set.words;
        let from = orders.len();
        let looks = self.of == Sought::Conversation && !self.asked.is_empty();
        let here = self.here;
        let (names, messages, files, listed) = (&mut self.names, &self.messages, &self.files, &self.listed);
        self.palette.missed = looks.then_some(messages).and_then(|messages| messages.missed(view));
        let palette = &mut self.palette;
        let stays = match self.of {
            Sought::Project => {
                let lines = |written: &str| places::homes(view, listed, written);
                palette.show(ui, view.set, words.say(SEARCH_PROJECTS), lines, orders)
            }
            Sought::Within(seat, project) => {
                let lines = |written: &str| {
                    let new = places::another(view, (seat, project), written);
                    new.into_iter().chain(names.lines(view, written, Some((seat, project)))).collect()
                };
                palette.show(ui, view.set, words.say(SEARCH_WITHIN), lines, orders)
            }
            Sought::Conversation => {
                let lines = |written: &str| {
                    let mut lines = names.lines(view, written, None);
                    if !written.is_empty() {
                        lines.extend(places::projects(view, written));
                        lines.extend(places::machines(view, written));
                    }
                    lines.extend(places::mochis(view, written));
                    lines.extend(commands::commands(view, written, here));
                    if !written.is_empty() {
                        lines.extend(places::themes(view, written));
                        lines = named(lines, written);
                        // They come after the rest is drawn, and move nothing from under the pointer.
                        lines.extend(places::files(view, files));
                        lines.extend(messages.lines(view));
                    }
                    lines
                };
                palette.show(ui, view.set, words.say(SEARCH_ALL), lines, orders)
            }
        };
        if std::mem::take(&mut self.palette.again) {
            self.messages.again();
        }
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
            Sought::Within(..) => {
                self.before = std::mem::take(&mut self.palette.written);
                String::new()
            }
            _ => std::mem::take(&mut self.before),
        };
        let within = if let Sought::Within(seat, project) = to { Some((view.at(seat), project)) } else { None };
        let project = within.and_then(|(view, project)| view?.store.project(project));
        self.palette.within = project.map(|project| project.name.clone());
        self.palette.begin(written);
        self.of = to;
    }

    /// Has the cores look for what is written, in the messages and among the files of the project in view.
    fn ask(&mut self, view: &View, orders: &mut Vec<Order>) {
        let written = self.palette.written.trim();
        if self.of != Sought::Conversation {
            return;
        }
        if self.asked == written {
            // A machine that came back meanwhile looks too.
            return self.messages.ask(view, written, orders);
        }
        self.asked = written.into();
        self.messages = Messages::default();
        self.messages.ask(view, written, orders);
        let project = view.thread().and_then(|thread| thread.project_id);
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

/// What has the very name that is written comes before all, with the rest of its group: Enter takes it.
fn named<'a>(mut lines: Vec<Line<'a>>, written: &str) -> Vec<Line<'a>> {
    let written = plain(written);
    let Some(at) = lines.iter().position(|line| plain(line.title) == written).filter(|at| *at > 0) else {
        return lines;
    };
    let mut first = lines.remove(at);
    let (mut own, others): (Vec<_>, Vec<_>) = lines.into_iter().partition(|line| line.group == first.group);
    first.more += own.iter_mut().map(|line| std::mem::take(&mut line.more)).sum::<usize>();
    [first].into_iter().chain(own).chain(others).collect()
}

/// A line of the machine in view: it says which one that is when the list does, and what it gives goes there.
fn placed<'a>(view: &View<'a>, line: Line<'a>) -> Line<'a> {
    let all = view.machines;
    let machine = all.tells(view.seat).then(|| (sign_of(all, view.seat), all.name(view.seat)));
    let order = if view.is_front() { line.order } else { line.order.on(view.seat) };
    Line { machine, order, ..line }
}
