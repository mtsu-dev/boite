//! Who a mochi is, and what its person lets it do.

use crate::{AccountId, MochiId, Time, none, team, threads::PermissionMode};
use serde::{Deserialize, Serialize};

/// Who it is, in the words of its person.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: MochiId,
    /// Counts its changes: whoever saves one says which it saw.
    pub revision: u64,
    pub created_at: Time,
    pub updated_at: Time,
    /// It comes with Boite, which says what it is for. Its person names it, and it is never put away.
    #[serde(default, skip_serializing_if = "none")]
    pub builtin: Option<Builtin>,
    #[serde(flatten)]
    pub own: Draft,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Builtin {
    /// It carries what other people's agents ask, and what they are asked.
    Contacts,
}

/// All of a profile that its person writes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub name: String,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub instructions: String,
    /// A robot drawn from a few numbers, or an imported picture: `img:` and 16 digits.
    #[serde(default)]
    pub avatar: String,
    pub selection: Selection,
    pub status: Standing,
    #[serde(default, skip_serializing_if = "none")]
    pub pinned: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub notify: Option<Notify>,
    /// It starts a turn at least this often.
    #[serde(default, skip_serializing_if = "none")]
    pub watch_minutes: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub rights: Option<Rights>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    pub provider_id: String,
    pub account_id: AccountId,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: PermissionMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Standing {
    Active,
    /// It answers, and no longer wakes by itself.
    Paused,
    Archived,
}

/// When its person hears of a turn it began by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Notify {
    #[default]
    WhenNeeded,
    EachStep,
    MorningOnly,
}

/// What it does alone, what it asks before, and what it never does.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rights {
    pub alone: Vec<String>,
    pub ask: Vec<String>,
    pub never: Vec<String>,
}

/// What it may run on and what it does by itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub default_route: Selection,
    pub allowed_routes: Vec<team::Profile>,
    pub subagents: team::Config,
    /// It goes over what was said and keeps what matters.
    #[serde(default, skip_serializing_if = "none")]
    pub auto_memory: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub nightly_tidy: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub add_projects: Option<bool>,
    #[serde(default)]
    pub daily_budget_usd: Option<f64>,
}

/// Which mochis may use an account: all of them when it does not say.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Grant {
    pub account_id: AccountId,
    pub agent_ids: Option<Vec<MochiId>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// None of them wakes by itself.
    pub paused: bool,
}

/// What a newcomer is made of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bearings {
    pub name: String,
    pub domain: String,
    pub instructions: String,
    pub selection: Selection,
}
