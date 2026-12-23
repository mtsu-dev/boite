//! Folders of their own for conversations: a worktree of the project, on a branch.

use crate::{
    DEVICE, Empty, Json, OWNER, ProjectId, ThreadId, Time, TurnId, call::methods, none, projects::ProjectParams,
    threads::Thread,
};
use serde::{Deserialize, Serialize};

/// What removing a worktree would lose, and who works in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Worktree {
    pub path: String,
    pub branch: Option<String>,
    /// Something in it is not committed.
    pub dirty: bool,
    /// It has commits that no other branch has.
    pub unmerged: bool,
    /// The default branch has all that those commits did, by other commits.
    pub applied: bool,
    /// Git still knows it, but its folder is gone.
    pub missing: bool,
    pub thread_id: Option<ThreadId>,
    pub thread_title: Option<String>,
    pub thread_archived: bool,
}

/// What a removed worktree had that was committed nowhere, kept as a commit.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recovery {
    /// Where the worktree was.
    pub path: String,
    pub commit: Option<String>,
    /// The name of the commit in the repository.
    pub recovery_path: String,
}

/// The first commit of a new worktree.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Start {
    pub commit: String,
    /// The branch it was taken from when the remote did not answer.
    #[serde(default, skip_serializing_if = "none")]
    pub fallback: Option<String>,
    /// That branch and the one of the remote each had commits the other had not.
    #[serde(default, skip_serializing_if = "none")]
    pub diverged: Option<bool>,
}

/// The core removed the worktree of a conversation that is over.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeRemoved {
    pub path: String,
    pub branch: Option<String>,
    pub branch_deleted: bool,
    pub reason: RemovedBecause,
    #[serde(default, skip_serializing_if = "none")]
    pub pull_request: Option<MergedIn>,
    pub removed_at: Time,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RemovedBecause {
    /// Nothing in it was missing elsewhere.
    Clean,
    /// A pull request was merged with exactly what it held. An older Boite says it apart from `Clean`.
    PrMerged,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MergedIn {
    pub number: u64,
    pub url: String,
}

/// The folder of a conversation is gone, and a person has to choose another.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderGone {
    pub path: String,
    pub at: Time,
    /// The turn that found out.
    pub turn_id: Option<TurnId>,
    pub branch: Option<String>,
    /// Whether the project can give it a new worktree.
    pub worktree: bool,
}

methods! {
    List = "worktrees.list" (ProjectParams) -> Vec<Worktree>, OWNER;
    Remove = "worktrees.remove" (RemoveParams) -> Removed, OWNER;
    Recoveries = "worktrees.recoveries" (Empty) -> Vec<Recovery>, OWNER;
    /// What the automatic cleanup would do to each worktree, done only when asked to.
    Cleanup = "storage.cleanup" (CleanupParams) -> Report, OWNER;
    RecoverFolder = "threads.recoverFolder" (RecoverParams) -> Json<Thread>, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveParams {
    pub project_id: ProjectId,
    pub path: String,
    #[serde(default)]
    pub force: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Removed {
    pub ok: bool,
    /// `false` when git kept the branch, or there was none.
    pub branch_deleted: bool,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct CleanupParams {
    #[serde(default)]
    pub apply: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub applied: bool,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub kind: ItemKind,
    pub path: String,
    pub project_id: Option<ProjectId>,
    pub branch: Option<String>,
    pub action: Action,
    pub reason: String,
    #[serde(default, skip_serializing_if = "none")]
    pub done: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemKind {
    Worktree,
    /// A folder in one of those a person named for passing work.
    Scratch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    /// The folder goes, and the branch with it.
    Remove,
    /// The folder goes. The branch stays, and the next message checks it out again.
    Retire,
    Keep,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoverParams {
    pub thread_id: ThreadId,
    pub action: FolderAction,
    #[serde(default, skip_serializing_if = "none")]
    pub project_id: Option<ProjectId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FolderAction {
    /// Look again.
    Check,
    /// Work in the folder of a project.
    Folder,
    /// Work in a new worktree.
    Worktree,
    /// None of them.
    #[serde(other)]
    Unknown,
}
