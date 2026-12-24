//! The desktop of a conversation: a screen nobody sees, where an agent runs programs that have windows and drives them
//! through `agent-desktop`. Where its owner wants that, [another](computer) drives those of the person instead.

pub mod computer;

use crate::{
    AGENT, OWNER, Stopped, ThreadId, Time, call::methods, none, rules::given, threads::ThreadParams, windows::Support,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, ops::RangeInclusive, path::PathBuf};

/// The shortest and the longest side of a screen, in pixels.
pub const SIDES: RangeInclusive<u32> = 320..=3840;
/// The screen when nobody says one.
pub const USUAL: (u32, u32) = (1280, 800);
/// How many words a command has at most, and how long each is.
pub const WORDS: usize = 256;
pub const LONGEST: usize = 32 << 10;

/// How many characters say what the mouse is to do, and how many seconds that takes at most.
pub const INSTRUCTION: usize = 500;
pub const POINTING: RangeInclusive<f64> = 1.0..=120.0;

/// Every program of a desktop has it in its environment.
pub const MARK: &str = "BOITE_DESKTOP_ID";

methods! {
    Status = "desktop.status" (ThreadParams) -> StatusAnswer, AGENT;
    /// Starts it, or gives the one there is.
    Start = "desktop.start" (StartParams) -> Started, AGENT;
    /// Starts a program on it, and the desktop first where there is none. It outlives the turn and ends with the
    /// desktop.
    Run = "desktop.run" (RunParams) -> Ran, AGENT;
    Stop = "desktop.stop" (ThreadParams) -> Stopped, AGENT;
    /// The `agent-desktop` of Boite, which is downloaded the first time.
    Tool = "desktop.tool" (ThreadParams) -> ToolAnswer, AGENT;
    /// One action of Codex Computer Use. The first in a program waits for a person to allow it.
    ComputerUse = "desktop.computerUse" (computer::Params) -> computer::Did, AGENT;
    /// A Dexter server of the owner moves the mouse of the desktop until it did what it was told.
    Point = "desktop.point" (PointParams) -> Pointed, AGENT;
    /// Keeps the key of that server, forgets it, or says whether there is one. Nothing gives it back.
    PointerKey = "desktop.pointerKey" (PointerKeyParams) -> PointerKeyAnswer, OWNER;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// An X server that draws in memory.
    X11,
    /// A hidden desktop in the session of the person.
    Windows,
    /// The desktop of the person on a Mac, where programs open behind what they do.
    Macos,
    /// The desktop of the person, where Codex Computer Use acts on Windows.
    Session,
}

/// What drives the programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Backend {
    AgentDesktop,
    CodexComputerUse,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusAnswer {
    pub support: DesktopSupport,
    pub session: Option<Session>,
    pub backend: Backend,
    /// Only while its setting is on: until then nothing of the ChatGPT app is looked at.
    #[serde(default, skip_serializing_if = "none")]
    pub computer_use: Option<computer::Status>,
    /// Only while its setting is on.
    #[serde(default, skip_serializing_if = "none")]
    pub pointer: Option<PointerStatus>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PointerStatus {
    #[serde(flatten)]
    pub support: Support,
    /// Where the server is, for its owner alone.
    pub url: Option<String>,
    pub key_saved: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DesktopSupport {
    #[serde(flatten)]
    pub support: Support,
    /// What is not installed, as a package manager calls it.
    #[serde(default, skip_serializing_if = "none")]
    pub missing: Option<Vec<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub kind: Kind,
    /// `:3`, the name of the hidden desktop, or `background` and `session` for that of the person.
    pub display: String,
    pub width: u32,
    pub height: u32,
    pub started_at: Time,
    /// What a program needs to be on it. An empty one is to be removed.
    pub env: BTreeMap<String, String>,
    pub apps: Vec<Running>,
}

/// A program that was started on it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Running {
    pub pid: u32,
    pub command: String,
    pub started_at: Time,
    /// `null` while it runs.
    pub exit_code: Option<i32>,
    /// The file with the start of what it wrote.
    pub log: PathBuf,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartParams {
    pub thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub height: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Started {
    pub session: Session,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunParams {
    pub thread_id: ThreadId,
    /// The program and its arguments.
    pub command: Vec<String>,
    pub cwd: PathBuf,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ran {
    pub app: Running,
    pub session: Session,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolAnswer {
    pub path: PathBuf,
    pub version: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PointParams {
    pub thread_id: ThreadId,
    /// One line, such as `Click the Save button`.
    pub instruction: String,
    #[serde(default, skip_serializing_if = "none")]
    pub timeout_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "none")]
    pub until: Option<Until>,
}

/// When the mouse has done what it was told.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Until {
    /// Once the server says so.
    #[default]
    Done,
    /// Once a button goes up.
    Release,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pointed {
    pub end: End,
    /// How often the model said what comes next.
    pub steps: u32,
    /// How many pictures of the screen it was sent.
    pub frames: u32,
    pub seconds: f64,
    #[serde(default, skip_serializing_if = "none")]
    pub model: Option<String>,
}

/// How the mouse came to rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum End {
    Complete,
    /// The model finds no way to do it.
    Impossible,
    Released,
    #[serde(rename = "timed out")]
    TimedOut,
    Stopped,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct PointerKeyParams {
    /// `null` forgets the one there is, and without it that one stays.
    #[serde(default, deserialize_with = "given", skip_serializing_if = "none")]
    pub key: Option<Option<String>>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PointerKeyAnswer {
    pub key_saved: bool,
}
