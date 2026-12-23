//! What Boite says of itself: its log, and what is made of it for whoever has to solve a problem.

use crate::{
    AGENT,
    Audience::Everyone,
    DEVICE, OWNER, ThreadId, Time, TurnId,
    call::{events, methods},
    none,
    threads::ThreadStatus,
};
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use std::{collections::BTreeMap, fmt};

methods! {
    /// The log as it is, the newest line first.
    Read = "core.logs" (Query) -> Vec<Record>, OWNER;
    /// The log without what is personal in it. An agent has the lines of its own conversations and those of none.
    Logs = "diagnostics.logs" (LogsParams) -> Vec<Record>, AGENT;
    Summarize = "diagnostics.summary" (SummaryParams) -> Summary, AGENT;
    /// One text a developer can solve a problem from.
    Export = "diagnostics.export" (ExportParams) -> Exported, AGENT;
    ExportFile = "diagnostics.exportFile" (NoChoice) -> ExportedFile, OWNER;
    /// An issue about Boite, as a draft or for real.
    Issue = "diagnostics.issue" (IssueParams) -> Drafted, AGENT;
    /// What a client has to say of itself.
    Report = "diagnostics.report" (ReportParams) -> Reported, DEVICE;
}

events! {
    Line = "core.log", |_| Everyone, OWNER;
}

/// Nothing, and nothing else either: a path would be one that the caller believes is used.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoChoice {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    Debug,
    Info,
    Warn,
    Error,
}

/// Which program a line is of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    #[default]
    Core,
    Shell,
    Ui,
}

impl Origin {
    fn is_core(&self) -> bool {
        *self == Self::Core
    }
}

/// Facts beside a line: numbers, names, never a text of somebody.
pub type Data = Map<String, Value>;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub level: Level,
    pub at: Time,
    /// The part of the program it comes from, and what happened there: what has both the same is the same problem.
    pub source: String,
    pub event: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "none", deserialize_with = "right")]
    pub thread_id: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "none", deserialize_with = "right")]
    pub turn_id: Option<TurnId>,
    #[serde(default, skip_serializing_if = "none")]
    pub duration_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "none")]
    pub data: Option<Data>,
}

/// A line as it is kept.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub id: String,
    /// Names one life of the core.
    pub run_id: String,
    #[serde(default, skip_serializing_if = "Origin::is_core")]
    pub origin: Origin,
    #[serde(flatten)]
    pub line: Line,
    /// What the conversation ran on then.
    #[serde(default, skip_serializing_if = "none")]
    pub provider_id: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub parent_thread_id: Option<ThreadId>,
}

/// A line about a conversation with a name that cannot be one still tells what happened.
fn right<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<Option<T>, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(from)?).ok())
}

/// How long something took, for a person.
pub fn lasted(ms: f64) -> String {
    let seconds = (ms / 1000.0).round() as u64;
    match ms {
        ..1000.0 => format!("{} ms", ms.round()),
        ..60_000.0 => format!("{:.1} s", ms / 1000.0),
        _ => format!("{} min {} s", seconds / 60, seconds % 60),
    }
}

/// A fact as it is written after its name: quoted only when it could be taken for more than one.
fn plain(fact: &Value) -> String {
    match fact.as_str() {
        Some(text) if !text.contains(|c: char| c.is_whitespace() || ",{}=".contains(c)) => text.into(),
        _ => fact.to_string(),
    }
}

/// One line of text, which `grep` finds by any id in it.
impl fmt::Display for Record {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Line { level, at, source, event, message, thread_id, turn_id, duration_ms, data } = &self.line;
        let (level, origin) = (format!("{level:?}").to_uppercase(), format!("{:?}", self.origin).to_lowercase());
        write!(f, "{} {level:5} {origin:5} {source}/{event}", at.precise())?;
        if let Some(thread) = thread_id {
            write!(f, " [{thread}")?;
            let model = self.model.iter().map(|model| format!("/{model}")).collect::<String>();
            self.provider_id.iter().try_for_each(|provider| write!(f, " {provider}{model}"))?;
            self.parent_thread_id.iter().try_for_each(|parent| write!(f, " <{parent}"))?;
            turn_id.iter().try_for_each(|turn| write!(f, " turn={turn}"))?;
            write!(f, "]")?;
        }
        duration_ms.iter().try_for_each(|took| write!(f, " ({})", lasted(*took)))?;
        write!(f, " {}", message.replace(['\r', '\n'], " "))?;
        let mut data: Vec<_> = data.iter().flatten().collect();
        // How it ended is what is looked for first.
        data.sort_by_key(|(name, _)| *name != "status");
        let facts: Vec<String> = data.iter().map(|(name, fact)| format!("{name}={}", plain(fact))).collect();
        if facts.is_empty() { Ok(()) } else { write!(f, " {{{}}}", facts.join(", ")) }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Query {
    /// 1 to 1000, and 100 when nothing is said.
    #[serde(default, skip_serializing_if = "none")]
    pub limit: Option<usize>,
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "none")]
    pub turn_id: Option<TurnId>,
    /// This level alone.
    #[serde(default, skip_serializing_if = "none")]
    pub level: Option<Level>,
    /// This one and those above.
    #[serde(default, skip_serializing_if = "none")]
    pub min_level: Option<Level>,
    #[serde(default, skip_serializing_if = "none")]
    pub origin: Option<Origin>,
    #[serde(default, skip_serializing_if = "none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub since: Option<Time>,
    #[serde(default, skip_serializing_if = "none")]
    pub until: Option<Time>,
    /// Something in the message, in what it is of, or in its facts.
    #[serde(default, skip_serializing_if = "none")]
    pub search: Option<String>,
    /// As somebody else would read it.
    #[serde(default, skip_serializing_if = "none")]
    pub anonymize: Option<bool>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Scope {
    /// Those of a conversation and of the ones it started.
    Thread,
    /// And those that are of no conversation.
    #[default]
    App,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogsParams {
    /// An agent names its own.
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    #[serde(default)]
    pub scope: Scope,
    /// 1 to 500, and 100 when nothing is said.
    #[serde(default, skip_serializing_if = "none")]
    pub limit: Option<usize>,
    #[serde(default, skip_serializing_if = "none")]
    pub min_level: Option<Level>,
    #[serde(default, skip_serializing_if = "none")]
    pub origin: Option<Origin>,
    #[serde(default, skip_serializing_if = "none")]
    pub since: Option<Time>,
    #[serde(default, skip_serializing_if = "none")]
    pub search: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryParams {
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    /// A day ago when nothing is said.
    #[serde(default, skip_serializing_if = "none")]
    pub since: Option<Time>,
}

/// What went wrong lately, and on what machine.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub generated_at: Time,
    pub environment: Environment,
    /// The errors first.
    pub problems: Vec<Trouble>,
    #[serde(default)]
    pub turn_problems: Vec<TurnTrouble>,
    /// Those the lines name, and those that moved.
    pub threads: Vec<Mentioned>,
    pub log_files: Vec<LogFile>,
    /// How many lines there are of each level.
    pub counts: BTreeMap<Level, usize>,
    pub since: Time,
}

/// The turns that failed for one cause.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnTrouble {
    pub cause: String,
    pub threads: usize,
    pub recovered: usize,
    pub failed: usize,
    pub unknown: usize,
}

/// Lines of the same place at the same level, however many.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trouble {
    pub origin: Origin,
    pub source: String,
    pub event: String,
    pub level: Level,
    pub count: usize,
    pub first_at: Time,
    pub last_at: Time,
    /// Of the last one.
    pub message: String,
    /// Five at most.
    pub thread_ids: Vec<ThreadId>,
    #[serde(default, skip_serializing_if = "none")]
    pub provider_id: Option<String>,
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Self { origin, source, event, level, count, last_at, message, thread_ids, .. } = self;
        let place = format!("{origin:?}/{source}/{event}").to_lowercase();
        write!(f, "{count}x {level:?} {place}, last {}: {}", last_at.precise(), message.replace(['\r', '\n'], " "))?;
        thread_ids.iter().try_for_each(|thread| write!(f, " {thread}"))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mentioned {
    pub thread_id: ThreadId,
    pub provider_id: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub status: ThreadStatus,
    pub parent_thread_id: Option<ThreadId>,
    /// What stands for its project.
    pub project: String,
    pub archived: bool,
    pub created_at: Time,
    pub updated_at: Time,
    pub warnings: usize,
    pub errors: usize,
    pub last_error: Option<String>,
}

impl fmt::Display for Mentioned {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Self { thread_id, provider_id, model, status, project, warnings, errors, .. } = self;
        let (model, status) = (model.as_deref().unwrap_or("default"), format!("{status:?}").to_lowercase());
        write!(f, "{thread_id} {provider_id}/{model} {status} in {project}: {errors} errors, {warnings} warnings")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Environment {
    pub version: String,
    pub channel: String,
    pub bundle_hash: Option<String>,
    pub platform: String,
    pub os_release: String,
    pub os_version: Option<String>,
    pub arch: String,
    pub cpus: usize,
    pub memory_mb: u64,
    pub free_memory_mb: u64,
    pub runtime: String,
    pub pid: u32,
    pub started_at: Time,
    pub uptime_ms: u64,
    /// How the processes of the agents are followed.
    pub trace: String,
    pub providers: Vec<Installed>,
    /// Those that are a number or a switch: no address, no path.
    pub settings: Data,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Installed {
    pub id: String,
    pub version: Option<String>,
    pub state: String,
}

impl fmt::Display for Installed {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        write!(to, "{} {} {}", self.id, self.version.as_deref().unwrap_or("-"), self.state)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LogFile {
    pub name: String,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportParams {
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "none")]
    pub since: Option<Time>,
    /// Only this conversation, those it started, and the lines that are of none.
    #[serde(default, skip_serializing_if = "none")]
    pub focus_thread_id: Option<ThreadId>,
    /// 1 to 20000, which is also what it is when nothing is said.
    #[serde(default, skip_serializing_if = "none")]
    pub limit: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Exported {
    pub name: String,
    /// Where it is on this machine, for the owner.
    pub path: Option<String>,
    pub bytes: usize,
    pub records: usize,
    pub text: String,
    pub summary: Summary,
}

/// The same, to be fetched.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExportedFile {
    pub name: String,
    pub bytes: usize,
    pub url: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueParams {
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    pub title: String,
    pub description: String,
    /// Yes when nothing is said.
    #[serde(default, skip_serializing_if = "none")]
    pub include_logs: Option<bool>,
    /// A draft when nothing is said.
    #[serde(default, skip_serializing_if = "none")]
    pub submit: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Drafted {
    pub repository: String,
    pub title: String,
    pub body: String,
    /// Where it is, once it is one.
    pub url: Option<String>,
    /// Opens it in a browser, with a shorter text.
    pub prefill_url: String,
    pub gh: Login,
    pub error: Option<String>,
    pub export_path: Option<String>,
}

/// What the GitHub CLI of this machine can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Login {
    Ready,
    Missing,
    Unauthenticated,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReportParams {
    /// 1 to 50.
    pub records: Vec<Line>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Reported {
    pub accepted: usize,
}
