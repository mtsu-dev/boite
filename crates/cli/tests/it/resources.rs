//! What agents cost, and that nothing of them stays.

use crate::core::{self, Core, Folder, PATIENCE, soon};
use api::{
    resources,
    threads::{LoadChanged, ThreadParams},
    trace,
    turns::TurnStatus,
};
use host::{Child, Host, Output, Spec};
use std::{fs, path::Path, time::Duration};

fn boite() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_boite"))
}

/// Runs a script of the shell in a host.
fn script(host: &Host, folder: &Folder, script: &str) -> Child {
    let spec = Spec {
        program: core::script(&folder.path().join("agent"), script).to_string_lossy().into_owned(),
        cwd: folder.path().to_string_lossy().into_owned(),
        agent: Some("one".into()),
        ..Spec::default()
    };
    host.spawn(Host::new_child().unwrap(), spec)
}

/// What a child printed until `wanted` is satisfied, or until it ended.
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

/// Waits for one that an agent started, by all the words it was started with.
async fn started(host: &Host, agent: &Child, wanted: impl Fn(&str) -> bool) -> u32 {
    let found = async {
        loop {
            let measured = host.measure(vec![agent.id]).await;
            let mut inside = measured.into_iter().flat_map(|measure| measure.inside);
            if let Some(found) = inside.rfind(|one| one.line.as_deref().is_some_and(&wanted)) {
                return found.pid;
            }
        }
    };
    tokio::time::timeout(PATIENCE, found).await.expect("the host knows it")
}

/// The shell of an agent has a session of its own. What it waits for ends with the agent. A server that it left behind,
/// with `nohup ... &`, is there for the person, and a turn ends its agent.
#[tokio::test]
async fn an_agent_takes_what_it_runs_and_not_what_it_left() {
    for is_asked in [false, true] {
        let folder = Folder::new();
        let (host, _) = Host::connect(folder.path(), boite()).await.unwrap();
        // The number that Windows gives it is not the one that its shell knows.
        let its = "sleep $2 & echo $1 $(cat /proc/$$/winpid 2> /dev/null || echo $$) .; wait";
        fs::write(folder.path().join("one"), its).unwrap();
        let alone = if cfg!(unix) { "perl -MPOSIX -e 'setsid(); exec @ARGV'" } else { "" };
        let all = format!("({alone} sh one left 1001 &); {alone} sh one held 1002 & read -r _; read -r _");
        let mut agent = script(&host, &folder, &all);
        // Only of one that somebody talks to does the end of its input mean anything.
        agent.write("\n");
        let text = printed(&mut agent, |text| text.matches('.').count() == 2).await;
        let pid = |name: &str| text.split_once(name).unwrap().1.split_whitespace().next().unwrap().parse().unwrap();
        let (left, held) = (pid("left"), pid("held"));
        assert!(core::runs(left) && core::runs(held));
        if is_asked {
            agent.kill(Duration::from_secs(5))
        } else {
            agent.close_input()
        }
        printed(&mut agent, |_| false).await;
        assert!(!core::runs(held), "it is gone when its agent is said to have ended");
        assert_eq!(core::runs(left), cfg!(unix), "a job of Windows holds all of it");
        #[cfg(unix)]
        assert!(std::process::Command::new("kill").args(["--", &format!("-{left}")]).status().unwrap().success());
        host.stop().await;
    }
}

/// Hermes has one that runs the turns of all its conversations, and the first of them starts it. macOS hides the
/// variables of the programs it brings, so there it is tested with another one, in the host.
#[cfg(not(target_os = "macos"))]
#[tokio::test]
async fn what_the_conversations_of_an_agent_share_outlives_the_one_that_started_it() {
    let folder = Folder::new();
    let (host, _) = Host::connect(folder.path(), boite()).await.unwrap();
    let alone = if cfg!(unix) { "setsid" } else { "" };
    // The number that Windows gives it is not the one that its shell knows.
    let runs = "sleep 1005 & cat /proc/$$/winpid 2> /dev/null || echo $$; wait";
    let shared = format!("{alone} sh -c '{runs}' hermes gateway run --quiet --idle-exit");
    // These start others at every moment, as they are ended too.
    let busy = "for one in 1 2 3 4; do (for each in $(seq 50); do sleep 1007 & done; wait) & done";
    let all = format!("(HERMES_GATEWAY_DETACHED=1 {shared} & sh -c 'sleep 1006; :' &); read -r _; {busy}; read -r _");
    let mut agent = script(&host, &folder, &all);
    let shared = printed(&mut agent, |text| text.ends_with('\n')).await.trim().parse().unwrap();
    let left = started(&host, &agent, |line| line.ends_with("1006") && !line.contains("-c")).await;
    agent.write("\n");
    started(&host, &agent, |line| line.ends_with("1007")).await;
    // It ends by itself, as one that crashed.
    agent.write("\n");
    printed(&mut agent, |_| false).await;
    assert!(!core::runs(left));
    let is_one = |line: &str| line.ends_with("1007");
    let inside = async || host.measure(vec![agent.id]).await.into_iter().flat_map(|measure| measure.inside);
    let others = async || inside().await.any(|one| one.ended.is_none() && one.line.as_deref().is_some_and(is_one));
    soon("those that they started meanwhile are gone", async || !others().await).await;
    assert!(core::runs(shared), "it would end with what it started");
    #[cfg(unix)]
    assert!(std::process::Command::new("kill").args(["--", &format!("-{shared}")]).status().unwrap().success());
    host.stop().await;
    assert!(!core::runs(shared), "nothing outlives the host on Windows");
}

/// Only how busy it is takes a moment to know.
#[tokio::test]
async fn an_agent_is_counted_as_soon_as_it_is_there() {
    let folder = Folder::new();
    let (host, _) = Host::connect(folder.path(), boite()).await.unwrap();
    let mut agent = script(&host, &folder, "echo; exec sleep 1003");
    printed(&mut agent, |text| text.ends_with('\n')).await;
    let [measure] = &*host.measure(vec![]).await else { panic!("one agent") };
    assert!(measure.load.processes >= 1 && measure.load.memory > 0, "{:?}", measure.load);
    host.stop().await;
}

#[tokio::test]
async fn a_host_works_in_a_folder_whose_path_no_socket_can_have() {
    let folder = Folder::new();
    let deep = folder.path().join("d".repeat(100)).join("e".repeat(100));
    fs::create_dir_all(&deep).unwrap();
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
    assert_eq!([&*agent.disk.source, &*agent.network.source], host::METERS);
    assert!(agent.load_available.memory && agent.load.memory_bytes > 0, "{agent:?}");
    let memory = core.call::<resources::Memory>(api::Empty {}).await;
    assert!(memory.limits.budget_mb > 0 && memory.agent_bytes >> 20 < memory.limits.budget_mb, "{memory:?}");
    let machine = core.call::<resources::Machine>(api::Empty {}).await;
    assert_eq!(machine.gpus.is_some(), !cfg!(target_os = "macos"), "no card is not the same as nothing known");
    assert!(machine.cpu.cores > 0 && machine.memory.total_bytes > 0 && !machine.volumes.is_empty(), "{machine:?}");

    let killed = core.call::<resources::KillTree>(ThreadParams { thread_id: thread.id }).await.killed;
    assert!(killed >= 1);
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Stopped);
    let row = core.row(thread.id).await;
    assert_eq!((row.retry, row.recovery), (None, None), "a person ended it: it does not go on by itself");
    soon("nothing of it is left", async || core.call::<resources::List>(api::Empty {}).await.is_empty()).await;
    core.stop().await;
}

/// Runs a script in the agent of a conversation: the shell of its own that `/run` has none of. On Windows it is one of
/// that system, for what `sh` starts there has no parent any more.
fn runs(folder: &Folder, name: &str, sh: &str, cmd: &str) -> String {
    let (shell, ending, script) = if cfg!(windows) { ("cmd /c", ".cmd", cmd) } else { ("sh", ".sh", sh) };
    let file = folder.path().join(name.to_string() + ending);
    fs::write(&file, script).unwrap();
    format!("/run {shell} {}", file.display())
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

#[tokio::test]
async fn whoever_watches_an_agent_sees_what_it_starts() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let (_other, mut unseen) = core.another().await;
    core.open(thread.id).await;
    // The word after it is a secret by its name, and stays out of what is kept.
    let line = runs(&folder, "work", "sleep 2.5 && true", "@ping -n 4 127.0.0.1 >nul");
    let turn = core.prompt(thread.id, &format!("{line} --token=hunter2hunter2\n/ask more?")).await;

    let shell =
        core.hear::<trace::Started>(|it| it.0.command_line.as_ref().is_some_and(|it| it.contains("work."))).await.0;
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

    core.call::<resources::KillTree>(ThreadParams { thread_id: thread.id }).await;
    core.finished(turn.id).await;
    core.hear::<trace::Exited>(|it| it.0.pid == agent.pid).await;
    let known = core.call::<trace::Get>(asked).await;
    assert!(known.iter().all(|it| it.exited_at.is_some()), "nothing runs any more: {known:?}");
    let told = std::iter::from_fn(|| unseen.try_next()).any(|it| it.name.starts_with("process."));
    assert!(!told, "one that watches nothing hears nothing of it");
    core.stop().await;
}

/// Windows gives a console to each program whose output is read, and tells of one before all is written of it.
#[cfg(windows)]
#[tokio::test]
async fn each_program_that_runs_is_named_and_no_console_is_one() {
    let folder = Folder::new();
    let (host, _) = Host::connect(folder.path(), boite()).await.unwrap();
    let starts =
        "for i in 1 2 3 4 5 6 7 8 9; do cmd /c exit; ping -n 1 127.0.0.1 >/dev/null; done; echo; exec sleep 1001";
    let mut agent = script(&host, &folder, starts);
    printed(&mut agent, |text| text.ends_with('\n')).await;
    let inside = host.measure(vec![agent.id]).await.remove(0).inside;
    let all: Vec<_> = inside.iter().map(|it| (it.pid, &*it.program, it.line.as_deref(), it.ended)).collect();
    let is_named = |name: &str| {
        let name = name.to_lowercase();
        name.ends_with(".exe") && !name.ends_with(r"\conhost.exe")
    };
    let is_told = all.iter().all(|(_, name, line, _)| is_named(name) && line.is_some_and(|line| !line.is_empty()));
    assert!(is_told && all.len() > 18, "{all:#?}");
    agent.kill(Duration::ZERO);
    host.stop().await;
}

/// Its system tells of each, and forgets them with the agent.
#[cfg(windows)]
#[tokio::test]
async fn what_an_agent_started_unwatched_is_known_after_it() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    // Whoever makes one looks at it until they leave it.
    core.call::<api::threads::Unsubscribe>(ThreadParams { thread_id: thread.id }).await;
    core.turn(thread.id, &runs(&folder, "work", "", "@ping -n 4 127.0.0.1 >nul")).await;
    // The agent is gone for good: asking shows what was written down, not what still runs.
    core.stop().await;
    let core = Core::start(&folder).await;
    let known = core.call::<trace::Get>(trace::GetParams { thread_id: thread.id, limit: None }).await;
    let is_it = |it: &resources::ProcessRecord| it.command_line.as_ref().is_some_and(|it| it.contains("work."));
    assert!(known.iter().any(is_it), "{known:?}");
    core.stop().await;
}

/// It ends them all with one code, which says that nothing failed by itself.
#[cfg(windows)]
#[tokio::test]
async fn what_ends_with_an_agent_is_known_as_stopped() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.open(thread.id).await;
    let turn = core.prompt(thread.id, &runs(&folder, "work", "", "@ping -n 1003 127.0.0.1 >nul")).await;
    let is_it = |it: &resources::ProcessRecord| it.command_line.as_ref().is_some_and(|line| line.contains("1003"));
    let ping = core.hear::<trace::Started>(|it| is_it(&it.0)).await.0;
    core.call::<resources::KillTree>(ThreadParams { thread_id: thread.id }).await;
    core.finished(turn.id).await;
    let ended = core.hear::<trace::Exited>(|it| it.0.pid == ping.pid).await.0;
    assert_eq!(ended.exit_code, Some(9), "{ended:?}");
    core.stop().await;
}

/// What is on the disks has its tests where the system is asked: here a folder may be in memory.
#[cfg_attr(windows, ignore = "the system does not count them apart")]
#[tokio::test]
async fn what_an_agent_moves_is_counted_while_somebody_looks() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = server.local_addr().unwrap().port();
    let talk = format!("exec 3<>/dev/tcp/127.0.0.1/{port}; while printf %4096d 1 >&3; do sleep 0.1; done");
    fs::write(folder.path().join("talk"), talk).unwrap();
    let turn = core.prompt(thread.id, &format!("/run bash {}", folder.path().join("talk").display())).await;
    let (mut reads, mut heard) = (server.accept().await.unwrap().0, tokio::io::sink());
    host::task::spawn(async move { tokio::io::copy(&mut reads, &mut heard).await });

    let first = core.call::<resources::Usage>(resources::UsageParams { watch: true }).await.agents.remove(0);
    assert_eq!((first.disk.read_bytes, first.disk.read_bytes_per_second), (Some(0), None), "nobody looked before");
    assert_eq!((first.disk.coverage.as_str(), first.disk.source.as_str()), ("partial", host::METERS[0]));
    let is_counted = host::METERS[1] != "unavailable";
    assert_eq!(first.network.coverage == "partial", is_counted, "{first:?}");
    tokio::time::sleep(Duration::from_secs(1)).await;
    let then = core.call::<resources::Usage>(resources::UsageParams { watch: true }).await.agents.remove(0);
    assert!(then.disk.write_bytes_per_second.is_some() && then.disk.since == first.disk.since, "{then:?}");
    assert_eq!(then.network.write_bytes > Some(4096), is_counted, "{then:?}");
    assert_eq!(then.network.write_bytes_per_second > Some(4096.0), is_counted, "{then:?}");
    core.stop_turn(&turn).await;
    core.stop().await;
}

#[cfg_attr(windows, ignore = "the system refuses it the memory first, see `bounds`")]
#[tokio::test]
async fn what_an_agent_started_gives_the_memory_back_and_the_agent_is_told() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let (_other, mut events) = core.another().await;
    let cap = serde_json::json!({ "threadMemoryCapMb": 100 });
    core.call::<api::settings::Set>(cap.as_object().unwrap().clone()).await;
    // One line without an end, which `tail` has to keep whole.
    let hog = "sleep 1; { head -c 300000000 /dev/zero; while printf x; do sleep 1; done; } | tail -n 1";
    let line = runs(&folder, "hog", hog, "");
    // It has said something by then, so that the note has a place in its answer.
    let turn = core.prompt(thread.id, &format!("/alone\n/tool Ready\n{line}")).await;

    let stopped = core.hear::<trace::MemoryEvent>(|it| it.what != trace::MemoryNews::Pressure).await;
    let limit = trace::MemoryNews::Killed { reason: trace::Limit::ThreadQuota, limit_bytes: 100 << 20 };
    assert_eq!((stopped.what, stopped.thread_id), (limit, Some(thread.id)));
    assert!(stopped.bytes > Some(50 << 20) && stopped.exe.is_some(), "{stopped:?}");
    let lines = core.ask::<api::logs::Read>(serde_json::json!({ "threadId": thread.id })).await;
    let line = lines.iter().find(|it| it.line.event == "memory.killed").expect("the log says so too");
    assert_eq!(line.line.source, "memory-guard");
    let noted = core.hear::<trace::Noted>(|_| true).await.0;
    let shown = core.open(thread.id).await;
    let (kept, answer) = (&shown["memoryEvents"], shown["messages"].as_array().unwrap().last().unwrap());
    assert_eq!((kept, &kept[0]["pid"]), (&serde_json::json!([noted]), &serde_json::json!(stopped.pid)));
    assert_eq!(kept[0]["anchor"]["messageId"], answer["id"], "it has its place in the answer");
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

/// What it starts before it says a word counts as the agent itself, which is never ended.
#[cfg_attr(windows, ignore = "the system refuses it the memory first, see `bounds`")]
#[tokio::test]
async fn an_agent_that_had_nothing_to_give_back_is_soon_looked_at_again() {
    let folder = Folder::new();
    // It has read all of it before it writes a word, which nobody reads. A `tail` that keeps a line moves it as it
    // grows, and macOS counts nothing of what was moved until it is read again.
    let helper = format!(
        "[ -z \"$BOITE_THREAD_ID\" ] || {{
            mkfifo '{0}'; dd if=/dev/zero bs=150000000 count=1 2>/dev/null | {{ read _ <'{0}'; }} & sleep 1
        }}; exec '{1}' \"$@\"",
        folder.path().join("never").display(),
        boite().display()
    );
    folder.offers("heavy", &["one"]);
    let file = folder.data().join("providers/heavy.json");
    let mut heavy: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    heavy["profiles"][std::env::consts::OS]["executable"][0]["value"] =
        serde_json::json!(core::script(&folder.path().join("heavy"), &helper));
    fs::write(file, heavy.to_string()).unwrap();
    let mut core = Core::start(&folder).await;
    let thread = core.thread_with(&folder, "heavy").await;
    let cap = serde_json::json!({ "threadMemoryCapMb": 100 });
    core.call::<api::settings::Set>(cap.as_object().unwrap().clone()).await;
    let turn = core.prompt(thread.id, "/ask And now?\n/run sleep 1001").await;
    let asked = core.hear::<api::questions::Asked>(|_| true).await.0;
    let spared = async |core: &Core| {
        let lines = core.ask::<api::logs::Read>(serde_json::json!({ "threadId": thread.id })).await;
        lines.iter().filter(|it| it.line.event == "memory.nothing-killable").count()
    };
    soon("nothing can be ended", async || spared(&core).await > 0).await;
    // It is looked at once more by then, and what starts now is not the agent.
    tokio::time::sleep(Duration::from_secs(5)).await;
    core.reply(&asked, "work").await;
    let ended = core.hear::<trace::MemoryEvent>(|it| it.what != trace::MemoryNews::Pressure);
    let ended = tokio::time::timeout(PATIENCE / 3, ended).await.expect("what it starts next is ended soon");
    assert!(ended.exe.is_some(), "{ended:?}");
    assert_eq!(spared(&core).await, 1, "it is said once");
    core.call::<resources::KillTree>(ThreadParams { thread_id: thread.id }).await;
    core.finished(turn.id).await;
    core.stop().await;
}

#[tokio::test]
async fn the_machine_stays_awake_while_an_agent_works_and_not_while_it_waits() {
    let folder = Folder::new();
    // Windows has no program for it: the core asks the system.
    for name in ["systemd-inhibit", "caffeinate"] {
        core::script(&folder.path().join("bin").join(name), "exec cat");
    }
    let mut core = Core::start_with(&folder, [("BOITE_KEEP_AWAKE", "1".into())]).await;
    let vigil = async |core: &Core| core.call::<trace::KeepAwake>(api::Empty {}).await;
    assert_eq!(vigil(&core).await, trace::Vigil { held: false, available: true });

    let thread = core.thread(&folder).await;
    let waiting = core.prompt(thread.id, "/ask forever?").await;
    core.hear::<api::questions::Asked>(|_| true).await;
    soon("nobody answers: it may sleep", async || !vigil(&core).await.held).await;
    let other = core.thread(&folder).await;
    let working = core.prompt(other.id, "/slow 1000\nA long answer.").await;
    soon("it is held while one works", async || vigil(&core).await.held).await;
    for (thread, turn) in [(thread, waiting), (other, working)] {
        // A turn runs a moment before its agent does, and until then there is nothing to end.
        let kill = async || core.call::<resources::KillTree>(ThreadParams { thread_id: thread.id }).await.killed;
        soon("its agent starts", async || kill().await > 0).await;
        core.finished(turn.id).await;
    }
    soon("it is given back once nothing works", async || !vigil(&core).await.held).await;
    core.stop().await;
}

/// A machine can refuse once, for want of its session, and allow it an hour later.
#[cfg(unix)]
#[tokio::test]
async fn a_machine_that_refused_to_stay_awake_is_asked_again() {
    let folder = Folder::new();
    let (allows, ended) = (folder.path().join("allows"), folder.path().join("ended"));
    for name in ["systemd-inhibit", "caffeinate"] {
        let script = format!("test -e '{}' && cat && touch '{}'", allows.display(), ended.display());
        core::script(&folder.path().join("bin").join(name), &script);
    }
    let mut core = Core::start_with(&folder, [("BOITE_KEEP_AWAKE", "1".into())]).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt(thread.id, "/run sleep 60").await;
    let refused = trace::Vigil { held: false, available: false };
    soon("the machine refused", async || core.call::<trace::KeepAwake>(api::Empty {}).await == refused).await;
    fs::write(allows, "").unwrap();
    let allowed = async {
        for keep_awake in [false, true].into_iter().cycle() {
            core.ask::<api::settings::Set>(serde_json::json!({ "keepAwake": keep_awake })).await;
            // It is what the agents were last looked at with.
            tokio::time::sleep(Duration::from_secs(2)).await;
            if core.call::<trace::KeepAwake>(api::Empty {}).await == (trace::Vigil { held: true, available: true }) {
                return;
            }
        }
    };
    tokio::time::timeout(PATIENCE, allowed).await.expect("it is asked again once it is turned off and on");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!ended.exists(), "what holds it goes on for as long as the work does");
    core.call::<resources::KillTree>(ThreadParams { thread_id: thread.id }).await;
    core.finished(turn.id).await;
    core.stop().await;
}
