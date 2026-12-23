//! Designs: drawings of a screen, side by side on a canvas. Each is a folder of the project,
//! `.boite/designs/<slug>/`, which the person and the agents both write in.

mod document;

pub use document::*;

use crate::{
    AGENT,
    Audience::Watchers,
    DEVICE, OWNER, ThreadId, Time,
    call::{events, methods},
    none,
    threads::ThreadParams,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Where they are in a project.
pub const ROOT: &str = ".boite/designs";

/// What a page of a design may weigh.
pub const PAGE: u64 = 1 << 20;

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

/// What a design is made from: a file of the folder, or what the owner chose or copied elsewhere.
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
        /// An archive of pages, their styles and their pictures.
        #[serde(default, skip_serializing_if = "none")]
        zip_base64: Option<String>,
        #[serde(default, skip_serializing_if = "none")]
        file_name: Option<String>,
    },
    FigmaClipboard {
        html: String,
    },
    FigmaFile {
        #[serde(default, skip_serializing_if = "none")]
        path: Option<String>,
        #[serde(default, skip_serializing_if = "none")]
        bytes_base64: Option<String>,
        #[serde(default, skip_serializing_if = "none")]
        file_name: Option<String>,
    },
    FigmaApi {
        url: String,
        #[serde(default, skip_serializing_if = "none")]
        token: Option<String>,
    },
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
