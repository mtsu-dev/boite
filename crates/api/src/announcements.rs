//! What the team of Boite has to say to everybody.

use crate::{
    Audience, DEVICE, Empty, Time,
    call::{events, methods},
    none,
    policy::Block,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

methods! {
    /// Those for this build, the newest first. They are looked for now and then while somebody asks.
    List = "announcements.list" (Empty) -> State, DEVICE;
    MarkRead = "announcements.markRead" (MarkReadParams) -> State, DEVICE;
}

events! {
    State = "announcements.changed", |_| Audience::Everyone, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub items: Vec<Listed>,
    /// When they were last heard of.
    pub fetched_at: Option<Time>,
    /// Why the last look failed. What was known stays.
    pub error: Option<String>,
    /// The administrator of this machine does not let it look.
    pub blocked: Option<Blocked>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Blocked {
    #[serde(flatten)]
    pub block: Block,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Listed {
    #[serde(flatten)]
    pub item: Announcement,
    pub read: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Announcement {
    pub id: String,
    /// A date in the words of ISO 8601, and so is `expires`.
    pub at: String,
    /// The builds it is for, when that is not all of them.
    #[serde(default, skip_serializing_if = "none")]
    pub channels: Option<Vec<Channel>>,
    #[serde(default, skip_serializing_if = "none")]
    pub min_version: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub max_version: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub expires: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub url: Option<String>,
    /// By language. English is always there.
    pub text: BTreeMap<String, Words>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Stable,
    Nightly,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Words {
    pub title: String,
    pub body: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MarkReadParams {
    pub ids: Vec<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub undo: Option<bool>,
}
