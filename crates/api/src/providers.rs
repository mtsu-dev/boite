//! Providers: the agents Boite can run, each described by a file.

use crate::{AGENT, DEVICE, Empty, Json, call::methods};
use serde::{Deserialize, Serialize};
use serde_json::Value;

methods! {
    List = "providers.list" (Empty) -> Listing, DEVICE | AGENT;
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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub default: bool,
}
