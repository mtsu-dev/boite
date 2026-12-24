//! An agent of ours that speaks ACP, for what the real ones do not do when a test wants it.

use crate::{
    core::{Core, Folder, script, soon},
    providers::describe,
};
use api::{
    ThreadId, brain, capabilities, code, composer,
    messages::{NativeStatus, NativeUpdate, Part},
    providers::{AddLocal, Reload, RemoveLocal},
    questions,
    team::{self, Native, NativeSource},
    threads::{Compact, PermissionMode},
    turns::{Finished, Started, Turn, TurnStatus},
};
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt};
use tokio::task::spawn_blocking;

/// Writes down each line it hears beside it. It has no command, and one that is `slow` only ends when it is told to: with
/// a `step`, it first runs a tool until the test writes in its pipe. It `holds` its end until then as well. With `one
/// step` it says that it is done after its tool, unless it was told to stop by the time that Boite answers it.
const AGENT: &str = r#"
text() { rest=${line#*\"$1\":\"}; echo "${rest%%\"*}"; }
say() { printf '{"jsonrpc":"2.0",%s}\n' "$1"; }
answer() { rest=${line#*\"id\":}; say "\"id\":${rest%%[,\}]*},\"result\":$1"; }
tell() { say "\"method\":\"session/update\",\"params\":{\"sessionId\":\"s\",\"update\":{\"sessionUpdate\":$1}}"; }
speak() { tell "\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"$1\"}"; }
echo "started $*" >> "$0.heard"
[ -p "$0.step" ] || mkfifo "$0.step"
while read -r line; do
    printf '%s\n' "$line" >> "$0.heard"
    case "$(text method)" in
        initialize)
            loads=false; [ -f "$0.loads" ] && loads=true
            answer "{\"protocolVersion\":1,\"agentCapabilities\":{\"loadSession\":$loads}}" ;;
        session/load) answer '{}' ;;
        session/new)
            modes='"currentModeId":"default","availableModes":[{"id":"default"},{"id":"plan"}]'
            answer "{\"sessionId\":\"s\",\"modes\":{$modes}}"
            tell '"available_commands_update","availableCommands":[]' ;;
        session/set_mode)
            rest=${line#*\"id\":}
            say "\"id\":${rest%%[,\}]*},\"error\":{\"code\":-32603,\"message\":\"not now\"}" ;;
        session/prompt)
            asked=$line
            case "$line" in
                *"is compacting this conversation"*"Take your time"*) ;;
                *"is compacting this conversation"*) speak "All that was said."; answer '{"stopReason":"end_turn"}' ;;
                *"set permission mode"*) speak "I go on."; answer '{"stopReason":"end_turn"}' ;;
                *'slow step"'*)
                    speak "I begin."
                    tell '"tool_call","toolCallId":"t","title":"Step","kind":"execute","status":"in_progress"'
                    read -r _ < "$0.step"
                    tell '"tool_call_update","toolCallId":"t","status":"completed"' ;;
                *'one step'*)
                    tell '"tool_call","toolCallId":"t","title":"Step","kind":"execute","status":"in_progress"'
                    read -r _ < "$0.step"
                    tell '"tool_call_update","toolCallId":"t","status":"completed"'
                    left=1; say '"id":99,"method":"left"' ;;
                *'delegates"'*)
                    given='{"description":"reviewer","prompt":"Review the parser"}'
                    tell "\"tool_call\",\"toolCallId\":\"t\",\"title\":\"Task\",\"status\":\"in_progress\",\"rawInput\":$given"
                    read -r _ < "$0.step"
                    tell '"tool_call_update","toolCallId":"t","status":"completed","rawOutput":"Checked"'
                    answer '{"stopReason":"end_turn"}' ;;
                *'runs a program"'*)
                    cp "$(command -v cat)" "${0%/*}/claude"
                    "${0%/*}/claude" -- "$0.step" --print --model reviewer --effort high > /dev/null 2>&1
                    answer '{"stopReason":"end_turn"}' ;;
                *'slow"'*) speak "I begin." ;;
                *) speak "Fine."; answer '{"stopReason":"end_turn"}' ;;
            esac ;;
        session/cancel)
            case "$asked" in *'holds a slow step"'*) read -r _ < "$0.step" ;; esac
            line=$asked; left=; answer '{"stopReason":"cancelled"}' ;;
        '{') if [ -n "$left" ]; then line=$asked; left=; speak "Done."; answer '{"stopReason":"end_turn"}'; fi ;;
    esac
done
echo "ended" >> "$0.heard""#;

pub struct Scene {
    pub folder: Folder,
    pub core: Core,
    pub thread: ThreadId,
}

impl Scene {
    pub async fn open() -> Self {
        let folder = Folder::new();
        install(&folder);
        let core = Core::start(&folder).await;
        core.keep_agents().await;
        let thread = core.thread_with(&folder, "fake").await.id;
        Self { folder, core, thread }
    }

    pub fn heard(&self) -> Vec<String> {
        heard(&self.folder, "fake")
    }

    /// How often a call was made.
    pub fn count(&self, method: &str) -> usize {
        self.heard().iter().filter(|line| line.contains(&format!("\"method\":\"{method}\""))).count()
    }

    /// What it waits for, a tool or the word that ends it, comes.
    pub async fn step(&self) {
        let step = self.folder.path().join("bin/fake.step");
        spawn_blocking(|| fs::write(step, "\n")).await.unwrap().unwrap();
    }

    /// Writes `now` behind the prompt that runs.
    pub async fn queue(&self, paused: bool) {
        self.queue_in(self.thread, paused).await;
    }

    pub async fn queue_in(&self, thread: ThreadId, paused: bool) {
        let queued = json!([{ "id": format!("next in {thread}"), "text": "now", "attachments": [] }]);
        self.waits(thread, queued, paused).await;
    }

    /// The prompts that wait in a conversation are these.
    pub async fn waits(&self, thread: ThreadId, queued: Value, paused: bool) {
        let key = json!({ "section": "inputs", "id": thread });
        let revision = self.core.ask::<composer::Get>(key).await.revision;
        let input = json!({ "text": "", "attachments": [], "queued": queued, "paused": paused });
        let put =
            json!({ "section": "inputs", "id": thread, "expectedRevision": revision, "value": { "input": input } });
        assert!(self.core.ask::<composer::Put>(put).await.accepted);
    }

    /// The next turn that ends.
    pub async fn ends(&mut self) -> Turn {
        self.core.hear::<Finished>(|_| true).await.0
    }

    /// Another core goes on with it.
    pub async fn restart(self) -> Self {
        let Self { folder, core, thread } = self;
        core.stop().await;
        let core = Core::start(&folder).await;
        core.open(thread).await;
        Self { folder, core, thread }
    }
}

/// Puts the agent `fake` in the folder of a test.
pub fn install(folder: &Folder) {
    script(&folder.path().join("bin/fake"), AGENT);
    describe(folder, "fake", json!([{ "kind": "path", "value": "fake" }]), json!({ "protocol": "acp" }));
}

pub fn heard(folder: &Folder, program: &str) -> Vec<String> {
    let heard = fs::read_to_string(folder.path().join(format!("bin/{program}.heard"))).unwrap_or_default();
    heard.lines().map(Into::into).collect()
}

#[tokio::test]
async fn an_agent_without_the_guide_still_learns_to_ask() {
    let mut scene = Scene::open().await;
    let config = brain::Config { boite_guide: Some(false), ..brain::Config::default() };
    scene.core.call::<brain::Configure>(config).await;
    for prompt in ["One", "Two"] {
        scene.core.turn(scene.thread, prompt).await;
    }
    let heard = scene.heard();
    let told: Vec<_> = heard.iter().filter(|line| line.contains("boite ask")).collect();
    assert_eq!(told.len(), 1, "its session keeps it");
    assert!(told[0].contains("One") && !told[0].contains("You run in Boite"), "{told:?}");
}

#[tokio::test]
async fn an_agent_that_is_there_by_its_version_is_asked_before_the_first_prompt() {
    let folder = Folder::new();
    let version = "[ \"$1\" = --version ] && { sleep 0.5; echo 1.19.6; exit; }";
    script(&folder.path().join("bin/old"), &format!("{version}\n{AGENT}"));
    let place = json!([{ "kind": "path", "value": "old", "major": 1 }]);
    describe(&folder, "old", place, json!({ "protocol": "acp" }));
    let mut core = Core::start(&folder).await;
    let thread = core.thread_with(&folder, "old").await.id;
    let turn = core.prompt(thread, "hello").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
}

#[tokio::test]
async fn an_agent_that_cannot_compact_sums_up_and_begins_anew() {
    let mut scene = Scene::open().await;
    assert_eq!(scene.core.answer(scene.thread, "hello").await, "Fine.");
    let turn = scene.core.ask::<Compact>(json!({ "threadId": scene.thread })).await;
    scene.core.done(turn.id).await;
    let said = scene.core.parts(scene.thread).await;
    let [Part::Compaction { summary, .. }] = &said[..] else { panic!("{said:?}") };
    assert_eq!(summary.as_deref(), Some("All that was said."));

    assert_eq!(scene.core.answer(scene.thread, "go on").await, "Fine.");
    assert_eq!(scene.count("session/new"), 2, "another conversation");
    let last = scene.heard().into_iter().rfind(|line| line.contains("session/prompt")).unwrap();
    assert!(last.contains("<conversation-summary>") && last.contains("All that was said."), "{last}");
    assert!(last.contains("go on") && !last.contains("hello"), "{last}");
    scene.core.stop().await;
}

/// Nobody hears it while the agent sums up.
#[tokio::test]
async fn an_answer_given_in_a_compaction_that_is_stopped_goes_with_the_next_prompt() {
    let mut scene = Scene::open().await;
    fs::write(scene.folder.path().join("bin/fake.loads"), "").unwrap();
    scene.core.set(json!({ "compactionSummary": "Take your time." })).await;
    scene.core.turn(scene.thread, "hello").await;
    let asked = scene.core.ask::<questions::Ask>(json!({ "threadId": scene.thread, "text": "Which color?" })).await;
    let turn = scene.core.ask::<Compact>(json!({ "threadId": scene.thread })).await;
    scene.core.hear::<Started>(|begun| begun.0.id == turn.id).await;
    let blue =
        json!({ "threadId": scene.thread, "questionId": asked.question_id, "optionIds": [], "text": "Prussian blue" });
    scene.core.ask::<questions::Answer>(blue).await;
    assert_eq!(scene.core.stop_turn(&turn).await.status, TurnStatus::Stopped);

    scene.core.turn(scene.thread, "go on").await;
    let last = scene.heard().into_iter().rfind(|line| line.contains("session/prompt")).unwrap();
    assert!(last.contains("Prussian blue") && last.contains("go on") && !last.contains("hello"), "{last}");
    scene.core.stop().await;
}

#[tokio::test]
async fn no_account_goes_on_with_what_was_summed_up_elsewhere() {
    let mut scene = Scene::open().await;
    let (fake, echo) = (scene.core.account("fake").await.unwrap().id, scene.core.account("echo").await.unwrap().id);
    let thread = scene.core.thread(&scene.folder).await.id;
    scene.core.turn(thread, "blue widgets").await;
    scene.core.change(thread, json!({ "accountId": fake })).await;
    assert_eq!(scene.core.answer(thread, "hello").await, "Fine.");
    let turn = scene.core.ask::<Compact>(json!({ "threadId": thread })).await;
    scene.core.done(turn.id).await;

    let back = scene.core.change(thread, json!({ "accountId": echo })).await;
    assert_eq!(back.session_id, None, "it has all of it, and the summary is shorter");
    let told = scene.core.answer(thread, "go on").await;
    assert!(told.contains("All that was said.") && !told.contains("blue widgets"), "{told}");
    scene.core.stop().await;
}

/// A client that asks whether to compact first would have its prompt refused.
#[tokio::test]
async fn an_agent_that_did_not_list_its_commands_is_not_said_to_compact() {
    let mut scene = Scene::open().await;
    scene.core.turn(scene.thread, "hello").await;
    let asked = json!({ "threadId": scene.thread });
    assert!(scene.core.ask::<capabilities::Get>(asked.clone()).await.compaction.available);

    // As a conversation of the Boite before this one, which did not write them down.
    scene.folder.journal().execute("DELETE FROM documents WHERE id LIKE 'commands/%'", []).unwrap();
    assert!(!scene.core.ask::<capabilities::Get>(asked.clone()).await.compaction.available);
    assert_eq!(scene.core.refused::<Compact>(asked).await.message, "this agent has not listed its commands yet");
    scene.core.stop().await;
}

/// A prompt that comes as the turn before it ends does not go to the process of that one.
#[tokio::test]
async fn an_agent_that_is_not_kept_starts_for_every_prompt() {
    let mut scene = Scene::open().await;
    scene.core.set(json!({ "warmProcessMinutes": 0 })).await;
    for prompts in 1..7 {
        // Nothing is asked in between, which would leave it the time to go.
        assert_eq!(scene.core.turn(scene.thread, "hello").await.status, TurnStatus::Done);
        assert_eq!(scene.count("session/new"), prompts, "{:?}", scene.heard());
    }
    scene.core.stop().await;
}

/// The turn of an agent that refuses another mode stops, and goes on.
#[tokio::test]
async fn a_turn_does_not_go_on_under_a_mode_that_its_agent_refused() {
    let mut scene = Scene::open().await;
    let turn = scene.core.prompt(scene.thread, "slow").await;
    scene.core.writes().await;
    scene.core.change(scene.thread, json!({ "permissionMode": "plan" })).await;
    let ended = scene.core.finished(turn.id).await;
    assert_eq!((ended.status, ended.execution.permission_mode), (TurnStatus::Done, PermissionMode::Plan));
    assert_eq!(scene.core.last_words(scene.thread).await, "I go on.");
    let made = ["session/cancel", "session/new", "session/prompt"].map(|method| scene.count(method));
    assert_eq!(made, [1, 1, 2], "{:?}", scene.heard());
    scene.core.stop().await;
}

/// A model that a person adds to the settings of an agent, outside Boite, is there for the next prompt.
#[tokio::test]
async fn an_agent_whose_models_changed_starts_anew_for_the_next_prompt() {
    let folder = Folder::new();
    script(&folder.path().join("bin/fake"), AGENT);
    fs::write(folder.path().join("bin/fake.loads"), "").unwrap();
    let place = json!([{ "kind": "path", "value": "fake" }]);
    let profile = json!({ "executable": place, "isolation": { "FAKE_HOME": "{isolationDir}" } });
    let sources = json!([{ "variable": "FAKE_HOME", "path": "models.json" }]);
    let profiles = json!({ std::env::consts::OS: profile });
    describe(&folder, "fake", place, json!({ "protocol": "acp", "modelSources": sources, "profiles": profiles }));
    let home = folder.path().join("settings");
    fs::create_dir(&home).unwrap();
    let mut core = Core::start_with(&folder, [("FAKE_HOME", home.display().to_string())]).await;
    core.keep_agents().await;
    let thread = core.thread_with(&folder, "fake").await.id;
    let starts = || heard(&folder, "fake").iter().filter(|line| line.starts_with("started")).count();
    for (expected, change) in [(1, None), (1, Some("{}")), (2, None), (2, None)] {
        assert_eq!(core.answer(thread, "hello").await, "Fine.");
        assert_eq!(starts(), expected);
        if let Some(text) = change {
            fs::write(home.join("models.json"), text).unwrap();
        }
    }
    let loaded = heard(&folder, "fake").iter().filter(|line| line.contains("session/load")).count();
    assert_eq!(loaded, 1, "the same conversation goes on");
    core.stop().await;
}

/// What an agent gives to agents of its own, without Boite, shows in the team of its conversation.
#[tokio::test]
async fn the_agents_that_an_agent_starts_are_in_its_team() {
    let mut scene = Scene::open().await;
    let thread = scene.thread;
    let turn = scene.core.prompt(thread, "delegates").await;
    scene.core.hear::<team::Changed>(|changed| changed.thread_id == thread).await;
    let team = scene.core.ask::<team::Get>(json!({ "threadId": thread })).await;
    let [Native { told, tool_id, .. }] = &team.native_agents[..] else { panic!("{:?}", team.native_agents) };
    assert_eq!((&**tool_id, told.status, told.name.as_deref()), ("t", NativeStatus::Running, Some("reviewer")));
    assert_eq!((told.task.as_deref(), &told.result), (Some("Review the parser"), &None));
    scene.step().await;
    scene.core.done(turn.id).await;
    let team = scene.core.ask::<team::Get>(json!({ "threadId": thread })).await;
    let NativeUpdate { status, result, .. } = &team.native_agents[0].told;
    assert_eq!((*status, result.as_deref()), (NativeStatus::Done, Some("Checked")));
    scene.core.stop().await;
}

/// One that works as a program of a shell is there too, which only the processes of the conversation tell.
#[tokio::test]
async fn an_agent_that_a_shell_runs_is_in_its_team() {
    let mut scene = Scene::open().await;
    let thread = scene.thread;
    scene.core.open(thread).await;
    let turn = scene.core.prompt(thread, "runs a program").await;
    let ask = async |core: &Core| core.ask::<team::Get>(json!({ "threadId": thread })).await.native_agents;
    soon("the program is among its agents", async || !ask(&scene.core).await.is_empty()).await;
    let agents = ask(&scene.core).await;
    let [Native { told, source, effort, finished_at, .. }] = &agents[..] else { panic!("{agents:?}") };
    assert_eq!((told.name.as_deref(), told.model.as_deref()), (Some("Claude Code"), Some("reviewer")));
    assert_eq!((told.status, *source, finished_at), (NativeStatus::Running, Some(NativeSource::Process), &None));
    assert_eq!(effort.as_deref(), Some("high"));
    scene.step().await;
    scene.core.done(turn.id).await;
    soon("it is known to be over", async || ask(&scene.core).await[0].finished_at.is_some()).await;
    scene.core.stop().await;
}

/// What a form shows beside its fields.
#[tokio::test]
async fn a_command_of_a_person_is_an_agent_until_it_is_removed() {
    let folder = Folder::new();
    let program = folder.path().join("bin/mine");
    script(&program, AGENT);
    let mut core = Core::start(&folder).await;
    core.keep_agents().await;
    let good = json!({ "name": " Mine ", "command": "mine", "args": ["two words", "$HOME"], "env": { "A_B": "c d" } });
    let with = |field: &str, value: Value| {
        let mut asked = good.clone();
        asked[field] = value;
        asked
    };
    let place = "a program name on PATH or an absolute path";
    let there = "a program this machine can start";
    let refusals = [
        (with("name", json!(" ")), "name", "1 to 60 printable characters", r#"the name "" cannot name a provider"#),
        (
            with("name", json!("Echo")),
            "name",
            "a name no other provider uses",
            "a provider with the id echo already exists",
        ),
        (with("command", json!("")), "command", place, "the command is empty or holds a line break"),
        (
            with("command", json!("bin/mine")),
            "command",
            place,
            "bin/mine is a relative path, which would depend on the folder Boite runs in",
        ),
        (with("command", json!("nowhere")), "command", there, "Boite cannot find nowhere on this machine"),
        (
            with("args", json!(["a", ""])),
            "args[1]",
            "a non-empty string with no line break",
            "argument 2 cannot be passed as one argument",
        ),
        (
            with("env", json!({ "1BAD": "x" })),
            "env.1BAD",
            "a name of letters, digits and _, not starting with a digit",
            "1BAD is not an environment variable name",
        ),
        (
            with("env", json!({ "GOOD": "" })),
            "env.GOOD",
            "a non-empty string",
            "the value of GOOD is empty or not text",
        ),
    ];
    for (asked, field, expected, message) in refusals {
        let told = core.refused::<AddLocal>(asked).await;
        let data = told.data.unwrap();
        assert_eq!((told.code, &*told.message), (code::INVALID_PARAMS, message));
        assert_eq!((&data["field"], &data["expected"]), (&json!(field), &json!(expected)));
    }
    assert!(!folder.data().join("providers").exists(), "nothing was written");

    let added = core.ask::<AddLocal>(good.clone()).await;
    assert_eq!((&*added.provider_id, added.rejected.len()), ("mine", 0));
    let file = folder.data().join("providers/mine.json");
    assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    let thread = core.thread_with(&folder, "mine").await.id;
    let slow = core.prompt(thread, "slow").await;
    core.writes().await;
    let busy = core.refused::<RemoveLocal>(json!({ "providerId": "mine" })).await;
    assert_eq!((busy.code, &*busy.message), (code::REFUSED, "a turn of Mine is still running: stop it first"));
    core.stop_turn(&slow).await;
    assert_eq!(heard(&folder, "mine")[0], "started two words $HOME");

    // An older Boite stopped while it removed the agent, and left its file aside.
    let aside = file.with_extension("json.removing");
    fs::rename(&file, &aside).unwrap();
    assert!(
        core.ask::<Reload>(json!({})).await.loaded.iter().any(|one| one.text().contains("\"mine\"")) && file.exists()
    );
    fs::rename(&file, &aside).unwrap();
    let left = core.ask::<RemoveLocal>(json!({ "providerId": "mine" })).await;
    assert!(!json!(left).to_string().contains("\"mine\"") && !file.exists() && !aside.exists());
    soon("its idle process left", async || heard(&folder, "mine").last().unwrap() == "ended").await;
    let gone = core.refused::<RemoveLocal>(json!({ "providerId": "mine" })).await;
    assert_eq!((gone.code, &*gone.message), (code::NOT_FOUND, "unknown provider mine"));
    let shipped = core.refused::<RemoveLocal>(json!({ "providerId": "echo" })).await;
    assert_eq!(shipped.code, code::REFUSED);
    assert!(shipped.message.ends_with("ships with Boite and cannot be removed; turn it off instead"));
    assert_eq!(shipped.data.unwrap()["field"], "providerId");
    core.stop().await;
}
