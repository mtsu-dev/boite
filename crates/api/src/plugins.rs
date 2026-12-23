//! What people add to Boite: where a plugin comes from, what it brings and may do, and how it is doing.

pub mod permissions;

use crate::{
    AGENT,
    Audience::Everyone,
    ById, DEVICE, Empty, OWNER, ThreadId, Time,
    accounts::Window,
    call::{events, methods},
    is_false, none,
};
use permissions::Permission;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

methods! {
    /// The recommended ones, then those of an address and of a folder, also when their manifest is refused.
    List = "plugins.list" (Empty) -> Vec<Plugin>, OWNER;
    /// Reads the manifest of a repository. It downloads no program and runs nothing.
    Inspect = "plugins.inspect" (InspectParams) -> Preview, OWNER;
    /// Installs exactly what was shown.
    Add = "plugins.add" (AddParams) -> Plugin, OWNER;
    /// Installs one of the list, or its newer version, or the same again.
    Install = "plugins.install" (InstallParams) -> Plugin, OWNER;
    Cancel = "plugins.cancel" (ById) -> Plugin, OWNER;
    Uninstall = "plugins.uninstall" (ById) -> Plugin, OWNER;
    SetGrants = "plugins.setGrants" (GrantsParams) -> Plugin, OWNER;
    SetEnabled = "plugins.setEnabled" (EnabledParams) -> Plugin, OWNER;
    /// Runs the plugin of a folder of this machine, as its author does before publishing it.
    Dev = "plugins.dev" (DevParams) -> Plugin, OWNER;
    /// The logins its account pools hold.
    Accounts = "plugins.accounts" (AccountsParams) -> Vec<Pool>, OWNER;
    ChangeAccount = "plugins.accountAction" (AccountParams) -> Vec<Pool>, OWNER;
    /// Its app or its service.
    App = "plugins.app" (ControlParams) -> Plugin, OWNER;
    Gateway = "plugins.gateway" (ControlParams) -> Plugin, OWNER;
    /// Whether its programs start with the core.
    Autostart = "plugins.autostart" (AutostartParams) -> Plugin, OWNER;
    /// Looks for newer versions of one recommended plugin or of all of them. It installs nothing.
    CheckUpdates = "plugins.checkUpdates" (CheckParams) -> Vec<Plugin>, OWNER;
    /// `boite <name> ...`, for a name that a plugin brings.
    Run = "plugins.command" (RunParams) -> Ran, AGENT;
    /// A plugin may ask for its own without any permission.
    GetSettings = "plugins.settings.get" (ById) -> Values, OWNER;
    SetSettings = "plugins.settings.set" (SetSettingsParams) -> Plugin, OWNER;
    /// What plugins add to the window of the app.
    Interfaces = "plugins.ui" (Empty) -> Vec<Interface>, DEVICE;
}

events! {
    /// One that was added and says that it is not installed is gone.
    Plugin = "plugins.updated", |_| Everyone, OWNER;
    /// Heard by the owner and by that plugin.
    SettingsChanged = "plugin.settings.changed", |_| Everyone, OWNER;
    InterfacesChanged = "plugins.uiUpdated", |_| Everyone, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InspectParams {
    pub url: String,
    #[serde(default, rename = "ref", skip_serializing_if = "none")]
    pub at: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddParams {
    pub preview_id: String,
    /// All that it asks for when absent.
    #[serde(default, skip_serializing_if = "none")]
    pub grants: Option<Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstallParams {
    pub id: String,
    /// When absent, all of it the first time, and nothing new afterwards.
    #[serde(default, skip_serializing_if = "none")]
    pub grants: Option<Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GrantsParams {
    pub id: String,
    pub grants: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EnabledParams {
    pub id: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DevParams {
    pub path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AccountsParams {
    pub id: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub refresh: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AccountParams {
    pub id: String,
    pub provider: String,
    pub action: AccountAction,
    #[serde(default, skip_serializing_if = "none")]
    pub email: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AccountAction {
    Add,
    Switch,
    Remove,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ControlParams {
    pub id: String,
    pub action: Control,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Control {
    Start,
    Stop,
    Restart,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AutostartParams {
    pub id: String,
    pub autostart: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CheckParams {
    #[serde(default, skip_serializing_if = "none")]
    pub id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunParams {
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    pub name: String,
    pub args: Vec<String>,
    pub cwd: String,
}

/// How a command of a plugin ended.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ran {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    /// It said more than what is here.
    pub truncated: bool,
}

/// What each setting of a plugin is set to.
pub type Values = Map<String, Value>;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetSettingsParams {
    pub id: String,
    pub values: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SettingsChanged {
    pub id: String,
    pub values: Values,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InterfacesChanged {
    /// Of all of them together, so that a client asks again only when they differ.
    pub digest: String,
}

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

/// Where a manifest was read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub url: String,
    #[serde(rename = "ref")]
    pub at: String,
    pub commit: String,
}

/// What of a manifest is not as it should be.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rejected {
    pub file: String,
    pub field: String,
    pub expected: String,
    pub message: String,
}

/// What a person reads before anything is downloaded.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    /// What [`Add`] takes. None when the manifest is refused.
    pub preview_id: Option<String>,
    pub source: Source,
    pub manifest: Option<Manifest>,
    pub rejected: Option<Rejected>,
    pub artifact: Option<Artifact>,
    pub platform: String,
    pub commands: Vec<String>,
    /// The version that is installed under the same id.
    pub replaces: Option<String>,
    pub expires_at: Time,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    Recommended,
    Url,
    /// A folder of this machine.
    Dev,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    NotInstalled,
    Installed,
    Installing,
    Error,
    /// Its manifest is not what this core takes.
    Rejected,
}

/// One plugin, as the settings show it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plugin {
    pub id: String,
    pub name: String,
    pub origin: Origin,
    pub description: String,
    pub homepage: Option<String>,
    pub version: Option<String>,
    /// What an install brings.
    pub available_version: Option<String>,
    pub status: Status,
    pub progress: f64,
    pub error: Option<String>,
    pub source: Option<Source>,
    /// What an install downloads here.
    pub artifact: Option<Artifact>,
    pub platform: String,
    /// The command lines that Boite runs.
    pub commands: Vec<String>,
    pub pools: Vec<String>,
    pub rejected: Option<Rejected>,
    pub app: Option<AppState>,
    pub gateway: Option<GatewayState>,
    pub updates: Option<Updates>,
    /// What it asks for. None for one of the first schema, whose programs hold the token of the owner.
    #[serde(default, skip_serializing_if = "none")]
    pub permissions: Option<Vec<Permission>>,
    #[serde(default, skip_serializing_if = "none")]
    pub granted: Option<Vec<Permission>>,
    /// What the version asks for that an install brings.
    #[serde(default, skip_serializing_if = "none")]
    pub requested: Option<Vec<Permission>>,
    pub runs_program: bool,
    pub adds: Option<Adds>,
    pub dev_path: Option<String>,
    pub enabled: bool,
    pub settings: Vec<Setting>,
    pub setting_values: Values,
}

/// What it brings to agents and to the composer, by name.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Adds {
    pub commands: Vec<String>,
    pub skills: Vec<String>,
    pub slash_commands: Vec<String>,
    pub prompt: bool,
    pub ui: bool,
}

/// How its app or its service is doing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppState {
    pub kind: AppKind,
    pub enabled: bool,
    pub autostart: bool,
    pub status: AppStatus,
    pub pid: Option<u32>,
    pub exit_code: Option<i32>,
    pub error: Option<String>,
    pub started_at: Option<Time>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppKind {
    /// Needs a screen.
    Desktop,
    Service,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppStatus {
    #[default]
    Stopped,
    Starting,
    Running,
    /// It failed too often to be started again by itself.
    Crashed,
    /// This machine has no screen for it.
    Unavailable,
}

/// How the gateway it brings is doing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayState {
    pub enabled: bool,
    pub autostart: bool,
    pub status: GatewayStatus,
    pub port: u16,
    pub version: Option<String>,
    pub pid: Option<u32>,
    pub exit_code: Option<i32>,
    pub error: Option<String>,
    pub started_at: Option<Time>,
    /// Where it keeps its logins.
    pub data_dir: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GatewayStatus {
    #[default]
    Stopped,
    Starting,
    Running,
    /// A newer version waits for the requests under way.
    Updating,
    Crashed,
}

/// Where newer versions of a recommended plugin are read, and what was found there last.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Updates {
    pub source: UpdateSource,
    pub checking: bool,
    pub checked_at: Option<Time>,
    pub next_check_at: Option<Time>,
    pub available: Option<Available>,
    /// Why what is there is not offered.
    pub ignored: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateSource {
    pub url: String,
    #[serde(rename = "ref")]
    pub at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Available {
    pub version: String,
    pub commit: String,
    pub checked_at: Time,
}

/// The logins it keeps for one provider.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pool {
    pub provider: String,
    pub accounts: Vec<PoolAccount>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolAccount {
    pub email: String,
    pub active: bool,
    pub windows: Vec<Window>,
    pub checked_seconds_ago: Option<f64>,
}

/// What one plugin adds to the window of the app.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Interface {
    pub id: String,
    pub name: String,
    pub version: String,
    /// Of the version and the files, not of the settings.
    pub digest: String,
    pub script: Option<String>,
    pub style: Option<String>,
    /// What its script may ask the core.
    pub permissions: Vec<Permission>,
    pub settings: Values,
    /// Why there is nothing to load.
    pub error: Option<String>,
}

/// The plugin that did something, by the name it had then: what it did is still there once it is gone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Actor {
    pub plugin_id: String,
    pub plugin_name: String,
}

/// The first words of `boite ...` that no plugin may take.
pub const BUILT_IN: &[&str] = &[
    "help", "mcp", "app", "ask", "attach", "bot", "browse", "browser", "contacts", "delegate", "design", "desktop",
    "device", "diff", "issue", "journal-check", "logs", "open", "pr", "preview", "preview-close", "projects", "proof",
    "secret", "send", "server", "settings", "show", "state", "status", "task", "thread", "threads", "todo", "report",
    "incidents", "transcripts", "view", "where", "window", "workflow", "plugin", "questions", "answer", "permissions",
    "allow", "deny", "mochi", "agent", "agents", "core", "change", "install", "host",
];
