//! Providers: the agents Boite can run, each described by a file.

use crate::{DEVICE, Empty, Json, call::methods, none};
use serde::{Deserialize, Serialize};
use serde_json::Value;

methods! {
    List = "providers.list" (Empty) -> Listing, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Listing {
    pub loaded: Vec<Json<Provider>>,
    /// Descriptions that could not be used, with the reason.
    pub rejected: Vec<Value>,
}

/// What a client needs of a provider. Its file says more; the rest passes through as it is written.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub short_name: String,
    pub protocol: String,
    pub available: bool,
    pub models: Vec<Model>,
}

/// A model an agent offers, from its provider's file or from the agent itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub default: bool,
    /// Kept for the conversations that use it.
    #[serde(default)]
    pub legacy: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub effort: Option<Efforts>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speeds: Vec<Choice>,
}

/// How hard a model can be asked to think.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Efforts {
    pub levels: Vec<Choice>,
    #[serde(default, skip_serializing_if = "none")]
    pub default: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "none")]
    pub description: Option<String>,
}
