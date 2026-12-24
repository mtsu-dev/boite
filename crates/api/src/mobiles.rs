//! The phones and tablets of the machine of the core, plugged in or emulated: which there are, and those a
//! conversation's Device panel shows. What is paired with Boite is in [`crate::devices`].

mod act;

pub use act::{Act, Point};

use crate::{
    AGENT,
    Audience::Watchers,
    DEVICE, ThreadId, Time,
    call::{events, methods},
    none,
    text::{texts, words},
    threads::ThreadParams,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt, ops::RangeInclusive, str::FromStr};

/// The machine of the core. There is no other yet.
pub const HERE: &str = "local";
/// How many a conversation shows at once.
pub const MOST: usize = 4;
/// The longest side a live picture may be asked for in.
pub const SIZES: RangeInclusive<u32> = 240..=2560;

methods! {
    List = "devices.list" (ThreadParams) -> Listed, DEVICE | AGENT;
    /// Starts it if it has to, and answers at once: [`Sessions`] and [`Changed`] tell when it is ready.
    Open = "devices.open" (OpenParams) -> Opened, DEVICE | AGENT;
    Sessions = "devices.sessions" (ThreadParams) -> Shows, DEVICE | AGENT;
    /// What its screen shows, as a JPEG.
    Frame = "devices.frame" (FrameParams) -> Framed, DEVICE;
    Input = "devices.input" (InputParams) -> Sent, DEVICE | AGENT;
    /// Its screen as a film. The answer comes with the next pictures, or after about a second without any.
    Stream = "devices.stream" (StreamParams) -> Film, DEVICE;
    Clipboard = "devices.clipboard" (ClipboardParams) -> Copied, DEVICE;
    /// Its whole screen, as a PNG.
    Screenshot = "devices.screenshot" (DeviceParams) -> Shot, DEVICE | AGENT;
    Close = "devices.close" (CloseParams) -> Closed, DEVICE | AGENT;
}

events! {
    Changed = "devices.changed", |changed| Watchers(changed.thread_id), DEVICE;
}

/// What its tools call it: an Android emulator by its name, a phone by its serial number, a simulator by its UDID.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MobileId(String);

impl MobileId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for MobileId {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for MobileId {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let is_right = |c: char| c.is_ascii_alphanumeric() || "._:@-".contains(c);
        if (1..=200).contains(&text.len()) && text.chars().all(is_right) {
            Ok(Self(text.into()))
        } else {
            Err("deviceId must be an id from `boite device list`")
        }
    }
}

texts!(MobileId);

words! {
    Platform { Android = "android", Ios = "ios", }

    Kind {
        Emulator = "emulator",
        Simulator = "simulator",
        Physical = "physical",
    }

    /// Whether it runs.
    Running {
        Stopped = "stopped",
        Booting = "booting",
        Running = "running",
    }

    /// How far one that a conversation shows is.
    Readiness {
        Booting = "booting",
        Ready = "ready",
        Failed = "failed",
    }

    /// What this machine would need, for a client to say in the language of its user.
    Missing {
        Sdk = "android-sdk",
        PlatformTools = "android-platform-tools",
        Emulator = "android-emulator",
        Mac = "macos",
        Xcode = "xcode",
    }

    Key {
        Back = "back",
        Home = "home",
        Recents = "recents",
        Enter = "enter",
        Backspace = "backspace",
        Power = "power",
        Rotate = "rotate",
        Tab = "tab",
        Delete = "delete",
        Up = "up",
        Down = "down",
        Left = "left",
        Right = "right",
    }

    Touch { Down = "down", Move = "move", Up = "up", Cancel = "cancel", }

    /// What it does with what is selected before it tells its clipboard.
    Copy { Copy = "copy", Cut = "cut", }

    /// The way something was sent to it.
    Via { Stream = "stream", Adb = "adb", }

    /// How a film is. Without one a client shows [frames](Frame).
    Playing {
        /// The setting is.
        Off = "off",
        /// Never for this device.
        Unavailable = "unavailable",
        Starting = "starting",
        Live = "live",
        Failed = "failed",
    }
}

/// What a machine can do with the devices of a platform.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Support {
    pub platform: Platform,
    pub available: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub missing: Option<Missing>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Host {
    pub id: String,
    pub name: String,
    pub platforms: Vec<Support>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mobile {
    pub id: MobileId,
    pub host_id: String,
    pub platform: Platform,
    pub name: String,
    pub kind: Kind,
    pub state: Running,
    /// The system of a simulator: `iOS 18.2`.
    #[serde(default, skip_serializing_if = "none")]
    pub runtime: Option<String>,
}

/// A device that a conversation shows.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    pub device_id: MobileId,
    pub host_id: String,
    pub platform: Platform,
    pub name: String,
    pub state: Readiness,
    #[serde(default, skip_serializing_if = "none")]
    pub error: Option<String>,
    /// Whether it can be touched from here. A simulator is only looked at.
    pub input: bool,
    pub opened_at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub hosts: Vec<Host>,
    pub devices: Vec<Mobile>,
    pub sessions: Vec<Shown>,
    /// Whether the owner lets devices play as a film.
    pub live_stream: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenParams {
    pub thread_id: ThreadId,
    /// Without it, the only one that runs, else the only one there is.
    #[serde(default, skip_serializing_if = "none")]
    pub device_id: Option<MobileId>,
    #[serde(default, skip_serializing_if = "none")]
    pub host_id: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub platform: Option<Platform>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Opened {
    pub session: Shown,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Shows {
    pub sessions: Vec<Shown>,
    /// What a command that drives each of them begins with. A paired device is not told the paths of this machine.
    #[serde(default, skip_serializing_if = "none")]
    pub control: Option<BTreeMap<MobileId, Vec<String>>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    pub thread_id: ThreadId,
    pub sessions: Vec<Shown>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceParams {
    pub thread_id: ThreadId,
    /// Without it, the only one the conversation shows.
    #[serde(default, skip_serializing_if = "none")]
    pub device_id: Option<MobileId>,
    #[serde(default, skip_serializing_if = "none")]
    pub host_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CloseParams {
    #[serde(flatten)]
    pub which: DeviceParams,
    /// It is powered off as well, and leaves every conversation.
    #[serde(default, skip_serializing_if = "none")]
    pub shutdown: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Closed {
    pub closed: Vec<MobileId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameParams {
    pub thread_id: ThreadId,
    pub device_id: MobileId,
    #[serde(default, skip_serializing_if = "none")]
    pub max_width: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub quality: Option<u8>,
    /// The picture the client has.
    #[serde(default, skip_serializing_if = "none")]
    pub previous: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Framed {
    /// Names this picture, at this size and quality.
    pub id: String,
    pub device_id: MobileId,
    /// Of the screen, whose pixels an [input](Input) is in.
    pub width: u32,
    pub height: u32,
    pub at: Time,
    #[serde(default, skip_serializing_if = "none")]
    pub base64: Option<String>,
    /// The client has it already, and nothing is sent.
    #[serde(default, skip_serializing_if = "none")]
    pub unchanged: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shot {
    pub device_id: MobileId,
    pub width: u32,
    pub height: u32,
    pub base64: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InputParams {
    pub thread_id: ThreadId,
    pub device_id: MobileId,
    pub input: Act,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Sent {
    pub ok: bool,
    pub via: Via,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardParams {
    pub thread_id: ThreadId,
    pub device_id: MobileId,
    #[serde(default, skip_serializing_if = "none")]
    pub copy: Option<Copy>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Copied {
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamParams {
    pub thread_id: ThreadId,
    pub device_id: MobileId,
    /// The longest side the client draws.
    #[serde(default, skip_serializing_if = "none")]
    pub max_size: Option<u32>,
    /// The last picture it has.
    #[serde(default, skip_serializing_if = "none")]
    pub after: Option<After>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct After {
    pub id: String,
    pub seq: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Film {
    pub device_id: MobileId,
    pub state: Playing,
    #[serde(default, skip_serializing_if = "none")]
    pub reason: Option<String>,
    #[serde(flatten)]
    pub picture: Option<Picture>,
    /// What is new since [`StreamParams::after`], or all since the last whole picture.
    pub chunks: Vec<Chunk>,
}

/// What a film is, once it plays.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Picture {
    /// Another one begins again, with a whole picture.
    pub id: String,
    /// As a browser wants it: `avc1.42c01f`.
    pub codec: String,
    #[serde(flatten)]
    pub size: Size,
    /// The screen the way it is held, whose pixels an [input](Input) is in.
    pub screen: Size,
}

/// One picture of H.264.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Chunk {
    pub seq: u64,
    /// It is whole, and needs none before it.
    pub key: bool,
    /// When it shows, in microseconds of the device.
    pub pts: u64,
    pub base64: String,
}
