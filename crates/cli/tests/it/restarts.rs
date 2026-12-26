//! The core ends in the middle of something, and another one takes its place.

use crate::{
    core::{Core, Folder, PATIENCE, holds, runs, script, sh, soon, words, write},
    team::{alone, spawn},
};
use api::{
    ThreadId, composer, logs, messages, questions, resources,
    team::{self, PauseOrigin},
    turns::{self, Operation, Turn, TurnStatus},
};
use host::{Host, Output, Spec};
use serde_json::json;
use std::{
    env, fs,
    io::{Read, Write},
    mem::ManuallyDrop,
    net::TcpStream,
    path::Path,
    process::Command,
};
use tokio::time::timeout;
#[cfg(unix)]
use tokio::time::{Duration, sleep};

#[tokio::test]
async fn an_agent_outlives_its_core() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let words = (0..60).map(|word| format!("w{word}")).collect::<Vec<_>>().join(" ");

    let turn = core.prompt(thread.id, &format!("/slow 20\n{words}")).await;
    core.hear::<messages::Delta>(|delta| delta.text.contains("w9 ")).await;
    core.crash().await;

    let mut core = Core::start(&folder).await;
    assert_eq!(core.finished_since(&turn).await.status, TurnStatus::Done);
    assert_eq!(core.last_words(thread.id).await, words, "every word, once");
    core.stop().await;
}

/// The host hears it at any time, before it greets the next core too.
#[tokio::test]
async fn an_agent_that_complains_outlives_its_core() {
    let (folder, program) = (Folder::new(), Path::new(env!("CARGO_BIN_EXE_boite")));
    let [shell, flag, script] = if cfg!(windows) {
        ["cmd", "/c", "for /l %i in (0,0,1) do @echo no 1>&2"]
    } else {
        ["sh", "-c", "while :; do echo no >&2; done"]
    };
    let spec = Spec { program: shell.into(), args: vec![flag.into(), script.into()], ..Spec::default() };
    let (mut host, _) = Host::connect(folder.path(), program).await.unwrap();
    let mut agent = host.spawn(Host::new_child().unwrap(), spec);
    while !matches!(agent.next().await, Output::Errors(_)) {}
    for _ in 0..5 {
        let left;
        (host, left) = Host::connect(folder.path(), program).await.unwrap();
        assert_eq!(left.iter().map(|it| (it.child, it.exit)).collect::<Vec<_>>(), [(agent.id, None)]);
    }
    host.stop().await;
}

/// The desktop app reads the output of its core to the end.
#[tokio::test]
async fn what_a_core_leaves_behind_holds_none_of_its_output() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (thread, other) = (core.thread(&folder).await, core.thread(&folder).await);
    core.prompt(thread.id, "/ask still there?").await;
    core.hear::<questions::Asked>(|_| true).await;
    core.crash().await;

    // The next one finds the host there, and starts a git that goes on without it.
    let (holds, runs) = (folder.path().join("holds"), folder.path().join("runs"));
    let git = format!("touch '{}'\nwhile [ -f '{}' ]; do sleep 0.1; done", sh(&runs), sh(&holds));
    script(&folder.path().join("bin/git"), &git);
    write(folder.path(), "holds", "");
    let core = Core::start(&folder).await;
    core.prompt(other.id, "hello").await;
    soon("git runs", async || runs.exists()).await;
    core.crash().await;

    fs::remove_file(holds).unwrap();
    Core::start(&folder).await.stop().await;
}

/// Whoever starts a core may have it inherit more than it tells. A test under Cargo does on Windows: its own output.
#[tokio::test]
async fn what_a_core_leaves_behind_holds_nothing_of_its_parent() {
    let folder = Folder::new();
    let mut parent = tokio::process::Command::new(env::current_exe().unwrap());
    parent.args(["--include-ignored", "--exact", "restarts::it_leaves_an_agent"]).env(LEFT_IN, folder.path());
    let ran = timeout(PATIENCE, parent.output()).await.expect("its output ends with it").unwrap();
    assert!(ran.status.success(), "{ran:?}");
    let agent = fs::read_to_string(folder.path().join("agent")).unwrap().parse().unwrap();
    assert!(runs(agent), "its output was open until the agent was gone");
    Core::start(&folder).await.stop().await;
}

const LEFT_IN: &str = "BOITE_TEST_LEFT_IN";

#[tokio::test]
#[ignore = "it is what the test above starts"]
async fn it_leaves_an_agent() {
    // The test above takes the folder away.
    let folder = ManuallyDrop::new(Folder::at(env::var_os(LEFT_IN).unwrap().into()));
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.prompt(thread.id, "/ask still there?").await;
    core.hear::<questions::Asked>(|_| true).await;
    let agent = core.call::<resources::List>(api::Empty {}).await[0].live[0].pid;
    write(folder.path(), "agent", agent.to_string());
    core.crash().await;
}

#[tokio::test]
async fn a_question_still_waits_after_a_restart() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt(thread.id, "/ask still there?").await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    core.crash().await;

    let mut core = Core::start(&folder).await;
    core.reply(&asked, "yes").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    assert_eq!(core.last_words(thread.id).await, "yes\n");
    core.stop().await;
}

/// Nobody asked a parent for more once somebody closed Boite with a child at work: it is not woken to hear of it.
#[tokio::test]
async fn a_team_waits_for_a_person_once_somebody_closed_its_core() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn(&core, parent, "/slow 60000\nfar away").await;
    core.hear::<messages::PartChanged>(|_| true).await;
    core.stop().await;

    let mut core = Core::reopen(&folder, parent).await;
    core.subscribe(child).await;
    let team = json!({ "threadId": parent });
    soon("what became of the child is written down", async || {
        !core.ask::<team::Get>(team.clone()).await.messages.is_empty()
    })
    .await;
    assert_eq!(core.open(parent).await["turns"], json!([]));
    let config = core.ask::<team::Get>(team.clone()).await.config;
    assert_eq!((config.paused, config.paused_by), (true, Some(PauseOrigin::Restart)));

    // A person has it work, and it hears of that too.
    core.turn(parent, "Where are we?").await;
    holds(&core.last_words(parent).await, &["Where are we?", "/slow 60000: stopped"]);
    let resumed = core.ask::<team::ResumeTeam>(team).await;
    assert_eq!((resumed.unpaused, resumed.agents), (true, vec![child]));
    let next = core.next_end(child).await;
    assert_eq!((next.status, next.execution.operation), (TurnStatus::Done, Some(Operation::Resume)));
    core.stop().await;
}

/// What goes on has not ended: the parent hears of it once, when it did.
#[tokio::test]
async fn a_person_has_a_team_go_on_that_a_closed_core_cut() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn(&core, parent, "/slow 60000\nfar away").await;
    core.hear::<messages::PartChanged>(|_| true).await;
    core.stop().await;

    let mut core = Core::reopen(&folder, parent).await;
    core.subscribe(child).await;
    let team = json!({ "threadId": parent });
    soon("what became of the child is written down", async || {
        !core.ask::<team::Get>(team.clone()).await.messages.is_empty()
    })
    .await;
    assert_eq!(core.ask::<team::ResumeTeam>(team).await.agents, [child]);
    assert_eq!(core.next_end(child).await.status, TurnStatus::Done);
    core.next_end(parent).await;
    // The end of the child would also join a turn that its parent has for nothing.
    let told = core.messages(parent).await.iter().map(|message| words(&message.parts)).collect::<String>();
    assert!(told.contains("/slow 60000: done") && !told.contains("/slow 60000: stopped"), "{told}");
    core.stop().await;
}

/// It knows of its own stop, and one word has all of them go on.
#[tokio::test]
async fn an_agent_stops_what_goes_on_after_a_closed_core() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let cut = spawn(&core, parent, "/slow 60000\none").await;
    core.hear::<messages::PartChanged>(|part| part.thread_id == cut).await;
    let other = spawn(&core, parent, "/slow 60000\ntwo").await;
    core.hear::<messages::PartChanged>(|part| part.thread_id == other).await;
    core.stop().await;

    let mut core = Core::reopen(&folder, parent).await;
    core.subscribe(other).await;
    let team = json!({ "threadId": parent });
    soon("what became of both is written down", async || core.ask::<team::Get>(team.clone()).await.messages.len() == 2)
        .await;
    let turn = core.prompt(other, "/ask Go on?").await;
    core.hear::<questions::Asked>(|_| true).await;
    core.turn(parent, "/run boite delegate stop").await;
    assert_eq!(core.finished_since(&turn).await.status, TurnStatus::Stopped);
    let seen = core.ask::<team::Get>(team.clone()).await;
    let results = seen.messages.iter().filter(|letter| letter.id.starts_with("result:")).count();
    assert_eq!((results, seen.config.paused_by), (2, Some(PauseOrigin::Agent)));
    let mut resumed = core.ask::<team::ResumeTeam>(team).await.agents;
    resumed.sort_by_key(|id| *id != cut);
    assert_eq!(resumed, [cut, other]);
    core.stop().await;
}

/// systemd ends all that is in a service with it, and says the same to one that stops as to one that starts again.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn an_agent_outlives_a_restart_of_the_service_of_its_core_and_not_its_stop() {
    let systemd = |words: &[&str]| Command::new("systemctl").arg("--user").args(words).output().unwrap().status;
    if !Command::new("systemctl").args(["--user", "show-environment"]).output().is_ok_and(|it| it.status.success()) {
        return eprintln!("skipped: whoever runs this has no systemd");
    }
    let folder = Folder::new();
    let unit = format!("--unit=boite-test-{}", std::process::id());
    let once = r#"rm "$0.once" 2> /dev/null && kill -TERM $$; exec /usr/bin/systemctl "$@""#;
    let asks = script(&folder.path().join("asks/systemctl"), once);
    let path = format!("PATH={}:{}", asks.parent().unwrap().display(), env::var("PATH").unwrap());
    let told = ["BOITE_DATA_DIR", "BOITE_ECHO", "BOITE_KEEP_AWAKE", "BOITE_TAILNET", "BOITE_WEB", "HOME", &path];
    let told = told.map(|name| format!("--setenv={name}"));
    let words = ["--user", "--quiet", "--collect", "--pipe", "--wait", "--property=CPUWeight=70", &unit];
    let boite = [env!("CARGO_BIN_EXE_boite"), "core", "--port", "0"];
    let words = words.into_iter().chain(told.iter().map(String::as_str)).chain(boite).collect::<Vec<_>>();
    let mut core = Core::called(Path::new("systemd-run"), &folder, &words, []).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt(thread.id, "/ask still there?").await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    let agent = core.call::<resources::List>(api::Empty {}).await[0].live[0].pid;
    let service = unit.trim_start_matches("--unit=");
    assert!(systemd(&["restart", service]).success());
    core.follow(&folder).await;

    let groups = fs::read_to_string(format!("/proc/{agent}/cgroup")).expect("it still runs");
    let own = groups.trim().rsplit('/').next().unwrap();
    assert!(own.starts_with("boite-host-"), "{groups}");
    let shown = |what: &str| {
        let shown = Command::new("systemctl").args(["--user", "show", own, what]).output().unwrap();
        String::from_utf8(shown.stdout).unwrap()
    };
    assert_eq!(shown("--property=CPUWeight").trim(), "CPUWeight=70", "the limits of the service");
    let last = shown("--property=Before");
    assert!(last.contains(service), "a machine that goes down ends the core first, which ends its agents: {last}");
    core.subscribe(thread.id).await;
    core.reply(&asked, "yes").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);

    core.prompt(thread.id, "/ask forever?").await;
    core.hear::<questions::Asked>(|_| true).await;
    let agent = core.call::<resources::List>(api::Empty {}).await[0].live[0].pid;
    // systemd ends all that is in the service then, and so may end what asks it why.
    fs::write(asks.with_extension("once"), "").unwrap();
    assert!(systemd(&["stop", service]).success());
    core.ended().await;
    assert!(!runs(agent), "it ends with the service");
    let core = Core::start(&folder).await;
    assert_eq!(cut(&core, thread.id).await, (TurnStatus::Stopped, true), "the next core takes the turn up");
    core.stop().await;
}

/// What became of the turn that asked, and whether another goes on with it.
#[cfg(unix)]
async fn cut(core: &Core, thread: ThreadId) -> (TurnStatus, bool) {
    let seen = core.open(thread).await;
    let turns: Vec<Turn> = serde_json::from_value(seen["turns"].clone()).unwrap();
    let cut = turns.iter().rfind(|turn| turn.execution.operation.is_none()).unwrap();
    (cut.status, seen["retry"].is_object() || turns.last().unwrap().id != cut.id)
}

/// A service restarts, or is stopped until later, and what ends the agents of a core that restarts is no accident. A
/// person who ends Boite in a terminal wants all of it to end. Windows has no signals.
#[cfg(unix)]
#[tokio::test]
async fn whoever_ends_it_says_what_becomes_of_its_agents() {
    let (stopped, closed) = ((TurnStatus::Stopped, true), (TurnStatus::Stopped, false));
    for (signal, keeper, stays, turn) in [
        ("-TERM", "1", true, (TurnStatus::Running, false)),
        ("-TERM", "0", false, stopped),
        ("-QUIT", "1", false, stopped),
        ("-INT", "1", false, closed),
        ("-HUP", "1", false, closed),
    ] {
        let folder = Folder::new();
        let mut core = Core::start_with(&folder, [("BOITE_KEEPER", keeper.into())]).await;
        let thread = core.thread(&folder).await;
        core.prompt(thread.id, "/ask forever?").await;
        core.hear::<questions::Asked>(|_| true).await;
        let agent = core.call::<resources::List>(api::Empty {}).await[0].live[0].pid;
        assert!(Command::new("kill").args([signal, &core.pid().to_string()]).status().unwrap().success());
        core.ended().await;
        if keeper == "0" {
            soon("nothing outlives it", async || !runs(agent)).await;
        }
        assert_eq!(runs(agent), stays, "after {signal}");
        let core = Core::start(&folder).await;
        assert_eq!(cut(&core, thread.id).await, turn, "after {signal}, {keeper}");
        core.stop().await;
    }
}

/// The system tells all that runs in a terminal that it closes, and the shell in there tells it again. And not even a kill ends a child that waits for a folder on a machine that is gone, and the host waits for its children.
#[cfg(unix)]
#[tokio::test]
async fn a_core_ends_whoever_hangs_up_and_whatever_its_host_does() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.prompt(thread.id, "/ask forever?").await;
    core.hear::<questions::Asked>(|_| true).await;
    let agent = core.call::<resources::List>(api::Empty {}).await[0].live[0].pid;
    let host = Command::new("ps").args(["-oppid=", "-p", &agent.to_string()]).output().unwrap().stdout;
    let host = String::from_utf8(host).unwrap();
    let tell = |signal| assert!(Command::new("kill").args([signal, host.trim()]).status().unwrap().success());

    tell("-STOP");
    let pid = core.pid().to_string();
    let closes = async {
        loop {
            Command::new("kill").args(["-HUP", &pid]).status().unwrap();
            sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::select! {
        () = core.ended() => {}
        () = closes => {}
    }
    tell("-CONT");
    soon("it does as it was told", async || !runs(agent)).await;
}

#[tokio::test]
async fn an_agent_whose_core_never_comes_back_ends() {
    for wish in [("BOITE_HOST_ALONE", "1".into()), ("BOITE_KEEPER", "0".into())] {
        let folder = Folder::new();
        let mut core = Core::start_with(&folder, [wish]).await;
        let thread = core.thread(&folder).await;
        core.prompt(thread.id, "/ask forever?").await;
        core.hear::<questions::Asked>(|_| true).await;
        let agent = core.call::<resources::List>(api::Empty {}).await[0].live[0].pid;
        core.crash().await;

        soon("nobody asks for it any more", async || !runs(agent)).await;
    }
}

#[tokio::test]
async fn a_conversation_outlives_its_host() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt(thread.id, "/ask forever?").await;
    core.hear::<questions::Asked>(|_| true).await;

    // The host has one core at a time: this takes the place of the real one, and ends it with its agents.
    let program = Path::new(env!("CARGO_BIN_EXE_boite"));
    let (host, _) = Host::connect(&folder.data(), program).await.unwrap();
    host.stop().await;

    let turn = core.finished(turn.id).await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Stopped, None));
    let next = core.hear::<turns::Started>(|event| event.0.id != turn.id).await.0;
    assert_eq!(next.execution.operation, Some(Operation::Resume));
    assert_eq!(core.finished(next.id).await.status, TurnStatus::Done);
    let log = core.call::<logs::Read>(logs::Query::default()).await;
    assert!(log.iter().any(|line| line.line.message.contains("the host ended")), "it says what cut the turn");
    core.stop().await;
}

#[tokio::test]
async fn an_agent_the_journal_no_longer_understands_ends_alone() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (thread, other) = (core.thread(&folder).await, core.thread(&folder).await);
    core.prompt(thread.id, "/ask forever?").await;
    core.hear::<questions::Asked>(|_| true).await;
    core.crash().await;
    folder.journal().execute("UPDATE runs SET data = '{}'", ()).unwrap();

    let mut core = Core::start(&folder).await;
    let opened = core.open(thread.id).await;
    assert_eq!((&opened["status"], &opened["turns"][0]["status"]), (&"error".into(), &"error".into()));
    for thread in [thread, other] {
        core.subscribe(thread.id).await;
        assert_eq!(core.turn(thread.id, "again").await.status, TurnStatus::Done);
    }
    core.stop().await;
}

#[tokio::test]
async fn a_turn_that_somebody_cut_by_closing_boite_keeps_its_count() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt(thread.id, "one two\n/ask forever?").await;
    core.hear::<questions::Asked>(|_| true).await;
    core.stop().await;

    let core = Core::start(&folder).await;
    let seen = core.open(thread.id).await;
    let cut: Turn = serde_json::from_value(seen["turns"][0].clone()).unwrap();
    assert_eq!((cut.id, cut.status), (turn.id, TurnStatus::Stopped));
    let used = cut.usage.expect("its agent said it as it was stopped");
    assert!(used.input_tokens > 0 && used.output_tokens > 0, "{used:?}");
    core.stop().await;
}

#[tokio::test]
async fn what_waited_when_boite_closed_is_answered_when_it_opens() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.prompt(thread.id, "/ask forever?").await;
    core.hear::<questions::Asked>(|_| true).await;
    let later = json!({ "threadId": thread.id, "prompt": "/slow 200\nI waited", "clientRequestId": "later" });
    assert_eq!(core.ask::<composer::Enqueue>(later).await.status, composer::Standing::Queued);
    core.stop().await;

    let mut core = Core::start(&folder).await;
    core.subscribe(thread.id).await;
    let answered = core.hear::<turns::Finished>(|event| event.0.status == TurnStatus::Done).await;
    assert_eq!(answered.0.thread_id, thread.id);
    assert_eq!(core.last_words(thread.id).await, "I waited");
    core.stop().await;
}

#[tokio::test]
async fn a_repeated_request_is_one_turn_until_it_is_old() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt_as("once", thread.id, "hello").await;
    assert_eq!(core.prompt_as("once", thread.id, "hello").await.id, turn.id);
    core.finished(turn.id).await;
    core.crash().await;
    folder.journal().execute_batch("UPDATE requests SET at = 0; UPDATE timers SET at = 0").unwrap();

    let core = Core::start(&folder).await;
    assert_ne!(core.prompt_as("once", thread.id, "hello").await.id, turn.id);
    core.stop().await;
}

#[cfg(unix)]
#[tokio::test]
async fn nobody_else_can_look_into_the_data_folder() {
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    assert_eq!(folder.data().metadata().unwrap().permissions().mode() & 0o777, 0o700);
    core.stop().await;
}

/// What the core answers to the script or the installer that asks for a path.
pub fn told(core: &Core, method: &str, path: &str, host: &str, token: &str) -> u16 {
    let mut stream = TcpStream::connect(core.url.trim_start_matches("http://")).unwrap();
    let head = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n");
    stream.write_all(format!("{head}Connection: close\r\nContent-Length: 0\r\n\r\n").as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer.split(' ').nth(1).unwrap().parse().unwrap()
}

#[tokio::test]
async fn whoever_ends_the_core_names_it_and_waits_for_its_agents() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let record = fs::read(folder.data().join("core.json")).unwrap();
    let pid = serde_json::from_slice::<serde_json::Value>(&record).unwrap()["pid"].clone();
    let idle = format!("/shutdown-if-idle?pid={pid}");
    let post = |path: &str| told(&core, "POST", path, "127.0.0.1", &core.token);
    assert_eq!(told(&core, "GET", "/shutdown-if-idle", "127.0.0.1", &core.token), 405);
    assert_eq!(told(&core, "POST", &idle, "127.0.0.1", "not the token"), 401);
    assert_eq!(told(&core, "POST", &idle, "other.example", &core.token), 403);
    assert_eq!([post("/shutdown-if-idle"), post("/shutdown-for-update?pid=1")], [412, 412]);

    let turn = core.prompt(thread, "/leave 60000 the build\n/ask go on?").await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    let post = |core: &Core, path: &str| told(core, "POST", path, "127.0.0.1", &core.token);
    assert_eq!(post(&core, &idle), 409);
    core.reply(&asked, "yes").await;
    core.finished(turn.id).await;
    assert_eq!(post(&core, &idle), 409, "what it left running is work too");
    core.call::<turns::Stop>(turns::StopParams { thread_id: thread, expected_turn_id: None }).await;
    soon("nothing is left running", async || core.row(thread).await.background_work.is_none()).await;
    assert_eq!(post(&core, &idle), 202);
    core.ended().await;
    // Its agent waits for the next one.
    Core::start(&folder).await.stop().await;
}
