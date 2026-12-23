//! What is said of the memory: to the log, and to the agent that has to do with less.

use super::MB;
use api::trace::{Limit, MemoryEvent, MemoryNews};
use serde_json::{Value, json};

/// A program without its folder.
pub fn name(program: &str) -> &str {
    program.rsplit(['/', '\\']).next().unwrap_or_default()
}

/// The line in the log with its name and its facts, and what the agent is told. None of what is only about the machine.
pub fn said(event: &MemoryEvent) -> Option<(&'static str, String, Value, String)> {
    const INSTEAD: &str = "for example `cargo build -j 2`";
    let less = |fact: String| {
        format!(
            "[Boite memory guard] {fact} Do not rerun it unchanged; lower parallelism, {INSTEAD}; close editors or \
             servers you started; run one heavy job at a time."
        )
    };
    let refused = |name, whose: &str, limit: &str| {
        let line = format!("An allocation was refused: the {whose} reached {limit}");
        let whose = if whose == "thread" { "this thread" } else { "the agents" };
        let fact = less(format!("An allocation was refused because {whose} reached {limit}."));
        Some((name, line, json!({ "state": event.state }), fact))
    };
    let megabytes = (event.bytes.unwrap_or_default() + MB / 2) / MB;
    match event.what {
        MemoryNews::Killed { reason, limit_bytes } => {
            let (most, pid) = (limit_bytes / MB, event.pid.unwrap_or_default());
            let exe = event.exe.as_deref().map_or("process", name);
            let (word, why) = match reason {
                Limit::ThreadQuota => ("thread-quota", "this conversation exceeded its memory quota"),
                Limit::Budget => ("budget", "the agents exceeded their shared memory budget"),
                Limit::Machine => ("machine", "available machine memory fell below the reserve"),
            };
            Some((
                "memory.killed",
                format!("Memory guard killed {exe} (pid {pid}, {megabytes} MB): {word} limit of {most} MB crossed"),
                json!({ "pid": pid, "exe": exe, "mb": megabytes, "reason": word, "limitMb": most, "state": event.state }),
                less(format!("Stopped {exe} (pid {pid}, {megabytes} MB) because {why} ({most} MB).")),
            ))
        }
        MemoryNews::Throttled { limit_bytes } => {
            let most = limit_bytes / MB;
            Some((
                "memory.throttled",
                format!(
                    "The thread's memory group keeps hitting its {most} MB high limit and stalls ({megabytes} MB charged)"
                ),
                json!({ "mb": megabytes, "limitMb": most }),
                format!(
                    "[Boite memory guard] This conversation's processes are being slowed by their memory limit \
                     ({most} MB): they stall instead of failing. Nothing was stopped. Start no other heavy job beside \
                     it, and lower parallelism for the next one, {INSTEAD}."
                ),
            ))
        }
        MemoryNews::ThreadCap => refused("memory.thread-cap", "thread", "its memory cap"),
        MemoryNews::Budget => refused("memory.budget", "agents", "their shared memory budget"),
        MemoryNews::Pressure => None,
    }
}
