//! The real Codex, with a model of ours behind it.

use crate::{
    core::{Core, Folder, words},
    mochis,
    mochis_passes::{apart, run},
    stage::{Line, Say, Stage},
    titles,
    workspace::ask,
};
use api::{
    ThreadId, TurnId,
    branches::Memory,
    messages::{self, Decision, Part, Role, Tool, ToolStatus},
    permissions, questions, routines, settings,
    threads::{self, PermissionMode, Thread},
    turns::{self, Turn, TurnStatus},
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf, time::Duration};

/// Codex in folders of its own, and the model it asks.
pub struct Set {
    pub folder: Folder,
    pub stage: Stage,
}

impl Set {
    /// Nothing where Codex is not installed: its tests have nothing to say there.
    pub async fn open(script: impl IntoIterator<Item = Line>) -> Option<Self> {
        if host::locate("codex").is_none() {
            eprintln!("skipped: codex is not installed");
            return None;
        }
        let (folder, stage) = (Folder::new(), Stage::open(script).await);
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
        fs::create_dir_all(folder.path().join("codex")).unwrap();
        fs::create_dir_all(folder.path().join("tmp")).unwrap();
        fs::write(folder.path().join("codex/config.toml"), config).unwrap();
        Some(Self { folder, stage })
    }

    pub async fn core(&self) -> Core {
        let path = |name: &str| self.folder.path().join(name).to_string_lossy().into_owned();
        // Codex does not want its home in the folder for temporary files.
        let env = [("CODEX_HOME", path("codex")), ("HOME", path("")), ("TMPDIR", path("tmp"))];
        let core = Core::start_with(&self.folder, env.into_iter().chain([("STAGE_KEY", "key".into())])).await;
        let ready = json!({ "warmProcessMinutes": 5 });
        core.call::<settings::Set>(serde_json::from_value(ready).unwrap()).await;
        core
    }

    /// The process that has the conversation, as the journal knows it.
    fn process(&self) -> Value {
        let run = self.folder.journal().query_row("SELECT data FROM runs", (), |row| row.get::<_, String>(0)).unwrap();
        serde_json::from_str::<Value>(&run).unwrap()["child"].clone()
    }

    /// What the model was sent last.
    fn heard(&self) -> String {
        self.stage.asked().last().unwrap()["input"].to_string()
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

async fn change(core: &Core, thread: ThreadId, change: Value) -> Thread {
    let mut params = change;
    params["threadId"] = json!(thread);
    core.call::<threads::Update>(serde_json::from_value(params).unwrap()).await.read().unwrap()
}

/// A conversation that runs whatever it wants.
pub async fn free_thread(core: &Core, folder: &Folder) -> Thread {
    let thread = core.thread_with(folder, "codex").await;
    change(core, thread.id, json!({ "permissionMode": "bypassPermissions" })).await;
    thread
}

async fn parts(core: &Core, thread: ThreadId) -> Vec<Part> {
    let messages = core.messages(thread).await;
    messages.last().unwrap().parts.iter().map(|part| part.read().unwrap()).collect()
}

fn tools(parts: Vec<Part>) -> Vec<Tool> {
    let tool = |part| if let Part::Tool(tool) = part { Some(tool) } else { None };
    parts.into_iter().filter_map(tool).collect()
}

async fn done(core: &mut Core, turn: TurnId) -> Turn {
    let turn = core.finished(turn).await;
    assert_eq!((turn.status, turn.error.as_deref()), (TurnStatus::Done, None));
    turn
}

/// Codex has begun to write.
async fn writes(core: &mut Core) {
    core.hear::<messages::PartChanged>(|part| matches!(part.part.read(), Ok(Part::Text(_)))).await;
}

async fn decide(core: &mut Core, decision: Decision) {
    let asked = core.hear::<permissions::Requested>(|_| true).await.0;
    core.call::<permissions::Answer>(permissions::AnswerParams { request_id: asked.id, decision, always: false }).await;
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
    let used = done(&mut core, turn.id).await.usage.unwrap();
    assert_eq!((used.input_tokens, used.cache_read_tokens, used.output_tokens), (2000, 400, 100));
    let shown = parts(&core, thread.id).await;
    let [Part::Thinking(thought), Part::Text(first), Part::Tool(call), Part::Text(last)] = &shown[..] else {
        panic!("{shown:?}")
    };
    assert_eq!((&*thought.text, &*first.text, &*last.text), ("Let me look.", "I look.", "It says out."));
    assert_eq!((&*call.name, call.status, call.exit_code), ("Bash", ToolStatus::Done, Some(0)));
    assert_eq!(call.output.as_deref(), Some("out\n"));
    assert_eq!(core.open(thread.id).await["context"]["tokens"], 1250);
    let tools = set.stage.asked()[0]["tools"].to_string();
    assert!(tools.contains("exec_command") && !tools.contains("multi_agent"), "subagents are of Boite: {tools}");

    // The same conversation, in another process.
    core.stop().await;
    let mut core = set.core().await;
    core.call::<threads::Subscribe>(threads::ThreadParams { thread_id: thread.id }).await;
    let image = json!({ "kind": "image", "mimeType": "image/png", "data": PIXEL, "name": null });
    let params = json!({ "threadId": thread.id, "prompt": "and this?", "attachments": [image] });
    let turn = core.call::<turns::Start>(serde_json::from_value(params).unwrap()).await;
    done(&mut core, turn.id).await;
    let heard = set.heard();
    assert!(
        ["I look.", "out\\n", "It says out.", "and this?", "data:image/png;base64,"]
            .iter()
            .all(|it| heard.contains(it)),
        "{heard}"
    );
    core.stop().await;
}

const PIXEL: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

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
    let mut core = set.core().await;
    let thread = free_thread(&core, &set.folder).await;
    let turn = core.prompt(thread.id, "write").await;
    done(&mut core, turn.id).await;
    let [edit] = &tools(parts(&core, thread.id).await)[..] else { panic!("one card") };
    assert_eq!((&*edit.name, edit.status), ("ApplyPatch", ToolStatus::Done));
    assert_eq!(edit.input["changes"][0]["diff"], "one\n");
    assert_eq!(fs::read_to_string(set.folder.path().join("project/a.txt")).unwrap(), "one\n");

    let process = set.process();
    let to = PermissionMode::Default;
    change(&core, thread.id, json!({ "permissionMode": to, "model": "other-model", "effort": "high" })).await;
    let turn = core.prompt(thread.id, "ask").await;
    decide(&mut core, Decision::Allow).await;
    decide(&mut core, Decision::Deny).await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    assert_eq!(asked.text, "Which one?");
    let answer = questions::QuestionAnswer { option_ids: vec![asked.options[1].id.clone()], text: None, value: None };
    core.call::<questions::Answer>(questions::AnswerParams { thread_id: thread.id, question_id: asked.id, answer })
        .await;
    done(&mut core, turn.id).await;
    let calls = tools(parts(&core, thread.id).await);
    let calls = calls.iter().map(|call| (call.status, call.output.as_deref())).collect::<Vec<_>>();
    assert_eq!(calls[0], (ToolStatus::Done, Some("yes\n")));
    assert_eq!(calls[1].0, ToolStatus::Denied);
    assert!(set.heard().contains(r#"{\"answers\":[\"B\"]}"#), "{}", set.heard());
    let asked = set.stage.asked().pop().unwrap();
    assert_eq!((&asked["model"], &asked["reasoning"]["effort"]), (&json!("other-model"), &json!("high")));
    assert_eq!(set.process(), process, "the process that was there goes on");
    core.stop().await;
}

#[tokio::test]
async fn codex_can_be_stopped_and_steered() {
    const WAIT: &str = "until [ -e go ]; do sleep 0.02; done; echo went";
    let script = [
        vec![Say::Call("exec_command", json!({ "cmd": WAIT, "yield_time_ms": 250 }))],
        vec![Say::Text("One "), Say::Wait(Duration::from_secs(60)), Say::Text("two.")],
        vec![shell(WAIT)],
        vec![Say::Text("Fine.")],
    ];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = free_thread(&core, &set.folder).await;
    let turn = core.prompt(thread.id, "count").await;
    writes(&mut core).await;
    let params = turns::StopParams { thread_id: thread.id, expected_turn_id: Some(turn.id) };
    core.call::<turns::Stop>(params).await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Stopped);
    let left = tools(parts(&core, thread.id).await);
    assert_eq!(left[0].status, ToolStatus::Done, "a command left running is no failure");
    let process = set.process();

    let turn = core.prompt(thread.id, "wait").await;
    core.hear::<messages::PartChanged>(|part| matches!(part.part.read(), Ok(Part::Tool(_)))).await;
    let steer = json!({ "threadId": thread.id, "turnId": turn.id, "prompt": "hurry", "clientRequestId": "1" });
    assert!(core.call::<turns::Steer>(serde_json::from_value(steer).unwrap()).await.accepted);
    fs::write(set.folder.path().join("project/go"), "").unwrap();
    done(&mut core, turn.id).await;
    assert!(set.heard().contains("hurry"), "{}", set.heard());
    assert_eq!(set.process(), process);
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
    done(&mut core, turn.id).await;
    let compact = threads::CompactParams { thread_id: thread.id, expected_selection_version: None };
    let turn = core.call::<threads::Compact>(compact).await;
    let steer = json!({ "threadId": thread.id, "turnId": turn.id, "prompt": "hurry", "clientRequestId": "1" });
    assert!(core.call::<turns::Steer>(serde_json::from_value(steer).unwrap()).await.accepted);
    done(&mut core, turn.id).await;
    let next = core.hear::<turns::Started>(|turns::Started(next)| next.id != turn.id).await.0;
    done(&mut core, next.id).await;
    assert_eq!(core.last_words(thread.id).await, "Hurried.");
    assert!(set.heard().contains("hurry"), "{}", set.heard());
    core.stop().await;
}

#[tokio::test]
async fn a_turn_goes_on_when_the_core_does_not() {
    const TEXT: &str = "One two three four five six seven eight nine ten.";
    let script = [
        vec![free_shell("echo yes")],
        vec![Say::Text("One two "), Say::Wait(Duration::from_millis(1500)), Say::Text(TEXT)],
    ];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = core.thread_with(&set.folder, "codex").await;
    let turn = core.prompt(thread.id, "go").await;
    let asked = core.hear::<permissions::Requested>(|_| true).await.0;
    core.crash().await;

    let mut core = set.core().await;
    core.call::<threads::Subscribe>(threads::ThreadParams { thread_id: thread.id }).await;
    let answer = permissions::AnswerParams { request_id: asked.id, decision: Decision::Allow, always: false };
    core.call::<permissions::Answer>(answer).await;
    writes(&mut core).await;
    core.crash().await;

    let mut core = set.core().await;
    core.call::<threads::Subscribe>(threads::ThreadParams { thread_id: thread.id }).await;
    done(&mut core, turn.id).await;
    let shown = core.messages(thread.id).await;
    assert_eq!(words(&shown.last().unwrap().parts), format!("One two \n\n{TEXT}"), "every word, once");
    let calls = tools(parts(&core, thread.id).await);
    assert_eq!(calls.iter().map(|call| call.output.as_deref()).collect::<Vec<_>>(), [Some("yes\n")]);
    assert_eq!(set.stage.asked().len(), 2, "nothing was asked twice");
    core.stop().await;
}

#[tokio::test]
async fn a_failure_says_what_codex_says() {
    let script = [
        vec![Say::Fail(401, "Incorrect API key provided")],
        vec![Say::Fail(429, "Slow down")],
        vec![Say::Fail(500, "Oops")],
        vec![Say::Text("Back.")],
    ];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = core.thread_with(&set.folder, "codex").await;
    let turn = core.prompt(thread.id, "try").await;
    let error = core.finished(turn.id).await.error.unwrap();
    assert!(error.ends_with("is signed out. Sign in again, then resume this conversation."), "{error}");
    for says in ["429 Too Many Requests", "high demand"] {
        let turn = core.prompt(thread.id, "try").await;
        let turn = core.given_up(&turn).await;
        assert_eq!(turn.status, TurnStatus::Error);
        assert!(turn.error.as_ref().is_some_and(|error| error.contains(says)), "{:?}", turn.error);
    }
    let turn = core.prompt(thread.id, "try").await;
    done(&mut core, turn.id).await;
    assert_eq!(core.last_words(thread.id).await, "Back.");
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_it_lost_is_told_to_it_again() {
    let script = ["Nice to meet you.", "You are Ada."].map(|text| vec![Say::Text(text)]);
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = core.thread_with(&set.folder, "codex").await;
    let turn = core.prompt(thread.id, "My name is Ada").await;
    core.finished(turn.id).await;
    core.stop().await;
    set.folder.lose("00000000-0000-7000-8000-000000000000");

    let mut core = set.core().await;
    core.call::<threads::Subscribe>(threads::ThreadParams { thread_id: thread.id }).await;
    let turn = core.prompt(thread.id, "Who am I?").await;
    let turn = core.finished(turn.id).await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    let heard = set.heard();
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
        let turn = core.prompt(thread.id, prompt).await;
        assert_eq!(core.finished(turn.id).await.error, None);
    }
    assert_eq!(set.heard().matches("My name is Ada").count(), 1);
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
        done(&mut core, turn.id).await;
    }
    let prompts = core.said_by(Role::User, thread.id).await;
    assert_eq!(core.rewind(thread.id, prompts[1]).await.session, Memory::Native);
    let turn = core.prompt(thread.id, "Buy a cherry").await;
    done(&mut core, turn.id).await;
    let heard = set.heard();
    assert!(heard.contains("Apricot noted") && heard.contains("Buy a cherry"), "{heard}");
    assert!(!heard.contains("lueberry"), "{heard}");
    core.stop().await;
}

#[tokio::test]
async fn a_title_is_asked_for_without_tools_and_leaves_nothing() {
    let Some(set) = Set::open([vec![Say::Text("Done.")]]).await else { return };
    let mut core = set.core().await;
    let thread = core.thread_with(&set.folder, "codex").await;
    let turn = core.prompt(thread.id, "Fix the login").await;
    core.finished(turn.id).await;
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
    let hooks = set.folder.path().join("codex/hooks.json");
    let says = json!({ "type": "command", "command": "echo hook-word" });
    fs::write(&hooks, json!({ "hooks": { "UserPromptSubmit": [{ "hooks": [says] }] } }).to_string()).unwrap();
    // Codex runs none that its person did not trust, by what it is.
    let trust = format!(
        r#"
        [hooks.state."{}:user_prompt_submit:0:0"]
        trusted_hash = "sha256:24db06f847553d38fe233846826551ce7fa9a50c384fcb59855b04ab9a0eda7a"
        "#,
        hooks.display()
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
    // A newer model is given its tools elsewhere, and the stage would take its requests for some on the side.
    let own = change(&core, own.id, json!({ "model": "gpt-5.5" })).await;
    let turn = core.prompt(own.id, "Hello").await;
    done(&mut core, turn.id).await;

    let (id, thread) = mochis::born_beside(&mut core, &own, "Pixel").await;
    let tray = apart(&core, id, "Look at the tray.").await;
    ask::<routines::Run>(&core, run(&tray, "one")).await;
    mochis::woken(&mut core, thread, turns::Operation::Event).await;
    let asked: Vec<_> = set.stage.asked().iter().map(ToString::to_string).collect();
    let heard = |request: &String| ["hook-word", "page-word"].map(|word| request.contains(word));
    assert_eq!(heard(&asked[0]), [true; 2], "a conversation of the person's own hears both");
    assert!(asked.iter().any(|request| request.contains("Look at the tray.")), "{asked:?}");
    assert_eq!(asked[1..].iter().find(|request| heard(request) != [false; 2]), None);
    core.stop().await;
}
