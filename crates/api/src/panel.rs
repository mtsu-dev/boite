//! What an agent asks a person to look at, beside the conversation or in the window of the app.

use crate::{
    AGENT,
    Audience::{Everyone, Watchers},
    OWNER, ThreadId, Time,
    browser::BoiteosThread,
    call::{events, methods},
    none,
};
use serde::{Deserialize, Deserializer, Serialize};

/// What the panel shows. A path is one of the folder of the conversation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Surface {
    File {
        path: String,
        #[serde(default, skip_serializing_if = "none")]
        line: Option<u32>,
    },
    Files {
        #[serde(default, skip_serializing_if = "none")]
        path: Option<String>,
    },
    Diff {
        #[serde(default, skip_serializing_if = "none")]
        path: Option<String>,
    },
    Browser {
        url: String,
        /// Set for a page of the folder that this core serves.
        #[serde(default, skip_serializing_if = "none")]
        artifact: Option<Previewed>,
    },
    Design {
        #[serde(default, skip_serializing_if = "none")]
        slug: Option<String>,
        #[serde(default, skip_serializing_if = "none")]
        frame_id: Option<String>,
    },
    Trace,
    Tasks,
    Workflow {
        #[serde(default, skip_serializing_if = "none")]
        run_id: Option<String>,
    },
}

/// Where a page of the folder is served: a client that came by another name than ours finds it by its port.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Previewed {
    pub path: String,
    pub port: u16,
}

/// What the window of the app is asked to show.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Target {
    Thread {
        thread_id: String,
        #[serde(default, skip_serializing_if = "none", deserialize_with = "machine")]
        core_id: Option<String>,
    },
    Agent {
        agent_id: String,
        #[serde(default, skip_serializing_if = "none", deserialize_with = "machine")]
        core_id: Option<String>,
    },
    Update,
}

/// `null` names no machine, and is not the same as naming none.
fn machine<'de, D: Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    Option::deserialize(from).map(|id: Option<String>| id.or_else(|| Some(String::new())))
}

methods! {
    /// Shows something in the panel of a conversation, to those who have it open.
    Open = "panel.open" (OpenParams) -> Shown, AGENT;
    /// Shows something in the windows of the owner.
    Reveal = "ui.reveal" (RevealParams) -> Delivered, OWNER;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenParams {
    pub thread_id: ThreadId,
    pub surface: Surface,
    /// The one of [`browser::CommandParams`](crate::browser::CommandParams).
    #[serde(default, skip_serializing_if = "none")]
    pub boiteos: Option<BoiteosThread>,
}

/// Whether anybody had the conversation open.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Shown {
    pub shown: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RevealParams {
    pub target: Target,
}

/// How many windows were told.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Delivered {
    pub delivered: usize,
}

events! {
    Requested = "panel.requested", |event| Watchers(event.thread_id), OWNER;
    Revealed = "ui.reveal", |_| Everyone, OWNER;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Requested {
    pub thread_id: ThreadId,
    pub surface: Surface,
    pub at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Revealed {
    pub target: Target,
}
