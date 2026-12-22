//! The folder of rules and skills that a person shares with every agent, and what Boite itself tells them.

use crate::{
    Audience, DEVICE, Empty, OWNER, Time,
    call::{events, methods},
    none, threads,
};
use serde::{Deserialize, Serialize};

methods! {
    /// The skills that only a person calls, for the composer.
    Commands = "brain.commands" (Empty) -> Vec<threads::Command>, DEVICE;
    Get = "brain.status" (Empty) -> Status, OWNER;
    Configure = "brain.configure" (Config) -> Status, OWNER;
    /// Brings in the commits of its upstream and sends its own. It never commits, merges or forces.
    Sync = "brain.sync" (Empty) -> Status, OWNER;
    /// Links the skills that an agent lacks into its own folder of them. What is there already stays.
    LinkSkills = "brain.linkSkills" (LinkSkillsParams) -> Status, OWNER;
}

events! {
    Config = "brain.configured", |_| Audience::Everyone, OWNER;
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub path: Option<String>,
    /// Whether agents are told its instructions and its skills. The skills that a person calls only need a path.
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub auto_pull: Option<AutoPull>,
    /// Whether the profiles of the agents on this machine are linked to its `AGENTS.md`, for what runs outside Boite.
    #[serde(default, skip_serializing_if = "none")]
    pub global_instructions: Option<bool>,
    /// Whether an agent is told what Boite is. It is, unless this says no.
    #[serde(default, skip_serializing_if = "none")]
    pub boite_guide: Option<bool>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoPull {
    pub on_startup: bool,
    /// 0 is never.
    pub interval_minutes: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Harness {
    Claude,
    Codex,
    Opencode,
    Pi,
    Grok,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LinkSkillsParams {
    pub harness: Harness,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub config: Config,
    pub entries: Vec<Entry>,
    pub problems: Vec<String>,
    /// `None` when the folder is not the root of a repository.
    pub git: Option<Git>,
    pub last_sync: Option<Time>,
    pub links: Vec<Link>,
    /// For each agent of this machine that lists skills by itself.
    #[serde(default, skip_serializing_if = "none")]
    pub skills: Option<Vec<Coverage>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Instructions,
    Skill,
    Plugin,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub kind: Kind,
    /// Inside the folder, with `/`.
    pub path: String,
    pub name: String,
    pub description: String,
    pub error: Option<String>,
    /// Only a person calls it, and no agent is told of it.
    #[serde(default, skip_serializing_if = "none")]
    pub disable_model_invocation: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Git {
    pub branch: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub dirty: bool,
}

/// The file where an agent reads its global instructions.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Link {
    pub name: String,
    pub path: String,
    pub state: LinkState,
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub remedy: Option<Remedy>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkState {
    Linked,
    /// Somebody else linked it.
    Existing,
    Blocked,
}

/// What a client explains how to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Remedy {
    WindowsDeveloperMode,
    /// The folder needs an `AGENTS.md` that can be shared.
    BrainAgentsMd,
}

/// How many of the skills of the folder an agent finds in its own.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Coverage {
    pub harness: Harness,
    pub name: String,
    pub path: String,
    pub total: usize,
    pub present: usize,
    pub missing: Vec<String>,
    pub error: Option<String>,
}
