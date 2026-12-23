//! What an agent asks about itself, through the `boite` command.

use crate::{
    AGENT, AccountId, Json, ProjectId, ThreadId, Time, TurnId,
    call::methods,
    context::Asked,
    letters::Address,
    none,
    threads::{Thread, ThreadParams},
};
use serde::{Deserialize, Serialize};

/// The variables every agent process finds, by which `boite` knows whom it speaks for.
pub mod env {
    pub const URL: &str = "BOITE_CORE_URL";
    pub const TOKEN: &str = "BOITE_AGENT_TOKEN";
    pub const THREAD: &str = "BOITE_THREAD_ID";
    /// The program that the `boite` of a package starts.
    pub const CORE: &str = "BOITE_CORE_EXECUTABLE";
}

methods! {
    Where = "agent.where" (ThreadParams) -> Place, AGENT;
    /// Those it can name, its own among them.
    Projects = "agent.projects" (ThreadParams) -> Vec<Known>, AGENT;
    /// Makes a folder a project, as the user does.
    AddProject = "agent.addProject" (AddProjectParams) -> AddedProject, AGENT;
    /// Reads or changes how the user groups the projects. The answer is how they are then.
    Categories = "agent.projectCategories" (CategoriesParams) -> Vec<Grouped>, AGENT;
    State = "agent.state" (StateParams) -> Reading, AGENT;
    /// Puts its own conversation in Done, once its turn is over and the user has read the answer.
    Finish = "agent.done" (FinishParams) -> Finished, AGENT;
    /// Starts an ordinary conversation, whose first answer comes back to it.
    SpawnThread = "agent.spawn" (SpawnThreadParams) -> Spawned, AGENT;
    /// What a conversation runs on, or what it is to run on.
    SetModel = "agent.model" (SetModelParams) -> ModelSet, AGENT;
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
    /// The name of its category.
    #[serde(default, skip_serializing_if = "none")]
    pub category: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddProjectParams {
    pub thread_id: ThreadId,
    pub path: String,
    #[serde(default, skip_serializing_if = "none")]
    pub name: Option<String>,
    /// Another machine of the group, on which the folder is.
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AddedProject {
    #[serde(flatten)]
    pub project: Known,
    /// Not when it was one already: nothing changed then.
    pub added: bool,
    /// The machine it is on, by the name to use, when it is another one.
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoriesParams {
    pub thread_id: ThreadId,
    pub action: Change,
}

/// What becomes of the categories. They and the projects go by id or by name.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Change {
    List,
    Add {
        name: String,
    },
    Rename {
        category: String,
        name: String,
    },
    Remove {
        category: String,
    },
    /// Those that are not named follow, as they were.
    Order {
        categories: Vec<String>,
    },
    Set {
        project: String,
        category: Option<String>,
    },
}

/// A category with the names of its projects.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Grouped {
    pub id: String,
    pub name: String,
    pub projects: Vec<String>,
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

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FinishParams {
    pub thread_id: ThreadId,
    /// Does not wait for the user to read the answer.
    #[serde(default, skip_serializing_if = "none")]
    pub now: Option<bool>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finished {
    pub thread_id: ThreadId,
    pub when: Leaves,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Leaves {
    TurnEnd,
    /// When the user has read the answer.
    Read,
    Done,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnThreadParams {
    pub thread_id: ThreadId,
    /// Its id, its name or its folder.
    pub project: String,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub worktree: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub context: Option<Asked>,
    pub request_id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub speed: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spawned {
    pub thread: Json<Thread>,
    pub turn_id: TurnId,
    pub address: Address,
    /// The name of its project.
    pub project: String,
    /// What to call the machine it is on, when that is another one.
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<String>,
}

/// A conversation that another one names in a message.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadLink {
    pub thread_id: ThreadId,
    pub title: String,
    pub project_id: Option<ProjectId>,
    pub project: Option<String>,
    /// The name of its machine, when that is another one.
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetModelParams {
    pub thread_id: ThreadId,
    /// Its own conversation when absent.
    #[serde(default, skip_serializing_if = "none")]
    pub target: Option<ThreadId>,
    /// `provider/model`. Without it and without an effort, nothing changes.
    #[serde(default, skip_serializing_if = "none")]
    pub model: Option<String>,
    /// Which one a model of another agent runs on, where several can.
    #[serde(default, skip_serializing_if = "none")]
    pub account: Option<AccountId>,
    #[serde(default, skip_serializing_if = "none")]
    pub effort: Option<String>,
    /// Stops the turn of a subagent, which goes on with the new model.
    #[serde(default, skip_serializing_if = "none")]
    pub now: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pick {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub speed: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSet {
    pub thread_id: ThreadId,
    /// Where the choice runs, which `running` may not.
    pub provider_id: String,
    pub account_id: AccountId,
    #[serde(flatten)]
    pub pick: Pick,
    pub when: Applies,
    /// What its turn that runs goes on with until then.
    #[serde(default, skip_serializing_if = "none")]
    pub running: Option<Pick>,
    /// The owner has to approve it first.
    #[serde(default, skip_serializing_if = "none")]
    pub asked: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Applies {
    /// Nothing was asked for.
    Current,
    /// It runs on that already.
    Unchanged,
    TurnEnd,
    Now,
}
