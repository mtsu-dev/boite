//! The real Codex, with a model of ours behind it.

use crate::{
    core::{Core, Folder, PIXEL, soon, tools, words},
    mochis,
    mochis_passes::{apart, run},
    providers::describe,
    stage::{Line, Say, Stage, installed},
    titles,
};
use api::{
    branches::Memory,
    messages::{self, Decision, Part, Role, ToolStatus},
    permissions, providers, questions, routines,
    threads::{self, PermissionMode, Thread},
    turns::{self, TurnStatus},
};
use serde_json::{Value, json};
use std::{env, fs, path::PathBuf};

const SHIPPED: &str = include_str!("../../../../packages/core/src/providers/shipped/codex.json");

/// Codex in folders of its own, and the model it asks.
pub struct Set {
    pub folder: Folder,
    pub stage: Stage,
}

impl Set {
    /// Nothing where Codex is not installed: its tests have nothing to say there.
    pub async fn open(script: impl IntoIterator<Item = Line>) -> Option<Self> {
        let codex = installed("codex")?;
        let (folder, stage) = (Folder::new(), Stage::open(script).await);
        folder.brings(&codex);
        let config = format!(
            r#"
            model = "gpt-stage"
            model_provider = "stage"
            features.default_mode_request_user_input = true
            [model_providers.stage]
            name = "stage"
            base_url = "{}/v1"
            wire_api = "responses"
            env_key = "STAGE_KEY"
            request_max_retries = 0
            stream_max_retries = 0
            "#,
            stage.url
        );
        ["codex", "tmp"].iter().for_each(|name| fs::create_dir_all(folder.path().join(name)).unwrap());
        fs::write(folder.path().join("codex/config.toml"), config).unwrap();
        // The core refuses an account without its login.
        fs::write(folder.path().join("codex/auth.json"), "{}").unwrap();
        Some(Self { folder, stage })
    }

    /// What its core is started with.
    pub fn env(&self) -> impl Iterator<Item = (&'static str, String)> {
        let path = |name: &str| self.folder.path().join(name).to_string_lossy().into_owned();
        // Codex does not want its home in the folder for temporary files.
        let env = [("CODEX_HOME", path("codex")), ("HOME", path("")), ("TMPDIR", path("tmp"))];
        env.into_iter().chain([("STAGE_KEY", "key".into())])
    }

    pub async fn core(&self) -> Core {
        let core = Core::start_with(&self.folder, self.env()).await;
        core.keep_agents().await;
        core
    }
}

fn shell(command: &str) -> Say {
    Say::Call("exec_command", json!({ "cmd": command }))
}

/// A command that the sandbox would not let through.
fn free_shell(command: &str) -> Say {
    let ask = json!({ "cmd": command, "sandbox_permissions": "require_escalated", "justification": "May I?" });
    Say::Call("exec_command", ask)
}

/// A newer model is given its tools elsewhere, and the stage would take its requests for some on the side.
const OLDER: &str = "gpt-5.5";

/// A conversation that runs whatever it wants.
pub async fn free_thread(core: &Core, folder: &Folder) -> Thread {
    let thread = core.thread_with(folder, "codex").await;
    core.change(thread.id, json!({ "permissionMode": "bypassPermissions" })).await;
    thread
}

#[tokio::test]
async fn a_turn_shows_what_codex_did() {
    let script = [
        vec![Say::Think("Let me look."), Say::Text("I look."), shell("echo out")],
        vec![Say::Text("It says out.")],
        vec![Say::Text("A picture.")],
    ];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = free_thread(&core, &set.folder).await;

    let turn = core.prompt(thread.id, "look").await;
    let used = core.done(turn.id).await.usage.unwrap();
    assert_eq!((used.input_tokens, used.cache_read_tokens, used.output_tokens), (2000, 400, 100));
    let shown = core.parts(thread.id).await;
    let [Part::Thinking(thought), Part::Text(first), Part::Tool(call), Part::Text(last)] = &shown[..] else {
        panic!("{shown:?}")
    };
    assert_eq!((&*thought.text, &*first.text, &*last.text), ("Let me look.", "I look.", "It says out."));
    assert_eq!((&*call.name, call.status, call.exit_code), ("Bash", ToolStatus::Done, Some(0)));
    assert_eq!(call.output.as_deref().map(str::trim_end), Some("out"));
    let context = &core.open(thread.id).await["context"];
    assert_eq!(context["tokens"], 1250);
    assert_eq!(context["breakdown"], json!({ "input": 1000, "cache": 200, "output": 50 }), "what a cold cache costs");
    let tools = set.stage.asked()[0]["tools"].to_string();
    assert!(tools.contains("exec_command") && !tools.contains("multi_agent"), "subagents are of Boite: {tools}");

    // The same conversation, in another process.
    core.stop().await;
    let mut core = set.core().await;
    core.subscribe(thread.id).await;
    let image = json!({ "kind": "image", "mimeType": "image/png", "data": PIXEL, "name": null });
    let params = json!({ "threadId": thread.id, "prompt": "and this?", "attachments": [image] });
    let turn = core.ask::<turns::Start>(params).await;
    core.done(turn.id).await;
    let heard = set.stage.heard();
    assert!(
        ["I look.", "It says out.", "and this?", "data:image/png;base64,"].iter().all(|it| heard.contains(it)),
        "{heard}"
    );
    core.stop().await;
}

#[tokio::test]
async fn codex_edits_asks_and_changes_its_ways() {
    let question = json!({ "questions": [{ "id": "pick", "header": "Pick", "question": "Which one?",
        "options": [{ "label": "A", "description": "a" }, { "label": "B", "description": "b" }] }] });
    let script = [
        vec![shell("apply_patch <<'EOF'\n*** Begin Patch\n*** Add File: a.txt\n+one\n*** End Patch\nEOF")],
        vec![Say::Text("Written.")],
        vec![free_shell("echo yes")],
        vec![free_shell("echo no")],
        vec![Say::Call("request_user_input", question)],
        vec![Say::Text("As you like.")],
    ];
    let Some(set) = Set::open(script).await else { return };
    let mut own: Value = serde_json::from_str(SHIPPED).unwrap();
    let effort = json!({ "default": "high", "levels": [{ "id": "high", "label": "High" }] });
    let more = json!({ "id": "other", "name": "Other", "effort": effort });
    own["id"] = "own".into();
    own["models"].as_array_mut().unwrap().push(more);
    describe(&set.folder, "own", own["profiles"][env::consts::OS]["executable"].clone(), own);
    let mut core = set.core().await;
    let thread = core.thread_with(&set.folder, "own").await;
    core.change(thread.id, json!({ "permissionMode": "bypassPermissions" })).await;
    let turn = core.prompt(thread.id, "write").await;
    core.done(turn.id).await;
    let [edit] = &tools(core.parts(thread.id).await)[..] else { panic!("one card") };
    assert_eq!((&*edit.name, edit.status), ("ApplyPatch", ToolStatus::Done));
    assert_eq!(edit.input["changes"][0]["diff"], "one\n");
    assert_eq!(fs::read_to_string(set.folder.path().join("project/a.txt")).unwrap(), "one\n");

    let process = set.folder.agent();
    let to = PermissionMode::Default;
    let probe = json!({ "providerId": "own", "accountId": thread.account_id });
    let listed = core.ask::<providers::Probe>(probe).await.models.read().unwrap();
    assert_eq!((&*listed[0].name, listed[0].default), ("Codex default", false));
    core.change(thread.id, json!({ "permissionMode": to, "model": "other", "effort": "high" })).await;
    let turn = core.prompt(thread.id, "ask").await;
    core.decide(Decision::Allow).await;
    core.decide(Decision::Deny).await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    assert_eq!(asked.text, "Pick: Which one?");
    let option_ids = vec![asked.options[1].id.clone()];
    let answer = questions::QuestionAnswer { option_ids, ..questions::QuestionAnswer::default() };
    core.call::<questions::Answer>(questions::AnswerParams::new(thread.id, asked.id, answer)).await;
    core.done(turn.id).await;
    let calls = tools(core.parts(thread.id).await);
    let calls = calls.iter().map(|call| (call.status, call.output.as_deref().map(str::trim_end))).collect::<Vec<_>>();
    assert_eq!(calls[0], (ToolStatus::Done, Some("yes")));
    assert_eq!(calls[1].0, ToolStatus::Denied);
    assert!(set.stage.heard().contains(r#"{\"answers\":[\"B\"]}"#), "{}", set.stage.heard());
    let asked = set.stage.asked().pop().unwrap();
    assert_eq!((&asked["model"], &asked["reasoning"]["effort"]), (&json!("other"), &json!("high")));
    assert_eq!(set.folder.agent(), process, "the process that was there goes on");
    core.stop().await;
}

#[tokio::test]
async fn codex_can_be_stopped_and_steered() {
    // Codex has the shell of the system run it.
    const WAIT: &str = if cfg!(windows) {
        "while (!(Test-Path go)) { Start-Sleep -Milliseconds 20 }; echo went"
    } else {
        "until [ -e go ]; do sleep 0.02; done; echo went"
    };
    let script = [
        vec![Say::Call("exec_command", json!({ "cmd": WAIT, "yield_time_ms": 250 }))],
        vec![Say::Text("One "), Say::Hold, Say::Text("two.")],
        vec![shell(WAIT)],
        vec![Say::Text("Fine.")],
    ];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = free_thread(&core, &set.folder).await;
    let turn = core.prompt(thread.id, "count").await;
    core.writes().await;
    let params = turns::StopParams { thread_id: thread.id, expected_turn_id: Some(turn.id) };
    core.call::<turns::Stop>(params).await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Stopped);
    let left = tools(core.parts(thread.id).await);
    assert_eq!(left[0].status, ToolStatus::Done, "a command left running is no failure");
    let process = set.folder.agent();

    let turn = core.prompt(thread.id, "wait").await;
    core.hear::<messages::PartChanged>(|part| matches!(part.part.read(), Ok(Part::Tool(_)))).await;
    core.steer(&turn, "hurry").await;
    fs::write(set.folder.path().join("project/go"), "").unwrap();
    core.done(turn.id).await;
    assert!(set.stage.heard().contains("hurry"), "{}", set.stage.heard());
    assert_eq!(set.folder.agent(), process);
    core.stop().await;
}

/// Codex takes nothing while it makes room.
#[tokio::test]
async fn what_codex_did_not_take_is_the_next_turn() {
    let script = [vec![Say::Text("Fine.")], vec![Say::Text("Hurried.")]];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = free_thread(&core, &set.folder).await;
    let turn = core.prompt(thread.id, "go").await;
    core.done(turn.id).await;
    let compact = threads::CompactParams { thread_id: thread.id, expected_selection_version: None };
    let turn = core.call::<threads::Compact>(compact).await;
    core.steer(&turn, "hurry").await;
    core.done(turn.id).await;
    let next = core.hear::<turns::Started>(|turns::Started(next)| next.id != turn.id).await.0;
    core.done(next.id).await;
    assert_eq!(core.last_words(thread.id).await, "Hurried.");
    assert!(set.stage.heard().contains("hurry"), "{}", set.stage.heard());
    core.stop().await;
}

#[tokio::test]
async fn codex_makes_room_in_a_copy_when_nobody_waits() {
    let script = [vec![Say::Text("Fine.")], vec![Say::Text("They asked for violet.")], vec![Say::Text("Went on.")]];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let rule =
        |moments: Value| json!({ "autoCompact": { "tokens": null, "moments": moments }, "backgroundCompaction": true });
    core.set(rule(json!(["turn-end"]))).await;
    let thread = core.thread_with(&set.folder, "codex").await.id;
    core.turn(thread, "go").await;
    let before = core.row(thread).await;
    soon("it goes on in the copy", async || core.row(thread).await.session_id != before.session_id).await;
    core.set(rule(json!([]))).await;
    assert_eq!(core.answer(thread, "go on").await, "Went on.");
    let asked = set.stage.asked();
    assert!(asked.len() == 3 && asked[2].to_string().contains("They asked for violet."), "{}", set.stage.heard());
    let turns = core.open(thread).await["turns"].take();
    assert!(turns.as_array().unwrap().iter().all(|turn| turn["execution"]["operation"].is_null()), "{turns}");
    core.stop().await;
}

#[tokio::test]
async fn a_turn_goes_on_when_the_core_does_not() {
    const TEXT: &str = "One two three four five six seven eight nine ten.";
    let script = [vec![free_shell("echo yes")], vec![Say::Text("One two "), Say::Hold, Say::Text(TEXT)]];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = core.thread_with(&set.folder, "codex").await;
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
    let calls = tools(core.parts(thread.id).await);
    let said = calls.iter().map(|call| call.output.as_deref().map(str::trim_end));
    assert_eq!(said.collect::<Vec<_>>(), [Some("yes")]);
    assert_eq!(set.stage.asked().len(), 2, "nothing was asked twice");
    core.stop().await;
}

#[tokio::test]
async fn a_failure_says_what_codex_says() {
    let script = [
        vec![Say::Fail(429, "Slow down")],
        vec![Say::Fail(500, "Oops")],
        vec![Say::Text("Back.")],
        vec![Say::Fail(401, "Incorrect API key provided")],
    ];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = core.thread_with(&set.folder, "codex").await;
    for says in ["429 Too Many Requests", "high demand"] {
        let turn = core.prompt(thread.id, "try").await;
        let turn = core.given_up(&turn).await;
        assert_eq!(turn.status, TurnStatus::Error);
        assert!(turn.error.as_ref().is_some_and(|error| error.contains(says)), "{:?}", turn.error);
    }
    let turn = core.prompt(thread.id, "try").await;
    core.done(turn.id).await;
    assert_eq!(core.last_words(thread.id).await, "Back.");
    let error = core.turn(thread.id, "try").await.error.unwrap();
    assert!(error.ends_with("is signed out. Sign in again, then resume this conversation."), "{error}");
    let refused = core.refused::<turns::Start>(json!({ "threadId": thread.id, "prompt": "try" })).await;
    assert!(refused.message.ends_with("is not logged in"), "{refused:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_it_lost_is_told_to_it_again() {
    let script = ["Nice to meet you.", "You are Ada."].map(|text| vec![Say::Text(text)]);
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = core.thread_with(&set.folder, "codex").await;
    core.turn(thread.id, "My name is Ada").await;
    core.stop().await;
    set.folder.lose("00000000-0000-7000-8000-000000000000");

    let mut core = set.core().await;
    core.subscribe(thread.id).await;
    let turn = core.turn(thread.id, "Who am I?").await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    let heard = set.stage.heard();
    assert!(heard.contains("My name is Ada") && heard.contains("Nice to meet you."), "{heard}");
    core.stop().await;
}

#[tokio::test]
async fn an_incognito_conversation_is_written_nowhere() {
    let script = ["Nice to meet you.", "You are Ada."].map(|text| vec![Say::Text(text)]);
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = core.incognito("codex").await;
    for prompt in ["My name is Ada", "Who am I?"] {
        assert_eq!(core.turn(thread.id, prompt).await.error, None);
    }
    assert_eq!(set.stage.heard().matches("My name is Ada").count(), 1);
    core.call::<threads::Remove>(threads::ThreadParams { thread_id: thread.id }).await;
    core.stop().await;
    assert_eq!(set.folder.holding("My name is Ada"), [""; 0].map(PathBuf::from));
}

#[tokio::test]
async fn a_prompt_said_anew_goes_to_the_session_as_it_was() {
    let script = ["Apricot noted.", "Blueberry noted.", "Cherry noted."].map(|text| vec![Say::Text(text)]);
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = core.thread_with(&set.folder, "codex").await;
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
}

#[tokio::test]
async fn a_title_is_asked_for_without_tools_and_leaves_nothing() {
    let Some(set) = Set::open([vec![Say::Text("Done.")]]).await else { return };
    let mut core = set.core().await;
    let thread = core.thread_with(&set.folder, "codex").await;
    core.turn(thread.id, "Fix the login").await;
    // What the stage says to a request that brings no tool.
    let named = titles::named(&mut core, 2).await;
    let asked: Vec<_> = set.stage.asked().iter().map(|asked| asked["tools"].clone()).skip(1).collect();
    assert_eq!((&*named.title, asked), ("aside", vec![]));
    let sessions = titles::files(&set.folder.path().join("codex/sessions"), "jsonl");
    assert_eq!(sessions.len(), 1, "{sessions:?}");
    core.stop().await;
}

/// The hook of a person says `hook-word`, and the page of their project `page-word`.
fn set_up(set: &Set) {
    // Codex names it by its whole path, as the system writes it.
    let hooks = set.folder.path().join("codex").join("hooks.json");
    let says = json!({ "type": "command", "command": "echo hook-word" });
    fs::write(&hooks, json!({ "hooks": { "UserPromptSubmit": [{ "hooks": [says] }] } }).to_string()).unwrap();
    // Codex runs none that its person did not trust, by what it is.
    let trust = format!(
        r#"
        [hooks.state.{}]
        trusted_hash = "sha256:24db06f847553d38fe233846826551ce7fa9a50c384fcb59855b04ab9a0eda7a"
        "#,
        json!(format!("{}:user_prompt_submit:0:0", host::real(&hooks).unwrap().display()))
    );
    let config = set.folder.path().join("codex/config.toml");
    let had = fs::read_to_string(&config).unwrap();
    fs::write(config, had + &trust).unwrap();
    // It reads the pages from the root of the repository down.
    fs::create_dir(set.folder.path().join(".git")).unwrap();
    fs::write(set.folder.path().join("AGENTS.md"), "page-word").unwrap();
}

#[tokio::test]
async fn a_mochi_goes_without_the_hooks_and_the_pages_of_its_person() {
    let Some(set) = Set::open([]).await else { return };
    set_up(&set);
    let mut core = set.core().await;
    let own = core.thread_with(&set.folder, "codex").await;
    let own = core.change(own.id, json!({ "model": OLDER })).await;
    let turn = core.prompt(own.id, "Hello").await;
    core.done(turn.id).await;

    let (id, thread) = mochis::born_beside(&mut core, &own, "Pixel").await;
    let tray = apart(&core, id, "Look at the tray.").await;
    core.ask::<routines::Run>(run(&tray, "one")).await;
    mochis::woken(&mut core, thread, turns::Operation::Event).await;
    let asked: Vec<_> = set.stage.asked().iter().map(ToString::to_string).collect();
    let heard = |request: &String| ["hook-word", "page-word"].map(|word| request.contains(word));
    assert_eq!(heard(&asked[0]), [true; 2], "a conversation of the person's own hears both");
    assert!(asked.iter().any(|request| request.contains("Look at the tray.")), "{asked:?}");
    assert_eq!(asked[1..].iter().find(|request| heard(request) != [false; 2]), None);
    core.stop().await;
}
