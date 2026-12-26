//! The conversations by their names, and by what else a person knows of them: their project, their model, their branch
//! and their pull request. They are looked through once for what is written, not at each frame.

use crate::{
    app::{Order, Shown, View},
    asks,
    export::BRANCH,
    order::{State, needs, spoken, state},
    palette::Line,
    row,
    spelling::{has, plain},
    store::Store,
    texts::{ARCHIVED_ONES, DONE_ONES, MODEL, NEEDS_YOU, RECENT, Text, WORKING_WORD},
    theme::icon,
};
use api::{ProjectId, ThreadId, threads::Thread};
use std::cmp::Reverse;

const PULL: Text = Text("Pull request", "Pull request");
/// How many of a group are shown, and how many inside one project.
const MOST: usize = 8;
const WITHIN: usize = 40;

/// What is known of a conversation besides its title, in the order of what it is worth.
#[derive(Clone, Copy, PartialEq)]
enum Why {
    Project,
    Model,
    Branch,
    Pull,
}

struct Hit {
    thread: ThreadId,
    group: Text,
    state: State,
    /// What answers when the title does not. The project is at the end of the line already.
    why: Option<Why>,
}

#[derive(Default)]
pub struct Names {
    /// What they were looked for with: the words, the project, and how the lists were.
    of: Option<(String, Option<ProjectId>, u64)>,
    hits: Vec<Hit>,
}

impl Names {
    /// Before anything is written: those that need the person, those at work, then the last ones. Then those that
    /// answer, in the same groups, the closest first.
    pub fn lines<'a>(&mut self, view: &View<'a>, written: &str, within: Option<ProjectId>) -> Vec<Line<'a>> {
        let version = view.store.version;
        let same = |of: &(String, Option<ProjectId>, u64)| of.0 == written && of.1 == within && of.2 == version;
        if !self.of.as_ref().is_some_and(same) {
            self.hits = find(view.store, &plain(written), within);
            self.of = Some((written.into(), within, version));
        }
        self.hits.iter().filter_map(|hit| hit.line(view)).collect()
    }
}

fn find(store: &Store, written: &str, within: Option<ProjectId>) -> Vec<Hit> {
    let known = |thread: &&Thread| {
        thread.parent_thread_id.is_none()
            && thread.agent_session_id.is_none()
            && !thread.incognito
            && (!written.is_empty() || !thread.archived)
            && within.is_none_or(|project| thread.project_id == Some(project))
    };
    let answers = store.threads.iter().filter(known);
    let mut found: Vec<_> =
        answers.filter_map(|thread| closeness(store, thread, written).map(|close| (thread, close))).collect();
    found.sort_by_key(|(thread, (far, _))| (*far, Reverse(spoken(thread))));
    let groups = [NEEDS_YOU, WORKING_WORD, RECENT, DONE_ONES, ARCHIVED_ONES];
    let mut hits = groups.map(|group| (group, Vec::new()));
    let most = if within.is_some() { WITHIN } else { MOST };
    for (thread, (_, why)) in found {
        let asks = store.request(thread.id).is_some();
        let state = if asks { State::Waits } else { state(thread).0 };
        let (group, state) = match state {
            _ if thread.archived => (if thread.done_at.is_some() { 3 } else { 4 }, State::Rests),
            state if state == State::Waits || needs(thread) => (0, state),
            state if state.is_busy() => (1, state),
            state => (2, state),
        };
        let (group, list) = &mut hits[group];
        if list.len() < most || matches!(*group, NEEDS_YOU | WORKING_WORD) {
            list.push(Hit { thread: thread.id, group: *group, state, why });
        }
    }
    hits.into_iter().flat_map(|(_, list)| list).collect()
}

/// How far from its title the words are, and where when it is elsewhere. Nothing when one of them is nowhere.
fn closeness(store: &Store, thread: &Thread, written: &str) -> Option<(usize, Option<Why>)> {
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
    ];
    let (mut far, mut why) = (0, None);
    for word in written.split_whitespace().filter(|word| !title.contains(word)) {
        let is_at = |(what, text): &(Why, String)| match what {
            Why::Pull => word.strip_prefix('#').unwrap_or(word) == text,
            _ => text.contains(word),
        };
        let at = others.iter().position(is_at)?;
        far += at + 2;
        why = why.filter(|why| *why != Why::Project).or(Some(others[at].0));
    }
    Some((far, why))
}

impl Hit {
    fn line<'a>(&self, view: &View<'a>) -> Option<Line<'a>> {
        let thread = view.store.thread(self.thread)?;
        let line = line(view, thread, view.set.words.say(self.group), self.state);
        let said = |what: Text, text: &str| view.set.words.named(what, text);
        let about = match self.why {
            None | Some(Why::Project) if self.group == NEEDS_YOU => {
                view.store.request(thread.id).map(|asked| asks::about(view.set.words, asked)).unwrap_or_default()
            }
            None | Some(Why::Project) => String::new(),
            Some(Why::Model) => said(MODEL, row::model(view.store, thread)),
            Some(Why::Branch) => said(BRANCH, thread.branch.as_deref()?),
            Some(Why::Pull) => said(PULL, &format!("#{}", view.store.pull(thread.id)?.number)),
        };
        Some(Line { about, ..line })
    }
}

/// A conversation as the search shows it.
pub fn line<'a>(view: &View<'a>, thread: &'a Thread, group: &'a str, state: State) -> Line<'a> {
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
