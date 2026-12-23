//! What agents cost, and that nothing of them stays.

use crate::core::{Core, Folder, PATIENCE};
use api::{resources, threads::LoadChanged, trace, turns::TurnStatus};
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
    tokio::time::timeout(PATIENCE, reading).await.expect("it prints");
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
    let usage = core.call::<resources::Usage>(resources::UsageParams { watch: true }).await;
    let [agent] = &*usage.agents else { panic!("one agent: {usage:?}") };
    assert_eq!((&*agent.provider_id, agent.thread_id.clone()), ("echo", thread.id.to_string()));
    let coverage = if cfg!(target_os = "linux") { "partial" } else { "unavailable" };
    assert_eq!((&*agent.disk.coverage, &*agent.network.coverage), (coverage, "unavailable"));
    assert!(agent.load_available.memory && agent.load.memory_bytes > 0, "{agent:?}");
    let memory = core.call::<resources::Memory>(api::Empty {}).await;
    assert!(memory.limits.budget_mb > 0 && memory.agent_bytes >> 20 < memory.limits.budget_mb, "{memory:?}");
    let machine = core.call::<resources::Machine>(api::Empty {}).await;
    assert_eq!(machine.gpus.is_some(), cfg!(target_os = "linux"), "no card is not the same as nothing known");
    assert!(machine.cpu.cores > 0 && machine.memory.total_bytes > 0 && !machine.volumes.is_empty(), "{machine:?}");

    let killed = core.call::<resources::KillTree>(api::threads::ThreadParams { thread_id: thread.id }).await.killed;
    assert!(killed >= 1);
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Error);
    assert!(core.call::<resources::List>(api::Empty {}).await.is_empty(), "nothing of it is left");
    core.stop().await;
}

/// Runs a script in the agent of a conversation: the shell of its own that `/run` has none of.
#[cfg(target_os = "linux")]
fn runs(folder: &Folder, name: &str, script: &str) -> String {
    let file = folder.path().join(name);
    std::fs::write(&file, script).unwrap();
    format!("/run sh {}", file.display())
}

/// It can be over before anybody looks, and no look tells with what code it ended.
#[tokio::test]
async fn an_agent_is_written_down_as_it_starts_and_as_it_ends() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.open(thread.id).await;
    let turn = core.prompt(thread.id, "hello").await;
    let started = core.hear::<trace::Started>(|_| true).await.0;
    let line = started.command_line.clone().unwrap();
    assert!(line.starts_with(&started.exe) && line.len() > started.exe.len(), "{started:?}");
    core.finished(turn.id).await;
    let ended = core.hear::<trace::Exited>(|it| it.0.pid == started.pid).await.0;
    assert_eq!((ended.exit_code, ended.started_at), (Some(0), started.started_at), "{ended:?}");
    let known = core.call::<trace::Get>(trace::GetParams { thread_id: thread.id, limit: None }).await;
    assert_eq!(known.iter().filter(|it| it.pid == started.pid).count(), 1, "{known:?}");
    core.stop().await;
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn whoever_watches_an_agent_sees_what_it_starts() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let (_other, mut unseen) = core.another().await;
    core.open(thread.id).await;
    // The word after it is a secret by its name, and stays out of what is kept.
    let line = runs(&folder, "work.sh", "sleep 2.5 && true");
    let turn = core.prompt(thread.id, &format!("{line} --token=hunter2hunter2\n/ask more?")).await;

    let shell =
        core.hear::<trace::Started>(|it| it.0.command_line.as_ref().is_some_and(|it| it.contains("work.sh"))).await.0;
    let kept = shell.command_line.clone().unwrap();
    assert!(!kept.contains("hunter2") && shell.thread_id == thread.id && shell.exited_at.is_none(), "{shell:?}");
    let sleeps = core.hear::<trace::Started>(|it| it.0.parent_pid == Some(shell.pid)).await.0;
    let ended = core.hear::<trace::Exited>(|it| it.0.pid == sleeps.pid).await.0;
    assert!(ended.exited_at >= Some(ended.started_at) && ended.started_at == sleeps.started_at, "{ended:?}");

    let asked = trace::GetParams { thread_id: thread.id, limit: None };
    let known = core.call::<trace::Get>(asked).await;
    let place = |pid| known.iter().position(|it| it.pid == pid);
    let agent = known.iter().find(|it| Some(it.pid) == shell.parent_pid).expect("the agent itself is there");
    assert!(agent.exited_at.is_none() && agent.cpu_ms.is_some() && place(sleeps.pid) < place(shell.pid), "{known:?}");
    assert_eq!(core.call::<trace::Get>(trace::GetParams { limit: Some(1), ..asked }).await.len(), 1);

    core.call::<resources::KillTree>(api::threads::ThreadParams { thread_id: thread.id }).await;
    core.finished(turn.id).await;
    core.hear::<trace::Exited>(|it| it.0.pid == agent.pid).await;
    let known = core.call::<trace::Get>(asked).await;
    assert!(known.iter().all(|it| it.exited_at.is_some()), "nothing runs any more: {known:?}");
    let told = std::iter::from_fn(|| unseen.try_next()).any(|it| it.name.starts_with("process."));
    assert!(!told, "one that watches nothing hears nothing of it");
    core.stop().await;
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn what_an_agent_started_gives_the_memory_back_and_the_agent_is_told() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let (_other, mut events) = core.another().await;
    let cap = serde_json::json!({ "threadMemoryCapMb": 100 });
    core.call::<api::settings::Set>(cap.as_object().unwrap().clone()).await;
    // One line without an end, which `tail` has to keep whole. What an agent starts first counts as itself.
    let line = runs(
        &folder,
        "hog.sh",
        "sleep 4; { head -c 300000000 /dev/zero; while printf x; do sleep 1; done; } | tail -n 1",
    );
    let turn = core.prompt(thread.id, &format!("/alone\n{line}")).await;

    let stopped = core.hear::<trace::MemoryEvent>(|it| it.what != trace::MemoryNews::Pressure).await;
    let limit = trace::MemoryNews::Killed { reason: trace::Limit::ThreadQuota, limit_bytes: 100 << 20 };
    assert_eq!((stopped.what, stopped.thread_id), (limit, Some(thread.id)));
    assert!(stopped.bytes > Some(50 << 20) && stopped.exe.is_some(), "{stopped:?}");
    let lines = core.ask::<api::logs::Read>(serde_json::json!({ "threadId": thread.id })).await;
    let line = lines.iter().find(|it| it.line.event == "memory.killed").expect("the log says so too");
    assert_eq!(line.line.source, "memory-guard");
    let status = core.call::<resources::Memory>(api::Empty {}).await;
    assert_eq!(status.limits.thread_memory_cap_mb, 100);
    core.finished(turn.id).await;
    // The echo was told to hear nothing while it works, so its next prompt begins with it.
    core.turn(thread.id, "and now?").await;
    let said = core.last_words(thread.id).await;
    assert!(
        said.contains("[Boite memory guard] Stopped ")
            && said.contains("exceeded its memory quota (100 MB). Do not rerun")
            && said.trim().ends_with("and now?"),
        "{said}"
    );
    let calm = async {
        loop {
            let told = events.next().await.expect("the core still runs");
            let heard = told.is::<trace::MemoryEvent>().then(|| told.read::<trace::MemoryEvent>().unwrap());
            if heard.is_some_and(|it| it.what == trace::MemoryNews::Pressure && it.state == resources::MemoryState::Ok)
            {
                return;
            }
        }
    };
    tokio::time::timeout(PATIENCE, calm).await.expect("it is over, and said to be");
    core.stop().await;
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn the_machine_stays_awake_while_an_agent_works_and_not_while_it_waits() {
    let folder = Folder::new();
    let inhibitor = folder.path().join("bin/systemd-inhibit");
    std::fs::write(&inhibitor, "#!/bin/sh\nexec cat\n").unwrap();
    std::fs::set_permissions(&inhibitor, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let mut core = Core::start_with(&folder, [("BOITE_KEEP_AWAKE", "1".into())]).await;
    let vigil = async |core: &Core| core.call::<trace::KeepAwake>(api::Empty {}).await;
    assert_eq!(vigil(&core).await, trace::Vigil { held: false, available: true });

    let thread = core.thread(&folder).await;
    let waiting = core.prompt(thread.id, "/ask forever?").await;
    core.hear::<api::questions::Asked>(|_| true).await;
    let lets_go = async || while vigil(&core).await.held {};
    tokio::time::timeout(PATIENCE, lets_go()).await.expect("nobody answers: it may sleep");
    let other = core.thread(&folder).await;
    let working = core.prompt(other.id, "/run sleep 1000").await;
    let holds = async { while !vigil(&core).await.held {} };
    tokio::time::timeout(PATIENCE, holds).await.expect("it is held while one works");
    for (thread, turn) in [(thread, waiting), (other, working)] {
        core.call::<resources::KillTree>(api::threads::ThreadParams { thread_id: thread.id }).await;
        core.finished(turn.id).await;
    }
    let lets_go = async { while vigil(&core).await.held {} };
    tokio::time::timeout(PATIENCE, lets_go).await.expect("it is given back once nothing works");
    core.stop().await;
}
