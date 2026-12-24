//! What a person points at, in a page or in a design, and sends with a prompt.

use crate::none;
use serde::{Deserialize, Serialize};
use serde_json::Number;

/// The order of the fields is the one an agent reads.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreviewReference {
    pub id: String,
    pub url: String,
    pub selector: String,
    /// The hosts of the shadow trees it is in, from the outermost.
    #[serde(default, skip_serializing_if = "none")]
    pub shadow_path: Option<Vec<String>>,
    pub text: String,
    pub bounds: Bounds,
    #[serde(default, skip_serializing_if = "none")]
    pub surface_id: Option<String>,
    /// Where the prompt names it.
    #[serde(default, skip_serializing_if = "none")]
    pub mention: Option<Mention>,
    #[serde(default, skip_serializing_if = "none")]
    pub design: Option<DesignPlace>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bounds {
    pub x: Number,
    pub y: Number,
    pub width: Number,
    pub height: Number,
}

/// In letters as JavaScript counts them.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mention {
    pub start: u32,
    pub end: u32,
}

/// A place in a design, or a pin somebody put there.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DesignPlace {
    pub slug: String,
    pub frame_id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub pin_id: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub frame_title: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub frame_file: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub has_stroke: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub author: Option<String>,
}
