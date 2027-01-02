//! What an agent asks of the browser of its conversation.

use super::{Codec, Passkey, PasskeyDecision};
use crate::{is_false, none};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum Action {
    Status,
    Profiles,
    ProfileAdd {
        name: String,
    },
    /// The same tab with the sign-ins of another profile.
    ProfileSwitch {
        profile: String,
    },
    Open {
        url: String,
        #[serde(default, skip_serializing_if = "none")]
        profile: Option<String>,
        /// In the tab of the command, else in the active one, when there is one.
        #[serde(default, skip_serializing_if = "is_false")]
        reuse: bool,
        /// A person typed the address: the tab stays when it does not open, for them to correct it.
        #[serde(default, skip_serializing_if = "is_false")]
        manual: bool,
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
    RecordingStart {
        /// Draws where the agent clicks.
        #[serde(default, skip_serializing_if = "none")]
        indicators: Option<bool>,
        #[serde(default, skip_serializing_if = "none")]
        frame_rate: Option<u32>,
        #[serde(default, skip_serializing_if = "none")]
        codec: Option<Codec>,
    },
    RecordingStop,
    RecordingRead {
        recording_id: String,
        offset: u64,
        #[serde(default, skip_serializing_if = "none")]
        max_bytes: Option<u64>,
    },
    RecordingDiscard {
        recording_id: String,
    },
    Recipes,
    RecipeGet {
        name: String,
    },
    RecipeSave {
        name: String,
        about: String,
        #[serde(default, skip_serializing_if = "none")]
        usage: Option<String>,
        source: String,
        sites: Vec<String>,
    },
    RecipeDelete {
        name: String,
    },
    /// How a run of one ended.
    RecipeResult {
        name: String,
        ok: bool,
        #[serde(default, skip_serializing_if = "none")]
        error: Option<String>,
    },
    Passkey {
        decision: PasskeyDecision,
        #[serde(default, skip_serializing_if = "none")]
        request_id: Option<String>,
        #[serde(default, skip_serializing_if = "none")]
        passkeys: Option<Vec<Passkey>>,
    },
    /// Of this command line alone: a script of an agent runs in a page nobody sees, and asks for each of its steps.
    Script(Script),
    /// What another version of a client asks for.
    #[serde(other)]
    Unknown,
}

impl Action {
    /// The word a client asks for it by.
    pub fn kind(&self) -> String {
        let told = crate::to_value(self).unwrap_or_default();
        told["kind"].as_str().unwrap_or("unknown").into()
    }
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorScheme {
    Light,
    Dark,
    #[default]
    System,
}

/// A script that starts, or the answers to what one that runs has asked.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Script {
    /// The one that runs, as the answer to its start named it: a conversation can have several.
    #[serde(default, skip_serializing_if = "none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub start: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<Value>,
}
