//! One reading of a pull request.

use super::{news::short, remarks::Remark};
use api::pulls::{BaseFailure, Checks, LinkedPullRequest, Queue, Seen};

/// What GitHub shows at one moment.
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
    /// Where the comments go on that are older than these.
    pub earlier: Option<String>,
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

impl Run {
    /// When it last moved.
    pub fn at(&self) -> &str {
        if self.finished.is_empty() { &self.started } else { &self.finished }
    }

    /// The one of two of the same name that has the word.
    pub fn rank(&self) -> (bool, &str) {
        (self.state == RunState::Running, self.at())
    }

    /// The same check that fails again is another failure. A status that is only written again is not.
    pub fn key(&self) -> String {
        [&self.name, &self.conclusion, &self.url, self.moment()].join("\n")
    }

    /// When it ran, if it did more than say something.
    pub fn moment(&self) -> &str {
        if self.workflow.is_some() { self.at() } else { "" }
    }

    /// The rules of a branch name a check without its workflow. One that a workflow calls has its own name: `a / b`.
    fn is(&self, required: &str) -> bool {
        let workflow = self.workflow.as_ref().filter(|workflow| !workflow.is_empty());
        let own = workflow.and_then(|workflow| self.name.strip_prefix(&**workflow)?.strip_prefix(" / "));
        own.unwrap_or(&self.name) == required
    }
}

impl Reading {
    /// What tells whether checks still run. Statuses only where there is nothing else: one that a bot left can wait
    /// for ever.
    pub fn jobs(&self) -> Vec<&Run> {
        let jobs: Vec<_> = self.runs.iter().filter(|run| run.workflow.is_some()).collect();
        if jobs.is_empty() { self.runs.iter().collect() } else { jobs }
    }

    /// How many checks that have to pass have not begun. None of a draft, which cannot be merged.
    pub fn waiting(&self) -> usize {
        let is_known = |name: &str| self.runs.iter().any(|run| run.is(name));
        if self.link.draft { 0 } else { self.required.iter().filter(|name| !is_known(name)).count() }
    }

    pub fn seen(&self) -> Seen {
        let count = |state| self.runs.iter().filter(|run| run.state == state).count();
        Seen {
            checked_at: self.link.checked_at,
            head: short(&self.head).into(),
            base: self.link.base.clone(),
            checks: Checks {
                total: self.runs.len() + self.waiting(),
                running: count(RunState::Running) + self.waiting(),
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
}
