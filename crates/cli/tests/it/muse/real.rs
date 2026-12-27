//! The real Muse, with a model of ours behind it.

use super::BIN;
use crate::{
    core::{Core, Folder, PIXEL, tools, words, write},
    stage::{Line, Say, Stage, installed},
};
use api::{
    accounts,
    branches::Memory,
    messages::{self, Decision, Part, Role, ToolStatus},
    permissions, questions,
    threads::{self, PermissionMode, Thread},
    turns::{self, TurnStatus},
};
use serde_json::json;
use std::{
    env::{self, consts::EXE_SUFFIX},
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

/// The real Muse in folders of its own, and the model it asks.
struct Set {
    folder: Folder,
    stage: Stage,
    /// What its core has for a `PATH`.
    path: String,
}

impl Set {
    /// Nothing where Muse is not installed: its tests have nothing to say there.
    async fn open(script: impl IntoIterator<Item = Line>) -> Option<Self> {
        let muse = installed("muse")?;
        let (folder, stage) = (Folder::new(), Stage::open(script).await);
        let path = bring(&folder, &muse);
        let config = folder.path().join("home/.config/muse");
        // Muse lists its own models only to who is signed in. In a window this small, it makes room when it is told to.
        let models = ["muse-one", "muse-two"]
            .map(|id| json!({ "model_id": id, "provider_id": "meta", "profile_id": "tbh", "visibility": "visible" }));
        let settings = json!({ "schema_version": 1, "model": "muse-one", "model_catalog": models,
            "endpoint_transport": { "base_url": format!("{}/v1", stage.url), "auth": "bearer" },
            "context_compaction": { "provider_context_limit_tokens": 60_000 } });
        write(&config, "settings.json", settings.to_string());
        // As `muse auth set` leaves it. The core refuses an account without its login.
        let login = json!({ "schema_version": 1, "providers": { "meta": { "api_key": "key" } } });
        write(&config, "auth.json", login.to_string());
        Some(Self { folder, stage, path })
    }

    /// Nothing leaves this machine.
    async fn core(&self) -> Core {
        let env = [("HTTPS_PROXY", "http://127.0.0.1:9".into()), ("PATH", self.path.clone())];
        let core = Core::start_with(&self.folder, env).await;
        core.keep_agents().await;
        core
    }

    /// A conversation in this mode.
    async fn thread(&self, core: &Core, mode: PermissionMode) -> Thread {
        let thread = core.thread_with(&self.folder, "muse").await;
        core.change(thread.id, json!({ "permissionMode": mode })).await;
        thread
    }
}

/// Has the core find the Muse of this machine through the `PATH` it gives: the launcher of Meta with the release that
/// it starts, or a program that is all of it. That one is in a folder named after its release, as where Boite installs
/// it: the core starts a release as it wants to be started.
fn bring(folder: &Folder, muse: &Path) -> String {
    let release = fs::read_to_string(muse.with_file_name(".muse-version"));
    let started = release.map(|release| format!("muse-bin-{}{EXE_SUFFIX}", release.trim()));
    let (bin, beside) = match &started {
        Ok(started) => (folder.path().join(BIN), vec![".muse-version", started]),
        Err(_) => (folder.path().join(release_of(muse)), vec![]),
    };
    fs::create_dir_all(&bin).unwrap();
    for name in beside.into_iter().chain(muse.file_name().and_then(OsStr::to_str)) {
        host::link_file(&muse.with_file_name(name), &bin.join(name)).unwrap();
    }
    let path = env::join_paths([bin].into_iter().chain(env::split_paths(&folder.programs())));
    path.unwrap().into_string().unwrap()
}

/// `Muse Code 1.4.13 (1.4.13-R6996.1)`
fn release_of(muse: &Path) -> String {
    let said = Command::new(muse).arg("--version").output().unwrap().stdout;
    let said = String::from_utf8(said).unwrap();
    said.split(['(', ')']).nth(1).unwrap_or_else(|| panic!("{said}")).into()
}

fn shell(command: &str) -> Say {
    Say::Call("bash", json!({ "command": command, "description": "Try." }))
}

/// Muse asks before it writes there, whatever it may do in the rest of the project.
fn protected(text: &str) -> Say {
    Say::Call("write_file", json!({ "path": ".git/config", "content": text }))
}

#[tokio::test]
async fn a_turn_shows_what_muse_did() {
    let script = [
        vec![Say::Think("Let me look."), Say::Text("I look."), shell("echo out")],
        vec![Say::Text("It says out.")],
        vec![Say::Text("A picture.")],
    ];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = set.thread(&core, PermissionMode::BypassPermissions).await;

    let turn = core.prompt(thread.id, "look").await;
    let used = core.done(turn.id).await.usage.unwrap();
    assert_eq!((used.input_tokens, used.cache_read_tokens, used.output_tokens), (2000, 400, 100));
    let shown = core.parts(thread.id).await;
    let [Part::Thinking(thought), Part::Text(first), Part::Tool(call), Part::Text(last)] = &shown[..] else {
        panic!("{shown:?}")
    };
    assert_eq!((&*thought.text, &*first.text, &*last.text), ("Let me look.", "I look.", "It says out."));
    // On Windows its shell is PowerShell, of which it tells as of any other tool.
    if cfg!(windows) {
        assert_eq!((&*call.name, call.status), ("powershell", ToolStatus::Done));
        assert!(call.output.as_ref().is_some_and(|output| output.contains("out")), "{call:?}");
    } else {
        assert_eq!((&*call.name, call.status, call.exit_code), ("Bash", ToolStatus::Done, Some(0)));
        assert_eq!(call.output.as_deref(), Some("out\n"));
    }
    assert_eq!(core.open(thread.id).await["context"]["tokens"], 1250);

    // The same conversation, in another process.
    core.stop().await;
    let mut core = set.core().await;
    core.subscribe(thread.id).await;
    let image = json!({ "kind": "image", "mimeType": "image/png", "data": PIXEL, "name": null });
    let params = json!({ "threadId": thread.id, "prompt": "and this?", "attachments": [image] });
    let turn = core.ask::<turns::Start>(params).await;
    core.done(turn.id).await;
    let heard = set.stage.heard();
    let told = ["I look.", "It says out.", "and this?", "data:image/png;base64,"];
    assert!(told.iter().all(|it| heard.contains(it)), "{heard}");
    core.stop().await;
}

#[tokio::test]
async fn muse_asks_and_changes_its_ways() {
    let question = json!({ "questions": [{ "id": "pick", "header": "Pick", "question": "Which one?",
        "options": [{ "label": "A", "description": "a" }, { "label": "B", "description": "b" }],
        "selection": { "mode": "single" } }] });
    let script = [
        vec![protected("one\n")],
        vec![protected("two\n")],
        vec![Say::Call("request_user_input", question.clone())],
        vec![Say::Text("As you like.")],
        vec![protected("three\n")],
        vec![Say::Text("Again.")],
        vec![Say::Call("request_user_input", question)],
        vec![Say::Text("On I go.")],
    ];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    core.set(json!({ "asyncQuestions": false })).await;
    let thread = set.thread(&core, PermissionMode::Default).await;
    let config = set.folder.path().join("project/.git/config");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    let turn = core.prompt(thread.id, "ask").await;
    core.decide(Decision::Allow).await;
    core.decide(Decision::Deny).await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    assert_eq!(asked.text, "Pick: Which one?");
    let answer = questions::QuestionAnswer {
        option_ids: vec![asked.options[1].id.clone()],
        ..questions::QuestionAnswer::default()
    };
    core.call::<questions::Answer>(questions::AnswerParams::new(thread.id, asked.id, answer)).await;
    core.done(turn.id).await;
    let calls = tools(core.parts(thread.id).await);
    let calls = calls.iter().map(|call| (&*call.name, call.status)).collect::<Vec<_>>();
    assert_eq!(calls, [("write_file", ToolStatus::Done), ("write_file", ToolStatus::Denied)]);
    assert_eq!(fs::read_to_string(&config).unwrap(), "one\n");

    let process = set.folder.agent();
    let to = PermissionMode::AcceptEdits;
    core.change(thread.id, json!({ "permissionMode": to, "model": "muse-two", "effort": "low" })).await;
    let turn = core.prompt(thread.id, "again").await;
    core.decide(Decision::Allow).await;
    core.done(turn.id).await;
    assert_eq!(fs::read_to_string(&config).unwrap(), "three\n", "a protected file is no edit like another");
    let asked = set.stage.asked().pop().unwrap();
    assert_eq!((&asked["model"], &asked["reasoning"]["effort"]), (&json!("muse-two"), &json!("low")));
    assert_eq!(set.folder.agent(), process, "the process that was there goes on");

    // It takes that nobody answered yet for an answer, and ends its turn with the card open.
    core.set(json!({ "asyncQuestions": true })).await;
    let turn = core.prompt(thread.id, "ask without waiting").await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    core.done(turn.id).await;
    assert_eq!((asked.r#async, &*core.last_words(thread.id).await), (Some(true), "On I go."));
    let heard = set.stage.heard();
    assert!(heard.contains("has not answered yet"), "{heard}");
    core.stop().await;
}

#[tokio::test]
async fn muse_can_be_stopped_and_steered() {
    // Muse can end a turn before it reads what was added to it, which then starts another one.
    let late = Say::Wait(Duration::from_secs(1));
    let script = [
        vec![Say::Text("One "), Say::Hold, Say::Text("two.")],
        vec![shell("until [ -e go ]; do sleep 0.02; done; echo went")],
        vec![Say::Text("Fine.")],
        vec![Say::Text("One "), Say::Hold, late, Say::Text("two.")],
        vec![Say::Text("Hurried.")],
    ];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = set.thread(&core, PermissionMode::BypassPermissions).await;
    let turn = core.prompt(thread.id, "count").await;
    core.writes().await;
    let stopped = set.folder.agent();
    assert_eq!(core.stop_turn(&turn).await.status, TurnStatus::Stopped);

    let turn = core.prompt(thread.id, "wait").await;
    core.hear::<messages::PartChanged>(|part| matches!(part.part.read(), Ok(Part::Tool(_)))).await;
    core.steer(&turn, "by the way").await;
    fs::write(set.folder.path().join("project/go"), "").unwrap();
    core.done(turn.id).await;
    assert!(set.stage.heard().contains("by the way"), "{}", set.stage.heard());
    let process = set.folder.agent();
    assert_ne!(process, stopped, "the one that was stopped went");

    // Nothing is left to do in the turn: Muse starts another, which is the same for whoever waits.
    let turn = core.prompt(thread.id, "count").await;
    core.writes().await;
    core.steer(&turn, "hurry").await;
    set.stage.go_on();
    core.done(turn.id).await;
    let shown = core.messages(thread.id).await.into_iter().skip_while(|said| said.head.turn_id != turn.id);
    let shown = shown.map(|said| words(&said.parts)).collect::<Vec<_>>();
    assert_eq!(shown, ["count", "One ", "hurry", "two.\n\nHurried."]);
    assert!(set.stage.heard().contains("hurry"), "{}", set.stage.heard());
    assert_eq!(set.folder.agent(), process);
    core.stop().await;
}

#[tokio::test]
async fn a_turn_goes_on_when_the_core_does_not() {
    const TEXT: &str = "One two three four five six seven eight nine ten.";
    let script = [vec![protected("one\n")], vec![Say::Text("One two "), Say::Hold, Say::Text(TEXT)]];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = set.thread(&core, PermissionMode::Default).await;
    fs::create_dir_all(set.folder.path().join("project/.git")).unwrap();
    let turn = core.prompt(thread.id, "go").await;
    let asked = core.hear::<permissions::Requested>(|_| true).await.0;
    core.crash().await;

    let mut core = set.core().await;
    core.subscribe(thread.id).await;
    core.allow(asked.id).await;
    core.writes().await;
    core.crash().await;
    set.stage.go_on();

    let mut core = set.core().await;
    assert_eq!(core.finished_since(&turn).await.status, TurnStatus::Done);
    let shown = core.messages(thread.id).await;
    assert_eq!(words(&shown.last().unwrap().parts), format!("One two \n\n{TEXT}"), "every word, once");
    assert_eq!(set.stage.asked().len(), 2, "nothing was asked twice");
    core.stop().await;
}

#[tokio::test]
async fn muse_makes_room() {
    let script = ["Apricot noted.", "Blueberry noted.", "Cherry noted."].map(|text| vec![Say::Text(text)]);
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = set.thread(&core, PermissionMode::Default).await;
    for prompt in ["Buy an apricot", "Buy a blueberry"] {
        let turn = core.prompt(thread.id, prompt).await;
        core.done(turn.id).await;
    }
    let compact = threads::CompactParams { thread_id: thread.id, expected_selection_version: None };
    let turn = core.call::<threads::Compact>(compact).await;
    core.done(turn.id).await;
    let shown = core.parts(thread.id).await;
    assert!(matches!(&shown[..], [Part::Compaction { pre_tokens: Some(_), .. }]), "{shown:?}");
    let turn = core.prompt(thread.id, "Buy a cherry").await;
    core.done(turn.id).await;
    assert!(set.stage.heard().contains("aside"), "what the stage says for a summary: {}", set.stage.heard());
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_goes_back_and_one_it_lost_is_told_again() {
    let script = ["Apricot noted.", "Blueberry noted.", "Cherry noted.", "All noted."];
    let Some(set) = Set::open(script.map(|text| vec![Say::Text(text)])).await else { return };
    let mut core = set.core().await;
    let thread = set.thread(&core, PermissionMode::Default).await;
    for prompt in ["Buy an apricot", "Buy a blueberry"] {
        let turn = core.prompt(thread.id, prompt).await;
        core.done(turn.id).await;
    }
    let prompts = core.said_by(Role::User, thread.id).await;
    assert_eq!(core.rewind(thread.id, prompts[1]).await.session, Memory::Native);
    let turn = core.prompt(thread.id, "Buy a cherry").await;
    core.done(turn.id).await;
    let heard = set.stage.heard();
    assert!(heard.contains("Apricot noted") && heard.contains("Buy a cherry"), "{heard}");
    assert!(!heard.contains("lueberry"), "{heard}");
    core.stop().await;

    set.folder.lose("00000000-0000-7000-8000-000000000000");
    let mut core = set.core().await;
    core.subscribe(thread.id).await;
    let turn = core.prompt(thread.id, "What do I buy?").await;
    core.done(turn.id).await;
    let heard = set.stage.heard();
    assert!(heard.contains("Buy an apricot") && heard.contains("Cherry noted."), "{heard}");
    core.stop().await;
}

#[tokio::test]
async fn a_failure_says_what_muse_says() {
    let script = [vec![Say::Fail(401, "Incorrect API key provided")], vec![Say::Text("Back.")]];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = set.thread(&core, PermissionMode::Default).await;
    let error = core.turn(thread.id, "try").await.error.unwrap();
    assert!(error.ends_with("is signed out. Sign in again, then resume this conversation."), "{error}");
    core.ask::<accounts::Check>(json!({ "accountId": thread.account_id, "refresh": true })).await;
    let turn = core.prompt(thread.id, "try").await;
    core.done(turn.id).await;
    assert_eq!(core.last_words(thread.id).await, "Back.");
    core.stop().await;
}

#[tokio::test]
async fn an_incognito_conversation_is_written_nowhere() {
    let script = ["Nice to meet you.", "You are Ada."].map(|text| vec![Say::Text(text)]);
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = core.incognito("muse").await;
    for prompt in ["My name is Ada", "Who am I?"] {
        assert_eq!(core.turn(thread.id, prompt).await.error, None);
    }
    assert_eq!(set.stage.heard().matches("My name is Ada").count(), 1);
    core.call::<threads::Remove>(threads::ThreadParams { thread_id: thread.id }).await;
    core.stop().await;
    assert_eq!(set.folder.holding("My name is Ada"), [""; 0].map(PathBuf::from));
}
