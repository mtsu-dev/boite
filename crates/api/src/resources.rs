//! What agents cost the machine, and what the machine has.

use crate::{
    DEVICE, Empty, OWNER, ProjectId, ThreadId, Time,
    call::methods,
    threads::{Load, ThreadParams, ThreadStatus},
};
use serde::{Deserialize, Serialize};

methods! {
    List = "resources.list" (Empty) -> Vec<ThreadResources>, OWNER;
    /// What the conversations at work use, for the owner and for a paired phone.
    Usage = "resources.usage" (UsageParams) -> Snapshot, DEVICE;
    Machine = "resources.machine" (Empty) -> MachineSnapshot, DEVICE;
    Memory = "resources.memoryStatus" (Empty) -> MemoryStatus, OWNER;
    /// Ends the agent of a conversation and everything it started.
    KillTree = "resources.killTree" (ThreadParams) -> KillTreeAnswer, OWNER;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadResources {
    pub thread_id: ThreadId,
    pub title: String,
    pub status: ThreadStatus,
    pub live: Vec<ProcessRecord>,
    pub load: Load,
    pub load_available: Known,
}

/// Which numbers of a load were measured. The others are zero because nobody knows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    pub cpu: bool,
    pub memory: bool,
}

/// A process, of which the contract has more than is measured here: the rest is null.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessRecord {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub thread_id: ThreadId,
    pub exe: String,
    pub command_line: Option<String>,
    pub started_at: Time,
    pub exited_at: Option<Time>,
    pub exit_code: Option<i32>,
    pub cpu_ms: Option<u64>,
    pub peak_memory_bytes: Option<u64>,
    pub io_bytes: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct UsageParams {
    /// Asked again and again by whoever shows it: what the agents read and write is counted meanwhile.
    #[serde(default)]
    pub watch: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub sampled_at: Time,
    pub agents: Vec<AgentUsage>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUsage {
    /// The conversation, or `login:<provider>` for a sign-in.
    pub thread_id: String,
    pub title: String,
    pub provider_id: String,
    pub model: Option<String>,
    pub status: ThreadStatus,
    pub project_id: Option<ProjectId>,
    pub parent_thread_id: Option<ThreadId>,
    pub load: Load,
    pub load_available: Known,
    pub disk: Bytes,
    pub network: Bytes,
}

/// What an agent read and wrote since somebody watches.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bytes {
    pub read_bytes: Option<u64>,
    pub write_bytes: Option<u64>,
    pub read_bytes_per_second: Option<f64>,
    pub write_bytes_per_second: Option<f64>,
    pub sampled_at: Option<Time>,
    pub since: Option<Time>,
    pub coverage: String,
    pub source: String,
    pub note: String,
}

impl Bytes {
    /// Nobody counted, and `note` says what.
    pub fn unknown(note: &str) -> Self {
        Self {
            read_bytes: None,
            write_bytes: None,
            read_bytes_per_second: None,
            write_bytes_per_second: None,
            sampled_at: None,
            since: None,
            coverage: "unavailable".into(),
            source: "unavailable".into(),
            note: note.into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineSnapshot {
    pub sampled_at: Time,
    pub hostname: String,
    pub os: String,
    pub os_label: Option<String>,
    pub cpu: Processor,
    pub memory: MachineMemory,
    /// Null where nothing reads them.
    pub gpus: Option<Vec<MachineGpu>>,
    /// How much of the busiest part of a card each agent takes, where the system says.
    pub agent_gpu: Option<Vec<AgentGpu>>,
    pub volumes: Vec<Volume>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineGpu {
    pub name: String,
    pub percent: Option<f64>,
    pub memory_used_bytes: Option<u64>,
    pub memory_total_bytes: Option<u64>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentGpu {
    pub thread_id: ThreadId,
    pub percent: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Processor {
    pub model: Option<String>,
    pub cores: usize,
    pub percent: Option<f64>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineMemory {
    pub total_bytes: u64,
    pub available_bytes: Option<u64>,
    pub agent_bytes: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Volume {
    pub name: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryStatus {
    pub state: MemoryState,
    pub agent_bytes: u64,
    pub available_bytes: Option<u64>,
    pub limits: MemoryLimits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MemoryState {
    Ok,
    Critical,
}

/// All zero when the person turned the protection off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryLimits {
    pub budget_mb: u64,
    pub thread_memory_cap_mb: u64,
    pub memory_reserve_mb: u64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct KillTreeAnswer {
    /// How many processes there were.
    pub killed: u32,
}
