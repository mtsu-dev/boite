//! A conversation that Claude Code compacts a copy of while it goes on.

use super::{Scene, bash, scene, set, start, told};
use crate::{
    core::soon,
    stage::{Line, Say},
    titles,
    workflows::when,
};
use api::{
    messages::{Part, Role, Tool, ToolStatus},
    turns::{Turn, TurnStatus},
    workflows::{self, StepStatus},
};
use serde_json::{Value, json};
use std::{fs, time::Duration};
use tokio::time::sleep;

const SUMMARY: &str = "<summary>They asked for a first thing.</summary>";

async fn begin(script: impl IntoIterator<Item = Line>) -> Option<Scene> {
    Some(ruled(scene(script).await?).await)
}

async fn ruled(scene: Scene) -> Scene {
    let rule = json!({ "autoCompact": { "tokens": 80_000, "moments": [] }, "backgroundCompaction": true });
    scene.core.set(rule).await;
    scene
}

#[tokio::test]
async fn it_goes_on_in_a_copy_that_has_what_was_said_since() {
    let script = [
        vec![Say::Fills(70_000), Say::Text("The first answer.")],
        vec![Say::Text(SUMMARY)],
        vec![Say::Fills(76_000), Say::Text("The second answer.")],
        vec![Say::Text("The third answer.")],
    ];
    let Some(mut scene) = begin(script).await else { return };
    let thread = scene.thread.id;
    scene.core.set(json!({ "warmProcessMinutes": 0 })).await;
    assert_eq!(scene.said("First").await.status, TurnStatus::Done);
    let before = scene.core.row(thread).await;
    soon("a copy is compacted", async || scene.stage.asked().len() == 2).await;
    assert_eq!(scene.said("Second").await.status, TurnStatus::Done);
    // Another turn like that one would reach the limit.
    soon("it goes on in the copy", async || {
        scene.core.row(thread).await.session_generation == before.session_generation + 1
    })
    .await;
    assert_ne!(scene.core.row(thread).await.session_id, before.session_id);
    let log = fs::read_to_string(scene.folder.data().join("logs/core.ndjson")).unwrap();
    let made = log.lines().find(|line| line.contains("background-compaction.made")).expect("its log tells of it");
    let made = serde_json::from_str::<Value>(made).unwrap();
    assert_eq!(made["data"]["outputTokens"], 50, "no turn has what the summary used: {made}");
    let last = scene.core.messages(thread).await.pop().unwrap();
    assert_eq!(last.head.role, Role::System);
    let parts = scene.parts().await;
    let [Part::Compaction { background: Some(true), pre_tokens: Some(76_200), .. }] = parts[..] else {
        panic!("{parts:?}")
    };

    // The copy began with the guide of then.
    scene.core.set(json!({ "boiteInstructions": { "coordination.guide": "Speak up." } })).await;
    assert_eq!(scene.said("Third").await.status, TurnStatus::Done);
    let asked = scene.stage.asked();
    let heard = told(asked.last().unwrap());
    let knows = ["They asked for a first thing.", "Second", "The second answer.", "Speak up.", "Third"];
    assert!(knows.iter().all(|known| heard.contains(known)), "{heard}");
    let not = ["The first answer.", "Your context was compacted ahead of time"];
    assert!(!not.iter().any(|not| heard.contains(not)), "its file has what was said since: {heard}");
    assert_eq!(asked.len(), 4, "no turn was made for it");
    scene.core.stop().await;
}

#[tokio::test]
async fn a_copy_that_nobody_took_goes_with_its_core() {
    let script = [vec![Say::Fills(70_000), Say::Text("The first answer.")], vec![Say::Text(SUMMARY)]];
    let Some(mut scene) = begin(script).await else { return };
    scene.said("First").await;
    let own = scene.core.row(scene.thread.id).await.session_id.unwrap();
    let all = scene.folder.path().join("home/.claude/projects");
    let has_summary = |file| fs::read_to_string(file).unwrap().contains("They asked for a first thing.");
    soon("a copy is compacted", async || titles::files(&all, "jsonl").into_iter().any(has_summary)).await;
    scene.core.stop().await;
    let left = titles::files(&all, "jsonl");
    assert!(matches!(&left[..], [left] if left.ends_with(format!("{own}.jsonl"))), "{left:?}");
}

/// A turn whose first request comes near the limit and whose second one is that full. What it runs then ends once
/// [`lets_go`](Scene::lets_go) says so.
fn work(full: u32, rest: impl IntoIterator<Item = Line>) -> Vec<Line> {
    let first = vec![Say::Fills(70_000), Say::Text("I begin."), bash("echo one")];
    let second = vec![Say::Fills(full), Say::Text("I go on."), bash("until [ -e go ]; do sleep 0.1; done; echo two")];
    [first, second].into_iter().chain(rest).collect()
}

impl Scene {
    /// It works, and a copy was asked for.
    async fn works(&mut self) -> Turn {
        self.choose(json!({ "permissionMode": "bypassPermissions" })).await;
        let turn = self.core.prompt(self.thread.id, "Work").await;
        soon("a copy is asked for", async || self.stage.asked().len() == 3).await;
        turn
    }

    /// It works on until its copy is there, and in that one from then on.
    async fn takes_over(&mut self) {
        let turn = self.works().await;
        soon("a copy is compacted", async || self.has_a_copy()).await;
        sleep(Duration::from_secs(1)).await;
        self.lets_go();
        let turn = self.core.finished(turn.id).await;
        assert_eq!((turn.status, &turn.error), (TurnStatus::Done, &None));
        let heard = told(self.stage.asked().last().unwrap());
        assert!(heard.contains("They asked for a first thing.") && heard.contains("aaaa"), "{heard}");
        let parts = self.all().await;
        assert_eq!((summaries(&parts), self.stage.asked().len()), (vec![true], 4), "{parts:?}");
    }

    /// Whether the copy has its summary.
    fn has_a_copy(&self) -> bool {
        let all = self.folder.path().join("home/.claude/projects");
        let has_summary = |file| fs::read_to_string(file).unwrap().contains("They asked for a first thing.");
        titles::files(&all, "jsonl").into_iter().any(has_summary)
    }

    fn lets_go(&self) {
        fs::write(self.folder.path().join("project/go"), "").unwrap();
    }

    /// The parts of the whole conversation.
    async fn all(&self) -> Vec<Part> {
        self.core
            .messages(self.thread.id)
            .await
            .into_iter()
            .flat_map(|message| message.parts)
            .map(|part| part.read().unwrap())
            .collect()
    }

    /// It waits with both results, and the model hears nothing.
    async fn waits(&self) {
        let is_done = |part: Part| matches!(part, Part::Tool(Tool { status: ToolStatus::Done, .. }));
        soon("both calls ended", async || {
            self.all().await.into_iter().filter(|part| is_done(part.clone())).count() == 2
        })
        .await;
        sleep(Duration::from_secs(2)).await;
        assert_eq!(self.stage.asked().len(), 3);
    }
}

/// The summaries of a conversation: whether each was made beside it.
fn summaries(parts: &[Part]) -> Vec<bool> {
    let of =
        |part: &Part| if let Part::Compaction { background, .. } = part { Some(background.is_some()) } else { None };
    parts.iter().filter_map(of).collect()
}

#[tokio::test]
async fn a_turn_that_reaches_the_limit_goes_on_in_its_copy() {
    let mut script = vec![vec![Say::Text("The answer before.")]];
    script.extend(work(81_000, [vec![Say::Text(SUMMARY)], vec![Say::Text("All done.")], vec![Say::Text("And more.")]]));
    let Some(mut scene) = begin(script).await else { return };
    let thread = scene.thread.id;
    scene.core.keep_agents().await;
    scene.said("Before").await;
    let before = scene.core.row(thread).await;
    scene.choose(json!({ "permissionMode": "bypassPermissions" })).await;
    let turn = scene.core.prompt(thread, "Work").await;
    soon("a copy is compacted", async || scene.stage.asked().len() == 4 && scene.has_a_copy()).await;
    scene.lets_go();
    let turn = scene.core.finished(turn.id).await;
    assert_eq!((turn.status, &turn.error), (TurnStatus::Done, &None));

    let after = scene.core.row(thread).await;
    assert_eq!(after.session_generation, before.session_generation + 1);
    assert_ne!(after.session_id, before.session_id);
    let asked = scene.stage.asked();
    assert_eq!(asked.len(), 5);
    let heard = told(&asked[4]);
    let knows =
        ["They asked for a first thing.", "I go on.", "two", "what happened after that point follows as it happened"];
    assert!(knows.iter().all(|known| heard.contains(known)), "{heard}");
    assert_eq!(heard.matches("I go on.").count(), 1, "{heard}");
    let not = ["The answer before.", "<recent-history>"];
    assert!(!not.iter().any(|not| heard.contains(not)), "its file has what was said since: {heard}");
    let parts = scene.all().await;
    assert_eq!(summaries(&parts), [true]);
    let odd = |part: &Part| matches!(part, Part::Hook { .. } | Part::Error { .. });
    assert!(!parts.iter().any(odd), "{parts:?}");
    assert_eq!(scene.core.last_words(thread).await, "All done.");
    // Three requests of its own. The one for the summary is not one of them.
    let usage = turn.usage.unwrap();
    assert_eq!((usage.input_tokens, usage.output_tokens), (70_000 + 81_000 + 1000, 150));

    // The next one goes on there too.
    assert_eq!(scene.said("More").await.status, TurnStatus::Done);
    assert_eq!(scene.core.row(thread).await.session_id, after.session_id);
    assert!(told(&scene.stage.asked()[5]).contains("All done."));
    scene.core.stop().await;
}

#[tokio::test]
async fn a_turn_waits_at_the_limit_for_its_copy() {
    let copy = vec![Say::Hold, Say::Text(SUMMARY)];
    let after = [copy, vec![Say::Text("All done.")], vec![Say::Text("It is blue.")]];
    let Some(mut scene) = begin(work(81_000, after)).await else { return };
    let turn = scene.works().await;
    scene.lets_go();
    scene.waits().await;
    scene.core.steer(&turn, "Paint it blue.").await;
    scene.stage.go_on();
    let turn = scene.core.finished(turn.id).await;
    assert_eq!((turn.status, &turn.error), (TurnStatus::Done, &None));
    let asked = scene.stage.asked();
    // What was added while it waited comes after the word to go on, in the same turn.
    assert_eq!(asked.len(), 5);
    let heard = told(&asked[4]);
    assert!(heard.contains("They asked for a first thing.") && heard.contains("two"), "{heard}");
    assert_eq!(heard.matches("Paint it blue.").count(), 1, "{heard}");
    assert_eq!(summaries(&scene.all().await), [true]);
    assert!(scene.core.last_words(scene.thread.id).await.ends_with("It is blue."));
    scene.core.stop().await;
}

#[tokio::test]
async fn a_turn_that_waits_for_its_copy_can_be_stopped() {
    let copy = vec![Say::Hold, Say::Text(SUMMARY)];
    let Some(mut scene) = begin(work(81_000, [copy])).await else { return };
    let turn = scene.works().await;
    let before = scene.core.row(scene.thread.id).await;
    scene.lets_go();
    scene.waits().await;
    let turn = scene.core.stop_turn(&turn).await;
    assert_eq!((turn.status, &turn.error), (TurnStatus::Stopped, &None));
    let after = scene.core.row(scene.thread.id).await;
    assert_eq!((after.session_id, after.session_generation), (before.session_id, before.session_generation));
    assert_eq!((summaries(&scene.all().await), scene.stage.asked().len()), (vec![], 3));
    scene.core.stop().await;
}

#[tokio::test]
async fn a_turn_without_a_copy_is_compacted_by_its_agent() {
    let script = [
        vec![Say::Fills(30_000), Say::Text("I begin."), bash("echo one")],
        vec![Say::Fills(81_000), Say::Text("I go on."), bash("echo two")],
        vec![Say::Text(SUMMARY)],
        vec![Say::Text("All done.")],
    ];
    let Some(mut scene) = begin(script).await else { return };
    let turn = scene.said("Work").await;
    assert_eq!((turn.status, &turn.error), (TurnStatus::Done, &None));
    assert_eq!(scene.core.row(scene.thread.id).await.session_generation, 0);
    assert_eq!(summaries(&scene.all().await), [false]);
    assert!(scene.core.last_words(scene.thread.id).await.ends_with("All done."));
    scene.core.stop().await;
}

/// The same work, which leaves a build running until there is `built`.
fn builds(rest: impl IntoIterator<Item = Line>) -> Vec<Line> {
    let build = json!({ "command": "until [ -e built ]; do sleep 0.1; done", "description": "Build it",
        "run_in_background": true });
    let mut script = work(81_000, rest);
    script[0] = vec![Say::Fills(70_000), Say::Text("I begin."), Say::Call("Bash", build)];
    script
}

/// How a request tells of a build that ended as the session of its agent was replaced.
const HANDED_ON: &str = "background work of yours ended while your session was replaced";

impl Scene {
    fn is_built(&self) {
        fs::write(self.folder.path().join("project/built"), "").unwrap();
    }

    /// The status of each turn, the first one first.
    fn turns(&self) -> Vec<String> {
        let journal = self.folder.journal();
        let mut all = journal.prepare("SELECT data ->> 'status' FROM turns ORDER BY queued, rowid").unwrap();
        all.query_map((), |row| row.get(0)).unwrap().map(Result::unwrap).collect()
    }
}

/// Its agent has not read that end when it stops for the copy, and would begin a turn for it.
#[tokio::test]
async fn work_that_ends_before_the_copy_takes_over_is_read_there_once() {
    let done = || vec![Say::Text("All done.")];
    let Some(mut scene) = begin(builds([vec![Say::Text(SUMMARY)], done(), done(), done()])).await else { return };
    let (thread, turn) = (scene.thread.id, scene.works().await);
    soon("a copy is compacted", async || scene.has_a_copy()).await;
    scene.is_built();
    soon("it is built", async || scene.core.row(thread).await.background_work.is_none()).await;
    scene.lets_go();
    let turn = scene.core.finished(turn.id).await;
    assert_eq!((turn.status, &turn.error), (TurnStatus::Done, &None));
    scene.core.rests(thread).await;
    assert_eq!(scene.turns(), ["done"]);
    assert_eq!(scene.core.row(thread).await.session_generation, 1);
    let heard = told(scene.stage.asked().last().unwrap());
    assert!(heard.contains("They asked for a first thing.") && heard.contains("(completed)"), "{heard}");
    assert_eq!(heard.matches(HANDED_ON).count(), 1, "{heard}");
    scene.core.stop().await;
}

/// It keeps its agent then, which reads that end by itself.
#[tokio::test]
async fn work_that_ends_after_the_limit_is_read_where_it_began() {
    let done = || vec![Say::Text("All done.")];
    let summary = || vec![Say::Text(SUMMARY)];
    let Some(mut scene) = begin(builds([summary(), summary(), done(), done()])).await else { return };
    let (thread, turn) = (scene.thread.id, scene.works().await);
    soon("a copy is compacted", async || scene.has_a_copy()).await;
    scene.lets_go();
    assert_eq!(scene.core.finished(turn.id).await.status, TurnStatus::Done);
    scene.is_built();
    soon("it goes on for that", async || scene.turns() == ["done", "done"]).await;
    assert_eq!(scene.core.row(thread).await.session_generation, 0);
    let heard = told(scene.stage.asked().last().unwrap());
    assert!(heard.contains("Build it") && !heard.contains(HANDED_ON), "{heard}");
    scene.core.stop().await;
}

#[tokio::test]
async fn a_step_whose_work_ends_before_its_copy_takes_over_ends_well() {
    let done = || vec![Say::Text("All done.")];
    let script = builds([vec![Say::Text(SUMMARY)], done(), done(), done(), done()]);
    let Some(mut scene) = begin(script).await else { return };
    scene.choose(json!({ "permissionMode": "bypassPermissions" })).await;
    let plan = json!({ "name": "Test", "steps": [{ "id": "work", "task": "Work" }] });
    let asked = json!({ "threadId": scene.thread.id, "plan": plan, "requestId": "1" });
    let run = scene.core.ask::<workflows::Start>(asked).await;
    soon("a copy is compacted", async || scene.stage.asked().len() >= 3 && scene.has_a_copy()).await;
    let now = when(&mut scene.core, &run, |run| run.nodes[0].instances[0].thread_id.is_some()).await;
    let step = now.nodes[0].instances[0].thread_id.unwrap();
    scene.is_built();
    soon("it is built", async || scene.core.row(step).await.background_work.is_none()).await;
    scene.lets_go();
    let over = when(&mut scene.core, &run, |run| run.nodes[0].status != StepStatus::Running).await;
    assert_eq!((over.nodes[0].status, over.nodes[0].instances[0].error.as_deref()), (StepStatus::Done, None));
    assert_eq!(scene.core.row(step).await.session_generation, 1);
    assert_eq!(scene.core.last_words(step).await, "All done.");
    let handed = scene.stage.asked().iter().filter(|asked| told(asked).contains(HANDED_ON)).count();
    assert_eq!(handed, 1);
    scene.core.stop().await;
}

/// Of a turn that reaches the limit as it goes on.
fn reaches() -> [Line; 4] {
    // It counts more for what a call gave back than we do.
    let first = vec![Say::Fills(70_000), Say::Text("I begin."), bash("echo one")];
    let long = "until [ -e go ]; do sleep 0.1; done; head -c 12000 /dev/zero | tr '\\0' 'a'";
    let second = vec![Say::Fills(76_300), Say::Text("I go on."), bash(long)];
    [first, second, vec![Say::Text(SUMMARY)], vec![Say::Text("All done.")]]
}

#[tokio::test]
async fn a_copy_takes_over_when_its_agent_would_compact() {
    let Some(mut scene) = begin(reaches()).await else { return };
    scene.takes_over().await;
    scene.core.stop().await;
}

/// The first copy is asked for an entry or for a session that is not there, as when its agent is slow to write it down.
#[cfg(unix)]
#[tokio::test]
async fn a_copy_waits_for_its_agent_to_write_down_what_it_said() {
    tokio::join!(comes_late("--resume-session-at"), comes_late("--resume"));
}

#[cfg(unix)]
async fn comes_late(what: &str) {
    const LATE: &str = r#"case " $* " in *" --resume-session-at "*)
    if [ ! -e "$HOME/looked" ]; then
        : > "$HOME/looked"
        left=$# last=
        while [ "$left" -gt 0 ]; do
            word=$1; shift
            [ "$last" = LATE ] && word=00000000-0000-4000-8000-000000000000
            set -- "$@" "$word"; last=$word left=$((left - 1))
        done
    fi;;
esac
exec "${0%/*}/real" "$@""#;
    let Some((folder, stage)) = set(reaches()).await else { return };
    let bin = folder.path().join("bin");
    fs::rename(bin.join("claude"), bin.join("real")).unwrap();
    crate::core::script(&bin.join("claude"), &LATE.replace("LATE", what));
    let core = start(&folder, &stage).await;
    let thread = core.thread_with(&folder, "claude").await;
    let mut scene = ruled(Scene { folder, stage, core, thread }).await;
    scene.takes_over().await;
    assert!(scene.folder.path().join("home/looked").exists());
    scene.core.stop().await;
}
