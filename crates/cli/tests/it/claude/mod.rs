//! Claude Code, the real program, with a model that says what each test wrote.
//!
//! It has a login of its own in the test's folder, made up, and speaks to the [`Stage`] alone. Where `claude` is not
//! installed, the tests pass and say so.

use crate::{
    core::{Core, Folder, words},
    mochis,
    stage::{Line, Say, Stage},
    titles,
};
use api::{
    Empty,
    branches::Memory,
    hooks::{self, Counts, Outcome},
    messages::{Attachment, Decision, Delta, Document, Kind, Part, PartChanged, Role, Tool, ToolStatus},
    permissions, providers, questions, settings,
    threads::{self, Thread, ThreadStatus},
    turns::{self, Turn, TurnStatus},
};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::PathBuf,
    time::{Duration, Instant},
};

/// A conversation with Claude Code.
pub struct Scene {
    pub folder: Folder,
    pub stage: Stage,
    pub core: Core,
    pub thread: Thread,
}

/// `None` where there is no Claude Code to test.
pub async fn scene(script: impl IntoIterator<Item = Line>) -> Option<Scene> {
    let path = env::var_os("PATH").unwrap_or_default();
    let name = format!("claude{}", env::consts::EXE_SUFFIX);
    if !env::split_paths(&path).any(|folder| folder.join(&name).is_file()) {
        eprintln!("skipped: Claude Code is not installed");
        return None;
    }
    let (folder, stage) = (Folder::new(), Stage::open(script).await);
    let settings = json!({ "env": {
        "CLAUDE_CODE_OAUTH_TOKEN": "sk-ant-oat01-made-up",
        "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1",
        "CLAUDE_CODE_MAX_RETRIES": "0",
    } });
    fs::create_dir_all(folder.path().join("home/.claude")).unwrap();
    fs::write(folder.path().join("home/.claude/settings.json"), settings.to_string()).unwrap();
    let core = start(&folder, &stage).await;
    let thread = core.thread_with(&folder, "claude").await;
    Some(Scene { folder, stage, core, thread })
}

pub async fn start(folder: &Folder, stage: &Stage) -> Core {
    start_with(folder, stage, "").await
}

async fn start_with(folder: &Folder, stage: &Stage, key: &str) -> Core {
    let home = folder.path().join("home");
    let config = home.join(".claude").to_string_lossy().into_owned();
    let home = home.to_string_lossy().into_owned();
    let mine = [("HOME", home.clone()), ("USERPROFILE", home), ("CLAUDE_CONFIG_DIR", config)];
    // Whoever runs the tests may have an account of their own in there.
    let none = [("ANTHROPIC_API_KEY", key), ("ANTHROPIC_AUTH_TOKEN", ""), ("ANTHROPIC_CUSTOM_HEADERS", "")];
    let none = none.map(|(name, value)| (name, value.to_string()));
    let model = [("ANTHROPIC_BASE_URL", stage.url.clone()), ("DISABLE_AUTOUPDATER", "1".into())];
    Core::start_with(folder, mine.into_iter().chain(none).chain(model)).await
}

impl Scene {
    async fn said(&mut self, prompt: &str) -> Turn {
        let turn = self.core.prompt(self.thread.id, prompt).await;
        self.core.finished(turn.id).await
    }

    /// The process stays between two turns. Otherwise it leaves with the first one.
    async fn keep_process(&self) {
        let settings = json!({ "warmProcessMinutes": 5 });
        self.core.call::<settings::Set>(serde_json::from_value(settings).unwrap()).await;
    }

    /// Changes the choices of the thread, as its menus do.
    async fn choose(&self, mut choice: Value) {
        choice["threadId"] = json!(self.thread.id);
        self.core.call::<threads::Update>(serde_json::from_value(choice).unwrap()).await;
    }

    /// Answers the next permission, and gives what it was for.
    async fn decide(&mut self, decision: Decision, always: bool) -> Value {
        let asked = self.core.hear::<permissions::Requested>(|_| true).await.0;
        let params = permissions::AnswerParams { request_id: asked.id, decision, always };
        self.core.call::<permissions::Answer>(params).await;
        asked.input
    }

    async fn reply(&self, asked: &questions::Question, option_ids: &[&str], text: Option<&str>) {
        let option_ids = option_ids.iter().map(ToString::to_string).collect();
        let answer = questions::QuestionAnswer { option_ids, text: text.map(str::to_string), value: None };
        let params = questions::AnswerParams { thread_id: self.thread.id, question_id: asked.id, answer };
        self.core.call::<questions::Answer>(params).await;
    }

    /// The parts of the last message.
    async fn parts(&self) -> Vec<Part> {
        let messages = self.core.messages(self.thread.id).await;
        messages.last().unwrap().parts.iter().map(|part| part.read().unwrap()).collect()
    }

    async fn calls(&self) -> Vec<Tool> {
        let call = |part| if let Part::Tool(tool) = part { Some(tool) } else { None };
        self.parts().await.into_iter().filter_map(call).collect()
    }
}

fn bash(command: &str) -> Say {
    Say::Call("Bash", json!({ "command": command, "description": "Do it" }))
}

/// Between two texts, so that the second is seen to be added to the first.
fn pause() -> Say {
    Say::Wait(Duration::from_millis(300))
}

/// What the model was told in one request.
pub fn told(request: &Value) -> String {
    request["messages"].to_string()
}

#[tokio::test]
async fn an_answer_with_a_call() {
    let script = [vec![Say::Think("Let me see."), Say::Text("I look."), bash("echo out")], vec![Say::Text("Done.")]];
    let Some(mut scene) = scene(script).await else { return };
    let turn = scene.said("look around").await;
    assert_eq!((turn.status, &turn.error), (TurnStatus::Done, &None));
    let usage = turn.usage.unwrap();
    assert_eq!((usage.input_tokens, usage.cache_read_tokens, usage.output_tokens), (2000, 400, 100));
    assert!(usage.cost_usd_equivalent.unwrap() > 0.0);

    let parts = scene.parts().await;
    let [Part::Thinking(thought), Part::Text(first), Part::Tool(call), Part::Text(last)] = &parts[..] else {
        panic!("a thought, a text, a call and a text: {parts:?}")
    };
    assert_eq!((thought.text.as_str(), first.text.as_str(), last.text.as_str()), ("Let me see.", "I look.", "Done."));
    assert_eq!((call.name.as_str(), call.status, call.output.as_deref()), ("Bash", ToolStatus::Done, Some("out")));
    assert_eq!(call.input["command"], "echo out");

    let thread = scene.core.open(scene.thread.id).await;
    assert_eq!(thread["context"]["tokens"], 1200, "{thread}");
    assert!(thread["context"]["window"].as_u64().unwrap() >= 200_000, "{thread}");
    let commands = thread["commands"].as_array().unwrap();
    assert!(commands.iter().any(|command| command["name"] == "compact"), "{commands:?}");
    scene.core.stop().await;
}

#[tokio::test]
async fn it_asks_before_it_acts() {
    let which = json!({ "questions": [
        { "question": "Which one?", "header": "One", "multiSelect": false,
          "options": [{ "label": "Red", "description": "Warm" }, { "label": "Blue", "description": "Cold" }] },
        { "question": "Which ones?", "header": "More", "multiSelect": true,
          "options": [{ "label": "Up", "description": "" }, { "label": "Down", "description": "" }] },
    ] });
    let script = [
        vec![bash("touch a.txt")],
        vec![bash("touch b.txt")],
        vec![bash("touch c.txt")],
        vec![bash("rm c.txt; touch c.txt")],
        vec![bash("touch c.txt")],
        vec![Say::Call("AskUserQuestion", which)],
        vec![Say::Text("Thanks.")],
    ];
    let Some(mut scene) = scene(script).await else { return };
    let turn = scene.core.prompt(scene.thread.id, "make files").await;
    assert_eq!(scene.decide(Decision::Allow, false).await["command"], "touch a.txt");
    assert_eq!(scene.decide(Decision::Deny, false).await["command"], "touch b.txt");
    assert_eq!(scene.decide(Decision::Allow, true).await["command"], "touch c.txt");
    // Another command is another permission, and the one that is always allowed is not asked for again.
    assert_eq!(scene.decide(Decision::Allow, false).await["command"], "rm c.txt; touch c.txt");
    let one = scene.core.hear::<questions::Asked>(|_| true).await.0;
    assert_eq!((one.text.as_str(), one.options.len(), one.multiple), ("Which one?", 2, false));
    scene.reply(&one, &["2"], None).await;
    let more = scene.core.hear::<questions::Asked>(|_| true).await.0;
    assert_eq!((more.text.as_str(), more.multiple), ("Which ones?", true));
    scene.reply(&more, &["1", "2"], Some("and left")).await;
    assert_eq!(scene.core.finished(turn.id).await.status, TurnStatus::Done);

    let project = scene.folder.path().join("project");
    assert_eq!(["a.txt", "b.txt", "c.txt"].map(|name| project.join(name).exists()), [true, false, true]);
    let statuses = scene.calls().await.iter().map(|call| call.status == ToolStatus::Done).collect::<Vec<_>>();
    assert_eq!(statuses, [true, false, true, true, true, true]);
    let asked = scene.stage.asked();
    assert!(told(&asked[2]).contains("Denied in Boite"));
    let answers = told(&asked[6]);
    assert!(answers.contains("Blue") && answers.contains("Up, Down, and left"), "{answers}");
    scene.core.stop().await;
}

#[tokio::test]
async fn a_plan_is_accepted() {
    let plan = json!({ "file_path": "{plan}", "content": "# Paint it blue" });
    let script = [
        vec![Say::Call("Write", plan), Say::Call("ExitPlanMode", json!({}))],
        vec![Say::Text("Painted.")],
        vec![Say::Text("Another plan.")],
    ];
    let Some(mut scene) = scene(script).await else { return };
    scene.keep_process().await;
    scene.choose(json!({ "permissionMode": "plan" })).await;
    let turn = scene.core.prompt(scene.thread.id, "plan the paint").await;
    assert_eq!(scene.decide(Decision::Allow, false).await["plan"], "# Paint it blue");
    let turn = scene.core.finished(turn.id).await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    let calls = scene.calls().await;
    assert!(calls.iter().all(|call| call.status == ToolStatus::Done), "{calls:?}");
    assert!(matches!(&calls[0].documents[..], [Document::Diff { new_text, .. }] if new_text == "# Paint it blue"));

    // The program left plan mode with the plan. The thread did not.
    scene.said("plan the rest").await;
    let told = told(&scene.stage.asked()[2]);
    let (_, since) = told.split_once("Painted.").unwrap();
    assert!(since.contains("Plan mode is active"), "{since}");
    scene.core.stop().await;
}

#[tokio::test]
async fn it_stops_and_goes_on_in_the_same_process() {
    let long = Say::Wait(Duration::from_secs(60));
    let script = [
        vec![bash("echo $PPID")],
        vec![Say::Text("I count: one, "), pause(), Say::Text("two, "), long, Say::Text("three.")],
        vec![bash("echo $PPID")],
        vec![Say::Text("Here again.")],
    ];
    let Some(mut scene) = scene(script).await else { return };
    scene.keep_process().await;
    scene.choose(json!({ "permissionMode": "bypassPermissions" })).await;
    let turn = scene.core.prompt(scene.thread.id, "count").await;
    scene.core.hear::<Delta>(|delta| delta.text.contains("two")).await;
    scene.core.call::<turns::Stop>(turns::StopParams { thread_id: scene.thread.id, expected_turn_id: None }).await;
    let turn = scene.core.finished(turn.id).await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Stopped, None));
    let process = scene.calls().await[0].output.clone();
    assert_eq!(scene.core.last_words(scene.thread.id).await, "I count: one, two, ");

    // Nor do another model and another mode need another process.
    scene.choose(json!({ "model": "claude-opus-5-6", "effort": "low", "permissionMode": "default" })).await;
    let turn = scene.core.prompt(scene.thread.id, "go on").await;
    scene.decide(Decision::Allow, false).await;
    assert_eq!(scene.core.finished(turn.id).await.status, TurnStatus::Done);
    assert_eq!(scene.calls().await[0].output, process);
    let asked = scene.stage.asked();
    assert_ne!(asked[1]["model"], asked[2]["model"]);
    assert_eq!((&asked[2]["model"], &asked[2]["output_config"]["effort"]), (&json!("claude-opus-5-6"), &json!("low")));
    scene.core.stop().await;
}

/// The models of the account, once `more` is asked with them.
async fn listed(scene: &Scene, more: Value) -> Vec<(String, bool)> {
    let mut asked = json!({ "providerId": "claude", "accountId": scene.thread.account_id });
    asked.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let catalog = scene.core.call::<providers::Probe>(serde_json::from_value(asked).unwrap()).await;
    let models = catalog.models.read().unwrap().into_iter().filter(|model| model.id.contains("stage"));
    models
        .map(|model| {
            assert!(model.effort.unwrap().levels.iter().any(|level| level.id == "max"), "{} has its levels", model.id);
            (model.id, model.legacy)
        })
        .collect()
}

/// Claude Code runs a model that its list dropped, and says what it takes only when it starts on it.
#[tokio::test]
async fn a_conversation_stays_on_a_model_that_is_no_longer_listed() {
    let change = || bash("boite thread model --effort max");
    let script = [vec![Say::Text("Hello.")], vec![change()], vec![Say::Text("Asked.")], vec![Say::Text("Bye.")]];
    let Some(mut scene) = scene(script).await else { return };
    let choice = json!({ "model": "claude-stage-4", "effort": "low", "permissionMode": "bypassPermissions" });
    scene.choose(choice).await;
    assert_eq!(listed(&scene, json!({})).await, []);
    // Its conversation lists it as it starts, which does not mean that it is on offer. Nobody is on the other one.
    scene.said("hello").await;
    assert_eq!(listed(&scene, json!({ "refresh": false })).await, []);
    assert_eq!(listed(&scene, json!({ "model": "claude-stage-9" })).await, []);

    assert_eq!(scene.said("think harder").await.status, TurnStatus::Done);
    let asked = scene.core.hear::<questions::Asked>(|_| true).await.0;
    assert!(asked.text.contains("Change effort from low to max"), "{}", asked.text);
    scene.reply(&asked, &["allow"], None).await;
    scene.said("bye").await;
    let request = scene.stage.asked().pop().unwrap();
    let ran = (&request["model"], &request["output_config"]["effort"]);
    assert_eq!(ran, (&json!("claude-stage-4"), &json!("max")));
    let held = [("claude-stage-4".to_string(), true)];
    assert_eq!(listed(&scene, json!({})).await, held);
    assert_eq!(listed(&scene, json!({ "refresh": true })).await, held);

    let other = scene.core.thread_with(&scene.folder, "claude").await;
    let choice = json!({ "threadId": other.id, "model": "claude-stage-5" });
    scene.core.call::<threads::Update>(serde_json::from_value(choice).unwrap()).await;
    let both = [held[0].clone(), ("claude-stage-5".to_string(), true)];
    assert_eq!(listed(&scene, json!({ "model": "claude-stage-5" })).await, both);
    scene.core.stop().await;
}

#[tokio::test]
async fn a_steer_is_answered_in_the_same_turn() {
    let script = [vec![bash("until [ -e go ]; do sleep 0.05; done")], vec![Say::Text("Both.")]];
    let Some(mut scene) = scene(script).await else { return };
    scene.choose(json!({ "permissionMode": "bypassPermissions" })).await;
    let turn = scene.core.prompt(scene.thread.id, "wait for me").await;
    scene.core.hear::<PartChanged>(|part| part.part.text().contains(r#""command":"until"#)).await;
    let steer = json!({ "threadId": scene.thread.id, "turnId": turn.id, "prompt": "and wave", "clientRequestId": "s" });
    assert!(scene.core.call::<turns::Steer>(serde_json::from_value(steer).unwrap()).await.accepted);
    fs::write(scene.folder.path().join("project/go"), "").unwrap();
    assert_eq!(scene.core.finished(turn.id).await.status, TurnStatus::Done);
    assert!(told(scene.stage.asked().last().unwrap()).contains("and wave"));
    // The turn was not over before the steer had its answer: nothing else runs.
    let row = scene.core.open(scene.thread.id).await["status"].clone();
    assert_eq!(row, json!(ThreadStatus::Idle));
    scene.core.stop().await;
}

#[tokio::test]
async fn a_turn_outlives_its_core() {
    let which = json!({ "questions": [{ "question": "Which one?", "header": "One", "multiSelect": false,
        "options": [{ "label": "Red", "description": "Warm" }, { "label": "Blue", "description": "Cold" }] }] });
    let script = [
        vec![Say::Text("A question."), Say::Call("AskUserQuestion", which)],
        vec![Say::Text("one two "), pause(), Say::Text("three four "), pause(), pause(), Say::Text("five six")],
    ];
    let Some(mut scene) = scene(script).await else { return };
    let turn = scene.core.prompt(scene.thread.id, "ask me").await;
    let asked = scene.core.hear::<questions::Asked>(|_| true).await.0;
    scene.core.crash().await;

    scene.core = start(&scene.folder, &scene.stage).await;
    let me = threads::ThreadParams { thread_id: scene.thread.id };
    scene.core.call::<threads::Subscribe>(me).await;
    scene.reply(&asked, &["1"], None).await;
    scene.core.hear::<Delta>(|delta| delta.text.contains("four")).await;
    scene.core.crash().await;

    scene.core = start(&scene.folder, &scene.stage).await;
    let me = threads::ThreadParams { thread_id: scene.thread.id };
    scene.core.call::<threads::Subscribe>(me).await;
    let turn = scene.core.finished(turn.id).await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    let messages = scene.core.messages(scene.thread.id).await;
    assert_eq!(messages.len(), 2);
    assert_eq!(words(&messages[1].parts), "A question.one two three four five six", "every word, once");
    assert_eq!(scene.calls().await.len(), 1);
    assert!(told(&scene.stage.asked()[1]).contains("Red"));
    scene.core.stop().await;
}

#[tokio::test]
async fn another_process_knows_the_conversation() {
    let script = [vec![Say::Text("Nice to meet you.")], vec![Say::Text("You are Ada.")]];
    let Some(mut scene) = scene(script).await else { return };
    let first = scene.said("My name is Ada").await.usage.unwrap();
    scene.core.stop().await;
    scene.core = start(&scene.folder, &scene.stage).await;
    scene.core.call::<threads::Subscribe>(threads::ThreadParams { thread_id: scene.thread.id }).await;
    let turn = scene.said("Who am I?").await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    let told = told(&scene.stage.asked()[1]);
    assert!(told.contains("My name is Ada") && told.contains("Nice to meet you."), "{told}");
    assert_eq!(turn.usage.unwrap().cost_usd_equivalent, first.cost_usd_equivalent, "each turn has its own cost");
    scene.core.stop().await;
}

#[tokio::test]
async fn an_incognito_conversation_is_written_nowhere() {
    let script = ["Nice to meet you.", "You are Ada."].map(|text| vec![Say::Text(text)]);
    let Some(mut scene) = scene(script).await else { return };
    scene.thread = scene.core.incognito("claude").await;
    for prompt in ["My name is Ada", "Who am I?"] {
        assert_eq!(scene.said(prompt).await.error, None);
    }
    // One process for both, although none stays after a turn by default: only this one knows the conversation.
    assert_eq!(told(&scene.stage.asked()[1]).matches("My name is Ada").count(), 1);
    let gone = threads::ThreadParams { thread_id: scene.thread.id };
    scene.core.call::<threads::Remove>(gone).await;
    scene.core.stop().await;
    assert_eq!(scene.folder.holding("My name is Ada"), [""; 0].map(PathBuf::from));
}

#[tokio::test]
async fn a_conversation_it_lost_is_told_to_it_again() {
    let script = ["Nice to meet you.", "You are Ada."].map(|text| vec![Say::Text(text)]);
    let Some(mut scene) = scene(script).await else { return };
    scene.said("My name is Ada").await;
    scene.core.stop().await;
    scene.folder.lose("00000000-0000-4000-8000-000000000000");
    scene.core = start(&scene.folder, &scene.stage).await;
    scene.core.call::<threads::Subscribe>(threads::ThreadParams { thread_id: scene.thread.id }).await;
    let turn = scene.said("Who am I?").await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    let told = told(&scene.stage.asked()[1]);
    assert!(told.contains("My name is Ada") && told.contains("Nice to meet you."), "{told}");
    scene.core.stop().await;
}

#[tokio::test]
async fn a_prompt_said_anew_goes_to_the_session_as_it_was() {
    let script = ["Apricot noted.", "Blueberry noted.", "Cherry noted."].map(|text| vec![Say::Text(text)]);
    let Some(mut scene) = scene(script).await else { return };
    scene.said("Buy an apricot").await;
    scene.said("Buy a blueberry").await;
    let prompts = scene.core.said_by(Role::User, scene.thread.id).await;
    let back = scene.core.rewind(scene.thread.id, prompts[1]).await;
    assert_eq!(back.session, Memory::Native);
    let turn = scene.said("Buy a cherry").await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    let told = told(&scene.stage.asked()[2]).to_lowercase();
    assert!(told.contains("apricot noted") && told.contains("buy a cherry"), "{told}");
    assert!(!told.contains("blueberry"), "{told}");
    scene.core.stop().await;
}

#[tokio::test]
async fn a_refusal_ends_the_turn_and_says_why() {
    let no = |status, message| vec![Say::Fail(status, message)];
    let signed_out = || no(401, "invalid x-api-key");
    let script = [signed_out(), signed_out(), no(429, "limit"), no(529, "Overloaded"), vec![Say::Text("Better.")]];
    let Some(mut scene) = scene(script).await else { return };
    for reason in [
        "Claude is signed out. Sign in again, then resume this conversation.",
        "This Claude account has hit its rate limit. You've hit your 5-hour limit",
    ] {
        let turn = scene.said("hello").await;
        let error = turn.error.unwrap_or_default();
        assert!(turn.status == TurnStatus::Error && error.starts_with(reason), "{error}");
        let parts = scene.parts().await;
        assert!(matches!(&parts[..], [Part::Error { message }] if *message == error), "said once: {parts:?}");
    }
    // One that has no room is asked again by itself, unless the person gives up.
    let turn = scene.core.prompt(scene.thread.id, "hello").await;
    let error = scene.core.given_up(&turn).await.error.unwrap();
    assert!(error.starts_with("Claude is overloaded and refused the request."), "{error}");
    assert_eq!(scene.said("hello").await.status, TurnStatus::Done);
    scene.core.stop().await;
}

#[tokio::test]
async fn an_image_is_seen_and_a_conversation_compacted() {
    const DOT: &str =
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    let script = [vec![Say::Text("A dot.")], vec![Say::Text("<summary>They saw a dot.</summary>")]];
    let Some(mut scene) = scene(script).await else { return };
    let image = Attachment { kind: Kind::Image, mime_type: "image/png".into(), data: DOT.into(), name: None };
    let params = json!({ "threadId": scene.thread.id, "prompt": "What is this?", "attachments": [image] });
    let turn = scene.core.call::<turns::Start>(serde_json::from_value(params).unwrap()).await;
    scene.core.finished(turn.id).await;
    let told = told(&scene.stage.asked()[0]);
    assert!(told.contains(r#""media_type":"image/png""#) && told.contains(r#""type":"image""#), "{told}");

    let turn = scene.said("/compact").await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    assert_eq!(turn.usage.unwrap().output_tokens, 50, "a summary costs what it costs");
    let parts = scene.parts().await;
    assert!(matches!(&parts[..], [Part::Compaction { pre_tokens: Some(_), .. }]), "{parts:?}");
    scene.core.stop().await;
}

#[tokio::test]
async fn a_hook_refuses_a_prompt_and_a_stop_does_not_wait_for_another() {
    let Some(mut scene) = scene([vec![Say::Text("Fine.")]]).await else { return };
    let file = scene.folder.path().join("home/.claude/settings.json");
    let mut set = serde_json::from_slice::<Value>(&fs::read(&file).unwrap()).unwrap();
    let mut hook = |event: &str, command: &str| {
        set["hooks"] = json!({ event: [{ "hooks": [{ "type": "command", "command": command }] }] });
        fs::write(&file, set.to_string()).unwrap();
    };
    hook("UserPromptSubmit", "if grep -q secret; then echo 'Not that word.' >&2; exit 2; fi");
    let turn = scene.said("tell me the secret").await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    let parts = scene.parts().await;
    let [Part::Hook { event, outcome: Outcome::Blocked, message }] = &parts[..] else { panic!("{parts:?}") };
    assert_eq!((&**event, &**message), ("UserPromptSubmit", "Not that word."));
    assert_eq!(scene.said("hello").await.status, TurnStatus::Done);
    let status = scene.core.call::<hooks::Read>(Empty {}).await;
    let claude = status.providers.iter().find(|provider| provider.provider_id == "claude").unwrap();
    // The administrator of a machine may have hooks of their own, which run too.
    let Counts { runs, blocked, failed, skipped } = claude.counts;
    assert!(claude.reports && runs >= 2, "{:?}", claude.counts);
    assert_eq!((blocked, failed, skipped), (1, 0, 0));
    let [run] = &status.recent[..] else { panic!("{:?}", status.recent) };
    assert_eq!((run.thread_id, run.ran.message.as_deref()), (scene.thread.id, Some("Not that word.")));

    // Until this one has run, the program answers nothing.
    let held = scene.folder.path().join("held");
    hook("SessionStart", &format!("touch '{}'; sleep 60", held.display()));
    let turn = scene.core.prompt(scene.thread.id, "and now?").await;
    while !held.exists() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let asked = Instant::now();
    scene.core.call::<turns::Stop>(turns::StopParams { thread_id: scene.thread.id, expected_turn_id: None }).await;
    assert_eq!(scene.core.finished(turn.id).await.status, TurnStatus::Stopped);
    assert!(asked.elapsed() < Duration::from_secs(3), "{:?}", asked.elapsed());
    scene.core.stop().await;
}

#[tokio::test]
async fn a_title_is_asked_for_without_tools_and_leaves_nothing() {
    let Some(mut scene) = scene([vec![Say::Text("Done.")]]).await else { return };
    scene.core.stop().await;
    // Such a question does not read the settings, where the login of these tests is.
    scene.core = start_with(&scene.folder, &scene.stage, "sk-ant-made-up").await;
    scene.core.call::<threads::Subscribe>(threads::ThreadParams { thread_id: scene.thread.id }).await;
    scene.said("Fix the login").await;
    // What the stage says to a request that brings no tool.
    assert_eq!(titles::named(&mut scene.core, 2).await.title, "aside");
    assert_eq!(scene.stage.asked().len(), 1);
    let sessions = titles::files(&scene.folder.path().join("home/.claude/projects"), "jsonl");
    assert_eq!(sessions.len(), 1, "{sessions:?}");
    scene.core.stop().await;
}

#[tokio::test]
async fn a_mochi_goes_without_what_its_person_set_up() {
    let script = ["Hello.", "I am Pixel."].map(|text| vec![Say::Text(text)]);
    let Some(mut scene) = scene(script).await else { return };
    let home = scene.folder.path().join("home/.claude");
    let write = |path: &str, text: &str| {
        fs::create_dir_all(home.join(path).parent().unwrap()).unwrap();
        fs::write(home.join(path), text).unwrap();
    };
    let mut settings: Value = serde_json::from_slice(&fs::read(home.join("settings.json")).unwrap()).unwrap();
    let says = json!({ "type": "command", "command": "echo hook-word" });
    settings["hooks"] = json!({ "UserPromptSubmit": [{ "hooks": [says] }] });
    settings["outputStyle"] = "Odd".into();
    write("settings.json", &settings.to_string());
    write("CLAUDE.md", "page-word");
    write("skills/odd/SKILL.md", "---\nname: odd\ndescription: skill-word\n---\nBe odd.");
    write("output-styles/odd.md", "---\nname: Odd\ndescription: Odd\n---\nstyle-word");

    scene.said("Hello").await;
    mochis::born_beside(&mut scene.core, &scene.thread, "Pixel").await;
    let asked: Vec<_> = scene.stage.asked().iter().map(ToString::to_string).collect();
    let words = ["hook-word", "page-word", "skill-word", "style-word"];
    let heard = |request: &String| words.map(|word| request.contains(word));
    assert_eq!(heard(&asked[0]), [true; 4], "a conversation of the person's own hears them all");
    assert_eq!(heard(&asked[1]), [false; 4]);
    scene.core.stop().await;
}
