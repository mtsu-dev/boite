//! The agents of the Agent Client Protocol: the real OpenCode, with a model on the [`Stage`].

use crate::{
    core::{Core, Folder, PATIENCE, words},
    stage::{Line, Say, Stage},
};
use api::{
    ThreadId, brain,
    messages::{self, Decision, Document, Part, Tool, ToolStatus},
    permissions, settings, threads,
    turns::{self, TurnStatus},
};
use serde_json::{Value, json};
use std::{env, fs, os::unix::fs::PermissionsExt, path::PathBuf, time::Duration};
use tokio::time::timeout;

/// OpenCode in a folder of its own, whose model is a [`Stage`].
pub struct Scene {
    pub folder: Folder,
    pub stage: Stage,
    path: String,
}

impl Scene {
    /// `None` where the program is not installed. Its file asks for version 2, which this build finds on the `PATH`:
    /// a script of that name starts the wanted one there, with the settings of the test.
    pub async fn open(program: &str, script: impl IntoIterator<Item = Line>) -> Option<Self> {
        let path = env::var("PATH").unwrap_or_default();
        let Some(real) = env::split_paths(&path).map(|folder| folder.join(program)).find(|file| file.is_file()) else {
            eprintln!("skipped: {program} is not installed");
            return None;
        };
        let (folder, stage) = (Folder::new(), Stage::open(script).await);
        fs::write(folder.path().join("project/notes.md"), "one\ntwo\n").unwrap();
        let model = |context: u32| {
            json!({ "name": "Stage", "reasoning": true, "tool_call": true,
                "limit": { "context": context, "output": 8000 } })
        };
        let config = json!({
            "autoupdate": false,
            "permission": { "bash": "ask", "shell": "ask", "edit": "allow" },
            "model": "stage/one",
            "small_model": "stage/one",
            "provider": { "stage": {
                "name": "Stage",
                "npm": "@ai-sdk/openai-compatible",
                "options": { "baseURL": format!("{}/v1", stage.url), "apiKey": "none" },
                "models": { "one": model(100_000), "two": model(50_000) },
            } },
        });
        let bin = folder.path().join("bin");
        fs::create_dir(&bin).unwrap();
        // Version 1 would fill its new settings folder with 170 MB of packages.
        let offline = "OPENCODE_DISABLE_MODELS_FETCH=1 npm_config_registry=http://127.0.0.1:9";
        let script = format!(
            "#!/bin/sh\nexport {offline} OPENCODE_CONFIG_CONTENT='{config}'\nexec '{}' \"$@\"\n",
            real.display()
        );
        fs::write(bin.join("opencode2"), script).unwrap();
        fs::set_permissions(bin.join("opencode2"), PermissionsExt::from_mode(0o755)).unwrap();
        let path = format!("{}:{path}", bin.display());
        Some(Self { folder, stage, path })
    }

    pub async fn core(&self) -> Core {
        let home = self.folder.path().to_string_lossy().into_owned();
        Core::start_with(&self.folder, [("PATH", self.path.clone()), ("HOME", home)]).await
    }

    /// A conversation whose process is kept for the next prompt.
    async fn warm(&self, core: &Core) -> ThreadId {
        core.call::<settings::Set>(serde_json::from_value(json!({ "warmProcessMinutes": 5 })).unwrap()).await;
        self.thread(core).await
    }

    pub async fn thread(&self, core: &Core) -> ThreadId {
        core.thread_with(&self.folder, "opencode-v2").await.id
    }
}

fn call(name: &'static str, input: Value) -> Say {
    Say::Call(name, input)
}

async fn parts(core: &Core, thread: ThreadId) -> Vec<Part> {
    core.messages(thread).await.last().unwrap().parts.iter().map(|part| part.read().unwrap()).collect()
}

fn calls(parts: &[Part]) -> Vec<&Tool> {
    parts.iter().filter_map(|part| if let Part::Tool(tool) = part { Some(tool) } else { None }).collect()
}

/// Waits until the agent has said this.
async fn hear(core: &mut Core, words: &str) {
    let mut said = String::new();
    let heard = async {
        while !said.contains(words) {
            let told = core.events.next().await.expect("the core still runs");
            if told.is::<messages::Delta>() {
                said += &told.read::<messages::Delta>().unwrap().text;
            } else if told.is::<messages::PartChanged>()
                && let Part::Text(text) = told.read::<messages::PartChanged>().unwrap().part.read().unwrap()
            {
                said += &text.text;
            }
        }
    };
    timeout(PATIENCE, heard).await.unwrap_or_else(|_| panic!("it never said {words}"));
}

async fn decide(core: &mut Core, decision: Decision) -> permissions::Permission {
    let asked = core.hear::<permissions::Requested>(|_| true).await.0;
    let answer = permissions::AnswerParams { request_id: asked.id, decision, always: false };
    core.call::<permissions::Answer>(answer).await;
    asked
}

async fn update(core: &Core, thread: ThreadId, what: Value) {
    let mut params = json!({ "threadId": thread });
    params.as_object_mut().unwrap().extend(what.as_object().unwrap().clone());
    core.call::<threads::Update>(serde_json::from_value(params).unwrap()).await;
}

const SHELL: &str = "bash|shell";

/// It thinks, speaks, calls and speaks again.
async fn answers(program: &str) {
    let input = json!({ "command": "echo out", "description": "Say out" });
    let first = vec![Say::Think("let me see"), Say::Text("I look. "), call(SHELL, input)];
    let Some(scene) = Scene::open(program, [first, vec![Say::Text("All good.")]]).await else { return };
    let mut core = scene.core().await;
    let thread = scene.thread(&core).await;

    let turn = core.prompt(thread, "hello").await;
    let asked = decide(&mut core, Decision::Allow).await;
    assert_eq!(asked.input["command"], "echo out");
    let turn = core.finished(turn.id).await;
    assert_eq!((turn.status, &turn.error), (TurnStatus::Done, &None));
    let usage = turn.usage.unwrap();
    assert!(usage.input_tokens >= 1000 && usage.output_tokens >= 50 && usage.cache_read_tokens >= 200, "{usage:?}");

    let said = parts(&core, thread).await;
    let [Part::Thinking(thought), Part::Text(before), Part::Tool(tool), Part::Permission { .. }, Part::Text(after)] =
        &said[..]
    else {
        panic!("{said:?}")
    };
    let texts = [&thought.text, &before.text, &after.text].map(|text| text.trim());
    assert_eq!(texts, ["let me see", "I look.", "All good."]);
    assert_eq!((tool.status, tool.output.as_deref()), (ToolStatus::Done, Some("out\n")));
    assert_eq!(tool.input["command"], "echo out");
    let row = core
        .hear::<threads::Updated>(|row| row.0.read().unwrap().context.is_some_and(|context| context.tokens >= 1200))
        .await;
    assert_eq!(row.0.read().unwrap().context.unwrap().window, Some(100_000));
    core.stop().await;
}

#[tokio::test]
async fn opencode_answers_with_a_call() {
    answers("opencode").await;
}

#[tokio::test]
async fn opencode_2_answers_with_a_call() {
    answers("opencode2").await;
}

#[tokio::test]
async fn an_edit_shows_its_diff_and_a_refused_call_does_not_run() {
    // Version 2 says `path`.
    let edit = json!({ "filePath": "notes.md", "path": "notes.md", "oldString": "two", "newString": "three" });
    let shell = json!({ "command": "touch ran", "description": "Leave a trace" });
    let Some(scene) = Scene::open("opencode", [vec![call("edit", edit)], vec![call(SHELL, shell)]]).await else {
        return;
    };
    let mut core = scene.core().await;
    let thread = scene.thread(&core).await;

    let turn = core.prompt(thread, "hello").await;
    decide(&mut core, Decision::Deny).await;
    // The refusal ends the turn of version 2.
    assert!(matches!(core.finished(turn.id).await.status, TurnStatus::Done | TurnStatus::Stopped));
    let said = parts(&core, thread).await;
    let [edited, refused] = calls(&said)[..] else { panic!("{said:?}") };
    let diff = edited.documents.iter().find_map(|document| match document {
        Document::Diff { path, old_text, new_text } => Some((path, old_text.trim(), new_text.trim())),
        Document::Markdown { .. } | Document::Image { .. } => None,
    });
    let (path, old, new) = diff.unwrap_or_else(|| panic!("{edited:?}"));
    assert!(path.ends_with("notes.md") && old.ends_with("two") && new.ends_with("three"), "{edited:?}");
    assert_eq!((edited.status, refused.status), (ToolStatus::Done, ToolStatus::Error));
    let project = scene.folder.path().join("project");
    assert_eq!(fs::read_to_string(project.join("notes.md")).unwrap(), "one\nthree\n");
    assert!(!project.join("ran").exists());
    core.stop().await;
}

/// The processes of the agent this test started so far, without the programs it runs for a moment.
fn processes(scene: &Scene) -> Vec<PathBuf> {
    let folder = scene.folder.path().join("project");
    let is_agent = |process: &PathBuf| {
        fs::read_link(process.join("cwd")).is_ok_and(|cwd| cwd == folder)
            && fs::read(process.join("cmdline"))
                .is_ok_and(|line| line.split(|byte| *byte == 0).any(|word| word == b"acp"))
    };
    fs::read_dir("/proc").unwrap().flatten().map(|entry| entry.path()).filter(is_agent).collect()
}

async fn stops(program: &str) {
    let slow = vec![Say::Text("one two "), Say::Wait(Duration::from_secs(60)), Say::Text("never")];
    let Some(scene) = Scene::open(program, [slow, vec![Say::Text("again")]]).await else { return };
    let mut core = scene.core().await;
    let thread = scene.warm(&core).await;

    let turn = core.prompt(thread, "hello").await;
    hear(&mut core, "one two").await;
    let before = processes(&scene);
    let stop = turns::StopParams { thread_id: thread, expected_turn_id: Some(turn.id) };
    core.call::<turns::Stop>(stop).await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Stopped);
    let turn = core.prompt(thread, "more").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    assert_eq!(core.last_words(thread).await, "again");
    let after = processes(&scene);
    assert!(before.iter().any(|process| after.contains(process)), "the same process answered");
    core.stop().await;
}

#[tokio::test]
async fn a_stopped_answer_leaves_the_agent_ready() {
    stops("opencode").await;
}

#[tokio::test]
async fn opencode_2_is_stopped_as_well() {
    stops("opencode2").await;
}

#[tokio::test]
async fn a_turn_goes_on_when_the_core_crashes() {
    let input = json!({ "command": "echo out", "description": "Say out" });
    let slow = vec![Say::Text("one two "), Say::Wait(Duration::from_secs(3)), Say::Text("three")];
    let Some(scene) = Scene::open("opencode", [vec![Say::Text("I look. "), call(SHELL, input)], slow]).await else {
        return;
    };
    let mut core = scene.core().await;
    let thread = scene.thread(&core).await;
    let turn = core.prompt(thread, "hello").await;
    core.hear::<permissions::Requested>(|_| true).await;
    core.crash().await;

    // The permission still waits, and its answer reaches the agent.
    let mut core = scene.core().await;
    core.call::<threads::Subscribe>(threads::ThreadParams { thread_id: thread }).await;
    let waiting = core.call::<permissions::List>(permissions::ListParams { thread_id: Some(thread) }).await;
    let [asked] = &waiting[..] else { panic!("{waiting:?}") };
    let answer = permissions::AnswerParams { request_id: asked.id, decision: Decision::Allow, always: false };
    core.call::<permissions::Answer>(answer).await;
    hear(&mut core, "one two").await;
    core.crash().await;

    let mut core = scene.core().await;
    core.call::<threads::Subscribe>(threads::ThreadParams { thread_id: thread }).await;
    let turn = core.finished(turn.id).await;
    assert_eq!((turn.status, &turn.error), (TurnStatus::Done, &None));
    let said = core.messages(thread).await;
    assert_eq!(said.len(), 2, "the prompt and one answer");
    assert_eq!(words(&said[1].parts), "I look. one two three");
    let said = parts(&core, thread).await;
    let [tool] = calls(&said)[..] else { panic!("{said:?}") };
    assert_eq!((tool.status, tool.output.as_deref()), (ToolStatus::Done, Some("out\n")));
    core.stop().await;
}

async fn goes_on(program: &str) {
    let Some(scene) = Scene::open(program, [vec![Say::Text("first")], vec![Say::Text("second")]]).await else { return };
    let mut core = scene.core().await;
    let thread = scene.thread(&core).await;
    let turn = core.prompt(thread, "hello").await;
    core.finished(turn.id).await;
    // Its process leaves at once, and the next prompt starts another with the model it now wants.
    update(&core, thread, json!({ "model": "stage/two" })).await;
    let turn = core.prompt(thread, "more").await;
    let turn = core.finished(turn.id).await;
    assert_eq!((turn.status, &turn.error), (TurnStatus::Done, &None));
    let said: Vec<_> = core.messages(thread).await.iter().map(|message| words(&message.parts)).collect();
    assert_eq!(said, ["hello", "first", "more", "second"]);
    let asked = scene.stage.asked();
    assert_eq!(asked.iter().map(|request| &request["model"]).collect::<Vec<_>>(), ["one", "two"]);
    assert!(asked[1]["messages"].to_string().contains("first"), "it knows what was said");
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_goes_on_in_another_process() {
    goes_on("opencode").await;
}

#[tokio::test]
async fn opencode_2_goes_on_in_another_process() {
    goes_on("opencode2").await;
}

async fn is_told_again(program: &str) {
    let Some(scene) = Scene::open(program, [vec![Say::Text("first")], vec![Say::Text("second")]]).await else { return };
    let mut core = scene.core().await;
    let thread = scene.thread(&core).await;
    let turn = core.prompt(thread, "hello").await;
    core.finished(turn.id).await;
    core.stop().await;
    scene.folder.lose("ses_0000000000000000000000000000");

    let mut core = scene.core().await;
    core.call::<threads::Subscribe>(threads::ThreadParams { thread_id: thread }).await;
    let turn = core.prompt(thread, "more").await;
    let turn = core.finished(turn.id).await;
    assert_eq!((turn.status, &turn.error), (TurnStatus::Done, &None));
    let heard = scene.stage.asked().pop().unwrap()["messages"].to_string();
    assert!(heard.contains("hello") && heard.contains("first") && heard.contains("more"), "{heard}");
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_it_lost_is_told_to_it_again() {
    is_told_again("opencode").await;
}

#[tokio::test]
async fn opencode_2_is_told_again_what_it_lost() {
    is_told_again("opencode2").await;
}

#[tokio::test]
async fn a_model_changes_between_two_prompts() {
    let script = [vec![Say::Text("first")], vec![Say::Text("second")]];
    let Some(scene) = Scene::open("opencode", script).await else { return };
    let mut core = scene.core().await;
    let thread = scene.warm(&core).await;
    let turn = core.prompt(thread, "hello").await;
    core.finished(turn.id).await;
    let before = processes(&scene);
    update(&core, thread, json!({ "model": "stage/two", "effort": "high", "permissionMode": "plan" })).await;
    let turn = core.prompt(thread, "more").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    let asked = scene.stage.asked();
    assert_eq!((&asked[0]["model"], &asked[1]["model"]), (&json!("one"), &json!("two")));
    assert_eq!(asked[1]["reasoning_effort"], "high");
    assert!(asked[1]["messages"].to_string().contains("Plan"), "it is told to plan");
    assert_eq!(processes(&scene), before, "in the same process");

    update(&core, thread, json!({ "model": "stage/none" })).await;
    let turn = core.prompt(thread, "and now").await;
    let error = core.finished(turn.id).await.error.unwrap();
    assert!(error.contains("stage/none"), "{error}");
    core.stop().await;
}

async fn takes_more_words(program: &str) {
    let slow = vec![Say::Text("one two "), Say::Wait(Duration::from_secs(1))];
    let Some(scene) = Scene::open(program, [slow, vec![Say::Text("three")]]).await else { return };
    let mut core = scene.core().await;
    let thread = scene.thread(&core).await;
    let turn = core.prompt(thread, "hello").await;
    hear(&mut core, "one two").await;
    let steer = json!({ "threadId": thread, "turnId": turn.id, "prompt": "in French", "clientRequestId": "steer" });
    core.call::<turns::Steer>(serde_json::from_value(steer).unwrap()).await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    let said: Vec<_> = core.messages(thread).await.iter().map(|message| words(&message.parts)).collect();
    assert_eq!(said, ["hello", "one two \n\nthree", "in French"]);
    assert!(scene.stage.asked()[1]["messages"].to_string().contains("in French"));
    core.stop().await;
}

/// They wait for the end of the prompt, and are the next one.
#[tokio::test]
async fn words_added_to_an_answer_come_after_it() {
    takes_more_words("opencode").await;
}

/// They join the prompt that runs.
#[tokio::test]
async fn opencode_2_takes_words_while_it_answers() {
    takes_more_words("opencode2").await;
}

/// It has no place for instructions of ours, so they come ahead of a prompt: once, and again when they changed.
#[tokio::test]
async fn it_is_told_the_rules_of_a_person_once() {
    let says = ["One.", "Two.", "Three."].map(|text| vec![Say::Text(text)]);
    let Some(scene) = Scene::open("opencode", says).await else { return };
    let mut core = scene.core().await;
    let root = scene.folder.path().join("brain");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("AGENTS.md"), "Always say please.").unwrap();
    let path = Some(root.to_string_lossy().into_owned());
    core.call::<brain::Configure>(brain::Config { path, enabled: true, ..brain::Config::default() }).await;
    let thread = scene.warm(&core).await;
    for prompt in ["first", "second", "third"] {
        if prompt == "third" {
            fs::write(root.join("AGENTS.md"), "Never say please.").unwrap();
        }
        let turn = core.prompt(thread, prompt).await.id;
        core.finished(turn).await;
    }
    let asked = scene.stage.asked().iter().map(|request| request["messages"].to_string()).collect::<Vec<_>>();
    let count = |rule: &str| asked.iter().map(|said| said.matches(rule).count()).collect::<Vec<_>>();
    assert_eq!((count("Always say please."), count("Never say please.")), (vec![1, 1, 1], vec![0, 0, 1]));
    core.stop().await;
}
