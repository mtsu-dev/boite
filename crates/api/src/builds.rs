//! The machines of a group that run each other's builds, and what the fleet of this one runs for a conversation.

use crate::{
    AGENT, Audience, OWNER, ThreadId,
    call::{events, methods},
    none,
    threads::AboutParams,
};
use serde::{Deserialize, Serialize};

methods! {
    /// Which machines of the group lend themselves, and why the others do not.
    List = "builds.list" (AboutParams) -> Builds, AGENT;
    /// What the fleet runs for a conversation, the last asked first. As long as this client watches it, each change is
    /// [said](Ran).
    Runs = "builds.runs" (RunsParams) -> Vec<Run>, OWNER;
}

events! {
    Ran = "builds.ran", |ran| Audience::Watchers(ran.thread_id), OWNER;
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunsParams {
    pub thread_id: ThreadId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Builds {
    /// Whether this machine has a fleet, without which it neither lends itself nor uses another.
    pub fleet: bool,
    /// Whether the others may use this one.
    pub lends: bool,
    pub machines: Vec<Lender>,
}

/// Another machine of the group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Lender {
    pub core_id: String,
    pub name: String,
    pub lends: bool,
    /// Why it does not.
    #[serde(default, skip_serializing_if = "none")]
    pub why: Option<String>,
}

/// One command that the fleet was given, times in seconds as it says them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub run: String,
    /// `waits`, `runs`, `ok`, `error`, or `exit` and its code.
    pub state: String,
    pub cmd: String,
    /// The machine it runs on, once it has one.
    #[serde(default, rename = "box")]
    pub machine: Option<String>,
    pub asked: u64,
    #[serde(default)]
    pub began: Option<u64>,
    #[serde(default)]
    pub secs: Option<f64>,
    /// How long the processors worked, once it ended.
    #[serde(default)]
    pub cpu: Option<f64>,
    /// What it waits for.
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ran {
    pub thread_id: ThreadId,
    pub runs: Vec<Run>,
}
