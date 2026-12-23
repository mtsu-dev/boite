//! An agent of ours that speaks ACP, for what the real ones do not do when a test wants it.

use crate::{
    core::{Core, Folder, soon},
    providers::{describe, script},
};
use api::{
    ThreadId, code,
    composer::Put,
    messages::Part,
    providers::{AddLocal, Reload, RemoveLocal},
    threads::Compact,
    turns::{self, TurnStatus},
};
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt};
use tokio::task::spawn_blocking;

/// Writes down each line it hears beside it. It has no command, and one that is `slow` only ends when it is told to: with
/// a `step`, it first runs a tool until the test writes in its pipe.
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
        initialize) answer '{"protocolVersion":1,"agentCapabilities":{}}' ;;
        session/new)
            answer '{"sessionId":"s"}'
            tell '"available_commands_update","availableCommands":[]' ;;
        session/prompt)
            asked=$line
            case "$line" in
                *"is compacting this conversation"*) speak "All that was said."; answer '{"stopReason":"end_turn"}' ;;
                *'slow step"'*)
                    speak "I begin."
                    tell '"tool_call","toolCallId":"t","title":"Step","kind":"execute","status":"in_progress"'
                    read -r _ < "$0.step"
                    tell '"tool_call_update","toolCallId":"t","status":"completed"' ;;
                *'slow"'*) speak "I begin." ;;
                *) speak "Fine."; answer '{"stopReason":"end_turn"}' ;;
            esac ;;
        session/cancel) line=$asked; answer '{"stopReason":"cancelled"}' ;;
    esac
done
echo "ended" >> "$0.heard""#;

struct Scene {
    folder: Folder,
    core: Core,
    thread: ThreadId,
}

impl Scene {
    async fn open() -> Self {
        let folder = Folder::new();
        script(&folder.path().join("bin/fake"), AGENT);
        describe(&folder, "fake", json!([{ "kind": "path", "value": "fake" }]), json!({ "protocol": "acp" }));
        let core = Core::start(&folder).await;
        core.keep_agents().await;
        let thread = core.thread_with(&folder, "fake").await.id;
        Self { folder, core, thread }
    }

    fn heard(&self) -> Vec<String> {
        heard(&self.folder, "fake")
    }

    /// How often a call was made.
    fn count(&self, method: &str) -> usize {
        self.heard().iter().filter(|line| line.contains(&format!("\"method\":\"{method}\""))).count()
    }
}

fn heard(folder: &Folder, program: &str) -> Vec<String> {
    let heard = fs::read_to_string(folder.path().join(format!("bin/{program}.heard"))).unwrap_or_default();
    heard.lines().map(Into::into).collect()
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

#[tokio::test]
async fn a_prompt_that_takes_no_words_ends_for_the_message_that_waits() {
    let mut scene = Scene::open().await;
    let slow = scene.core.prompt(scene.thread, "slow step").await;
    scene.core.writes().await;
    let queued = json!([{ "id": "next", "text": "now", "attachments": [] }]);
    let input = json!({ "text": "", "attachments": [], "queued": queued, "paused": false });
    let put = json!({ "section": "inputs", "id": scene.thread, "expectedRevision": 0, "value": { "input": input } });
    assert!(scene.core.ask::<Put>(put).await.accepted);
    assert_eq!(scene.count("session/cancel"), 0, "not in the middle of a call");
    let step = scene.folder.path().join("bin/fake.step");
    spawn_blocking(|| fs::write(step, "\n")).await.unwrap().unwrap();
    assert_eq!(scene.core.finished(slow.id).await.status, TurnStatus::Stopped);
    let next = scene.core.hear::<turns::Finished>(|_| true).await.0;
    assert_eq!((next.status, &*scene.core.last_words(scene.thread).await), (TurnStatus::Done, "Fine."));
    assert_eq!((scene.count("session/new"), scene.count("session/cancel")), (1, 1), "it is told in the same process");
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
