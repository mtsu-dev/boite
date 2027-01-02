//! What an agent did in a turn, as steps: enough to draw a turn, and nothing of what was said in it.

use crate::{
    Audience::About,
    DEVICE, MessageId, ThreadId, Time, TurnId,
    call::{events, methods},
    messages::{Part, ToolStatus},
    none,
    turns::TurnStatus,
};
use serde::{Deserialize, Serialize};

/// What a call is for. A command line is for the greatest thing that its programs do, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Deed {
    Search,
    Read,
    Web,
    Edit,
    Command,
    Agent,
    Other,
}

impl Deed {
    /// By the first word of the name of a tool, such as `Read`, `read_file`, `mcp__docs__search` or `Edit src/main.rs`.
    pub fn named(name: &str) -> Option<Self> {
        let own = if name.contains(' ') { name } else { name.rsplit("__").next()?.rsplit('.').next()? };
        Some(match own.split(|letter: char| !letter.is_alphanumeric()).next()?.to_ascii_lowercase().as_str() {
            "read" | "notebookread" | "get" | "list" | "fetch" | "view" | "show" | "skill" => Self::Read,
            "grep" | "glob" | "ls" | "find" | "search" | "toolsearch" => Self::Search,
            "webfetch" | "websearch" | "web" => Self::Web,
            "edit" | "write" | "multiedit" | "notebookedit" | "applypatch" | "apply" => Self::Edit,
            "bash" | "shell" | "exec" => Self::Command,
            "agent" | "task" => Self::Agent,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Think,
    Read,
    Edit,
    Run,
    /// For the person.
    Wait,
}

/// One thing an agent did, by the part of a message that says it. What a turn did between two steps is a thought that
/// nobody wrote down.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub message_id: MessageId,
    pub part_index: usize,
    pub kind: Kind,
    pub started_at: Time,
    /// Absent while it goes on.
    #[serde(default, skip_serializing_if = "none")]
    pub finished_at: Option<Time>,
    /// Read or changed.
    #[serde(default)]
    pub lines: u32,
    #[serde(default)]
    pub failed: bool,
}

impl Step {
    /// What a part says was done, if it does.
    pub fn of(message_id: MessageId, part_index: usize, part: &Part) -> Option<Self> {
        let (kind, started_at, finished_at, lines, failed) = match part {
            Part::Thinking(thought) => (Kind::Think, thought.started_at, thought.finished_at.flatten(), None, false),
            Part::Permission { started_at, finished_at, .. } | Part::Question { started_at, finished_at, .. } => {
                (Kind::Wait, *started_at, *finished_at, None, false)
            }
            Part::Tool(call) => {
                let kind = match call.deed? {
                    Deed::Search | Deed::Read | Deed::Web => Kind::Read,
                    Deed::Edit => Kind::Edit,
                    Deed::Command | Deed::Agent | Deed::Other => Kind::Run,
                };
                let failed = matches!(call.status, ToolStatus::Error | ToolStatus::Denied);
                (kind, call.started_at, call.finished_at, call.lines, failed)
            }
            _ => return None,
        };
        let lines = lines.unwrap_or_default();
        Some(Self { message_id, part_index, kind, started_at: started_at?, finished_at, lines, failed })
    }
}

methods! {
    /// What was done in the last turn of some conversations, or in all of their turns since a moment.
    Steps = "turns.steps" (StepsParams) -> StepsAnswer, DEVICE;
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepsParams {
    pub thread_ids: Vec<ThreadId>,
    #[serde(default, skip_serializing_if = "none")]
    pub since: Option<Time>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StepsAnswer {
    pub turns: Vec<Work>,
}

/// A turn, without its words.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Work {
    pub thread_id: ThreadId,
    pub turn_id: TurnId,
    pub status: TurnStatus,
    pub started_at: Option<Time>,
    pub finished_at: Option<Time>,
    pub steps: Vec<Step>,
}

events! {
    /// A step that starts, changes or ends, for whoever shows a conversation without its messages.
    Stepped = "turn.step", |event| About(event.thread_id), DEVICE;
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stepped {
    pub thread_id: ThreadId,
    pub turn_id: TurnId,
    pub step: Step,
}
