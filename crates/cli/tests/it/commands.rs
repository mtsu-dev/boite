//! `boite` in a terminal: the one of an agent, and the one of the owner.

use crate::core::{Core, Folder, commands, soon, words};
use api::{
    agent::env,
    questions::{self, Asked},
    turns::Finished,
};
use serde_json::Value;
use std::{
    io::Write,
    process::{Command, Stdio},
};

/// What the owner reads after a command, or why it was refused. These tests may themselves run in an agent of Boite,
/// whose variables would lead to its core.
pub fn boite(folder: &Folder, words: &[&str]) -> Result<String, String> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_boite"));
    for name in [env::URL, env::TOKEN, env::THREAD] {
        command.env_remove(name);
    }
    let ran = command.args(words).env("BOITE_DATA_DIR", folder.data()).current_dir(folder.path()).output().unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap().trim_end().to_string();
    if ran.status.success() { Ok(text(ran.stdout)) } else { Err(text(ran.stderr)) }
}

/// A core that starts instead would refuse the port: it was one on the port of every day, with the folder of every day.
#[test]
fn a_core_that_is_asked_for_help_or_its_version_says_it_and_starts_nothing() {
    let folder = Folder::new();
    for words in
        [&["core", "--help", "--port", "none"][..], &["core", "--port", "none", "-h"], &["core", "pair", "--help"]]
    {
        assert!(boite(&folder, words).unwrap().starts_with("Usage: boite <command>"), "{words:?}");
    }
    for words in [&["core", "--version", "--port", "none"][..], &["core", "--port", "none", "-V"], &["--version"]] {
        assert_eq!(boite(&folder, words).unwrap(), env!("CARGO_PKG_VERSION"), "{words:?}");
    }
    assert!(!folder.data().exists());
}

/// An agent may work on Boite itself, and what it starts would open the folder of its owner.
#[tokio::test]
async fn an_agent_is_not_told_the_folder_of_its_core() {
    let folder = Folder::new();
    let mut core = Core::start_with(&folder, [("BOITE_DATA_DIR", folder.data().to_string_lossy().into())]).await;
    let thread = core.thread(&folder).await;
    let around = core.answer(thread.id, if cfg!(windows) { "/shell set BOITE" } else { "/shell printenv" }).await;
    assert!(around.contains("BOITE_THREAD_ID") && !around.contains("BOITE_DATA_DIR"), "{around}");
    core.stop().await;
}

#[tokio::test]
async fn an_agent_finds_the_command_of_its_own_core() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let lines =
        ["where", "projects", "ask Which? Red Blue", "ask list", "state inbox", "threads", "projects --data-dir x"];
    let prompt = commands(lines);
    let turn = core.prompt(thread.id, &prompt).await;
    let asked = core.hear::<Asked>(|_| true).await.0;
    core.finished(turn.id).await;

    // The question is a message of its own, and either may be the last.
    let said: String = core.messages(thread.id).await.iter().skip(1).map(|message| words(&message.parts)).collect();
    for expected in [
        &format!("thread: {}\n", thread.id),
        &format!("cwd: {}\n", thread.cwd),
        "agent: echo echo\n",
        " (this thread) no-git\n",
        &format!("asked: {}\nKeep working.", asked.id),
        &format!("question {} ({}, one option, or text): Which?\n  option ", asked.id, thread.id),
        &format!("{} needs you: question, ", thread.id),
        "no other thread is reachable; the user can turn communication on ",
    ] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }
    assert!(!said.contains("error: "), "--data-dir changes nothing for an agent:\n{said}");

    let answer = serde_json::json!({
        "threadId": thread.id, "questionId": asked.id, "optionIds": [asked.options[0].id], "text": "as a rose",
    });
    core.ask::<questions::Answer>(answer).await;
    core.hear::<Finished>(|next| next.0.id != turn.id).await;
    assert_eq!(core.last_words(thread.id).await.trim(), "> Which?\n\nRed\nas a rose");
}

#[tokio::test]
async fn the_owner_leads_a_conversation_from_a_terminal() {
    let folder = Folder::new();
    let boite = |words: &[&str]| boite(&folder, words);
    assert!(boite(&["projects"]).unwrap_err().starts_with("error: no core has run on "));
    let mut core = Core::start(&folder).await;

    let added = boite(&["projects", "add", "project", "--name", "Mine"]).unwrap();
    assert!(added.contains("\nname: Mine\n") && added.ends_with("\ngit: no"), "{added}");
    let started = boite(&["thread", "new", "mine", "/ask ready?", "--model", "echo/echo"]).unwrap();
    let id = started.lines().next().unwrap().strip_prefix("thread: ").unwrap().to_string();
    let mut asked = vec![];
    soon("its agent asks", async || {
        asked = core.ask::<questions::List>(serde_json::json!({})).await;
        !asked.is_empty()
    })
    .await;
    let question = asked.remove(0);
    let busy = "error: threadId: a turn is still running; expected an idle conversation family";
    assert_eq!(boite(&["thread", "done", &id]).unwrap_err(), busy);
    let shown = boite(&["thread", "show", &id]).unwrap();
    assert!(shown.contains(&format!("\nquestion {} ({id}, ", question.id)), "{shown}");
    let answer = serde_json::json!({ "threadId": id, "questionId": question.id, "optionIds": [], "text": "yes" });
    core.ask::<questions::Answer>(answer).await;
    core.hear::<Finished>(|_| true).await;

    let title = boite(&["thread", "title", &id, "A", "better", "name"]).unwrap();
    assert_eq!(title, format!("renamed: {id} \"A better name\""));
    let line = format!("{id} idle \"A better name\" project=\"Mine\"");
    assert_eq!(boite(&["threads", "--project", "mine"]).unwrap(), format!("{line} machine=here"));
    let read = boite(&["threads", "read", &id]).unwrap();
    let last = read.strip_prefix("script: /ask ready?\nassistant: ").unwrap();
    assert!(last.contains("yes"), "{last}");
    assert!(boite(&["thread", "show", &id]).unwrap().ends_with(&format!("\nlast answer: {last}")));
    let nobody = "thr_00000000000000000000";
    let missing = format!("error: no thread {nobody}; boite threads lists them");
    assert_eq!(boite(&["thread", "show", nobody]).unwrap_err(), missing);
    assert_eq!(boite(&["thread", "done", &id]).unwrap(), format!("done: {id}"));
    assert_eq!(boite(&["threads"]).unwrap(), "threads: none");
    assert_eq!(
        boite(&["threads", "--archived"]).unwrap(),
        format!("{} machine=here", line.replace("idle", "idle,done"))
    );

    let raw: Value = serde_json::from_str(&boite(&["settings", "--json"]).unwrap()).unwrap();
    assert_eq!(boite(&["settings", "listenOnLan"]).unwrap(), format!("listenOnLan {}", raw["listenOnLan"]));
    assert!(boite(&["contacts"]).unwrap().starts_with("Contacts mochi (only its own thread):"));
    assert!(boite(&["ask", "Which?"]).unwrap_err().contains("--thread"));
    assert!(boite(&["ask", "Which?", "--loud"]).unwrap_err().contains("unknown flag --loud"));
}

#[tokio::test]
async fn an_agent_reads_a_question_of_its_own() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt(thread.id, "/run boite ask Which? Red Blue").await;
    let asked = core.hear::<Asked>(|_| true).await.0;
    core.finished(turn.id).await;

    let mut say = async |command: &str| {
        let turn = core.prompt(thread.id, &format!("/run boite ask {command}")).await;
        core.finished(turn.id).await;
        core.last_words(thread.id).await
    };
    let shown = say(&format!("show {}", asked.id)).await;
    assert!(shown.starts_with(&format!("question {} ({}, ", asked.id, thread.id)), "{shown}");
    assert!(shown.contains(": Which?\n") && shown.contains(": Blue"), "{shown}");
    let unknown = say("show qst_0").await;
    assert!(unknown.contains("no question qst_0 waits in this conversation; boite ask list has"), "{unknown}");
    assert!(say("list").await.contains(": Which?"), "to look at a question asks nothing and closes none");
}

/// What `boite-core` answers a machine with no window, whatever it ends with: its output, and what it says beside it.
pub fn at_the_server(folder: &Folder, words: &[&str], typed: &str) -> (Option<i32>, String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_boite"));
    command.arg("core").args(words).args(["--data-dir", folder.data().to_str().unwrap()]);
    let pipes = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = pipes.spawn().unwrap();
    // One that refuses first reads nothing.
    let _ = child.stdin.take().unwrap().write_all(typed.as_bytes());
    let ran = child.wait_with_output().unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    (ran.status.code(), text(ran.stdout), text(ran.stderr))
}

#[tokio::test]
async fn a_machine_with_no_window_is_led_from_its_terminal() {
    let (here, there) = (Folder::new(), Folder::new());
    let file = here.data().join("core.json");
    let none = format!(
        "boite-core pair: no core has run on {}: {} does not exist. Start the core first.\n",
        here.data().display(),
        file.display()
    );
    assert_eq!(at_the_server(&here, &["pair"], ""), (Some(1), String::new(), none));
    assert!(!here.data().exists(), "asking makes nothing");
    let server = Core::start(&here).await;

    // A link that lets in one other computer of the owner.
    let (code, link, said) = at_the_server(&here, &["pair", "--owner"], "");
    assert!(link.contains("/?grant=") && link.ends_with('\n') && code == Some(0), "{link}{said}");
    assert!(said.starts_with("pairing link for the owner role, good for one use until 20"), "{said}");

    let (_, listed, _) = at_the_server(&here, &["accounts", "--refresh"], "");
    let echo = listed.lines().find(|line| line.starts_with("echo\t")).unwrap();
    assert_eq!(echo.split('\t').count(), 3, "{listed}");
    let (_, listed, _) = at_the_server(&here, &["accounts", "--json"], "");
    assert!(serde_json::from_str::<Vec<Value>>(&listed).unwrap().iter().any(|account| account["providerId"] == "echo"));

    // An invitation never stands where every program of the machine reads it.
    let _other = Core::start(&there).await;
    let alone = (Some(0), "this machine belongs to no group\n".to_string(), String::new());
    assert_eq!(at_the_server(&here, &["group"], ""), alone);
    let nowhere = at_the_server(&here, &["group", "invite"], "").2;
    assert_eq!(nowhere, "boite-core group: This machine belongs to no group.\n");
    let made = at_the_server(&here, &["group", "create", "Home"], "").1;
    assert!(made.starts_with("group Home, 1 machine, 0 devices\n  * "), "{made}");
    let invite = at_the_server(&here, &["group", "invite"], "").1;
    let typed = at_the_server(&there, &["group", "join", invite.trim()], "");
    let refused = "boite-core group: group join takes no argument: give the invitation on its standard input, so it \
                   stays out of the process list\n";
    assert_eq!(typed, (Some(1), String::new(), refused.into()));
    let joined = at_the_server(&there, &["group", "join"], &invite).1;
    assert!(joined.starts_with("group Home, 2 machines, 0 devices\n"), "{joined}");
    assert_eq!(at_the_server(&there, &["group", "leave"], ""), alone);

    // The options may come first, and `boite core` beside the app is started another way.
    #[cfg(unix)]
    for before in [&["core"][..], &["cli", "core"]] {
        let mut app = Command::new(env!("CARGO_BIN_EXE_boite"));
        std::os::unix::process::CommandExt::arg0(&mut app, "boite-core");
        app.args(before).args(["--port", "0", "--data-dir"]).arg(here.data()).args(["group", "status"]);
        let ran = app.output().unwrap();
        assert!(ran.stdout.starts_with(b"group Home, "), "{before:?}: {ran:?}");
    }

    let (_, _, said) = at_the_server(&here, &["tailscale", "of"], "");
    assert_eq!(said, "boite-core tailscale: tailscale takes status, on or off, got of\n");
    let (_, _, said) = at_the_server(&here, &["--replace", "tailscale", "--port", "0", "of"], "");
    assert_eq!(said, "boite-core tailscale: tailscale takes status, on or off, got of\n");
    drop(server);
}
