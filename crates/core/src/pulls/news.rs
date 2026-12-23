//! What is new on a pull request: a pure function of what an agent was told and of what GitHub shows now, and the
//! words it is told in.

use super::{former::Known, remarks::Remark};
use api::{
    pulls::{BaseFailure, Checks, LinkedPullRequest, PullState, Queue, Seen},
    triggers::Moment,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Lines of a list.
const LISTED: usize = 10;

/// One reading of GitHub.
#[derive(Clone, Debug)]
pub struct Reading {
    pub link: LinkedPullRequest,
    /// The last commit.
    pub head: String,
    pub runs: Vec<Run>,
    /// The checks its base asks for, whether they began or not.
    pub required: Vec<String>,
    /// What fails on the base itself.
    pub base: Option<BaseRun>,
    pub base_head: String,
    /// The reviews that somebody asked for, and those that ask for changes.
    pub asked: Vec<String>,
    pub refused: Vec<String>,
    /// None while GitHub works it out.
    pub conflicting: Option<bool>,
    pub behind: Option<bool>,
    pub queue: Option<Queue>,
    pub closed_by: Option<String>,
    pub closed_at: Option<String>,
    /// Moves with every remark.
    pub stamp: String,
    /// The oldest first. None when they were not asked for.
    pub remarks: Option<Vec<Remark>>,
    /// GitHub has more than this.
    pub more: bool,
    pub body: String,
    /// The login it was read under: what that one writes is the agent's own.
    pub viewer: String,
}

/// A check, or the status that something else than a workflow left.
#[derive(Clone, Debug)]
pub struct Run {
    pub name: String,
    /// None for a status.
    pub workflow: Option<String>,
    pub state: RunState,
    /// In the words of GitHub.
    pub conclusion: String,
    pub url: String,
    pub started: String,
    pub finished: String,
    pub required: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunState {
    Running,
    Passed,
    Failed,
}

#[derive(Clone, Debug)]
pub struct BaseRun {
    pub sha: String,
    pub run: Run,
}

/// What an agent knows of a pull request.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    head: String,
    /// The runs that failed, and the checks that passed.
    failed: Vec<String>,
    passed: Vec<String>,
    base: Option<String>,
    conflicting: bool,
    behind: bool,
    queued: bool,
    /// The moment of the last remark, and those of that very second.
    through: String,
    remarks: Vec<String>,
    pub stamp: String,
    /// None in what an older Boite kept: it did not look.
    asked: Option<Vec<String>>,
    refused: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Change {
    kind: Kind,
    /// The commit, the branch or the person it is about.
    on: String,
    /// Each with what tells it from the others.
    items: Vec<(String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Base,
    Failed,
    Passed,
    Remarks,
    Conflict,
    Dequeued,
    Behind,
    Merged,
    Closed,
}

impl Run {
    /// When it last moved.
    pub fn at(&self) -> &str {
        if self.finished.is_empty() { &self.started } else { &self.finished }
    }

    /// The one of two of the same name that has the word.
    pub fn rank(&self) -> (bool, &str) {
        (self.state == RunState::Running, self.at())
    }

    /// The same check that fails again is another failure.
    fn key(&self) -> String {
        [&self.name, &self.conclusion, &self.url, self.at()].join("\n")
    }

    fn is(&self, required: &str) -> bool {
        self.name.strip_suffix(required).is_some_and(|rest| rest.is_empty() || rest.ends_with(" / "))
    }

    fn line(&self) -> String {
        let how = if self.conclusion == "FAILURE" { String::new() } else { format!(" ({})", plain(&self.conclusion)) };
        format!("{}{how}{}", self.name, after(&self.url))
    }
}

impl From<Known> for Memory {
    fn from(known: Known) -> Self {
        let Known { head, passed, conflicting, behind, queued, remarks_through, remark_ids } = known;
        let (head, through, remarks) = (head.unwrap_or_default(), remarks_through, remark_ids);
        Self { head, passed, conflicting, behind, queued, through, remarks, ..Self::default() }
    }
}

impl Memory {
    /// What an agent knows that has just been shown `reading`.
    pub fn of(reading: &Reading) -> Self {
        news(&Self::default(), reading).1
    }
}

/// What to tell an agent that knows `memory`, and what it knows then.
pub fn news(memory: &Memory, reading: &Reading) -> (Vec<Change>, Memory) {
    let mut told = vec![];
    let mut next = memory.clone();
    next.base = reading.base.as_ref().map(|base| format!("{}\n{}", base.sha, base.run.key()));
    if let Some(BaseRun { sha, run }) = &reading.base
        && next.base != memory.base
    {
        let what = format!("({}): {} failed ({}){}", short(sha), run.name, plain(&run.conclusion), after(&run.url));
        told.push(Change::new(Kind::Base, &reading.link.base, vec![(next.base.clone().unwrap_or_default(), what)]));
    }
    checks(&mut next, reading, &mut told);
    if let Some(remarks) = &reading.remarks {
        let new: Vec<_> = remarks.iter().filter(|remark| next.is_new(remark)).collect();
        let asks = new.iter().filter(|remark| remark.asks(&reading.viewer));
        let items: Vec<_> = asks.map(|remark| (remark.id.clone(), remark.line())).collect();
        if !items.is_empty() {
            told.push(Change::new(Kind::Remarks, "", items));
        }
        if let Some(last) = new.iter().map(|remark| &remark.at).max() {
            if *last != next.through {
                (next.through, next.remarks) = (last.clone(), vec![]);
            }
            next.remarks.extend(new.iter().filter(|remark| remark.at == *last).map(|remark| remark.id.clone()));
        }
        next.stamp.clone_from(&reading.stamp);
    }
    next.conflicting = reading.conflicting.unwrap_or(memory.conflicting);
    next.behind = reading.behind.unwrap_or(memory.behind);
    next.queued = reading.queue.is_some();
    next.asked = Some(reading.asked.clone());
    next.refused = Some(reading.refused.clone());
    let new = [
        (Kind::Conflict, next.conflicting && !memory.conflicting),
        (Kind::Dequeued, memory.queued && !next.queued),
        // The queue brings a branch up to date by itself.
        (Kind::Behind, next.behind && !memory.behind && !next.queued),
    ];
    told.extend(new.iter().filter(|new| new.1).map(|new| Change::new(new.0, &reading.link.base, vec![])));
    (told, next)
}

/// What of it may wake a mochi, each with what tells it from the same thing at another time.
pub fn moments(new: &[Change], memory: &Memory, reading: &Reading) -> Vec<(Moment, String)> {
    let mut found = vec![];
    for change in new {
        let failed = change.items.iter().map(|item| &item.0);
        match change.kind {
            Kind::Failed => {
                let runs = failed.filter_map(|name| reading.runs.iter().find(|run| run.name == *name));
                found.extend(runs.map(|run| (Moment::CiFailed, format!("{}\n{}", reading.head, run.key()))));
            }
            Kind::Base => found.extend(failed.map(|key| (Moment::CiFailed, key.clone()))),
            Kind::Conflict => {
                let key = json!([reading.head, reading.base_head, reading.link.base]);
                found.push((Moment::Conflict, key.to_string()));
            }
            Kind::Passed | Kind::Remarks | Kind::Dequeued | Kind::Behind | Kind::Merged | Kind::Closed => {}
        }
    }
    let lists = [
        (Moment::ReviewRequested, &memory.asked, &reading.asked),
        (Moment::ChangesRequested, &memory.refused, &reading.refused),
    ];
    for (moment, known, now) in lists {
        let Some(known) = known else { continue };
        found.extend(now.iter().filter(|id| !known.contains(id)).map(|id| (moment, id.clone())));
    }
    found
}

/// The first check that fails on a commit is told at once. The others wait until nothing runs and go together, as does
/// the word that all passed.
fn checks(next: &mut Memory, reading: &Reading, told: &mut Vec<Change>) {
    if next.head != reading.head {
        next.head.clone_from(&reading.head);
        next.failed.clear();
        next.passed.clear();
    }
    if reading.runs.is_empty() {
        return;
    }
    let jobs = reading.jobs();
    let running = reading.is_waiting() || jobs.iter().any(|run| run.state == RunState::Running);
    let failing: Vec<_> = reading.runs.iter().filter(|run| run.state == RunState::Failed).collect();
    next.failed.retain(|key| failing.iter().any(|run| run.key() == *key));
    let new: Vec<_> = failing.iter().filter(|run| !next.failed.contains(&run.key())).collect();
    if !new.is_empty() && (next.failed.is_empty() || !running) {
        // A job that starts when all others ended, to sum them up, says nothing that they did not.
        let sums_up = |run: &Run| {
            let ended = |other: &&Run| !other.finished.is_empty() && other.finished <= run.started;
            let mut others = jobs.iter().filter(|other| other.name != run.name && other.workflow == run.workflow);
            run.required && run.workflow.is_some() && !run.started.is_empty() && others.all(ended)
        };
        if next.failed.is_empty() || !new.iter().all(|run| sums_up(run)) {
            let items = new.iter().map(|run| (run.name.clone(), run.line())).collect();
            told.push(Change::new(Kind::Failed, short(&reading.head), items));
        }
        next.failed = failing.iter().map(|run| run.key()).collect();
    }
    let required: Vec<_> = reading.runs.iter().filter(|run| run.required).collect();
    let (needed, kind) = if required.is_empty() { (jobs, "") } else { (required, "required ") };
    if needed.iter().any(|run| run.state == RunState::Failed) {
        next.passed.clear();
    } else if !running && needed.iter().all(|run| run.state == RunState::Passed) {
        let names: Vec<_> = needed.iter().map(|run| run.name.clone()).collect();
        let more = !kind.is_empty() && names.iter().any(|name| !next.passed.contains(name));
        if next.passed.is_empty() || more {
            let (count, s) = (names.len(), if names.len() == 1 { "" } else { "s" });
            let what = format!("All {count} {kind}check{s} passed");
            told.push(Change::new(Kind::Passed, short(&reading.head), vec![(String::new(), what)]));
        }
        next.passed = names;
    }
}

impl Reading {
    /// What tells whether checks still run. Statuses only where there is nothing else: one that a bot left can wait
    /// for ever.
    fn jobs(&self) -> Vec<&Run> {
        let jobs: Vec<_> = self.runs.iter().filter(|run| run.workflow.is_some()).collect();
        if jobs.is_empty() { self.runs.iter().collect() } else { jobs }
    }

    /// Whether a check that has to pass has not begun.
    fn is_waiting(&self) -> bool {
        !self.link.draft && self.required.iter().any(|name| !self.runs.iter().any(|run| run.is(name)))
    }

    pub fn seen(&self) -> Seen {
        let count = |state| self.runs.iter().filter(|run| run.state == state).count();
        Seen {
            checked_at: self.link.checked_at,
            head: short(&self.head).into(),
            base: self.link.base.clone(),
            checks: Checks {
                total: self.runs.len(),
                running: count(RunState::Running),
                failed: count(RunState::Failed),
            },
            base_failure: self.base.as_ref().map(|BaseRun { sha, run }| BaseFailure {
                sha: sha.clone(),
                name: run.name.clone(),
                conclusion: run.conclusion.clone(),
                url: run.url.clone(),
            }),
            conflicting: self.conflicting == Some(true),
            behind: self.behind == Some(true),
            queue: self.queue,
        }
    }

    /// That it is merged or closed. Nothing to say when the agent did it itself: under its login, while it worked.
    pub fn end(&self, at_work: bool) -> Option<Change> {
        let kind = match self.link.state {
            PullState::Open => return None,
            PullState::Merged => Kind::Merged,
            PullState::Closed => Kind::Closed,
        };
        let by = self.closed_by.as_ref()?;
        let own = at_work && by.eq_ignore_ascii_case(&self.viewer);
        (!own).then(|| Change::new(kind, by, vec![]))
    }
}

impl Memory {
    fn is_new(&self, remark: &Remark) -> bool {
        remark.at > self.through || remark.at == self.through && !self.remarks.contains(&remark.id)
    }
}

pub fn short(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}

/// `CHANGES_REQUESTED` as a person would write it.
pub fn plain(word: &str) -> String {
    word.to_lowercase().replace('_', " ")
}

pub fn after(url: &str) -> String {
    if url.is_empty() { String::new() } else { format!(" {url}") }
}

impl Change {
    fn new(kind: Kind, on: &str, items: Vec<(String, String)>) -> Self {
        Self { kind, on: on.into(), items }
    }

    pub fn said(remarks: &[Remark]) -> Self {
        let items = remarks.iter().map(|remark| (remark.id.clone(), remark.line())).collect();
        Self::new(Kind::Remarks, "", items)
    }

    fn lines(&self) -> Vec<String> {
        let Self { kind, on, items } = self;
        let first = items.first().map_or("", |item| &item.1);
        let head = match kind {
            Kind::Base => return vec![format!("- Base {on} {first}")],
            Kind::Passed => return vec![format!("- {first} on {on}.")],
            Kind::Failed => format!("- Checks failed on {on}:"),
            Kind::Remarks if items.len() == 1 => "- 1 new comment or review:".into(),
            Kind::Remarks => format!("- {} new comments or reviews:", items.len()),
            Kind::Conflict => format!("- The branch now conflicts with {on}."),
            Kind::Behind => format!(
                "- The branch is behind {on}, which requires it up to date before merging: merge {on} into it if your \
                 task asks for the merge."
            ),
            Kind::Dequeued => format!(
                "- It left the merge queue of {on} without merging: read why on the pull request, fix it and queue it \
                 again if your task asks for the merge."
            ),
            Kind::Merged => format!("- {on} merged the pull request; its watch ended."),
            Kind::Closed => format!("- {on} closed the pull request; its watch ended."),
        };
        let more = items.len().checked_sub(LISTED).filter(|more| *more > 0).map(|more| format!("  - and {more} more"));
        let listed = items.iter().take(LISTED).map(|item| format!("  - {}", item.1));
        [head].into_iter().chain(listed).chain(more).collect()
    }

    fn label(&self) -> &'static str {
        match self.kind {
            Kind::Base => "base check failed",
            Kind::Failed => "checks failed",
            Kind::Passed => "checks passed",
            Kind::Remarks => "new comments",
            Kind::Conflict => "merge conflict",
            Kind::Dequeued => "left the merge queue",
            Kind::Behind => "behind base",
            Kind::Merged => "merged",
            Kind::Closed => "closed",
        }
    }
}

/// Adds what is new to what waits to be told, and drops what is no longer so.
pub fn gather(waiting: &mut Vec<Change>, new: Vec<Change>, memory: &Memory) {
    for change in new {
        match waiting.iter_mut().find(|known| known.kind == change.kind) {
            Some(known) if known.on == change.on && matches!(change.kind, Kind::Failed | Kind::Remarks) => {
                known.items.retain(|(key, _)| !change.items.iter().any(|item| item.0 == *key));
                known.items.extend(change.items);
            }
            Some(known) => *known = change,
            None => waiting.push(change),
        }
    }
    let passed = waiting.iter().find(|change| change.kind == Kind::Passed).map(|change| change.on.clone());
    let ended = waiting.iter().any(|change| matches!(change.kind, Kind::Merged | Kind::Closed));
    waiting.retain(|change| match change.kind {
        Kind::Failed => passed.as_ref().is_none_or(|head| *head == change.on),
        Kind::Behind => memory.behind && !memory.queued && !ended,
        Kind::Dequeued => !ended,
        Kind::Base => change.items.first().map(|item| &item.0) == memory.base.as_ref(),
        _ => true,
    });
}

/// The words that wake an agent, and the line a person sees in their place.
pub fn message(updates: &[(u64, String, Vec<Change>)], hint: Option<&str>) -> (String, String) {
    let (these, they) = if updates.len() == 1 { ("this pull request", "it") } else { ("these pull requests", "they") };
    let mut lines = vec![format!("Boite is watching {these} for you and {they} changed.")];
    let mut labels = vec![];
    for (number, url, changes) in updates {
        lines.push(format!("Pull request #{number} ({url}):"));
        lines.extend(changes.iter().flat_map(Change::lines));
        labels.push(format!("#{number}: {}", changes.iter().map(Change::label).collect::<Vec<_>>().join(", ")));
    }
    let then = "Look into each item and act on it as your task requires, then end your turn: Boite keeps watching and \
                wakes you on the next change, so do not poll. `boite pr unwatch <url>` stops a watch.";
    lines.extend([String::new(), then.into()]);
    lines.extend(hint.map(str::to_string));
    (lines.join("\n"), format!("Pull request update, {}", labels.join("; ")))
}

#[cfg(test)]
mod tests;
