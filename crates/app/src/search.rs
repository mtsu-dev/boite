//! What a person looks for by its name: a conversation, or what was said in one, and the project of a new conversation.

use crate::{
    app::{Order, Shown, View},
    asks, chords,
    order::{State, spoken, state},
    palette::{Line, Palette, answers},
    store::News,
    texts::{ADD_PROJECT, COMMANDS, DONE_ONES, NEEDS_YOU, PROJECTS, RECENT, Text, WORKING_WORD},
    theme::icon,
};
use api::{
    MessageId, Time,
    messages::{Part, Role},
    projects::Project,
    rules::Whole,
    search::{Found, Match, Search as Messages, SearchParams},
    threads::Thread,
};
use std::cmp::Reverse;

const SEARCH_ALL: Text =
    Text("Search conversations, messages or projects", "Cherchez une conversation, un message ou un projet");
const SEARCH_PROJECTS: Text = Text("Search projects", "Rechercher un projet");
const MENTIONS: Text = Text("Mentions in messages", "Mentions dans les messages");

/// How many are shown by their name.
const NAMES: usize = 8;
/// How many messages.
const FOUND: Whole<1, 50> = Whole(20);
/// How many places of one conversation.
const PASSAGES: usize = 50;
pub const HERE: Text = Text("Find in this conversation", "Chercher dans cette conversation");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sought {
    #[default]
    Conversation,
    /// Where a new conversation goes.
    Project,
    /// What was said in the conversation on screen.
    Here,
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
        if self.of != Sought::Project && self.asked != written {
            self.asked = written.into();
            if written.is_empty() {
                self.found.clear();
            } else {
                let params = SearchParams { query: written.into(), limit: Some(FOUND), include_archived: Some(true) };
                orders.push(Order::ask::<Messages>(params, News::Found));
            }
        }
        match self.of {
            Sought::Project => {
                self.palette.show(ui, view.set, words.say(SEARCH_PROJECTS), |written| projects(view, written), orders)
            }
            Sought::Here => {
                let lines = |written: &str| within(view, written, &self.found);
                self.palette.show(ui, view.set, words.say(HERE), lines, orders)
            }
            Sought::Conversation => {
                let found = &self.found;
                let lines = |written: &str| match written {
                    "" => standing(view),
                    written => {
                        let mut lines = named(view, written);
                        let projects = projects(view, written).into_iter().filter(|line| line.project.is_some());
                        lines.extend(projects.map(|line| Line { group: words.say(PROJECTS), on: false, ..line }));
                        lines.extend(found.iter().filter_map(|found| said(view, found)));
                        lines.extend(commands(view, written));
                        lines
                    }
                };
                self.palette.show(ui, view.set, words.say(SEARCH_ALL), lines, orders)
            }
        }
    }
}

fn projects<'a>(view: &View<'a>, written: &str) -> Vec<Line<'a>> {
    let words = view.set.words;
    let shown = view.store.projects.iter().filter(|project| project.archived != Some(true));
    let found = shown.filter(|project| answers(&format!("{} {}", project.name, project.path), written));
    let line = |project: &'a Project| Line {
        project: Some(project),
        title: &project.name,
        beside: &project.path,
        on: view.project() == Some(project.id),
        order: Order::Show(Shown::Draft(project.id)),
        ..Line::default()
    };
    let new = Line { title: words.say(ADD_PROJECT), order: Order::Browse(None), ..Line::default() };
    found.map(line).chain([new]).collect()
}

fn line<'a>(view: &View<'a>, thread: &'a Thread, group: &'a str, state: State) -> Line<'a> {
    let project = thread.project_id.and_then(|project| view.store.project(project));
    Line {
        group,
        project,
        mark: icon::FOLDER,
        title: &thread.title,
        end: project.map_or("", |project| &project.name),
        last: view.set.words.ago(spoken(thread)),
        state,
        order: Order::Show(Shown::Thread(thread.id)),
        ..Line::default()
    }
}

/// The conversations of the projects, the last a person spoke in first, with those that are `away` or without them.
fn all<'a>(view: &View<'a>, away: bool) -> Vec<(&'a Thread, State)> {
    let mut all: Vec<_> = view
        .store
        .threads
        .iter()
        .filter(|thread| thread.parent_thread_id.is_none() && thread.agent_session_id.is_none())
        .filter(|thread| away || !thread.archived)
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
    grouped(view, all(view, false))
}

/// Conversations by how they stand, those that need the person first.
fn grouped<'a>(view: &View<'a>, all: Vec<(&'a Thread, State)>) -> Vec<Line<'a>> {
    let words = view.set.words;
    let (mut waiting, mut working, mut recent, mut over) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (thread, state) in all {
        if thread.archived {
            over.push(line(view, thread, words.say(DONE_ONES), State::Rests));
        } else if state.needs() {
            let about = view.store.request(thread.id).map(|asked| asks::about(words, asked)).unwrap_or_default();
            waiting.push(Line { about, ..line(view, thread, words.say(NEEDS_YOU), state) });
        } else if state.is_busy() {
            working.push(line(view, thread, words.say(WORKING_WORD), state));
        } else if recent.len() < NAMES {
            recent.push(line(view, thread, words.say(RECENT), state));
        }
    }
    over.truncate(NAMES);
    waiting.into_iter().chain(working).chain(recent).chain(over).collect()
}

/// What the window can do, with the keys that do the same.
fn commands<'a>(view: &View<'a>, written: &str) -> Vec<Line<'a>> {
    let words = view.set.words;
    let here = matches!(view.shown, Shown::Thread(_));
    let offered = chords::ALL.iter().filter(|command| here || !command.here);
    let answers = |text: Text| answers(text.0, written) || answers(text.1, written);
    let offered = offered.filter(|command| command.id != "palette" && answers(command.name));
    let line = |command: &chords::Command| Line {
        group: words.say(COMMANDS),
        mark: command.mark,
        title: words.say(command.name),
        last: view.store.chords.label(command.id, words.french).unwrap_or_default(),
        order: Order::Run(command.id.into()),
        ..Line::default()
    };
    offered.map(line).collect()
}

/// Those found by their title first, then by their project, their branch or the number of their pull request.
fn named<'a>(view: &View<'a>, written: &str) -> Vec<Line<'a>> {
    let known = |thread: &Thread| {
        let project = thread.project_id.and_then(|project| view.store.project(project));
        let project = project.map_or("", |project| project.name.as_str());
        let pull = view.store.pull(thread.id).map(|pull| format!("#{}", pull.number)).unwrap_or_default();
        format!("{} {project} {} {pull}", thread.title, thread.branch.as_deref().unwrap_or_default())
    };
    let mut named = all(view, true);
    named.retain(|(thread, _)| answers(&known(thread), written));
    named.sort_by_key(|(thread, _)| !answers(&thread.title, written));
    grouped(view, named)
}

/// A place where the words were said.
fn said<'a>(view: &View<'a>, found: &Match) -> Option<Line<'a>> {
    let words = view.set.words;
    let thread = view.store.thread(view.store.root(found.thread_id))?;
    let about = words.said_by(found.role, &found.snippet.replace('\n', " "));
    let order = Order::Read(found.thread_id, found.message_id);
    Some(Line { about, order, ..line(view, thread, words.say(MENTIONS), State::Rests) })
}

/// Where the words were said in the conversation on screen, the last first: in what the window holds of it, then in what
/// the core found further up.
fn within<'a>(view: &View<'a>, written: &str, found: &[Match]) -> Vec<Line<'a>> {
    let (Some(open), Some(first)) = (&view.store.open, written.split_whitespace().next()) else {
        return Vec::new();
    };
    let known = open.messages.iter().rev().flat_map(|message| {
        let texts =
            message.parts.iter().filter_map(|part| if let Part::Text(text) = part { Some(&*text.text) } else { None });
        texts.filter(|text| answers(text, written)).map(|text| (&message.head, around(text, first)))
    });
    let known = known.map(|(head, said)| (head.id, head.role, head.created_at, said));
    let further = found.iter().filter(|found| {
        found.thread_id == open.thread && !open.messages.iter().any(|message| message.head.id == found.message_id)
    });
    let further = further.map(|found| (found.message_id, found.role, found.message_created_at, found.snippet.clone()));
    let line = |(id, role, at, said): (MessageId, Role, Time, String)| Line {
        title: view.set.words.say(if role == Role::User { Text("You", "Vous") } else { Text("Agent", "Agent") }),
        mark: if role == Role::User { icon::PENCIL } else { icon::BOT },
        about: said.replace('\n', " "),
        last: view.set.words.ago(at),
        order: Order::Read(open.thread, id),
        ..Line::default()
    };
    known.chain(further).take(PASSAGES).map(line).collect()
}

/// The words around the first place where this one is.
fn around(text: &str, word: &str) -> String {
    let at = text.to_lowercase().find(&word.to_lowercase()).unwrap_or_default();
    let before = text.char_indices().map(|(index, _)| index).take_while(|index| *index <= at).collect::<Vec<_>>();
    let from = before.iter().rev().nth(24).copied().unwrap_or_default();
    text[from..].chars().take(160).collect()
}
