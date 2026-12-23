//! A person who watches a tab: the pictures they get, and what they do in them.

use super::Direction;
use crate::{ThreadId, Time, is_false, none};
use serde::{Deserialize, Serialize};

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
#[serde(untagged)]
pub enum StreamPath {
    Open {
        path: String,
    },
    /// A tab that the desktop app shows has no stream: its pictures are asked for one by one.
    Pull {
        pull: bool,
    },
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
        #[serde(default, skip_serializing_if = "none")]
        fit: Option<bool>,
        #[serde(default, skip_serializing_if = "none")]
        follow: Option<bool>,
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
