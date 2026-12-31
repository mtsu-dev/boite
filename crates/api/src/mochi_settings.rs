//! What an agent reads of the settings of a [mochi](crate::mochis), and the card on which it asks a person to change
//! one.

use crate::{
    AGENT, DEVICE, MochiId, QuestionId, ThreadId,
    call::methods,
    mochis::{Choice, Profile},
    none,
    rules::some,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

methods! {
    Read = "agents.settings.read" (ReadParams) -> Reading, AGENT;
    /// Asks a person to change one. The outcome comes as a message, unless a subagent asked and has ended.
    Request = "agents.settings.request" (RequestParams) -> Requested, AGENT;
    /// The person agrees. At the machine itself, they may give another value.
    Apply = "agents.settings.apply" (ApplyParams) -> Profile, DEVICE;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Key {
    Name,
    Domain,
    Instructions,
    Avatar,
    Status,
    Model,
    Effort,
    AutoMemory,
    NightlyTidy,
    AddProjects,
    Subagents,
    DailyBudget,
    Notify,
    Watch,
    MorningBrief,
    Alone,
    /// Of a card drawn when a mochi was given its projects one by one.
    Projects,
    /// Of a card drawn when all that happened in those could wake it.
    EventWakes,
}

impl Key {
    pub const ALL: [Self; 16] = [
        Self::Name,
        Self::Domain,
        Self::Instructions,
        Self::Avatar,
        Self::Status,
        Self::Model,
        Self::Effort,
        Self::AutoMemory,
        Self::NightlyTidy,
        Self::AddProjects,
        Self::Subagents,
        Self::DailyBudget,
        Self::Notify,
        Self::Watch,
        Self::MorningBrief,
        Self::Alone,
    ];

    /// Why there is no such setting any more.
    pub const fn retired(self) -> Option<&'static str> {
        match self {
            Self::Projects => Some(
                "projects: no longer a mochi setting; a personal mochi reaches every active project, drafts aside, with no card",
            ),
            Self::EventWakes => Some(
                "eventWakes: no longer a mochi setting; a mochi wakes only for the threads it started, was handed or watches",
            ),
            Self::Name
            | Self::Domain
            | Self::Instructions
            | Self::Avatar
            | Self::Status
            | Self::Model
            | Self::Effort
            | Self::AutoMemory
            | Self::NightlyTidy
            | Self::AddProjects
            | Self::Subagents
            | Self::DailyBudget
            | Self::Notify
            | Self::Watch
            | Self::MorningBrief
            | Self::Alone => None,
        }
    }
}

/// What a card about a mochi asks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ask {
    pub agent_id: MochiId,
    pub agent_name: String,
    pub key: Key,
    pub value: Value,
    /// What it was when the agent asked.
    pub previous: Value,
    /// Its models are named with their provider: always so on a card about one.
    #[serde(default, skip_serializing_if = "none")]
    pub model_refs: Option<bool>,
}

/// About the mochi of a conversation, or another by its id or its name.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadParams {
    pub thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "none")]
    pub agent: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    pub agent_id: MochiId,
    pub agent_name: String,
    pub settings: Vec<Setting>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Setting {
    pub key: Key,
    pub value: Value,
    #[serde(default, skip_serializing_if = "none")]
    pub choices: Option<Vec<Choice>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RequestParams {
    #[serde(flatten)]
    pub about: ReadParams,
    pub key: Key,
    /// For `alone`, the line to add.
    pub value: Value,
    /// What the person reads.
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Requested {
    pub question_id: QuestionId,
    pub setting: Ask,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyParams {
    pub thread_id: ThreadId,
    pub question_id: QuestionId,
    /// Instead of what the card proposes.
    #[serde(default, deserialize_with = "some", skip_serializing_if = "none")]
    pub value: Option<Value>,
}
