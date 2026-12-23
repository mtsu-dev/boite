//! A design as it is written in the folder of its project.

use crate::{Time, none};
use serde::{Deserialize, Serialize, Serializer};

/// A number that a page wrote. A whole one is written as one, so that saving a design changes no line but its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd, Deserialize)]
#[serde(transparent)]
pub struct Number(pub f64);

impl Serialize for Number {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let whole = self.0 as i64;
        if whole as f64 == self.0 { serializer.serialize_i64(whole) } else { serializer.serialize_f64(self.0) }
    }
}

/// `design.json`: what is on the canvas, and what was said of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    pub version: u32,
    pub slug: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "none")]
    pub description: Option<String>,
    /// The style that all its pages share. The files are named from the folder of the design.
    pub tokens_file: String,
    pub frames: Vec<Frame>,
    #[serde(default)]
    pub edges: Vec<Edge>,
    #[serde(default)]
    pub tweaks: Vec<Tweak>,
    #[serde(default)]
    pub annotations: Vec<Annotation>,
    #[serde(default, skip_serializing_if = "none")]
    pub source: Option<Source>,
    /// Whoever saves one says which it changed.
    #[serde(default)]
    pub updated_at: Time,
}

/// A page, and where it is on the canvas.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Frame {
    pub id: String,
    pub title: String,
    pub file: String,
    /// A page that a server of the project draws in its place.
    #[serde(default, skip_serializing_if = "none")]
    pub url: Option<String>,
    pub x: Number,
    pub y: Number,
    pub width: Number,
    pub height: Number,
    #[serde(default, skip_serializing_if = "none")]
    pub device: Option<Device>,
    #[serde(default, skip_serializing_if = "none")]
    pub variant: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub locked: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Device {
    Desktop,
    Tablet,
    Mobile,
    None,
}

/// An arrow from a page to another.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Edge {
    pub id: String,
    pub from: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "none")]
    pub from_side: Option<Side>,
    #[serde(default, skip_serializing_if = "none")]
    pub to_side: Option<Side>,
    #[serde(default, skip_serializing_if = "none")]
    pub label: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

/// A variable of the style that has a control of its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tweak {
    pub id: String,
    pub label: String,
    pub variable: String,
    pub kind: Control,
    pub value: String,
    #[serde(default, skip_serializing_if = "none")]
    pub min: Option<Number>,
    #[serde(default, skip_serializing_if = "none")]
    pub max: Option<Number>,
    #[serde(default, skip_serializing_if = "none")]
    pub step: Option<Number>,
    #[serde(default, skip_serializing_if = "none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub options: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Control {
    Range,
    Color,
    Choice,
    Toggle,
}

/// Something said of a place of a page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Annotation {
    #[serde(default)]
    pub id: String,
    pub frame_id: String,
    pub x: Number,
    pub y: Number,
    #[serde(default, skip_serializing_if = "none")]
    pub selector: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub element_text: Option<String>,
    pub text: String,
    /// A line drawn by hand.
    #[serde(default, skip_serializing_if = "none")]
    pub stroke: Option<Vec<Point>>,
    /// Set by the core. Without one, nobody knows whose words these are.
    #[serde(default, skip_serializing_if = "none")]
    pub author: Option<Author>,
    #[serde(default, skip_serializing_if = "none")]
    pub resolved: Option<bool>,
    #[serde(default)]
    pub created_at: Time,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: Number,
    pub y: Number,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Author {
    User,
    Agent,
    Device,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub kind: Origin,
    /// The file it was made from.
    #[serde(default, skip_serializing_if = "none")]
    pub origin: Option<String>,
    pub imported_at: Time,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Origin {
    Boite,
    ClaudeDesign,
    FigmaFile,
    FigmaApi,
    FigmaClipboard,
    Html,
}
