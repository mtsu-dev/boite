//! The browser of an agent: a Chrome on the machine of its conversation, what is done in it and who watches.

use crate::{
    AGENT, Audience, DEVICE, Done, OWNER, ThreadId, Time,
    call::{events, methods},
    none,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Where a client opens the socket its pictures come on, before the ticket it was given.
pub const STREAM: &str = "/browser-stream/";

/// Why such a socket closed, beside the codes of every connection.
pub mod stream_close {
    pub const TAB_GONE: u16 = 4404;
    pub const REFUSED: u16 = 1008;
}

methods! {
    /// One thing done in the browser of a conversation, or read from it.
    Command = "browser.command" (CommandParams) -> Reply, AGENT;
    Status = "browser.remoteStatus" (StatusParams) -> Tabs, DEVICE;
    /// The socket the pictures of a tab come on.
    Stream = "browser.remoteStream" (StreamParams) -> StreamPath, DEVICE;
    /// One picture, for a client that cannot open such a socket.
    Frame = "browser.remoteFrame" (FrameParams) -> FrameAnswer, DEVICE;
    Input = "browser.remoteInput" (InputParams) -> InputAnswer, DEVICE;
    /// The text a person selected in the page, for their clipboard.
    Selection = "browser.remoteSelection" (SelectionParams) -> SelectionAnswer, DEVICE;
    /// The client shows a tab in a way of its own, which keeps it awake.
    Watch = "browser.remoteWatch" (WatchParams) -> Done, OWNER;
}

events! {
    Changed = "browser.remoteChanged", |event| Audience::Watchers(event.thread_id), DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandParams {
    pub thread_id: ThreadId,
    /// The active one when it is absent.
    #[serde(default, skip_serializing_if = "none")]
    pub tab_id: Option<String>,
    pub action: Action,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum Action {
    Status,
    Profiles,
    ProfileAdd {
        name: String,
    },
    Open {
        url: String,
        #[serde(default, skip_serializing_if = "none")]
        profile: Option<String>,
        /// In the active tab, when there is one.
        #[serde(default, skip_serializing_if = "is_false")]
        reuse: bool,
    },
    Navigate {
        url: String,
    },
    Activate,
    Show,
    Close {
        /// A person closed it, who may close what they use.
        #[serde(default, skip_serializing_if = "is_false")]
        manual: bool,
    },
    History {
        direction: Direction,
    },
    Snapshot(Look),
    Click(Click),
    Hover {
        selector: String,
    },
    Focus {
        selector: String,
    },
    Scrollintoview {
        selector: String,
    },
    Check {
        selector: String,
        #[serde(default, skip_serializing_if = "is_false")]
        force: bool,
    },
    Uncheck {
        selector: String,
        #[serde(default, skip_serializing_if = "is_false")]
        force: bool,
    },
    Fill {
        selector: String,
        text: String,
    },
    Type {
        selector: String,
        text: String,
    },
    Select {
        selector: String,
        values: Vec<String>,
    },
    Press {
        key: String,
    },
    Scroll {
        x: f64,
        y: f64,
        #[serde(default, skip_serializing_if = "none")]
        selector: Option<String>,
    },
    Get {
        what: Property,
        #[serde(default, skip_serializing_if = "none")]
        selector: Option<String>,
        #[serde(default, skip_serializing_if = "none")]
        name: Option<String>,
    },
    Wait(Wait),
    Dialog {
        decision: Decision,
        #[serde(default, skip_serializing_if = "none")]
        text: Option<String>,
    },
    Evaluate {
        expression: String,
    },
    Screenshot,
    Resize {
        width: u32,
        height: u32,
    },
    ResetViewport,
    Preset {
        preset: Preset,
        #[serde(default, skip_serializing_if = "none")]
        orientation: Option<Orientation>,
    },
    Appearance {
        color_scheme: ColorScheme,
    },
    Diagnostics {
        #[serde(default, skip_serializing_if = "is_false")]
        clear: bool,
    },
    Network {
        #[serde(default, skip_serializing_if = "none")]
        filter: Option<String>,
    },
    NetworkDetail {
        call_id: String,
    },
    NetworkStop,
    Downloads,
    DownloadWait {
        download_id: String,
        #[serde(default, skip_serializing_if = "none")]
        timeout_ms: Option<u64>,
    },
    DownloadRead {
        download_id: String,
        offset: u64,
        #[serde(default, skip_serializing_if = "none")]
        max_bytes: Option<u64>,
    },
    DownloadDiscard {
        download_id: String,
    },
    /// Of this command line alone: a script of an agent runs in a page nobody sees, and asks for each of its steps.
    Script(Script),
    /// What another version of a client asks for.
    #[serde(other)]
    Unknown,
}

fn is_false(set: &bool) -> bool {
    !set
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Back,
    Forward,
    Reload,
}

/// Which of a page a snapshot tells.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Look {
    /// Only what can be acted on.
    #[serde(default, skip_serializing_if = "is_false")]
    pub interactive: bool,
    /// Without the containers.
    #[serde(default, skip_serializing_if = "is_false")]
    pub compact: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub depth: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub selector: Option<String>,
    /// With where each link leads.
    #[serde(default, skip_serializing_if = "is_false")]
    pub urls: bool,
    /// Set when the agent reads the answer itself, whole or as what changed since the last one it read.
    #[serde(default, skip_serializing_if = "none")]
    pub view: Option<Shown>,
    #[serde(default, skip_serializing_if = "none")]
    pub max_chars: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shown {
    Diff,
    Full,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Click {
    pub selector: String,
    #[serde(default, skip_serializing_if = "none")]
    pub count: Option<u32>,
    /// Through the page itself, when something is drawn over the target.
    #[serde(default, skip_serializing_if = "is_false")]
    pub force: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub button: Option<Button>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifiers: Vec<Modifier>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Button {
    #[default]
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Modifier {
    Alt,
    Control,
    Meta,
    Shift,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Property {
    Text,
    Html,
    Value,
    Attr,
    Title,
    Url,
    Count,
    Box,
    Visible,
    Enabled,
    Checked,
}

/// One condition, or `ms` alone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wait {
    #[serde(default, skip_serializing_if = "none")]
    pub ms: Option<u64>,
    #[serde(default, skip_serializing_if = "none")]
    pub selector: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub r#fn: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub load: Option<Load>,
    #[serde(default, skip_serializing_if = "none")]
    pub timeout_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Load {
    Load,
    Domcontentloaded,
    Networkidle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    Accept,
    Dismiss,
    Status,
}

/// The screens a page is tried on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Preset {
    #[serde(rename = "iphone-se")]
    IphoneSe,
    #[serde(rename = "iphone-15-pro")]
    Iphone15Pro,
    #[serde(rename = "pixel-8")]
    Pixel8,
    #[serde(rename = "galaxy-s24")]
    GalaxyS24,
    #[serde(rename = "ipad-mini")]
    IpadMini,
    #[serde(rename = "ipad-pro-11")]
    IpadPro11,
    #[serde(rename = "laptop-1366x768")]
    Laptop,
    #[serde(rename = "desktop-1920x1080")]
    Desktop,
}

impl Preset {
    pub fn size(self, orientation: Option<Orientation>) -> (u32, u32) {
        let (width, height): (u32, u32) = match self {
            Self::IphoneSe => (375, 667),
            Self::Iphone15Pro => (393, 852),
            Self::Pixel8 => (412, 915),
            Self::GalaxyS24 => (360, 780),
            Self::IpadMini => (768, 1024),
            Self::IpadPro11 => (834, 1194),
            Self::Laptop => (1366, 768),
            Self::Desktop => (1920, 1080),
        };
        match orientation {
            None => (width, height),
            Some(Orientation::Portrait) => (width.min(height), width.max(height)),
            Some(Orientation::Landscape) => (width.max(height), width.min(height)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Orientation {
    Portrait,
    Landscape,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorScheme {
    Light,
    Dark,
    System,
}

/// A script that starts, or the answers to what one that runs has asked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Script {
    #[serde(default, skip_serializing_if = "none")]
    pub start: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<Value>,
}

/// What a command answers. `value` is what each action says it is.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reply {
    #[serde(default, skip_serializing_if = "none")]
    pub tab_id: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub value: Option<Value>,
    #[serde(default, skip_serializing_if = "none")]
    pub screenshot: Option<Screenshot>,
    /// Those that began while the command ran.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub downloads: Vec<Download>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Screenshot {
    /// Always `image/png`.
    pub mime: String,
    pub base64: String,
}

/// What an action did to the page.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Acted {
    pub ok: bool,
    /// Where the page is, when the action moved it.
    #[serde(default, skip_serializing_if = "none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub navigated: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub loading: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dialogs: Vec<Dialog>,
    #[serde(default, skip_serializing_if = "none")]
    pub value: Option<Value>,
}

/// A question of a page, and what it was told.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dialog {
    /// `alert`, `confirm` or `prompt`.
    pub r#type: String,
    pub message: String,
    pub accepted: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub value: Option<String>,
}

/// Something a page complained of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Complaint {
    pub at: Time,
    /// `console`, `exception` or `network`.
    pub kind: String,
    pub level: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "none")]
    pub url: Option<String>,
}

/// One request of a page to a server.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkCall {
    pub id: String,
    pub at: Time,
    pub method: String,
    pub url: String,
    pub r#type: String,
    #[serde(default, skip_serializing_if = "none")]
    pub status: Option<u16>,
    #[serde(default, skip_serializing_if = "none")]
    pub mime_type: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "none")]
    pub failed: Option<String>,
}

/// The same with what it carried. What a password or a token was is never told, only how long it is.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkDetail {
    #[serde(flatten)]
    pub call: NetworkCall,
    pub request_headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "none")]
    pub response_headers: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "none")]
    pub request_body: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub response_body: Option<String>,
    pub notes: Vec<String>,
    /// The line of a script that repeats it.
    pub fetch: String,
}

/// A file that a page downloaded. It waits away from every project until an agent copies it out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    pub id: String,
    pub name: String,
    /// Without its query, which can hold a token.
    pub url: String,
    pub state: DownloadState,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "none")]
    pub total_bytes: Option<u64>,
    pub started_at: Time,
    #[serde(default, skip_serializing_if = "none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub kind: Option<DownloadKind>,
    #[serde(default, skip_serializing_if = "none")]
    pub warning: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub reason: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DownloadState {
    Downloading,
    Done,
    Canceled,
    Failed,
}

/// From the most harmless to the one to beware of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DownloadKind {
    Text,
    Image,
    Media,
    Document,
    Other,
    Archive,
    Script,
    Executable,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusParams {
    pub thread_id: ThreadId,
}

/// The tabs of a conversation, and whether its machine can open one.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tabs {
    pub live: bool,
    pub tabs: Vec<Tab>,
    pub available: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tab {
    pub tab_id: String,
    pub url: String,
    pub title: String,
    pub profile: String,
    #[serde(default, skip_serializing_if = "none")]
    pub profile_name: Option<String>,
    pub active: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub health: Option<Health>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub loading: bool,
    /// What the server answered with, from 400 on.
    #[serde(default, skip_serializing_if = "none")]
    pub http_error: Option<u16>,
    pub failed_scripts: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    pub thread_id: ThreadId,
    pub live: bool,
    pub tabs: Vec<Tab>,
    /// The agent asks that the person sees it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub show: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamParams {
    pub thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "none")]
    pub tab_id: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub max_width: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub quality: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StreamPath {
    pub path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameParams {
    pub thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "none")]
    pub tab_id: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub max_width: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub quality: Option<u32>,
    /// The picture the client shows already.
    #[serde(default, skip_serializing_if = "none")]
    pub after: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FrameAnswer {
    New(Picture),
    #[serde(rename_all = "camelCase")]
    Same {
        /// Always `true`.
        unchanged: bool,
        id: String,
        tab_id: String,
        at: Time,
        waited_ms: u64,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Picture {
    #[serde(flatten)]
    pub page: Page,
    pub base64: String,
    pub waited_ms: u64,
}

/// What a picture shows. Whoever acts in it names its `id`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub id: String,
    pub tab_id: String,
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub at: Time,
    pub url: String,
    pub sizing: Sizing,
}

/// Who decided how large a page is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sizing {
    #[default]
    Free,
    /// The panel of somebody who watches.
    Fit,
    /// The agent or a person, by a size they chose: nobody's panel changes it.
    Pinned,
}

/// What the core says on the socket of a tab, beside the pictures.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum StreamTold {
    Page { page: Page },
}

/// What a client says there: it has the last picture, or shows them at another width.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum StreamAsked {
    Ack,
    Size { max_width: u32 },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InputParams {
    pub thread_id: ThreadId,
    pub frame_id: String,
    pub input: Gesture,
}

/// A point of a picture, from 0 to 1 on either side.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// What a person does in the page they watch. `width` and `height` are of the page as they saw it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Gesture {
    Tap {
        #[serde(flatten)]
        at: Point,
        width: u32,
        height: u32,
        #[serde(default, skip_serializing_if = "none")]
        count: Option<u32>,
        #[serde(default, skip_serializing_if = "is_false")]
        shift: bool,
    },
    Drag {
        from: Point,
        to: Point,
        width: u32,
        height: u32,
    },
    Pointer {
        action: PointerAction,
        #[serde(flatten)]
        at: Point,
        width: u32,
        height: u32,
        #[serde(default, skip_serializing_if = "none")]
        buttons: Option<u32>,
    },
    Text {
        text: String,
    },
    Press {
        keys: Vec<String>,
    },
    SelectAll,
    Viewport {
        width: u32,
        height: u32,
        #[serde(default, skip_serializing_if = "is_false")]
        fit: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        follow: bool,
    },
    ResetViewport,
    Key {
        key: String,
    },
    Scroll {
        x: f64,
        y: f64,
        #[serde(default, skip_serializing_if = "none")]
        at: Option<Point>,
    },
    Navigate {
        url: String,
    },
    History {
        direction: Direction,
    },
    Reload,
    /// One of the options of the list a tap at the same point opened.
    Choose {
        #[serde(flatten)]
        at: Point,
        width: u32,
        height: u32,
        index: usize,
        label: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PointerAction {
    Move,
    Down,
    Up,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InputAnswer {
    /// Always `true`.
    pub ok: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub picker: Option<Picker>,
}

/// The list a tap landed on. Chrome opens it in a window that no picture shows, so whoever watches draws it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Picker {
    pub selected: i64,
    pub options: Vec<PickerOption>,
    pub rect: Rect,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PickerOption {
    pub label: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub disabled: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub group: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionParams {
    pub thread_id: ThreadId,
    pub frame_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SelectionAnswer {
    pub text: String,
    pub truncated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchParams {
    pub thread_id: ThreadId,
    pub tab_id: String,
}
