//! The conversations by their names, and by what else a person knows of them: their project, their model, their branch,
//! their pull request and their machine. They are looked through once for what is written, not at each frame.

use super::placed;
use crate::{
    app::{Machines, Order, Seat, Shown, View},
    asks,
    export::BRANCH,
    order::{State, needs, spoken, state},
    palette::Line,
    row,
    spelling::{has, plain},
    store::Store,
    texts::{ARCHIVED_ONES, DONE_ONES, MODEL, NEEDS_YOU, OPEN_CONVERSATION, RECENT, Text, WORKING_WORD},
    theme::icon,
};
use api::{ProjectId, ThreadId, threads::Thread};
use std::cmp::Reverse;

const PULL: Text = Text("Pull request", "Pull request");
const OF_ANOTHER: Text = Text("in {}", "dans {}");
/// How many of each group are shown before anything is written, how many that answer, and how many inside one project.
/// Those that need the person and those at work are never left out.
const RESTS: [usize; 5] = [usize::MAX, usize::MAX, 6, 3, 0];
const ANSWERS: [usize; 5] = [usize::MAX, usize::MAX, 8, 6, 6];
const WITHIN: usize = 40;

/// What is known of a conversation besides its title, in the order of what it is worth.
#[derive(Clone, Copy, PartialEq)]
enum Why {
    Project,
    Model,
    Branch,
    Pull,
    Parent,
    Machine,
}

struct Hit {
    seat: Seat,
    thread: ThreadId,
    group: Text,
    state: State,
    /// What answers when the title does not. The project and the machine are at the end of the line already.
    why: Option<Why>,
    /// How many of its group were left out, said by the first.
    more: usize,
}

/// A project, and the machine it is on.
pub type Within = (Seat, ProjectId);

/// The words, the project, and how the lists were.
type Asked = (String, Option<Within>, Vec<(Seat, u64)>);

#[derive(Default)]
pub struct Names {
    /// What they were looked for with.
    of: Option<Asked>,
    hits: Vec<Hit>,
}

impl Names {
    /// Before anything is written: those that need the person, those at work, then the last ones. Then those that
    /// answer, in the same groups, the closest first. Those of all the machines are together.
    pub fn lines<'a>(&mut self, view: &View<'a>, written: &str, within: Option<Within>) -> Vec<Line<'a>> {
        let versions = view.machines.stores().map(|(seat, store)| (seat, store.version));
        let same = |of: &Asked| of.0 == written && of.1 == within && versions.clone().eq(of.2.iter().copied());
        if !self.of.as_ref().is_some_and(same) {
            self.hits = find(view.machines, &plain(written), within);
            self.of = Some((written.into(), within, versions.collect()));
        }
        self.hits.iter().filter_map(|hit| hit.line(view)).collect()
    }
}

fn find(machines: Machines, written: &str, within: Option<Within>) -> Vec<Hit> {
    let known = |(seat, store): (Seat, &Store), thread: &Thread| {
        // A subagent is found by its words, and does not take the place of what a person began. What it was for is over
        // with it.
        (thread.parent_thread_id.is_none() || !written.is_empty() && !thread.archived)
            && !is_of_mochi(store, thread)
            && !thread.incognito
            && (!written.is_empty() || !thread.archived || thread.done_at.is_some())
            && within.is_none_or(|within| thread.project_id.map(|project| (seat, project)) == Some(within))
    };
    let mut found = Vec::new();
    for (seat, store) in machines.stores() {
        let machine = if machines.is_several() { plain(machines.name(seat)) } else { String::new() };
        let answers = store.threads.iter().filter(|thread| known((seat, store), thread));
        let close = |thread| closeness(store, thread, &machine, written).map(|close| ((seat, store), thread, close));
        found.extend(answers.filter_map(close));
    }
    found.sort_by_key(|(_, thread, (far, _))| (*far, thread.parent_thread_id.is_some(), Reverse(spoken(thread))));
    let groups = [NEEDS_YOU, WORKING_WORD, RECENT, DONE_ONES, ARCHIVED_ONES];
    let mut hits = groups.map(|group| (group, Vec::new()));
    let most = if written.is_empty() { RESTS } else { ANSWERS };
    for ((seat, store), thread, (_, why)) in found {
        let asks = store.request(thread.id).is_some();
        let state = if asks { State::Waits } else { state(thread).0 };
        let (group, state) = match state {
            _ if thread.archived => (if thread.done_at.is_some() { 3 } else { 4 }, State::Rests),
            state if state == State::Waits || needs(thread) => (0, state),
            state if state.is_busy() => (1, state),
            state => (2, state),
        };
        // Those put away answer inside a project only once something is written.
        let most = if within.is_some() && most[group] > 0 { WITHIN.max(most[group]) } else { most[group] };
        let (group, list): &mut (Text, Vec<Hit>) = &mut hits[group];
        if list.len() < most {
            list.push(Hit { seat, thread: thread.id, group: *group, state, why, more: 0 });
        } else if let Some(first) = list.first_mut() {
            first.more += 1;
        }
    }
    hits.into_iter().flat_map(|(_, list)| list).collect()
}

/// How far from its title the words are, and where when it is elsewhere. Nothing when one of them is nowhere.
fn closeness(store: &Store, thread: &Thread, machine: &str, written: &str) -> Option<(usize, Option<Why>)> {
    let title = plain(&thread.title);
    if has(&title, written) {
        // The beginning of a word is what a person types.
        let begins = |word: &str| title.starts_with(word) || title.contains(&format!(" {word}"));
        return Some((usize::from(!written.split_whitespace().all(begins)), None));
    }
    let project = thread.project_id.and_then(|project| store.project(project));
    let number = store.pull(thread.id).map(|pull| pull.number.to_string());
    let others = [
        (Why::Project, plain(project.map_or("", |project| &project.name))),
        (Why::Model, plain(row::model(store, thread))),
        (Why::Branch, plain(thread.branch.as_deref().unwrap_or_default())),
        (Why::Pull, number.unwrap_or_default()),
        (Why::Parent, plain(parent(store, thread))),
        (Why::Machine, machine.into()),
    ];
    let (mut far, mut why) = (0, None);
    for word in written.split_whitespace().filter(|word| !title.contains(word)) {
        let is_at = |(what, text): &(Why, String)| match what {
            Why::Pull => word.strip_prefix('#').unwrap_or(word) == text,
            _ => text.contains(word),
        };
        let at = others.iter().position(is_at)?;
        far += at + 2;
        why = why.filter(|why| !matches!(why, Why::Project | Why::Machine)).or(Some(others[at].0));
    }
    Some((far, why))
}

/// Whether it is that of a mochi, which has a line of its own, or one where the mochi looks after its memory.
fn is_of_mochi(store: &Store, thread: &Thread) -> bool {
    let parent = thread.parent_thread_id.filter(|_| thread.project_id.is_none()).and_then(|id| store.thread(id));
    thread.agent_session_id.is_some() || parent.is_some_and(|parent| parent.agent_session_id.is_some())
}

/// The title of the conversation that a subagent works for.
fn parent<'a>(store: &'a Store, thread: &Thread) -> &'a str {
    thread.parent_thread_id.and_then(|parent| store.thread(parent)).map_or("", |parent| &parent.title)
}

impl Hit {
    fn line<'a>(&self, view: &View<'a>) -> Option<Line<'a>> {
        let view = &view.at(self.seat)?;
        let thread = view.store.thread(self.thread)?;
        let line = line(view, thread, view.set.words.say(self.group), self.state);
        let said = |what: Text, text: &str| view.set.words.named(what, text);
        let about = match self.why {
            None | Some(Why::Project | Why::Machine | Why::Parent) if thread.parent_thread_id.is_some() => {
                view.set.words.fill(OF_ANOTHER, parent(view.store, thread))
            }
            None | Some(Why::Project | Why::Machine | Why::Parent) if self.group == NEEDS_YOU => {
                view.store.request(thread.id).map(|asked| asks::about(view.set.words, asked)).unwrap_or_default()
            }
            None | Some(Why::Project | Why::Machine | Why::Parent) => String::new(),
            Some(Why::Model) => said(MODEL, row::model(view.store, thread)),
            Some(Why::Branch) => said(BRANCH, thread.branch.as_deref()?),
            Some(Why::Pull) => said(PULL, &format!("#{}", view.store.pull(thread.id)?.number)),
        };
        Some(Line { about, more: self.more, ..line })
    }
}

/// A conversation of the machine in view, as the search shows it.
pub fn line<'a>(view: &View<'a>, thread: &'a Thread, group: &'a str, state: State) -> Line<'a> {
    let project = thread.project_id.and_then(|project| view.store.project(project));
    let line = Line {
        group,
        project,
        goes: OPEN_CONVERSATION,
        mark: icon::FOLDER,
        title: &thread.title,
        end: project.map_or("", |project| &project.name),
        last: view.set.words.ago(spoken(thread)),
        state,
        order: Order::Show(Shown::Thread(thread.id)),
        ..Line::default()
    };
    placed(view, line)
}
