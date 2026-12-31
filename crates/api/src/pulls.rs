//! Pull requests: those a conversation is about, and what Boite tells its agent of them.

use crate::{
    AGENT,
    Audience::Watchers,
    DEVICE, ThreadId, Time,
    call::{events, methods},
    none,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum PullState {
    Open,
    Closed,
    Merged,
}

/// A pull request that a conversation is about.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkedPullRequest {
    pub url: String,
    /// `owner/name`.
    pub repository: String,
    pub number: u64,
    pub title: String,
    pub state: PullState,
    pub draft: bool,
    pub head: String,
    pub base: String,
    /// Empty when GitHub no longer has it.
    pub head_repository: String,
    /// When the reading that said this began.
    pub checked_at: Time,
    /// Why the last reading failed.
    #[serde(default, skip_serializing_if = "none")]
    pub error: Option<String>,
}

/// What the row of a conversation shows of its pull request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Badge {
    pub number: u64,
    pub url: String,
    pub state: PullState,
}

/// A pull request read on GitHub for an agent, which is woken when it needs a look.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PullRequestWatch {
    pub url: String,
    pub repository: String,
    pub number: u64,
    pub since: Time,
    pub seen: Option<Seen>,
    /// Why the last reading got no answer.
    pub paused: Option<Paused>,
}

impl PullRequestWatch {
    /// Whether its checks, or the queue it stands in, still have to say how it goes.
    pub fn waits(&self) -> bool {
        self.seen.as_ref().is_none_or(|seen| seen.checks.running > 0 || seen.queue.is_some())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Seen {
    pub checked_at: Time,
    /// The commit, abbreviated.
    pub head: String,
    pub base: String,
    pub checks: Checks,
    #[serde(default, skip_serializing_if = "none")]
    pub base_failure: Option<BaseFailure>,
    pub conflicting: bool,
    /// Behind a base that only takes branches that are up to date. An older version did not look.
    #[serde(default)]
    pub behind: bool,
    pub queue: Option<Queue>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Checks {
    pub total: usize,
    pub running: usize,
    pub failed: usize,
}

/// The first check that fails on the base itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BaseFailure {
    pub sha: String,
    pub name: String,
    pub conclusion: String,
    pub url: String,
}

/// Its place in the merge queue: 1 is next.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Queue {
    pub position: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Paused {
    pub reason: PauseReason,
    pub until: Time,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PauseReason {
    RateLimit,
    Unreachable,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub url: String,
    pub title: String,
    pub body: String,
    pub state: PullState,
    pub head: String,
    pub base: String,
    pub checked_at: Time,
    pub checks: Vec<Check>,
    /// Those of the discussion and of the lines, the oldest first.
    pub comments: Vec<Comment>,
    pub reviews: Vec<Comment>,
    /// GitHub has more than this.
    pub truncated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    /// In the words of GitHub: `SUCCESS`, `IN_PROGRESS`.
    pub state: String,
    pub url: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Comment {
    pub author: String,
    pub body: String,
    pub url: String,
    /// As GitHub writes it: `2026-12-22T10:00:00Z`.
    pub at: String,
    /// Where in the files.
    #[serde(default, skip_serializing_if = "none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub line: Option<u32>,
    /// What a review says: `APPROVED`, `CHANGES_REQUESTED`.
    #[serde(default, skip_serializing_if = "none")]
    pub state: Option<String>,
}

/// One page of the files a pull request changes.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullFiles {
    pub files: Vec<PullFile>,
    pub page: u32,
    pub has_more: bool,
    pub truncated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullFile {
    pub path: String,
    #[serde(default, skip_serializing_if = "none")]
    pub previous_path: Option<String>,
    pub status: String,
    pub additions: u32,
    pub deletions: u32,
    /// None for a file that is not text.
    pub patch: Option<String>,
    /// How many characters of the patch were left out.
    #[serde(default, skip_serializing_if = "none")]
    pub omitted: Option<usize>,
}

methods! {
    /// The one a row shows: a link, or the pull request of its branch.
    Badged = "threads.pullRequest" (LookParams) -> Option<Badge>, DEVICE;
    Linked = "threads.pullRequests" (LookParams) -> Vec<LinkedPullRequest>, DEVICE | AGENT;
    Link = "threads.linkPullRequest" (LinkParams) -> Vec<LinkedPullRequest>, AGENT;
    Unlink = "threads.unlinkPullRequest" (LinkParams) -> Vec<LinkedPullRequest>, AGENT;
    ReadReview = "threads.pullRequestReview" (LinkParams) -> Review, DEVICE;
    ReadFiles = "threads.pullRequestFiles" (FilesParams) -> PullFiles, DEVICE;
    Watch = "threads.watchPullRequest" (WatchParams) -> PullRequestWatch, AGENT;
    /// One of them, or all. Answers with those left.
    Unwatch = "threads.unwatchPullRequest" (WatchParams) -> Vec<PullRequestWatch>, DEVICE | AGENT;
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LookParams {
    pub thread_id: ThreadId,
    /// Asks GitHub again, whatever is known.
    #[serde(default)]
    pub refresh: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkParams {
    pub thread_id: ThreadId,
    pub url: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilesParams {
    pub thread_id: ThreadId,
    pub url: String,
    pub page: u32,
    /// This file of the page alone, with more of its patch.
    #[serde(default, skip_serializing_if = "none")]
    pub path: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchParams {
    pub thread_id: ThreadId,
    /// Or the number of a linked one. The only one there is when absent.
    #[serde(default, skip_serializing_if = "none")]
    pub url: Option<String>,
}

events! {
    LinksChanged = "threads.pullRequestsChanged", |event| Watchers(event.thread_id), DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinksChanged {
    pub thread_id: ThreadId,
    pub pull_requests: Vec<LinkedPullRequest>,
}
