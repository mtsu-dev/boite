//! What wakes a [mochi](crate::mochis) from outside: a webhook, files, a pull request, mail, the register of incidents.

use crate::{
    AGENT, MailboxId, MochiId, OWNER, ProjectId, Removed, ThreadId, Time, TriggerId, TurnId,
    call::methods,
    incidents::{Action, IncidentStatus, Priority},
    is_false,
    mails::{Filter, Mail, Sorter},
    none,
};
use serde::{Deserialize, Serialize};

/// What opens one that is a webhook is in none of these records.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trigger {
    pub id: TriggerId,
    pub revision: u64,
    pub created_at: Time,
    pub updated_at: Time,
    #[serde(flatten)]
    pub own: Draft,
    /// The revision that the last save made. What happened since then moves only `revision`.
    #[serde(default, skip_serializing_if = "none")]
    pub config_revision: Option<u64>,
    pub has_secret: bool,
    /// Below the address of the core.
    pub webhook_path: Option<String>,
    /// The folder of its project cannot be watched. It is tried again.
    #[serde(default, skip_serializing_if = "is_false")]
    pub watch_unavailable: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub watch_unavailable_reason: Option<Unwatched>,
    pub last_fired_at: Option<Time>,
    pub last_outcome: Option<Outcome>,
    #[serde(default)]
    pub last_outcome_at: Option<Time>,
}

/// What its person, or its mochi, says of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub agent_id: MochiId,
    pub name: String,
    pub prompt: String,
    pub enabled: bool,
    /// It fires at most once in this time.
    pub cooldown_seconds: u32,
    pub source: Source,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unwatched {
    /// It has too many folders.
    Limit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// It began a turn.
    Fired,
    /// It waits for the mochi, or for its own cooldown.
    Queued,
    /// The mochi was paused, or its budget spent.
    Skipped,
    Error,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum Source {
    Webhook,
    File {
        project_id: ProjectId,
        /// Paths and globs, from the folder of the project.
        patterns: Vec<String>,
        /// How long changes are gathered, from the first one on.
        debounce_ms: u64,
    },
    Pr {
        project_id: ProjectId,
        events: Vec<Moment>,
    },
    Mail {
        mailbox_id: MailboxId,
        filter: Filter,
        /// The model that reads each mail first.
        #[serde(default, skip_serializing_if = "none")]
        triage: Option<Sorter>,
    },
    Incidents {
        project_id: ProjectId,
        #[serde(default)]
        critical_only: bool,
    },
}

impl Source {
    /// The project where it happens.
    pub fn project(&self) -> Option<ProjectId> {
        match self {
            Self::File { project_id, .. } | Self::Pr { project_id, .. } | Self::Incidents { project_id, .. } => {
                Some(*project_id)
            }
            Self::Webhook | Self::Mail { .. } => None,
        }
    }
}

/// What happens to a pull request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Moment {
    CiFailed,
    ReviewRequested,
    ChangesRequested,
    Conflict,
    Merged,
}

/// What happened, as the mochi reads it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum Event {
    Webhook {
        summary: String,
        #[serde(default, skip_serializing_if = "none")]
        event_name: Option<String>,
    },
    File {
        paths: Vec<String>,
        #[serde(default, skip_serializing_if = "is_zero")]
        more: usize,
    },
    Pr {
        #[serde(flatten)]
        first: Pull,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        additional: Vec<Pull>,
    },
    Mail {
        mails: Vec<Mail>,
        #[serde(default, skip_serializing_if = "is_zero")]
        more: usize,
    },
    Incidents {
        project_id: ProjectId,
        incidents: Vec<Incident>,
        #[serde(default, skip_serializing_if = "is_zero")]
        more: usize,
    },
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pull {
    pub events: Vec<Moment>,
    pub url: String,
}

/// Without its title and its body: others wrote those.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Incident {
    pub id: u32,
    pub change: Action,
    pub status: IncidentStatus,
    pub priority: Priority,
    pub critical: bool,
}

methods! {
    /// Makes one or changes it. A new webhook answers its secret, this one time. A mochi does this only for itself, and
    /// makes no webhook.
    Save = "agents.trigger.save" (SaveParams) -> Saved, AGENT;
    Remove = "agents.trigger.remove" (TriggerParams) -> Removed, AGENT;
    /// Sends it a sample, which may wait like any event.
    Test = "agents.trigger.test" (TestParams) -> Tested, AGENT;
    /// Another secret. The one before opens nothing from then on.
    Rotate = "agents.trigger.rotateSecret" (TriggerParams) -> Rotated, OWNER;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveParams {
    #[serde(default, skip_serializing_if = "none")]
    pub id: Option<TriggerId>,
    #[serde(default, skip_serializing_if = "none")]
    pub expected_revision: Option<u64>,
    pub value: Draft,
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Saved {
    pub trigger: Trigger,
    #[serde(default, skip_serializing_if = "none")]
    pub secret: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerParams {
    pub trigger_id: TriggerId,
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestParams {
    pub trigger_id: TriggerId,
    /// The same one is answered the same, and sends nothing twice.
    pub request_id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tested {
    pub outcome: Outcome,
    pub turn_id: Option<TurnId>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Rotated {
    pub trigger: Trigger,
    pub secret: String,
}
