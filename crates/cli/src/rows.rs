//! A conversation on one line, the same for its owner and for a mochi.

use crate::boite::word;
use anyhow::{Result, bail};
use api::{
    ThreadId,
    mochis::Watch,
    permissions::Permission,
    projects::Project,
    pulls::Badge,
    questions::Question,
    residents::Row,
    talk::Archived,
    threads::{Thread, ThreadStatus, Wake},
};
use serde_json::json;

/// What the most of an answer is that is shown whole, and what is kept of a longer one, in characters.
const ANSWER: (usize, usize) = (4000, 3900);

fn head(machine: Option<&String>, id: ThreadId, status: &str, title: &str) -> String {
    format!("{}{id} {status} {}", machine.map(|machine| format!("{machine}/")).unwrap_or_default(), json!(title))
}

fn status(status: ThreadStatus, is_archived: bool, is_done: Option<bool>) -> String {
    let away = match (is_archived, is_done) {
        (true, Some(true)) => ",done",
        (true, _) => ",archived",
        (false, _) => "",
    };
    word(&status) + away
}

fn with(line: String, facts: impl IntoIterator<Item = Option<String>>) -> String {
    facts.into_iter().flatten().fold(line, |line, fact| line + " " + &fact)
}

pub fn line(row: &Row) -> String {
    let line = head(row.machine.as_ref(), row.id, &status(row.status, row.archived, row.done), &row.title);
    let facts = [
        row.project.as_ref().map(|project| format!("project={}", json!(project))),
        row.branch.as_ref().map(|branch| format!("branch={branch}")),
        (row.questions > 0).then(|| format!("questions={}", row.questions)),
        (row.permissions > 0).then(|| format!("permissions={}", row.permissions)),
        row.pull_request.as_ref().map(|Badge { number, state, .. }| format!("pr=#{number}:{}", word(state))),
        row.folder_gone.as_ref().map(|gone| format!("folder-gone={}", json!(gone))),
    ];
    with(line, facts)
}

fn at(machine: Option<&String>) -> Option<String> {
    Some(format!("machine={}", machine.map_or("here", String::as_str)))
}

pub fn listed(row: &Row) -> String {
    with(line(row), [at(row.machine.as_ref())])
}

pub fn archived(one: &Archived) -> String {
    let line = head(None, one.id, &status(one.status, one.archived, one.done), &one.title);
    let project = one.project.as_ref().map(|project| format!("project={}", json!(project)));
    with(line, [project, one.branch.as_ref().map(|branch| format!("branch={branch}")), at(None)])
}

/// A conversation on the desk of a mochi which is in none of its projects.
pub fn on_desk(watch: &Watch) -> String {
    let line = head(watch.machine.as_ref(), watch.thread_id, &word(&watch.state), &watch.title);
    let facts = [
        Some(format!("desk={}", word(&watch.origin))),
        watch.pull_request.as_ref().map(|pull| format!("pr=#{}:{}", pull.number, word(&pull.state))),
        watch.stalled_since.map(|_| "stalled".into()),
        at(watch.machine.as_ref()),
        watch.unreachable.as_ref().map(|why| format!("unreachable={}", json!(why))),
    ];
    with(line, facts)
}

/// The conversations of the owner, and what is around them.
pub struct Owned {
    pub projects: Vec<Project>,
    pub questions: Vec<Question>,
    pub permissions: Vec<Permission>,
}

impl Owned {
    pub fn row(&self, thread: &Thread) -> Row {
        let project = self.projects.iter().find(|project| Some(project.id) == thread.project_id);
        Row {
            id: thread.id,
            title: thread.title.clone(),
            project_id: thread.project_id,
            project: project.map(|project| project.name.clone()),
            status: thread.status,
            archived: thread.archived,
            done: (thread.archived && thread.done_at.is_some()).then_some(true),
            branch: thread.branch.clone(),
            questions: self.questions.iter().filter(|one| one.thread_id == thread.id).count(),
            permissions: self.permissions.iter().filter(|one| one.thread_id == thread.id).count(),
            pull_request: None,
            updated_at: thread.updated_at,
            last_completed_at: None,
            folder_gone: thread.folder_gone.as_ref().map(|gone| gone.path.clone()),
            machine: None,
        }
    }
}

/// When the agent asked to be woken.
pub fn woken(wake: Option<&Wake>) -> Option<String> {
    let Wake { at, reason, .. } = wake?;
    let why = reason.as_ref().filter(|why| !why.is_empty()).map(|why| format!(" ({why})"));
    Some(format!("wake: due {}{}", at.iso(), why.unwrap_or_default()))
}

pub fn permission(asked: &Permission, machine: Option<&String>) -> String {
    let there = machine.map(|machine| format!("{machine}/")).unwrap_or_default();
    let about = asked.description.as_ref().filter(|about| !about.is_empty()).map(|about| format!(" {about}"));
    format!("permission {} ({there}{}): {}{}", asked.id, asked.thread_id, asked.tool_name, about.unwrap_or_default())
}

pub fn last(answer: Option<&String>) -> String {
    format!("last answer: {}", answer.map_or("(none)", String::as_str))
}

/// An answer as it is shown: its beginning, when it is long.
pub fn answer(text: &str) -> Option<String> {
    let text = text.trim();
    let is_long = text.encode_utf16().count() > ANSWER.0;
    let shown = if is_long { start(text, ANSWER.1) + "\n[Truncated.]" } else { text.into() };
    (!text.is_empty()).then_some(shown)
}

/// The first characters of a text, counted as JavaScript does.
pub fn start(text: &str, most: usize) -> String {
    let mut left = most;
    let fits = |letter: &char| left.checked_sub(letter.len_utf16()).map(|rest| left = rest).is_some();
    text.chars().take_while(fits).collect()
}

/// A project by its id, its folder or its name.
pub fn project<'a, T>(all: &'a [T], named: &str, of: impl Fn(&T) -> [&str; 3]) -> Result<&'a T> {
    let exact = |at: usize| all.iter().find(|one| of(one)[at] == named);
    if let Some(found) = exact(0).or_else(|| exact(1)) {
        return Ok(found);
    }
    let named_so = |one: &&T| of(one)[2].to_lowercase() == named.to_lowercase();
    match all.iter().filter(named_so).collect::<Vec<_>>()[..] {
        [one] => Ok(one),
        [] => bail!("no project {named}; boite projects lists them"),
        ref several => {
            let ids = several.iter().map(|one| of(one)[0]).collect::<Vec<_>>().join(", ");
            bail!("{} projects are named {named}; name one by its id: {ids}", several.len())
        }
    }
}

pub fn of_owner<'a>(all: &'a [Project], named: &str) -> Result<&'a Project> {
    project(all, named, |one| [one.id.as_str(), &one.path, &one.name])
}
