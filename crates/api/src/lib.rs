//! What crosses a wire: ids, records, methods and events. Types, and nothing that runs.
//!
//! A method is declared once, in the file of its domain, and the core, the command line and the app
//! all use that one declaration:
//!
//! ```ignore
//! methods! {
//!     /// One conversation with its latest messages.
//!     Get = "threads.get" (GetParams) -> Snapshot, DEVICE | AGENT;
//! }
//!
//! routes.read::<threads::Get>(get);                       // the core answers it
//! let page = client.call::<threads::Get>(params).await?;  // a client asks for it
//! ```
//!
//! Until the Svelte client is gone the contract is `packages/contracts`: a type here must serialise to
//! what the type of the same name accepts there.

mod call;
mod id;
pub mod json;
mod text;
mod time;
mod wire;

pub mod accounts;
pub mod activity;
pub mod agent;
pub mod announcements;
pub mod artifacts;
pub mod asides;
pub mod attachments;
pub mod brain;
pub mod branches;
pub mod browser;
pub mod builds;
pub mod capabilities;
pub mod composer;
pub mod contacts;
pub mod context;
pub mod core;
pub mod council;
pub mod designs;
pub mod desktop;
pub mod devices;
pub mod domains;
pub mod files;
pub mod gateway;
pub mod git;
pub mod group;
pub mod hooks;
pub mod imports;
pub mod incidents;
pub mod installs;
pub mod journal;
pub mod keybindings;
pub mod letters;
pub mod logs;
pub mod mails;
pub mod mcp;
pub mod merges;
pub mod messages;
pub mod mobiles;
pub mod mochi_settings;
pub mod mochis;
pub mod moves;
pub mod named;
pub mod notebooks;
pub mod panel;
pub mod panel_apps;
pub mod permissions;
pub mod plugins;
pub mod policy;
pub mod presence;
pub mod projects;
pub mod providers;
pub mod pulls;
pub mod push;
pub mod questions;
pub mod references;
pub mod remote;
pub mod residents;
pub mod resources;
pub mod routines;
pub mod rules;
pub mod scheduler;
pub mod screens;
pub mod search;
pub mod secrets;
pub mod settings;
pub mod shared;
pub mod speech;
pub mod steps;
pub mod talk;
pub mod team;
pub mod telemetry;
pub mod terminals;
pub mod threads;
pub mod todos;
pub mod trace;
pub mod transcripts;
pub mod trash;
pub mod triggers;
pub mod turns;
pub mod update;
pub mod usage;
pub mod wakes;
pub mod whips;
pub mod windows;
pub mod workflows;
pub mod worktrees;

pub use call::{AGENT, Audience, Callers, DEVICE, Event, Method, OWNER};
pub use id::{
    AccountId, CouncilId, MailboxId, MessageId, MochiId, MochiSessionId, PanelAppId, PanelSourceId, ProjectId,
    QuestionId, RemoteId, RequestId, RoutineId, RunId, SessionId, ThreadId, TriggerId, TurnId, random,
};
pub use json::{Json, apart, from_text, from_value, is_false, merge, none, to_value};
pub use time::Time;
pub use wire::{Bit, Incoming, LARGEST, PACED, PACED_PIECE, PIECE, PIECE_MARK, Problem, Request, close, code};

/// The version of the conversation between a client and a core.
pub const PROTOCOL: u32 = 2;

/// Parameters of a method that takes none, and the payload of an event that says only that it happened.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Empty {}

/// The answer of a method that only had to do something: `{"ok":true}`.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Done {
    ok: bool,
}

pub const DONE: Done = Done { ok: true };

/// Parameters of a method about one thing, that its domain knows by an id of its own.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ById {
    pub id: String,
}

/// Whether to look now and answer with what that finds, or to answer with what is known.
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Refresh {
    #[serde(default)]
    pub refresh: bool,
}

/// Whether there was something to take away.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Removed {
    pub removed: bool,
}

/// Whether something was running.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Stopped {
    pub stopped: bool,
    /// How many stops another machine was not told of yet.
    #[serde(default, skip_serializing_if = "none")]
    pub pending: Option<u32>,
}

/// Whether something was still waiting.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Cancelled {
    pub cancelled: bool,
}
