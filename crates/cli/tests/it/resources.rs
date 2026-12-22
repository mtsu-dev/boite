//! What agents cost, and that nothing of them stays.

use crate::core::{Core, Folder};
use api::{resources, threads::LoadChanged, turns::TurnStatus};
use host::{Child, Host, Output, Spec};
use std::{path::Path, time::Duration};

fn boite() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_boite"))
}

/// Runs a script of the shell in a host.
#[cfg(unix)]
fn script(host: &Host, folder: &Folder, script: &str) -> Child {
    let spec = Spec {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), script.into()],
        cwd: folder.path().to_string_lossy().into_owned(),
        ..Spec::default()
    };
    host.spawn(Host::new_child().unwrap(), spec)
}

/// What a child printed until `wanted` is satisfied, or until it ended.
#[cfg(unix)]
async fn printed(child: &mut Child, wanted: impl Fn(&str) -> bool) -> String {
    let mut text = String::new();
    let reading = async {
        while !wanted(&text) {
            match child.next().await {
                Output::Wrote { bytes, .. } => text += std::str::from_utf8(&bytes).unwrap(),
                Output::Started { .. } | Output::Errors(_) => {}
                Output::Exited(_) | Output::Lost(_) => break,
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(20), reading).await.expect("it prints");
    text
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn what_left_the_group_of_an_agent_ends_with_it() {
    let folder = Folder::new();
    let (host, _) = Host::connect(folder.path(), boite()).await.unwrap();
    // A session of its own, and a parent that is gone: nothing but the host still knows whose this is.
    let left = "(setsid sh -c 'echo $$; sleep 1000; :' &) ; exec sleep 1000";
    let mut agent = script(&host, &folder, left);
    let pid = printed(&mut agent, |text| text.ends_with('\n')).await;
    // Empty once it is dead, even before it is buried.
    let runs = || std::fs::read(format!("/proc/{}/cmdline", pid.trim())).is_ok_and(|line| !line.is_empty());
    assert!(runs());

    agent.kill(Duration::from_secs(5));
    printed(&mut agent, |_| false).await;
    assert!(!runs(), "it is gone when its agent is said to have ended");
    host.stop().await;
}

#[cfg(unix)]
#[tokio::test]
async fn a_host_works_in_a_folder_whose_path_no_socket_can_have() {
    let folder = Folder::new();
    let deep = folder.path().join("d".repeat(100)).join("e".repeat(100));
    std::fs::create_dir_all(&deep).unwrap();
    let (host, _) = Host::connect(&deep, boite()).await.unwrap();
    assert_eq!(printed(&mut script(&host, &folder, "echo here"), |_| false).await, "here\n");
    host.stop().await;
}

#[tokio::test]
async fn an_agent_at_work_shows_what_it_uses_and_can_be_ended() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt(thread.id, "/ask forever?").await;
    let told = core.hear::<LoadChanged>(|told| told.thread_id == thread.id).await;
    assert!(told.load.processes >= 1);

    let all = core.call::<resources::List>(api::Empty {}).await;
    let [row] = &*all else { panic!("one agent: {all:?}") };
    assert_eq!((row.thread_id, row.live[0].thread_id), (thread.id, thread.id));
    let usage = core.call::<resources::Usage>(resources::UsageParams {}).await;
    assert_eq!(usage.agents[0].provider_id, "echo");
    let memory = core.call::<resources::Memory>(api::Empty {}).await;
    assert!(memory.limits.budget_mb > 0 && memory.agent_bytes >> 20 < memory.limits.budget_mb, "{memory:?}");
    let machine = core.call::<resources::Machine>(api::Empty {}).await;
    assert!(machine.cpu.cores > 0 && machine.memory.total_bytes > 0 && !machine.volumes.is_empty(), "{machine:?}");

    let killed = core.call::<resources::KillTree>(resources::KillTreeParams { thread_id: thread.id }).await.killed;
    assert!(killed >= 1);
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Error);
    assert!(core.call::<resources::List>(api::Empty {}).await.is_empty(), "nothing of it is left");
    core.stop().await;
}
