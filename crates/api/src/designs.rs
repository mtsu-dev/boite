//! Designs: drawings of a screen, side by side on a canvas. Each is a folder of the project,
//! `.boite/designs/<slug>/`, which the person and the agents both write in.

use crate::{
    AGENT,
    Audience::Watchers,
    DEVICE, OWNER, ThreadId, Time,
    call::{events, methods},
    none,
    threads::ThreadParams,
};
use serde::{Deserialize, Serialize, Serializer};
use std::collections::BTreeMap;

/// Where they are in a project.
pub const ROOT: &str = ".boite/designs";
/// What a page of a design may weigh.
pub const PAGE: u64 = 1 << 20;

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

methods! {
    List = "design.list" (ThreadParams) -> Vec<Summary>, DEVICE | AGENT;
    /// All that a page needs to draw one.
    Get = "design.get" (DesignParams) -> Bundle, DEVICE | AGENT;
    Create = "design.create" (CreateParams) -> Document, AGENT;
    Save = "design.save" (SaveParams) -> Document, AGENT;
    WriteFrame = "design.frame.write" (WriteFrameParams) -> Document, AGENT;
    RemoveFrame = "design.frame.remove" (RemoveFrameParams) -> Document, AGENT;
    /// Says something of a page, or settles it. A paired device can only add.
    Annotate = "design.annotate" (AnnotateParams) -> Document, DEVICE | AGENT;
    Import = "design.import" (ImportParams) -> Imported, AGENT;
    /// Reads the variables of the styles of the project. With a design, they become its own.
    ExtractSystem = "design.extractSystem" (ExtractParams) -> Extracted, AGENT;
    Delete = "design.delete" (DesignParams) -> Deleted, OWNER;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub slug: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "none")]
    pub description: Option<String>,
    pub frame_count: usize,
    pub open_annotations: usize,
    #[serde(default, skip_serializing_if = "none")]
    pub source_kind: Option<Origin>,
    pub updated_at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignParams {
    pub thread_id: ThreadId,
    pub slug: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bundle {
    pub document: Document,
    pub tokens_css: String,
    /// The text of each page, by the id of its frame.
    pub frames: BTreeMap<String, String>,
    /// Where to fetch each file of `assets/`.
    pub asset_urls: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateParams {
    pub thread_id: ThreadId,
    /// Made from the title when nobody says.
    #[serde(default, skip_serializing_if = "none")]
    pub slug: Option<String>,
    pub title: String,
    #[serde(default, skip_serializing_if = "none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub tokens_css: Option<String>,
    /// Starts with the variables of the styles of the project.
    #[serde(default)]
    pub from_project_tokens: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveParams {
    pub thread_id: ThreadId,
    pub slug: String,
    /// With the `updatedAt` it was read with: one that changed since is not lost.
    pub document: Document,
    #[serde(default, skip_serializing_if = "none")]
    pub tokens_css: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteFrameParams {
    pub thread_id: ThreadId,
    pub slug: String,
    pub frame: Frame,
    /// The page itself, or a file of the folder of the conversation. Without either, it stays as it is.
    #[serde(default, skip_serializing_if = "none")]
    pub html: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub html_file: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveFrameParams {
    pub thread_id: ThreadId,
    pub slug: String,
    pub frame_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnotateParams {
    pub thread_id: ThreadId,
    pub slug: String,
    #[serde(default, skip_serializing_if = "none")]
    pub annotation: Option<Annotation>,
    #[serde(default, skip_serializing_if = "none")]
    pub remove_id: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub resolve_id: Option<String>,
    /// `false` opens it again.
    #[serde(default, skip_serializing_if = "none")]
    pub resolved: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportParams {
    pub thread_id: ThreadId,
    pub source: ImportSource,
    #[serde(default, skip_serializing_if = "none")]
    pub slug: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
}

/// What a design is made from. The kinds of Figma are known only to be refused in clear words.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum ImportSource {
    /// A page, a drawing or a picture of the folder, or the text of a page.
    Html {
        #[serde(default, skip_serializing_if = "none")]
        path: Option<String>,
        #[serde(default, skip_serializing_if = "none")]
        html: Option<String>,
        #[serde(default, skip_serializing_if = "none")]
        title: Option<String>,
        #[serde(default, skip_serializing_if = "none")]
        width: Option<Number>,
        #[serde(default, skip_serializing_if = "none")]
        height: Option<Number>,
    },
    ClaudeDesign {
        #[serde(default, skip_serializing_if = "none")]
        path: Option<String>,
        #[serde(default, skip_serializing_if = "none")]
        html: Option<String>,
        #[serde(default, skip_serializing_if = "none")]
        file_name: Option<String>,
    },
    FigmaClipboard {
        html: String,
    },
    FigmaFile {},
    FigmaApi {},
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Imported {
    pub document: Document,
    pub frames_imported: usize,
    pub tokens_extracted: usize,
    pub assets_imported: usize,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractParams {
    pub thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "none")]
    pub slug: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Extracted {
    pub tokens_css: String,
    pub summary: String,
    pub sources: Vec<String>,
    pub token_count: usize,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Deleted {
    pub deleted: bool,
}

events! {
    Updated = "design.updated", |event| Watchers(event.thread_id), DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Updated {
    pub thread_id: ThreadId,
    pub slug: String,
    /// The `updatedAt` it has now.
    pub at: Time,
    /// Set when it was not the core that wrote.
    #[serde(default, skip_serializing_if = "none")]
    pub disk: Option<bool>,
}
