//! Conversations that go elsewhere: to another machine of the group.

use crate::{
    AGENT, Cancelled, DEVICE, Done, Json, MochiId, OWNER, ProjectId, ThreadId, Time,
    call::methods,
    mochis::MochiParams,
    none,
    threads::{Thread, ThreadParams},
};
use serde::{Deserialize, Serialize};

methods! {
    /// Where a conversation can go: the machines of the group that have its project. One that does not answer is not
    /// in it.
    Machines = "threads.moveMachines" (ThreadParams) -> Vec<Target>, DEVICE;
    /// Sends it there, now or once its turn is over. Again while that one is silent, to ask it once more.
    ToMachine = "threads.moveToMachine" (ToMachineParams) -> Json<Thread>, DEVICE;
    /// Neither, as long as nothing left.
    Cancel = "threads.moveMachineCancel" (ThreadParams) -> Json<Thread>, DEVICE;
    /// An agent finds that its conversation belongs on another machine. A person chooses which.
    Propose = "agent.proposeMachineMove" (ProposeParams) -> Done, AGENT;
    /// To another project of this machine, now or once its turn is over.
    Move = "threads.move" (MoveParams) -> Json<Thread>, DEVICE;
    MoveCancel = "threads.moveCancel" (ThreadParams) -> Json<Thread>, DEVICE;
    /// The same of an agent with its own conversation.
    AgentMove = "agent.move" (AgentMoveParams) -> AgentMoved, AGENT;
    /// Sends a mochi to another machine, all of it, and answers once it lives there.
    MoveMochi = "agents.move" (MochiMoveParams) -> MochiMoved, OWNER;
    /// What would go and what would stay, without moving anything.
    PreviewMochi = "agents.move.preview" (PreviewParams) -> Preview, OWNER;
    /// The same move as soon as nothing runs in the mochi.
    QueueMochi = "agents.move.queue" (MochiMoveParams) -> Leaving, OWNER;
    CancelMochi = "agents.move.cancel" (MochiParams) -> Cancelled, OWNER;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToMachineParams {
    pub thread_id: ThreadId,
    pub core_id: String,
    /// As that machine calls it.
    pub project_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposeParams {
    pub thread_id: ThreadId,
    pub reason: String,
}

/// A project on another machine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub core_id: String,
    pub machine: String,
    pub project_id: String,
    pub project: String,
}

/// How far a conversation is on its way, as its row shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "status")]
pub enum MachineMove {
    /// By its agent.
    Proposed {
        reason: String,
    },
    /// For the end of its turn.
    Waiting {
        target: Target,
    },
    Moving {
        target: Target,
    },
    /// Everything is there, and nobody knows here whether it lives there already.
    Confirming {
        target: Target,
        reason: String,
    },
    /// It stayed here.
    Failed {
        target: Target,
        reason: String,
    },
    Moved {
        target: Target,
        thread: Link,
    },
}

/// A conversation somewhere else.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub thread_id: String,
    pub title: String,
    pub project_id: String,
    pub project: String,
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<String>,
}

/// Where a conversation was and where it is, said with its next prompt: its agent worked somewhere else until then.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    pub from: End,
    pub to: End,
    pub note: String,
    pub at: Time,
    /// Whoever asked for it, when it was the agent: it knows, so its next prompt says nothing of it.
    #[serde(default, skip_serializing_if = "none")]
    pub by: Option<By>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct End {
    pub project_id: String,
    pub name: String,
    pub cwd: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveParams {
    pub thread_id: ThreadId,
    pub project_id: ProjectId,
    /// Whether what still runs in the background may end with it.
    #[serde(default, skip_serializing_if = "none")]
    pub stop_background: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentMoveParams {
    pub thread_id: ThreadId,
    /// Its id, its name or its folder.
    pub project: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum By {
    User,
    Agent,
}

/// Where a conversation goes once its turn is over.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingMove {
    pub project_id: ProjectId,
    pub project: String,
    pub by: By,
    pub at: Time,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum When {
    TurnEnd,
    Done,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentMoved {
    pub thread_id: ThreadId,
    pub project_id: ProjectId,
    pub project: String,
    pub project_path: String,
    /// Nobody knows it before the folder is made.
    pub cwd: Option<String>,
    pub when: When,
    pub stops_background: bool,
}

/// A mochi and the machine it goes to: its name, its id or the start of it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MochiMoveParams {
    pub agent_id: MochiId,
    pub machine: String,
    /// The same again asks about the same move.
    #[serde(default, skip_serializing_if = "none")]
    pub request_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MochiMoved {
    pub agent_id: MochiId,
    /// The id of the machine.
    pub machine: String,
    /// Its conversation there.
    pub thread_id: String,
    pub project_ids: Vec<String>,
    pub group_projects: Vec<String>,
}

/// A move that waits for a mochi to be at rest, or for the word of the other machine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Leaving {
    pub agent_id: MochiId,
    pub machine: String,
    pub request_id: String,
    pub at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewParams {
    pub agent_id: MochiId,
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<String>,
}

/// What a move would take of a mochi and what it would leave.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    /// A few of the conversations of its desk.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thread_titles: Vec<String>,
    pub brain: Contents,
    /// Its folder has only the files that every Boite knows.
    pub plain: bool,
    pub left: Left,
    /// Why it cannot go as it is.
    pub problem: Option<String>,
}

/// The files of a mochi, by kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contents {
    pub files: usize,
    pub bytes: u64,
    pub notebooks: usize,
    pub skills: usize,
    pub open_items: usize,
    pub runs: usize,
    pub others: usize,
}

/// How many of each thing stay behind.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Left {
    pub triggers: u64,
    pub mailboxes: u64,
    pub connectors: u64,
    pub decisions: u64,
    pub threads: u64,
    pub grants: u64,
    /// The picture it wears was too large.
    pub picture: bool,
    /// The mochis it was made of.
    pub merged: Vec<String>,
    pub messages: u64,
    #[serde(default, skip_serializing_if = "none")]
    pub work_folder: Option<WorkFolder>,
    /// The routines that run a command, which go, and were written for the machine it leaves.
    #[serde(default, skip_serializing_if = "none")]
    pub checks: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "none")]
    pub remote: Option<u64>,
    /// The pages that it keeps in its panel.
    #[serde(default, skip_serializing_if = "none")]
    pub apps: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkFolder {
    pub path: String,
    pub files: u64,
    pub bytes: u64,
    /// There are more than were counted.
    pub more: bool,
}
