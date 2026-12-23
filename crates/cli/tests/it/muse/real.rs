//! The real Muse, with a model of ours behind it.

use super::install;
use crate::{
    core::{Core, Folder, PIXEL, tools, words},
    stage::{Line, Say, Stage},
};
use api::{
    branches::Memory,
    messages::{self, Decision, Part, Role, ToolStatus},
    permissions, questions,
    threads::{self, PermissionMode, Thread},
    turns::{self, TurnStatus},
};
use serde_json::json;
use std::{fs, path::PathBuf, time::Duration};

/// The real Muse in folders of its own, and the model it asks.
struct Set {
    folder: Folder,
    stage: Stage,
}

impl Set {
    /// Nothing where Muse is not installed: its tests have nothing to say there.
    async fn open(script: impl IntoIterator<Item = Line>) -> Option<Self> {
        let release = host::locate("muse").and_then(|launcher| {
            let release = fs::read_to_string(launcher.with_file_name(".muse-version")).ok()?.trim().to_string();
            Some((launcher.with_file_name(format!("muse-bin-{release}")), release))
                .filter(|(program, _)| program.is_file())
        });
        let Some((program, release)) = release else {
            eprintln!("skipped: muse is not installed");
            return None;
        };
        let (folder, stage) = (Folder::new(), Stage::open(script).await);
        // The key takes the place of an account, and nothing leaves this machine. In a window this small, Muse makes
        // room when it is told to.
        let limit = "context_compaction.provider_context_limit_tokens=60000";
        let script = format!(
            "export META_API_KEY=key HTTPS_PROXY=http://127.0.0.1:9\nexec '{}' \"$@\" -c {limit}",
            program.display()
        );
        install(&folder, &release, &script);
        let settings = json!({ "schema_version": 1, "model": "muse-one",
            "endpoint_transport": { "base_url": format!("{}/v1", stage.url), "auth": "bearer" } });
        fs::create_dir_all(folder.path().join("home/.config/muse")).unwrap();
        fs::write(folder.path().join("home/.config/muse/settings.json"), settings.to_string()).unwrap();
        Some(Self { folder, stage })
    }

    async fn core(&self) -> Core {
        let core = Core::start(&self.folder).await;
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
    assert_eq!((&*call.name, call.status, call.exit_code), ("Bash", ToolStatus::Done, Some(0)));
    assert_eq!(call.output.as_deref(), Some("out\n"));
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
        vec![Say::Call("request_user_input", question)],
        vec![Say::Text("As you like.")],
        vec![protected("three\n")],
        vec![Say::Text("Again.")],
    ];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = set.thread(&core, PermissionMode::Default).await;
    let config = set.folder.path().join("project/.git/config");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    let turn = core.prompt(thread.id, "ask").await;
    core.decide(Decision::Allow).await;
    core.decide(Decision::Deny).await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    assert_eq!(asked.text, "Which one?");
    let answer = questions::QuestionAnswer { option_ids: vec![asked.options[1].id.clone()], text: None, value: None };
    core.call::<questions::Answer>(questions::AnswerParams { thread_id: thread.id, question_id: asked.id, answer })
        .await;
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
    core.stop().await;
}

#[tokio::test]
async fn muse_can_be_stopped_and_steered() {
    let script = [
        vec![Say::Text("One "), Say::Wait(Duration::from_secs(60)), Say::Text("two.")],
        vec![shell("until [ -e go ]; do sleep 0.02; done; echo went")],
        vec![Say::Text("Fine.")],
        vec![Say::Text("One "), Say::Wait(Duration::from_millis(1500)), Say::Text("two.")],
        vec![Say::Text("Hurried.")],
    ];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = set.thread(&core, PermissionMode::BypassPermissions).await;
    let turn = core.prompt(thread.id, "count").await;
    core.writes().await;
    assert_eq!(core.stop_turn(&turn).await.status, TurnStatus::Stopped);
    let process = set.folder.agent();

    let turn = core.prompt(thread.id, "wait").await;
    core.hear::<messages::PartChanged>(|part| matches!(part.part.read(), Ok(Part::Tool(_)))).await;
    core.steer(&turn, "by the way").await;
    fs::write(set.folder.path().join("project/go"), "").unwrap();
    core.done(turn.id).await;
    assert!(set.stage.heard().contains("by the way"), "{}", set.stage.heard());

    // Nothing is left to do in the turn: Muse starts another, which is the same for whoever waits.
    let turn = core.prompt(thread.id, "count").await;
    core.writes().await;
    core.steer(&turn, "hurry").await;
    core.done(turn.id).await;
    let answer = core.messages(thread.id).await.into_iter().rfind(|said| said.head.role == Role::Assistant).unwrap();
    assert_eq!(words(&answer.parts), "One \n\ntwo.\n\nHurried.");
    assert!(set.stage.heard().contains("hurry"), "{}", set.stage.heard());
    assert_eq!(set.folder.agent(), process);
    core.stop().await;
}

#[tokio::test]
async fn a_turn_goes_on_when_the_core_does_not() {
    const TEXT: &str = "One two three four five six seven eight nine ten.";
    let script = [
        vec![protected("one\n")],
        vec![Say::Text("One two "), Say::Wait(Duration::from_millis(1500)), Say::Text(TEXT)],
    ];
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

    let mut core = set.core().await;
    core.subscribe(thread.id).await;
    core.done(turn.id).await;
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
