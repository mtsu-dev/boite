//! What a [mochi](crate::mochis) does regularly, and when.

use crate::{
    AGENT, DEVICE, MochiId, OWNER, RoutineId, ThreadId, Time, TurnId,
    call::methods,
    mochis::{Began, Who},
    none,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Routine {
    pub id: RoutineId,
    pub revision: u64,
    pub created_at: Time,
    pub updated_at: Time,
    pub agent_id: MochiId,
    pub name: String,
    pub prompt: String,
    pub schedule: Schedule,
    pub enabled: bool,
    pub next_at: Option<Time>,
    pub last_turn_id: Option<TurnId>,
    /// The moment of the last one, whether it ran or not.
    pub last_scheduled_at: Option<Time>,
    #[serde(default)]
    pub last_outcome: Option<Outcome>,
    /// A command that says whether there is anything to wake for.
    #[serde(default)]
    pub check: Option<String>,
    /// The mark of what it printed last.
    #[serde(default)]
    pub check_seen: Option<String>,
    /// How many of its turns in a row had nothing to say.
    #[serde(default, skip_serializing_if = "none")]
    pub quiet_run: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub builtin: Option<Builtin>,
    /// It runs in a conversation of its own, and only what it finds comes to the one of the mochi.
    #[serde(default, skip_serializing_if = "none")]
    pub apart: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Done,
    Quiet,
    Error,
    Stopped,
    /// The mochi was paused, or its budget spent.
    Skipped,
    /// Its check found nothing new.
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Builtin {
    /// The morning brief.
    Morning,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum Schedule {
    Once {
        at: Time,
    },
    Interval {
        every_minutes: u32,
    },
    Daily {
        /// `HH:MM`, on the clocks of the time zone.
        time: String,
        timezone: String,
        /// 0 is Sunday. Every day when there is none.
        #[serde(default, skip_serializing_if = "none")]
        days: Option<Vec<u8>>,
    },
    Monthly {
        day: u8,
        time: String,
        timezone: String,
    },
    Yearly {
        month: u8,
        day: u8,
        time: String,
        timezone: String,
    },
}

methods! {
    /// An agent says only what it changes; its person sends all of it.
    Save = "agents.routine.save" (SaveParams) -> Routine, AGENT;
    Remove = "agents.routine.remove" (RoutineParams) -> Removed, AGENT;
    /// Now, whatever its schedule says.
    Run = "agents.routine.run" (RunParams) -> Began, OWNER;
    /// What the runs of one routine found, or the last run of each.
    Checkpoints = "agents.checkpoints" (CheckpointsParams) -> Vec<Checkpoint>, DEVICE | AGENT;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveParams {
    #[serde(default, skip_serializing_if = "none")]
    pub id: Option<RoutineId>,
    #[serde(default, skip_serializing_if = "none")]
    pub expected_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    /// The fields of a [`Routine`] that are given.
    pub value: Map<String, Value>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutineParams {
    pub routine_id: RoutineId,
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Removed {
    pub removed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunParams {
    pub routine_id: RoutineId,
    pub request_id: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointsParams {
    #[serde(flatten)]
    pub who: Who,
    #[serde(default, skip_serializing_if = "none")]
    pub routine_id: Option<RoutineId>,
}

/// What a run of a routine apart left for the next.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Checkpoint {
    pub routine_id: RoutineId,
    /// None once the routine is gone.
    pub routine_name: Option<String>,
    pub path: String,
    pub at: Time,
    pub outcome: Noticed,
    #[serde(default, skip_serializing_if = "none")]
    pub text: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Noticed {
    Quiet,
    Finding,
}
