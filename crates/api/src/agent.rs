//! What an agent asks about itself, through the `boite` command.

use crate::{AGENT, ProjectId, ThreadId, Time, call::methods, none};
use serde::{Deserialize, Serialize};

/// The variables every agent process finds, by which `boite` knows whom it speaks for.
pub mod env {
    pub const URL: &str = "BOITE_CORE_URL";
    pub const TOKEN: &str = "BOITE_AGENT_TOKEN";
    pub const THREAD: &str = "BOITE_THREAD_ID";
}

methods! {
    Where = "agent.where" (OwnParams) -> Place, AGENT;
    /// Those it can name, its own among them.
    Projects = "agent.projects" (OwnParams) -> Vec<Known>, AGENT;
    State = "agent.state" (StateParams) -> Reading, AGENT;
}

/// The conversation of the agent that asks. The core refuses any other.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnParams {
    pub thread_id: ThreadId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    pub thread_id: ThreadId,
    pub title: String,
    pub project_id: Option<ProjectId>,
    pub project_path: Option<String>,
    pub cwd: String,
    pub branch: Option<String>,
    /// Whether `cwd` is not the folder of the project itself.
    pub worktree: bool,
    pub provider_id: String,
    pub model: String,
}

/// A project, as an agent sees it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Known {
    pub id: ProjectId,
    pub name: String,
    pub path: String,
    pub repository: bool,
    /// Whether each conversation has a folder of its own in it.
    pub drafts: bool,
    pub current: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StateParams {
    /// An owner names none.
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    pub domain: String,
}

/// A part of what the user sees in the app.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "domain", rename_all = "camelCase")]
pub enum Reading {
    Version { version: Version },
    Inbox { inbox: Vec<InboxRow> },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Version {
    pub version: String,
    pub channel: String,
    /// The updates it follows. None yet.
    pub track: Option<String>,
    pub platform: String,
    pub arch: String,
    pub build: String,
    /// The version of Bun, for the TypeScript core.
    pub bun: Option<String>,
}

/// A conversation that waits for the user, or has something new to read.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxRow {
    pub thread_id: ThreadId,
    pub title: String,
    pub project: Option<String>,
    /// `question`, `permission`, `failed` or `done`.
    pub kind: String,
    /// `needs` the user, or `updates` to read.
    pub section: String,
    pub nested: bool,
    pub at: Time,
}
