//! The windows that programs show on the machine of the core: which there are, pictures of one, and the one a
//! conversation's panel shows. They are only looked at.

use crate::{
    AGENT,
    Audience::Watchers,
    DEVICE, Done, OWNER, ProjectId, RequestId, ThreadId, Time,
    call::{events, methods},
    none,
    rules::{Name, Program},
    threads::ThreadParams,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use std::{fmt, path::PathBuf, str::FromStr, time::Duration};

/// How long a capture waits for a person to answer its card.
pub const PATIENCE: Duration = Duration::from_secs(10 * 60);
/// The longest side of a picture when nobody says one.
pub const USUAL: u32 = 1280;
/// How long a clip may be in seconds, and how many pictures it takes in one.
pub const LONGEST: f64 = 10.0;
pub const FASTEST: u32 = 4;

/// Never shown, by the name of their program: what keeps passwords, and the screens where a person proves who they are.
pub const EXCLUDED: &[&str] = &[
    "1password",
    "bitwarden",
    "keepass",
    "keepassxc",
    "keepass2",
    "dashlane",
    "logonui",
    "lockapp",
    "credentialuibroker",
    "consent",
];

methods! {
    /// The windows a person sees, minimized ones too, and the one the panel shows.
    List = "windows.list" (ThreadParams) -> Listed, DEVICE | AGENT;
    Screenshot = "windows.screenshot" (ScreenshotParams) -> Shot, AGENT;
    /// Several pictures on one sheet, each with its number and its time.
    Clip = "windows.clip" (ClipParams) -> Clipped, AGENT;
    /// Has the panel of the conversation show a window. No picture is taken until somebody looks.
    Watch = "windows.watch" (WatchParams) -> Watching, AGENT;
    Frame = "windows.frame" (FrameParams) -> Framed, DEVICE;
    Close = "windows.close" (ThreadParams) -> Closed, DEVICE | AGENT;
    /// What a person answers on a card.
    Consent = "windows.consent" (ConsentParams) -> Done, DEVICE;
    Allowlist = "windows.allowlist" (AllowlistParams) -> Allowed, OWNER;
    Revoke = "windows.revoke" (RevokeParams) -> Allowed, OWNER;
}

events! {
    Changed = "windows.changed", |changed| Watchers(changed.thread_id), DEVICE;
}

/// What the system calls a window, until it closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowId(pub u64);

impl fmt::Display for WindowId {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for WindowId {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse().map(Self).map_err(|_| "a window is named by its number in `boite window list`")
    }
}

impl Serialize for WindowId {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for WindowId {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        String::deserialize(from)?.parse().map_err(de::Error::custom)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Window {
    pub id: WindowId,
    /// The file name of its program.
    pub process: String,
    pub pid: u32,
    pub width: u32,
    pub height: u32,
    pub minimized: bool,
    /// Only of a program the project allows: that of another can name a document, a mail or an account.
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
    pub allowed: bool,
    /// Never shown, whoever asks.
    #[serde(default, skip_serializing_if = "none")]
    pub excluded: Option<bool>,
}

/// Which window is meant. Several that fit are refused.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    Id(WindowId),
    /// The name of its program, whatever its case, with `.exe` or without.
    Process(Program),
    /// A part of its title, if the project allows its program.
    Title(Name),
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Crop {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub unit: Unit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    /// Pixels of the window.
    Px,
    /// Of its size, from 0 to 1.
    Fraction,
}

/// Whether this machine shows its windows, and why not.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Support {
    pub available: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub reason: Option<String>,
}

impl From<Option<String>> for Support {
    /// From what stands in the way, if anything does.
    fn from(reason: Option<String>) -> Self {
        Self { available: reason.is_none(), reason }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Listed {
    pub windows: Vec<Window>,
    pub support: Support,
    pub watch: Option<Watched>,
}

/// The window a panel shows.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Watched {
    pub window_id: WindowId,
    pub process: String,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
    pub opened_at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotParams {
    pub thread_id: ThreadId,
    pub target: Target,
    /// A new `.png`, in the folder of the conversation, its project or its folder for pictures. That is also where one
    /// goes that is not given.
    #[serde(default, skip_serializing_if = "none")]
    pub output: Option<PathBuf>,
    /// The longest side. 0 is the size of the window.
    #[serde(default, skip_serializing_if = "none")]
    pub max: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub crop: Option<Crop>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

/// A picture that was written.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shot {
    pub window_id: WindowId,
    pub process: String,
    pub path: String,
    #[serde(flatten)]
    pub size: Size,
    /// Of the window.
    pub source: Size,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipParams {
    pub thread_id: ThreadId,
    pub target: Target,
    pub seconds: f64,
    #[serde(default, skip_serializing_if = "none")]
    pub fps: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub output: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "none")]
    pub max: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Clipped {
    #[serde(flatten)]
    pub sheet: Shot,
    pub frames: u32,
    pub seconds: f64,
    pub fps: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchParams {
    pub thread_id: ThreadId,
    pub target: Target,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Watching {
    pub watch: Watched,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameParams {
    pub thread_id: ThreadId,
    pub window_id: WindowId,
    #[serde(default, skip_serializing_if = "none")]
    pub max_width: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub quality: Option<u8>,
    /// The picture the client has.
    #[serde(default, skip_serializing_if = "none")]
    pub previous: Option<String>,
}

/// What the window of a panel shows, as a JPEG.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Framed {
    /// Names this picture, at this size and quality.
    pub id: String,
    pub window_id: WindowId,
    #[serde(flatten)]
    pub size: Size,
    pub at: Time,
    #[serde(default, skip_serializing_if = "none")]
    pub base64: Option<String>,
    /// The client has it already, and nothing is sent.
    #[serde(default, skip_serializing_if = "none")]
    pub unchanged: Option<bool>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Closed {
    /// Whether there was something to close.
    pub closed: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsentParams {
    pub thread_id: ThreadId,
    pub request_id: RequestId,
    pub answer: Answer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    Once,
    /// In this project, until somebody takes it back.
    Always,
    Refuse,
    /// Nobody answered in time. No client says this.
    Expired,
}

/// What a capture is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptureKind {
    Screenshot,
    Clip,
    /// The panel, which shows the window as it changes.
    Stream,
}

/// The card on which an agent asks to look at a program. It has no title: the agent can read its conversation.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ask {
    pub request_id: RequestId,
    pub kind: CaptureKind,
    pub process: String,
    pub path: String,
    pub expires_at: Time,
    /// `null` while it waits.
    pub answer: Option<Answer>,
}

/// The card that says what was looked at.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Taken {
    pub kind: CaptureKind,
    pub window_id: WindowId,
    pub process: String,
    #[serde(flatten)]
    pub size: Size,
    pub at: Time,
    pub thumbnail: Option<Thumbnail>,
    #[serde(default, skip_serializing_if = "none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub frames: Option<u32>,
    /// The copy that the conversation keeps.
    #[serde(default, skip_serializing_if = "none")]
    pub artifact_id: Option<String>,
}

/// A small JPEG, in base64.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Thumbnail {
    pub data: String,
    #[serde(flatten)]
    pub size: Size,
}

/// A program that a project lets its agents look at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AllowedApp {
    pub path: String,
    pub process: String,
    pub added_at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Allowed {
    pub apps: Vec<AllowedApp>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AllowlistParams {
    pub project_id: ProjectId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RevokeParams {
    pub project_id: ProjectId,
    pub path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    pub thread_id: ThreadId,
    pub watch: Option<Watched>,
}
