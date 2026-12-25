//! What a plugin says of itself.

use super::permissions::Permission;
use crate::{Empty, none};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// What a plugin says of itself in the `boite-plugin.json` at the root of its repository.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub schema: u8,
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub homepage: String,
    #[serde(default, skip_serializing_if = "none")]
    pub runtime: Option<Runtime>,
    /// The name of its program, without an extension.
    #[serde(default, skip_serializing_if = "none")]
    pub executable: Option<String>,
    /// By platform, or under `any` for a script.
    #[serde(default, skip_serializing_if = "none")]
    pub artifacts: Option<BTreeMap<String, Artifact>>,
    #[serde(default, skip_serializing_if = "none")]
    pub permissions: Option<Vec<Permission>>,
    #[serde(default, skip_serializing_if = "none")]
    pub settings: Option<Vec<Setting>>,
    pub provides: Provides,
}

/// How its program runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Runtime {
    Native,
    /// One script for every machine, that Boite runs with Bun.
    Bun,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    pub url: String,
    pub sha256: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Provides {
    #[serde(default, skip_serializing_if = "none")]
    pub account_pools: Option<Pools>,
    #[serde(default, skip_serializing_if = "none")]
    pub desktop_app: Option<Empty>,
    #[serde(default, skip_serializing_if = "none")]
    pub gateway: Option<Empty>,
    #[serde(default, skip_serializing_if = "none")]
    pub service: Option<Empty>,
    #[serde(default, skip_serializing_if = "none")]
    pub commands: Option<Vec<Command>>,
    #[serde(default, skip_serializing_if = "none")]
    pub skills: Option<Vec<Skill>>,
    /// Lines for every agent.
    #[serde(default, skip_serializing_if = "none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub slash_commands: Option<Vec<SlashCommand>>,
    #[serde(default, skip_serializing_if = "none")]
    pub ui: Option<InterfaceFiles>,
}

/// The providers whose logins its program keeps.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pools {
    pub providers: Vec<String>,
}

/// A `boite <name>` for agents.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Command {
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "none")]
    pub usage: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub body: String,
}

/// A `/name` of the composer, that stands for a longer prompt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlashCommand {
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "none")]
    pub hint: Option<String>,
    pub prompt: String,
}

/// Paths in the repository of what the window of the app loads.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterfaceFiles {
    #[serde(default, skip_serializing_if = "none")]
    pub script: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub style: Option<String>,
}

/// A setting that Boite draws for a plugin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Setting {
    pub key: String,
    #[serde(rename = "type")]
    pub kind: SettingKind,
    pub label: String,
    #[serde(default, skip_serializing_if = "none")]
    pub description: Option<String>,
    pub default: Value,
    #[serde(default, skip_serializing_if = "none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "none")]
    pub step: Option<f64>,
    #[serde(default, skip_serializing_if = "none")]
    pub options: Option<Vec<Choice>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SettingKind {
    Switch,
    Number,
    Slider,
    Text,
    Select,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

/// The first words of `boite ...` that no plugin may take: its own commands, and what it starts itself as.
pub const BUILT_IN: &[&str] = &[
    "help",
    "mcp",
    "app",
    "ask",
    "attach",
    "bot",
    "browse",
    "browser",
    "builds",
    "contacts",
    "delegate",
    "design",
    "desktop",
    "device",
    "diff",
    "doctor",
    "issue",
    "journal-check",
    "logs",
    "open",
    "pr",
    "preview",
    "preview-close",
    "projects",
    "proof",
    "secret",
    "send",
    "server",
    "settings",
    "show",
    "state",
    "status",
    "task",
    "thread",
    "threads",
    "todo",
    "report",
    "incidents",
    "transcripts",
    "view",
    "where",
    "window",
    "workflow",
    "plugin",
    "questions",
    "answer",
    "permissions",
    "allow",
    "deny",
    "mochi",
    "agent",
    "agents",
    "core",
    "change",
    "try",
    "host",
    "echo",
    "opencode",
    "speech",
    "desktop-hold",
    "desktop-run",
];
