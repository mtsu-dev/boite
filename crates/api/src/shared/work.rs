//! Work that the agent of one owner has done on the machine of another.

use super::{Place, Scope, ThreadRef};
use crate::{AGENT, DEVICE, Done, OWNER, ThreadId, Time, call::methods, none, threads::PermissionMode};
use serde::{Deserialize, Serialize};

methods! {
    /// The conversation whose profiles the other side takes.
    HostOf = "sharedCompute.host" (HostParams) -> Host, OWNER;
    Models = "sharedCompute.models" (ModelsParams) -> Vec<WorkRoute>, DEVICE | AGENT;
    StartJob = "sharedCompute.start" (StartParams) -> Job, AGENT;
    /// The jobs that a conversation started.
    Jobs = "sharedCompute.list" (Scope) -> Vec<Job>, DEVICE | AGENT;
    GetJob = "sharedCompute.get" (JobParams) -> Job, DEVICE | AGENT;
    /// Tells the one that works something more.
    SendJob = "sharedCompute.send" (SendParams) -> Done, DEVICE | AGENT;
    CancelJob = "sharedCompute.cancel" (CancelParams) -> Job, DEVICE | AGENT;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostParams {
    pub shared_project_id: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Host {
    pub thread_id: Option<ThreadId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModelsParams {
    #[serde(flatten)]
    pub scope: Scope,
    pub host: Place,
}

/// An agent that the other side lets work, and in what it is held.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkRoute {
    pub profile_id: String,
    pub provider_id: String,
    pub protocol: String,
    pub model: Option<String>,
    pub efforts: Vec<String>,
    pub permission_mode: PermissionMode,
    pub protection: Boundary,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Boundary {
    pub supported: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub boundary: Option<Walls>,
    #[serde(default, skip_serializing_if = "none")]
    pub reason: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Walls {
    IsolatedProcess,
    NoTools,
}

/// What is to be done, where and from which commit on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub request_id: String,
    pub host: Place,
    pub profile_id: String,
    pub task: String,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
    pub base_commit: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StartParams {
    #[serde(flatten)]
    pub scope: Scope,
    #[serde(flatten)]
    pub task: Task,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobParams {
    #[serde(flatten)]
    pub scope: Scope,
    pub job_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendParams {
    #[serde(flatten)]
    pub scope: Scope,
    pub job_id: String,
    pub text: String,
    pub request_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelParams {
    #[serde(flatten)]
    pub scope: Scope,
    pub job_id: String,
    pub request_id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobStatus {
    Queued,
    Running,
    Waiting,
    /// The machine started again meanwhile, and does not try it twice.
    Uncertain,
    Done,
    Failed,
    Cancelled,
    Revoked,
}

impl JobStatus {
    #[must_use]
    pub fn is_over(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled | Self::Revoked)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: String,
    /// Grows with each change on the machine that does it.
    pub revision: u64,
    pub shared_project_id: String,
    pub request_id: String,
    pub source: ThreadRef,
    pub host: Place,
    pub worker: Option<ThreadRef>,
    pub grant_revision: u64,
    pub profile_id: String,
    pub provider_id: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: PermissionMode,
    pub status: JobStatus,
    /// Of the board that an older version had.
    #[serde(default)]
    pub claim_id: Option<String>,
    pub result: Option<Outcome>,
    pub error: Option<String>,
    pub created_at: Time,
    pub updated_at: Time,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub repository: String,
    pub branch: String,
    pub base_commit: String,
    pub commit: String,
    pub dirty: bool,
    pub text: String,
}
