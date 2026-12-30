//! Claude Code, the real program, with a model that says what each test wrote.
//!
//! It has a login of its own in the test's folder, made up, and speaks to the [`Stage`] alone. Where `claude` is not
//! installed, the tests pass and say so.

mod changes;
mod copies;
mod gate;
mod hooks;
#[cfg(unix)]
mod late;
mod lists;
mod meters;
mod sessions;
mod starts;

use crate::{
    core::{Core, Folder, PIXEL, tools},
    stage::{Line, Say, Stage, installed},
    titles,
};
use api::{
    accounts,
    messages::{Attachment, Decision, Delta, Document, Kind, Part, PartChanged, Tool, ToolStatus},
    permissions, providers, questions,
    threads::{Thread, ThreadStatus},
    turns::{self, Turn, TurnStatus},
};
use base64::prelude::{BASE64_STANDARD, Engine};
use serde_json::{Value, json};
use std::{fs, io::Cursor, time::Duration};

/// A conversation with Claude Code.
pub struct Scene {
    pub folder: Folder,
    pub stage: Stage,
    pub core: Core,
    pub thread: Thread,
}

/// `None` where there is no Claude Code to test.
pub async fn scene(script: impl IntoIterator<Item = Line>) -> Option<Scene> {
    let (folder, stage) = set(script).await?;
    let core = start(&folder, &stage).await;
    let thread = core.thread_with(&folder, "claude").await;
    Some(Scene { folder, stage, core, thread })
}

/// Its folder, and the model it asks.
pub async fn set(script: impl IntoIterator<Item = Line>) -> Option<(Folder, Stage)> {
    let claude = installed("claude")?;
    let (folder, stage) = (Folder::new(), Stage::open(script).await);
    folder.brings(&claude);
    let settings = json!({ "env": {
        "CLAUDE_CODE_OAUTH_TOKEN": "sk-ant-oat01-made-up",
        "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1",
        "CLAUDE_CODE_MAX_RETRIES": "0",
    } });
    fs::create_dir_all(folder.path().join("home/.claude")).unwrap();
    fs::write(folder.path().join("home/.claude/settings.json"), settings.to_string()).unwrap();
    // The core refuses an account without its login. The agent goes by the token above.
    fs::write(folder.path().join("home/.claude/.credentials.json"), "{}").unwrap();
    Some((folder, stage))
}

pub async fn start(folder: &Folder, stage: &Stage) -> Core {
    start_with(folder, stage, "").await
}

async fn start_with(folder: &Folder, stage: &Stage, key: &str) -> Core {
    Core::start_with(folder, env(folder, stage, key)).await
}

/// What its core is started with.
pub fn env(folder: &Folder, stage: &Stage, key: &str) -> impl Iterator<Item = (&'static str, String)> {
    let home = folder.path().join("home");
    let config = home.join(".claude").to_string_lossy().into_owned();
    let home = home.to_string_lossy().into_owned();
    let mine = [("HOME", home.clone()), ("USERPROFILE", home), ("CLAUDE_CONFIG_DIR", config)];
    // Whoever runs the tests may have an account of their own in there.
    let none = [("ANTHROPIC_API_KEY", key), ("ANTHROPIC_AUTH_TOKEN", ""), ("ANTHROPIC_CUSTOM_HEADERS", "")];
    let none = none.map(|(name, value)| (name, value.to_string()));
    let model = [("ANTHROPIC_BASE_URL", stage.url.clone()), ("DISABLE_AUTOUPDATER", "1".into())];
    mine.into_iter().chain(none).chain(model)
}

impl Scene {
    async fn said(&mut self, prompt: &str) -> Turn {
        self.core.turn(self.thread.id, prompt).await
    }

    /// Changes the choices of the thread, as its menus do.
    async fn choose(&self, choice: Value) {
        self.core.change(self.thread.id, choice).await;
    }

    /// Answers the next permission, and gives what it was for.
    async fn decide(&mut self, decision: Decision, always: bool) -> Value {
        let asked = self.core.hear::<permissions::Requested>(|_| true).await.0;
        let params = permissions::AnswerParams { request_id: asked.id, decision, always, scope: None };
        self.core.call::<permissions::Answer>(params).await;
        asked.input
    }

    async fn reply(&self, asked: &questions::Question, option_ids: &[&str], text: Option<&str>) {
        let option_ids = option_ids.iter().map(ToString::to_string).collect();
        let answer = questions::QuestionAnswer {
            option_ids,
            text: text.map(str::to_string),
            ..questions::QuestionAnswer::default()
        };
        let params = questions::AnswerParams::new(self.thread.id, asked.id, answer);
        self.core.call::<questions::Answer>(params).await;
    }

    /// The parts of the last message.
    async fn parts(&self) -> Vec<Part> {
        self.core.parts(self.thread.id).await
    }

    async fn calls(&self) -> Vec<Tool> {
        tools(self.parts().await)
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
    // Its questions hold the turn, as the person chose here.
    scene.core.set(json!({ "asyncQuestions": false })).await;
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
async fn its_questions_do_not_hold_the_turn() {
    let one = |text: &str| {
        json!({ "question": text, "header": "One", "multiSelect": false,
            "options": [{ "label": "Red", "description": "Warm" }, { "label": "Blue", "description": "Cold" }] })
    };
    let which = json!({ "questions": [one("Which one?"), one("And then?")] });
    let script =
        [vec![Say::Call("AskUserQuestion", which)], vec![Say::Text("I go on.")], vec![Say::Text("Blue it is.")]];
    let Some(mut scene) = scene(script).await else { return };
    let turn = scene.core.prompt(scene.thread.id, "ask me").await;
    let first = scene.core.hear::<questions::Asked>(|_| true).await.0;
    let second = scene.core.hear::<questions::Asked>(|_| true).await.0;
    assert_eq!((&*first.text, first.r#async), ("Which one?", Some(true)));
    assert_eq!((&*second.text, second.r#async), ("And then?", Some(true)));
    assert_eq!(scene.core.finished(turn.id).await.status, TurnStatus::Done);
    assert_eq!(scene.calls().await[0].status, ToolStatus::Done);
    let asked = told(&scene.stage.asked()[1]);
    assert!(asked.contains("has not answered yet"), "{asked}");
    scene.reply(&first, &["2"], None).await;
    scene.core.hear::<turns::Finished>(|next| next.0.id != turn.id).await;
    let asked = told(&scene.stage.asked()[2]);
    assert!(asked.contains("> Which one?") && asked.contains("Blue"), "{asked}");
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
    scene.core.keep_agents().await;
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
async fn a_stopped_one_goes_and_another_goes_on() {
    let script = [
        vec![Say::Text("I count: one, "), pause(), Say::Text("two, "), Say::Hold, Say::Text("three.")],
        vec![Say::Text("Here again.")],
        vec![bash("echo $PPID")],
        vec![Say::Text("Still here.")],
    ];
    let Some(mut scene) = scene(script).await else { return };
    scene.core.keep_agents().await;
    scene.choose(json!({ "permissionMode": "bypassPermissions" })).await;
    let turn = scene.core.prompt(scene.thread.id, "count to three").await;
    scene.core.hear::<Delta>(|delta| delta.text.contains("two")).await;
    let first = scene.folder.agent();
    scene.core.call::<turns::Stop>(turns::StopParams { thread_id: scene.thread.id, expected_turn_id: None }).await;
    let turn = scene.core.finished(turn.id).await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Stopped, None));
    assert_eq!(scene.core.last_words(scene.thread.id).await, "I count: one, two, ");
    assert_eq!(scene.said("go on").await.status, TurnStatus::Done);
    let process = scene.folder.agent();
    assert_ne!(process, first);
    assert!(told(&scene.stage.asked()[1]).contains("count to three"), "it has the same conversation");

    // Another model and another mode need no other process.
    scene.choose(json!({ "model": "claude-opus-5-6", "effort": "low", "permissionMode": "default" })).await;
    let turn = scene.core.prompt(scene.thread.id, "go on").await;
    scene.decide(Decision::Allow, false).await;
    assert_eq!(scene.core.finished(turn.id).await.status, TurnStatus::Done);
    assert_eq!(scene.folder.agent(), process);
    let asked = scene.stage.asked();
    assert_ne!(asked[1]["model"], asked[2]["model"]);
    assert_eq!((&asked[2]["model"], &asked[2]["output_config"]["effort"]), (&json!("claude-opus-5-6"), &json!("low")));
    scene.core.stop().await;
}

/// The models of the account, once `more` is asked with them.
async fn listed(scene: &Scene, more: Value) -> Vec<(String, bool)> {
    let mut asked = json!({ "providerId": "claude", "accountId": scene.thread.account_id });
    asked.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let catalog = scene.core.ask::<providers::Probe>(asked).await;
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
    scene.choose(json!({ "permissionMode": "bypassPermissions" })).await;
    scene.folder.is_on(scene.thread.id, "claude-stage-4", "low");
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
    scene.folder.is_on(other.id, "claude-stage-5", "low");
    let both = [held[0].clone(), ("claude-stage-5".to_string(), true)];
    assert_eq!(listed(&scene, json!({ "model": "claude-stage-5" })).await, both);
    // One with a long window too, whatever it is called.
    let long = scene.core.thread_with(&scene.folder, "claude").await;
    scene.folder.is_on(long.id, "claude-stage-6[1m]", "low");
    let all = [both[0].clone(), both[1].clone(), ("claude-stage-6[1m]".to_string(), true)];
    assert_eq!(listed(&scene, json!({ "model": "claude/claude-stage-6[1m]" })).await, all);
    scene.core.stop().await;
}

#[tokio::test]
async fn a_steer_is_answered_in_the_same_turn() {
    let script = [vec![bash("until [ -e go ]; do sleep 0.05; done")], vec![Say::Text("Both.")]];
    let Some(mut scene) = scene(script).await else { return };
    scene.choose(json!({ "permissionMode": "bypassPermissions" })).await;
    let turn = scene.core.prompt(scene.thread.id, "wait for me").await;
    scene.core.hear::<PartChanged>(|part| part.part.text().contains(r#""command":"until"#)).await;
    scene.core.steer(&turn, "and wave").await;
    fs::write(scene.folder.path().join("project/go"), "").unwrap();
    assert_eq!(scene.core.finished(turn.id).await.status, TurnStatus::Done);
    assert!(told(scene.stage.asked().last().unwrap()).contains("and wave"));
    // The turn was not over before the steer had its answer: nothing else runs.
    let row = scene.core.open(scene.thread.id).await["status"].clone();
    assert_eq!(row, json!(ThreadStatus::Idle));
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
        // The person signed in again.
        let account = json!({ "accountId": scene.thread.account_id, "refresh": true });
        scene.core.ask::<accounts::Check>(account).await;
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
    let script = [vec![Say::Text("A dot.")], vec![Say::Text("<summary>They saw a dot.</summary>")]];
    let Some(mut scene) = scene(script).await else { return };
    let mut wide = Cursor::new(vec![]);
    image::DynamicImage::new_rgb8(2400, 60).write_to(&mut wide, image::ImageFormat::Png).unwrap();
    let images = [PIXEL.into(), BASE64_STANDARD.encode(wide.into_inner())].map(|data| Attachment {
        kind: Kind::Image,
        mime_type: "image/png".into(),
        data,
        name: None,
    });
    let params = json!({ "threadId": scene.thread.id, "prompt": "What is this?", "attachments": images });
    let turn = scene.core.ask::<turns::Start>(params).await;
    scene.core.finished(turn.id).await;
    let told = told(&scene.stage.asked()[0]);
    assert!(told.contains(r#""media_type":"image/png""#) && told.contains(r#""type":"image""#), "{told}");
    let given = told.split(r#""data":""#).skip(1).map(|data| BASE64_STANDARD.decode(data.split('"').next().unwrap()));
    let widths = given.map(|data| image::load_from_memory(&data.unwrap()).unwrap().width()).collect::<Vec<_>>();
    assert_eq!(widths, [1, 2000], "one that is too long would have every later request refused");

    let turn = scene.said("/compact").await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    assert_eq!(turn.usage.unwrap().output_tokens, 50, "a summary costs what it costs");
    let parts = scene.parts().await;
    assert!(matches!(&parts[..], [Part::Compaction { pre_tokens: Some(_), .. }]), "{parts:?}");
    scene.core.stop().await;
}

#[tokio::test]
async fn a_title_is_asked_for_without_tools_and_leaves_nothing() {
    let Some(mut scene) = scene([vec![Say::Text("Done.")]]).await else { return };
    scene.core.stop().await;
    // Such a question does not read the settings, where the login of these tests is.
    scene.core = start_with(&scene.folder, &scene.stage, "sk-ant-made-up").await;
    scene.core.subscribe(scene.thread.id).await;
    scene.said("Fix the login").await;
    // What the stage says to a request that brings no tool.
    assert_eq!(titles::named(&mut scene.core, 2).await.title, "aside");
    assert_eq!(scene.stage.asked().len(), 1);
    let sessions = titles::files(&scene.folder.path().join("home/.claude/projects"), "jsonl");
    assert_eq!(sessions.len(), 1, "{sessions:?}");
    scene.core.stop().await;
}

#[tokio::test]
async fn a_message_moves_a_long_command_to_the_background_and_wakes_when_it_ends() {
    let script = [
        vec![bash("touch started && until [ -e go ]; do sleep 0.05; done && echo finished > done")],
        vec![Say::Text("I heard.")],
        vec![Say::Text("Awake.")],
    ];
    let Some(mut scene) = scene(script).await else { return };
    scene.choose(json!({ "permissionMode": "bypassPermissions" })).await;
    let thread = scene.thread.id;
    let turn = scene.core.prompt(thread, "do the work").await;
    let project = scene.folder.path().join("project");
    crate::core::soon("starts", async || project.join("started").exists()).await;
    // Queue via the UI composer path while the command is still blocked on `go`.
    let put = json!({
        "section": "inputs", "id": thread, "expectedRevision": 0,
        "value": { "input": { "text": "", "attachments": [],
            "queued": [{ "id": "also", "text": "and wave", "attachments": [] }], "paused": false } }
    });
    assert!(scene.core.ask::<api::composer::Put>(put).await.accepted);
    // Claude reads the queued message and finishes the turn without waiting for `go`.
    scene.core.hear::<PartChanged>(|event| event.part.text().contains("I heard.")).await;
    assert!(!project.join("done").exists(), "the command was still running in the background");
    assert_eq!(scene.core.finished(turn.id).await.status, TurnStatus::Done);
    assert!(scene.stage.asked().iter().any(|req| told(req).contains("and wave")));
    assert!(scene.core.row(thread).await.background_work.is_some(), "thread stays busy while background command runs");
    // Letting the backgrounded command finish wakes the agent.
    fs::write(project.join("go"), "").unwrap();
    let wake = scene.core.next_end(thread).await;
    assert_eq!(wake.status, TurnStatus::Done);
    assert!(project.join("done").exists());
    scene.core.rests(thread).await;
    scene.core.stop().await;
}
