//! What somebody else's agents did here, what they may read all the same, and who looks at it.

use super::{Actor, Scope};
use crate::{AGENT, DEVICE, Done, OWNER, Time, call::methods, none};
use serde::{Deserialize, Serialize};

methods! {
    /// What happened, a page at a time.
    Activity = "sharedAccess.get" (ActivityParams) -> ActivityPage, DEVICE | AGENT;
    GetReviewer = "sharedAccess.reviewConfig" (OverridesParams) -> ReviewConfig, OWNER;
    Overrides = "sharedAccess.overrides" (OverridesParams) -> Vec<Override>, OWNER;
    /// Lends one file for some time.
    Lend = "sharedAccess.override" (OverrideParams) -> Override, OWNER;
    TakeBack = "sharedAccess.revokeOverride" (TakeBackParams) -> Done, OWNER;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Directory,
    Read,
    Letter,
    Board,
    Compute,
    File,
    Tool,
    Attachment,
    Result,
}

/// What a file is that nobody else is to see.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Secret {
    Environment,
    PrivateKey,
    Credential,
    Secret,
    OutsideProject,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ruling {
    Allowed,
    Denied,
}

/// One thing that somebody else's agent did. No text, no file and no path is in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Deed {
    pub id: String,
    pub shared_project_id: String,
    pub actor: Actor,
    pub action: Action,
    pub decision: Ruling,
    pub reason: String,
    pub classification: Option<Secret>,
    pub job_id: Option<String>,
    pub at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActivityParams {
    #[serde(flatten)]
    pub scope: Scope,
    /// The last one that was seen.
    #[serde(default, skip_serializing_if = "none")]
    pub after: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActivityPage {
    pub events: Vec<Deed>,
    pub verdicts: Vec<Verdict>,
    pub next: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Finding {
    Legitimate,
    Suspicious,
    Violation,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Consequence {
    None,
    Revoked,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    pub id: String,
    pub shared_project_id: String,
    pub event_ids: Vec<String>,
    pub verdict: Finding,
    pub reason: String,
    pub action: Consequence,
    pub at: Time,
}

/// The model that looks at what happened, on an account of this owner. Off without one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReviewConfig {
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub provider_id: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub account_id: Option<String>,
    /// `null` for the model of the agent's own configuration.
    #[serde(default, skip_serializing_if = "none", with = "present")]
    pub model: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "none", with = "present")]
    pub effort: Option<Option<String>>,
    /// Whether a violation that this machine confirms ends the association.
    #[serde(default, skip_serializing_if = "none")]
    pub revoke_on_violation: Option<bool>,
}

/// Tells `null` from what is not there.
mod present {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(value: &Option<Option<String>>, to: S) -> Result<S::Ok, S::Error> {
        value.clone().flatten().serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Option<String>>, D::Error> {
        Option::deserialize(from).map(Some)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Use {
    Read,
    Publish,
    Execute,
}

/// A file that is lent although it looks like a secret: that very one, and no other that takes its place.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Override {
    pub id: String,
    pub shared_project_id: String,
    pub path: String,
    pub actions: Vec<Use>,
    /// For one job. Without it, for the folder of the project.
    pub job_id: Option<String>,
    pub reason: String,
    pub expires_at: Time,
    pub revoked_at: Option<Time>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverridesParams {
    pub shared_project_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Lent {
    pub path: String,
    pub actions: Vec<Use>,
    pub job_id: Option<String>,
    pub reason: String,
    pub expires_at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverrideParams {
    pub shared_project_id: String,
    #[serde(rename = "override")]
    pub lent: Lent,
    pub request_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TakeBackParams {
    pub shared_project_id: String,
    pub override_id: String,
}
