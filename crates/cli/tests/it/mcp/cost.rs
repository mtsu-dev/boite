//! What the servers of an agent cost is what its conversation costs, and they end with it.

use super::{Agent, PROGRAM, save};
use crate::core::{self, Core, Folder, script, soon};
use api::{
    ThreadId, resources,
    threads::{LoadChanged, ThreadParams},
    trace,
};
use serde_json::json;

/// An agent at work, which greeted a server of its own that did this first.
async fn serves(folder: &Folder, core: &mut Core, first: &str) -> (ThreadId, Agent) {
    let program = script(&folder.path().join("serves"), &format!("{first}\n{PROGRAM}"));
    let env = json!({ "LOG": folder.path().join("serves.log"), "KEY": "none" });
    let server = json!({ "name": "Serves", "transport": "stdio", "command": program, "args": [], "scope": "global",
        "projectIds": [], "enabled": true, "env": env });
    save(core, server).await;
    let thread = core.thread(folder).await.id;
    let agent = Agent::new(core, thread).await;
    let hello = json!({ "protocolVersion": "2025-06-18", "capabilities": {} });
    let about = agent.ask("serves", "initialize", hello).await;
    assert_eq!(about["result"]["serverInfo"]["name"], "notes", "{about}");
    (thread, agent)
}

/// Such as the browser it opened.
fn is_it(process: &resources::ProcessRecord) -> bool {
    process.command_line.as_ref().is_some_and(|line| line.ends_with("1005") && !line.contains("-c"))
}

#[tokio::test]
async fn it_is_in_the_load_of_the_conversation() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (thread, _agent) = serves(&folder, &mut core, "sleep 1005 &").await;
    // The agent, the server and what that one started.
    core.hear::<LoadChanged>(|told| told.thread_id == thread && told.load.processes >= 3).await;
    let all = core.call::<resources::List>(api::Empty {}).await;
    let usage = core.call::<resources::Usage>(resources::UsageParams { watch: true }).await;
    let [row] = &*all else { panic!("one agent: {all:?}") };
    let [agent] = &*usage.agents else { panic!("one agent: {usage:?}") };
    assert!(row.load.processes >= 3 && agent.load.processes >= 3, "{row:?} {agent:?}");
    core.stop().await;
}

#[tokio::test]
async fn it_is_among_the_processes_of_the_conversation() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (thread, _agent) = serves(&folder, &mut core, "sleep 1005 &").await;
    let asked = trace::GetParams { thread_id: thread, limit: None };
    let known = async || core.call::<trace::Get>(asked).await.into_iter().find(is_it);
    soon("it is written down", async || known().await.is_some()).await;
    let all = core.call::<resources::List>(api::Empty {}).await;
    assert!(all[0].live.iter().any(|it| is_it(it) && it.thread_id == thread), "{all:?}");
    // It is over with its server, and that is said once somebody looks.
    core.call::<api::mcp::Remove>(api::ById { id: "serves".into() }).await;
    soon("it is said to be over", async || known().await.unwrap().exited_at.is_some()).await;
    core.stop().await;
}

#[tokio::test]
async fn it_ends_by_hand_with_the_agent() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    // One that has no ear for a goodbye.
    let (thread, _agent) = serves(&folder, &mut core, "trap '' TERM\nsleep 1005 &").await;
    let mut pid = None;
    soon("it runs", async || {
        let all = core.call::<resources::List>(api::Empty {}).await;
        pid = all.iter().flat_map(|row| &row.live).find(|it| is_it(it)).map(|it| it.pid);
        pid.is_some()
    })
    .await;
    let killed = core.call::<resources::KillTree>(ThreadParams { thread_id: thread }).await.killed;
    assert!(killed >= 3, "{killed}");
    soon("it is gone", async || !core::runs(pid.unwrap())).await;
    core.stop().await;
}

#[cfg_attr(windows, ignore = "the system refuses it the memory first, see `bounds`")]
#[tokio::test]
async fn it_gives_the_memory_back() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    core.ask::<api::settings::Set>(json!({ "threadMemoryCapMb": 100 })).await;
    // One line without an end, which `tail` has to keep whole.
    let hog = "{ head -c 300000000 /dev/zero; while printf x; do sleep 1; done; } | tail -n 1 > \"$LOG.hog\" &";
    let (thread, agent) = serves(&folder, &mut core, hog).await;
    let stopped = core.hear::<trace::MemoryEvent>(|it| it.what != trace::MemoryNews::Pressure).await;
    let limit = trace::MemoryNews::Killed { reason: trace::Limit::ThreadQuota, limit_bytes: 100 << 20 };
    assert_eq!((stopped.what, stopped.thread_id), (limit, Some(thread)));
    assert!(stopped.bytes > Some(50 << 20) && stopped.exe.is_some(), "{stopped:?}");
    assert!(agent.call("serves", "read_note").await.is_ok(), "the server itself goes on");
    core.stop().await;
}
