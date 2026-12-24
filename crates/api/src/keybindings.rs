//! The keys a person chose, where they differ from those the clients have.

use crate::{Audience, DEVICE, Empty, OWNER, call::events, call::methods, none};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

methods! {
    Get = "keybindings.get" (Empty) -> Keybindings, DEVICE;
    Set = "keybindings.set" (SetParams) -> Keybindings, OWNER;
    /// One command has its own keys back, or all of them have.
    Reset = "keybindings.reset" (ResetParams) -> Keybindings, OWNER;
}

events! {
    /// Somebody chose others, here or in the file.
    Keybindings = "keybindings.updated", |_| Audience::Everyone, DEVICE;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Keybindings {
    /// The file they are in, which may not be there.
    pub path: String,
    /// `null` is for a command that has no key.
    pub bindings: BTreeMap<String, Option<Keys>>,
    /// What the file says that makes no sense.
    pub errors: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Keys {
    One(String),
    Several(Vec<Key>),
}

/// `mod+shift+k`, and where it counts when that is not everywhere.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Key {
    Anywhere(String),
    Somewhere { key: String, when: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetParams {
    pub command: String,
    /// What the file would say. The core tells what is wrong with it.
    pub chord: serde_json::Value,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ResetParams {
    #[serde(default, skip_serializing_if = "none")]
    pub command: Option<String>,
}
