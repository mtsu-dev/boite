//! A child of a team: what it answered, what it waits for and where it works.

use super::{Machine, Settlement};
use crate::{Json, ThreadId, TurnId, none, threads::Thread, turns::Turn};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Child {
    pub thread: Json<Thread>,
    pub profile_id: String,
    pub task: String,
    pub last_turn: Option<Turn>,
    /// The start of what its last turn answered.
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub result_ref: Option<ResultRef>,
    #[serde(default, skip_serializing_if = "none")]
    pub settlement: Option<Settlement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs_input: Vec<Need>,
    #[serde(default, skip_serializing_if = "none")]
    pub worktree: Option<OwnFolder>,
    /// Where it works, when that is another machine of the group.
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<Machine>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultRef {
    pub agent_id: ThreadId,
    pub turn_id: TurnId,
}

/// What a child waits for somebody to say.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Need {
    Question {
        id: String,
        text: String,
        options: Vec<String>,
        allow_text: bool,
        multiple: bool,
        blocking: bool,
        /// Only a person answers it, such as what an agent asks of a setting.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        for_owner: bool,
    },
    Permission {
        id: String,
        tool_name: String,
        description: Option<String>,
    },
}

/// What an answer to a question looks like.
pub fn answer_form(options: bool, allow_text: bool, multiple: bool) -> String {
    let labels = if multiple { "one or more option labels separated by commas" } else { "one option label" };
    let words = if allow_text { ", or free text" } else { "" };
    if options { format!("{labels} as written{words}") } else { "free text".into() }
}

impl Need {
    /// The name of what was asked.
    pub fn id(&self) -> &str {
        match self {
            Self::Question { id, .. } | Self::Permission { id, .. } => id,
        }
    }

    /// How `boite` shows what a child waits for.
    pub fn line(&self, child: ThreadId) -> String {
        match self {
            Self::Permission { tool_name, description, .. } => {
                let about = description.as_deref().map(|about| format!(" ({})", clip(about, 160))).unwrap_or_default();
                format!(
                    "  needs the user's approval: {tool_name}{about}; only the user can approve it, in its conversation"
                )
            }
            Self::Question { text, for_owner: true, .. } => {
                let text = json!(clip(text, 300));
                format!("  waits for the user: {text}; only the user can answer it, in its conversation")
            }
            Self::Question { text, options, blocking, .. } => {
                let blocked = if *blocking { " (blocked)" } else { "" };
                let options = options.iter().map(|label| json!(label).to_string()).collect::<Vec<_>>().join(" | ");
                let options = if options.is_empty() {
                    options
                } else {
                    format!(" {}", clip(&format!("options: {options}"), 300))
                };
                let text = json!(clip(text, 300));
                format!("  asks{blocked}: {text}{options}; answer: boite send {child} \"<answer>\"")
            }
        }
    }
}

/// The start of a text, on one line.
fn clip(text: &str, most: usize) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect()
}

/// The worktree of a child.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OwnFolder {
    pub branch: String,
    pub path: String,
    /// The commit it was made from.
    pub base: Option<String>,
    pub state: FolderState,
    /// How many commits it has beyond that one.
    #[serde(default, skip_serializing_if = "none")]
    pub commits: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub dirty: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub error: Option<String>,
}

impl OwnFolder {
    /// Where the work of a child is: the branch to merge, or that nothing was left to merge.
    pub fn line(&self) -> String {
        let Self { branch, path, .. } = self;
        let base = self.base.as_ref().map_or("its base", |base| base.get(..12).unwrap_or(base));
        let error = self.error.as_ref().map(|error| format!(" ({error})")).unwrap_or_default();
        let commits = self.commits.unwrap_or_default();
        match self.state {
            FolderState::Pending => {
                format!("Worktree: {path} on branch {branch}, made from your HEAD when its first turn starts{error}.")
            }
            FolderState::Active => format!("Worktree: {path} on branch {branch}, in use{error}."),
            FolderState::Removed if commits > 0 => format!(
                "Worktree: removed with its branch {branch}, whose commits were merged or are on another branch."
            ),
            FolderState::Removed => {
                format!("Worktree: removed with its branch {branch}, no commit and no change beyond {base}.")
            }
            FolderState::Kept => {
                let plural = if commits == 1 { "" } else { "s" };
                let (dirty, then, last) = if self.dirty == Some(true) {
                    (" and uncommitted changes", " once its changes are committed", "")
                } else {
                    ("", "", " Once this subagent is done, Boite removes the folder and keeps the branch.")
                };
                format!(
                    "Worktree kept: {path} on branch {branch}, {commits} commit{plural} beyond {base}{dirty}{error}. \
                     Merge it with git merge {branch}{then}.{last}"
                )
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FolderState {
    /// It is made as the first turn starts.
    Pending,
    Active,
    Kept,
    Removed,
}
