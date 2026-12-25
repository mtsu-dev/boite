//! The real Vibe, Grok and Hermes, each with a model of ours behind it.

use crate::{
    core::{Core, Folder, script, tools, write},
    stage::{Line, Say, Stage, installed},
};
use api::{
    ThreadId,
    messages::{Decision, Document, ToolStatus},
    threads::Compact,
    turns::TurnStatus,
};
use serde_json::{Value, json};
use std::{fs, path::Path};

/// What one of them has that the others do otherwise.
struct Real {
    id: &'static str,
    program: &'static str,
    /// Its settings, from its home folder. `URL` stands for the model.
    settings: &'static [(&'static str, &'static str)],
    /// How its model runs a command.
    run: fn(&str) -> Say,
    /// How its model makes a file.
    make: fn(&Path, &str) -> Say,
    /// Whether it shows what it changed in a file.
    has_diff: bool,
    /// Another model of its settings.
    other: Option<&'static str>,
}

const VIBE: Real = Real {
    id: "vibe",
    program: "vibe-acp",
    settings: &[
        (
            ".vibe/config.toml",
            r#"
active_model = "one"
enable_telemetry = false
enable_update_checks = false
enable_auto_update = false
[[providers]]
name = "stage"
api_base = "URL/v1"
api_key_env_var = "STAGE_KEY"
api_style = "openai"
backend = "generic"
[[models]]
name = "stage-one"
provider = "stage"
alias = "one"
[[models]]
name = "stage-two"
provider = "stage"
alias = "two"
"#,
        ),
        (".vibe/.env", "STAGE_KEY=none\n"),
    ],
    run: |command| Say::Call("bash", json!({ "command": command })),
    make: |path, text| Say::Call("write_file", json!({ "path": path, "content": text })),
    has_diff: true,
    other: Some("two"),
};

const GROK: Real = Real {
    id: "grok",
    program: "grok",
    settings: &[
        (
            ".grok/config.toml",
            r#"
[cli]
auto_update = false
[models]
default = "one"
[model.one]
model = "stage-one"
base_url = "URL/v1"
api_key = "none"
context_window = 100000
[model.two]
model = "stage-two"
base_url = "URL/v1"
api_key = "none"
context_window = 100000
"#,
        ),
        (".grok/auth.json", "{}"),
    ],
    run: |command| Say::Call("run_terminal_command", json!({ "command": command, "description": "Runs it" })),
    make: |path, text| Say::Call("search_replace", json!({ "file_path": path, "old_string": "", "new_string": text })),
    has_diff: true,
    other: Some("two"),
};

const HERMES: Real = Real {
    id: "hermes",
    program: "hermes",
    settings: &[(
        ".hermes/config.yaml",
        r#"
model:
  default: stage-one
  provider: custom
  base_url: URL/v1
  api_key: none
  context_length: 100000
# What its conversations share outlives them, and not for long.
gateway:
  unmanaged_idle_exit_seconds: 30
"#,
    )],
    run: |command| Say::Call("terminal", json!({ "command": command })),
    make: |path, text| Say::Call("write_file", json!({ "path": path, "content": text })),
    has_diff: false,
    other: None,
};

/// One of them in folders of its own, and the model it asks.
struct Set {
    folder: Folder,
    stage: Stage,
    real: &'static Real,
}

impl Set {
    /// Nothing where it is not installed. The script is given the folder of the project.
    async fn open(real: &'static Real, lines: impl FnOnce(&Path) -> Vec<Line>) -> Option<Self> {
        let program = installed(real.program)?;
        let folder = Folder::new();
        let stage = Stage::open(lines(&folder.path().join("project"))).await;
        let models = json!({ "object": "list", "data": [{ "id": "stage-one" }, { "id": "stage-two" }] });
        stage.give("/v1/models", 200, models);
        for (path, text) in real.settings {
            write(&folder.home(), path, text.replace("URL", &stage.url));
        }
        // Hermes looks for its home elsewhere on Windows.
        let own = folder.home().join(".hermes");
        let start = format!("export HERMES_HOME='{}'; exec '{}' \"$@\"", own.display(), program.display());
        script(&folder.path().join("bin").join(real.program), &start);
        Some(Self { folder, stage, real })
    }

    async fn core(&self) -> Core {
        let core = Core::start(&self.folder).await;
        core.keep_agents().await;
        core
    }

    async fn thread(&self, core: &Core) -> ThreadId {
        core.thread_with(&self.folder, self.real.id).await.id
    }

    /// The last request the model had.
    fn asked(&self) -> Value {
        self.stage.asked().pop().unwrap()
    }
}

async fn shows_its_work_and_goes_on(real: &'static Real) {
    let script = |project: &Path| {
        vec![
            vec![Say::Text("I look."), (real.run)("echo out")],
            vec![Say::Text("It says out.")],
            vec![(real.make)(&project.join("new.txt"), "first\n")],
            vec![Say::Text("Made.")],
            vec![Say::Text("Again.")],
            vec![Say::Text("Other model.")],
        ]
    };
    let Some(set) = Set::open(real, script).await else { return };
    let mut core = set.core().await;
    let thread = set.thread(&core).await;
    core.change(thread, json!({ "permissionMode": "bypassPermissions" })).await;
    assert!(core.answer(thread, "look").await.ends_with("It says out."));
    let ran = tools(core.parts(thread).await).remove(0);
    let texts = ran.documents.iter().filter_map(|shown| match shown {
        Document::Markdown { text, .. } => Some(text.clone()),
        Document::Diff { .. } | Document::Image { .. } => None,
    });
    let said = unix(&ran.output.clone().into_iter().chain(texts).collect::<Vec<_>>().join("\n"));
    assert!(ran.status == ToolStatus::Done && said.contains("out\n") && !said.contains("exit: "), "{ran:?}");

    core.change(thread, json!({ "permissionMode": "default" })).await;
    let turn = core.prompt(thread, "make it").await;
    core.decide(Decision::Allow).await;
    core.done(turn.id).await;
    assert_eq!(unix(&fs::read_to_string(set.folder.path().join("project/new.txt")).unwrap()), "first\n");
    let made = tools(core.parts(thread).await).remove(0);
    let is_new = |shown: &Document| matches!(shown, Document::Diff { new_text, .. } if unix(new_text) == "first\n");
    assert_eq!(made.documents.iter().any(is_new), real.has_diff, "{made:?}");
    core.stop().await;

    let mut core = set.core().await;
    core.subscribe(thread).await;
    assert_eq!(core.answer(thread, "once more").await.trim(), "Again.");
    let asked = set.asked();
    assert!(asked["model"] == "stage-one" && asked.to_string().contains("It says out."), "{asked}");
    if let Some(other) = real.other {
        core.change(thread, json!({ "model": other })).await;
        assert_eq!(core.answer(thread, "and you?").await, "Other model.");
        assert_eq!(set.asked()["model"], "stage-two");
    }
    core.stop().await;
}

/// A session that was made shorter may have lost the rules of Boite.
async fn is_stopped_and_compacts(real: &'static Real) {
    let script = |_: &Path| {
        let mut lines = vec![
            vec![Say::Text("I begin."), Say::Hold],
            vec![Say::Text("Here again.")],
            vec![Say::Text("Yes.")],
            vec![Say::Text("After.")],
        ];
        // It asks for the summary with all its tools, and takes a short one for a failure.
        if real.id == "grok" {
            let words = "The person asked whether the agent was there. ".repeat(40);
            lines.insert(3, vec![Say::Text(format!("<summary>\n{words}\n</summary>").leak())]);
        }
        lines
    };
    let Some(set) = Set::open(real, script).await else { return };
    let mut core = set.core().await;
    let thread = set.thread(&core).await;
    let turn = core.prompt(thread, "wait").await;
    core.writes().await;
    assert_eq!(core.stop_turn(&turn).await.status, TurnStatus::Stopped);
    for (prompt, answer, is_told) in [("still there?", "Here again.", true), ("sure?", "Yes.", false)] {
        assert_eq!(core.answer(thread, prompt).await.trim(), answer);
        assert_eq!(told_last(&set).contains("You run in Boite"), is_told, "{prompt}");
    }
    let turn = core.ask::<Compact>(json!({ "threadId": thread })).await;
    core.done(turn.id).await;
    assert_eq!(core.answer(thread, "go on").await.trim(), "After.");
    let told = told_last(&set);
    assert!(told.contains("go on") && told.contains("You run in Boite"), "{told}");
    core.stop().await;
}

/// A text whose lines may end as they do on Windows.
fn unix(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// The prompt of the last request.
fn told_last(set: &Set) -> String {
    let asked = set.asked();
    let rows = asked["messages"].as_array().unwrap();
    rows.iter().rfind(|row| row["role"] == "user").unwrap()["content"].to_string()
}

#[tokio::test]
async fn vibe_shows_its_work_and_goes_on() {
    shows_its_work_and_goes_on(&VIBE).await;
}

#[tokio::test]
async fn grok_shows_its_work_and_goes_on() {
    shows_its_work_and_goes_on(&GROK).await;
}

#[tokio::test]
async fn hermes_shows_its_work_and_goes_on() {
    shows_its_work_and_goes_on(&HERMES).await;
}

#[tokio::test]
async fn vibe_is_told_the_rules_again_once_it_compacted() {
    is_stopped_and_compacts(&VIBE).await;
}

#[tokio::test]
async fn grok_is_told_the_rules_again_once_it_compacted() {
    is_stopped_and_compacts(&GROK).await;
}
