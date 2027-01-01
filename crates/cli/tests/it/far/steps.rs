//! Steps of a workflow that run on another machine: the run stays here, and goes by what that machine says of each.

use super::{Far, far};
use crate::{
    core::{Core, Folder, commands, words, write},
    group::AsItIs,
    team::alone,
};
use api::{
    ThreadId,
    messages::Role,
    questions,
    team::{self, Child},
    threads::{self, Thread, ThreadStatus},
    workflows::{self, Changed, Run, RunStatus, StepStatus},
};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::timeout;

/// Before the harness gives up: what the run is at says more.
const LATE: Duration = Duration::from_secs(60);

impl Far {
    async fn run(&self, id: &str, steps: Value) -> Run {
        let plan = json!({ "name": id, "steps": steps });
        self.near.ask::<workflows::Start>(json!({ "threadId": self.parent, "plan": plan, "requestId": id })).await
    }

    async fn control(&self, run: &Run, action: &str) -> Run {
        let asked = json!({ "threadId": self.parent, "runId": run.id, "action": action });
        self.near.ask::<workflows::Control>(asked).await
    }

    async fn when(&mut self, run: &Run, wanted: impl Fn(&Run) -> bool) -> Run {
        loop {
            let asked = json!({ "threadId": self.parent, "runId": run.id });
            let now = self.near.ask::<workflows::Get>(asked).await;
            if wanted(&now) {
                return now;
            }
            let news = self.near.hear::<Changed>(|event| event.run_id == run.id);
            assert!(timeout(LATE, news).await.is_ok(), "nothing more came of {now:?}");
        }
    }

    /// The question of a step, as the parent sees it, once it does.
    async fn question(&mut self) -> Value {
        loop {
            let mut row = self.near.open(self.parent).await;
            if let Some(asking) = row["subagentQuestions"].get_mut(0) {
                return asking.take();
            }
            let parent = self.parent;
            let news = self.near.hear::<threads::Updated>(|event| event.0.read().unwrap().id == parent);
            if timeout(LATE, news).await.is_err() {
                let runs = self.near.ask::<AsItIs<workflows::List>>(json!({ "threadId": parent })).await;
                panic!("no question came: {runs}");
            }
        }
    }

    /// What the machine has of the steps it was given: all but its first conversation, which is its own.
    async fn steps(&self) -> Vec<Thread> {
        let mut all: Vec<Thread> =
            self.far.ask::<threads::List>(json!({ "includeArchived": true })).await.read().unwrap();
        all.sort_by_key(|thread| thread.created_at);
        all.split_off(1)
    }
}

/// What a conversation was begun with.
async fn brief(core: &Core, thread: ThreadId) -> String {
    words(&core.first_messages(thread).await[0].parts)
}

/// A person answers it where it was asked.
async fn answer(far: &Core, text: &str) {
    let asked = far.ask::<questions::List>(json!({})).await.pop().expect("it is asked there");
    let given = json!({ "threadId": asked.thread_id, "questionId": asked.id, "optionIds": [], "text": text });
    far.ask::<questions::Answer>(given).await;
}

fn block(value: Value) -> String {
    format!("```json\n{value}\n```")
}

/// The answer to `[question]` ends the step that asks it, which the test agent of either Boite knows.
async fn live(mut it: Far) {
    let machine = it.machine[..8].to_string();
    let unknown = json!({ "name": "x", "steps": [{ "id": "a", "task": "a", "machine": "nowhere" }] });
    let why = it.near.refused::<workflows::Check>(json!({ "threadId": it.parent, "plan": unknown })).await.message;
    assert!(why.starts_with("steps[0].machine: no machine nowhere in this group; the others are"), "{why}");

    let steps = json!([
        { "id": "scan", "task": "The shed is old" },
        { "id": "read", "machine": machine, "task": "It says: {{scan}}" },
        { "id": "ask", "machine": machine, "after": ["read"], "task": "[question] The shed is blue" },
        { "id": "report", "after": ["read"], "task": "Then: {{ask}}" },
    ]);
    let run = it.run("Read", steps).await;
    let failed = it.when(&run, |run| run.nodes[1].status == StepStatus::Failed).await;
    let why = failed.nodes[1].instances[0].error.clone().unwrap();
    assert!(why.contains("boite settings request groupThreads true --machine"), "{why}");
    it.let_in().await;
    it.control(&run, "retry").await;

    let asking = it.question().await;
    assert_eq!(asking["machine"]["coreId"], it.machine);
    let now = it.when(&run, |run| run.nodes[2].status == StepStatus::Running).await;
    let result = |index: usize| now.nodes[index].instances[0].result.as_ref().unwrap();
    // Not what it said: the test agent of the other Boite says all that it was told, which is more than a step passes on.
    let scan = result(0).chars().take(20).collect::<String>();
    let read = brief(&it.far, it.steps().await[0].id).await;
    assert!(read.contains(&format!("It says: {scan}")), "{read}");
    let there = now.nodes[2].instances[0].machine.clone().unwrap();
    assert_eq!(there.core_id.as_ref(), Some(&it.machine));
    assert_eq!(now.nodes[2].instances[0].thread_id, None, "it has no conversation here");
    answer(&it.far, "short").await;
    let done = it.when(&run, |run| run.delivered).await;
    assert_eq!(done.status, RunStatus::Done, "{done:?}");
    let blue = done.nodes[2].instances[0].result.as_ref().unwrap().chars().take(20).collect::<String>();
    let there = it.far.first_messages(it.steps().await[1].id).await;
    assert!(there.iter().any(|message| words(&message.parts).trim_start().starts_with(&blue)), "{blue} {there:?}");
    let report = brief(&it.near, done.nodes[3].instances[0].thread_id.unwrap()).await;
    assert!(report.contains(&format!("Then: {blue}")), "{report}");
    assert!(done.nodes[1].instances[0].usage.is_some(), "what it took there counts here");
    let agents: Vec<Child> = serde_json::from_value(it.team().await["agents"].take()).unwrap();
    assert!(agents.is_empty(), "a step is no subagent");
    assert_eq!(it.steps().await.len(), 2);

    // One whose answer has not the shape that was asked for is told so once.
    let shape = json!([{ "id": "count", "machine": machine, "task": "Many", "output": { "n": "number" } }]);
    let run = it.run("Shape", shape).await;
    let over = it.when(&run, |run| run.status == RunStatus::Failed).await;
    let one = &over.nodes[0].instances[0];
    assert_eq!(one.error.as_deref(), Some("output: the answer has no ```json block"));
    assert_eq!((one.attempts, one.machine.as_ref().unwrap().corrections), (1, 1), "{one:?}");

    // One that is stopped here is stopped there.
    let run = it.run("Stop", json!([{ "id": "ask", "machine": machine, "task": "[question]" }])).await;
    it.question().await;
    let stopped = it.control(&run, "stop").await;
    assert_eq!((stopped.status, stopped.nodes[0].status), (RunStatus::Stopped, StepStatus::Stopped));
    while it.steps().await.iter().any(|thread| thread.status == ThreadStatus::Waiting) {
        it.far.hear::<threads::Updated>(|_| true).await;
    }
    assert!(it.far.ask::<questions::List>(json!({})).await.is_empty());
}

#[tokio::test]
async fn a_step_runs_on_another_machine() {
    let folders = [Folder::new(), Folder::new()];
    live(far(alone(&folders[0]).await, alone(&folders[1]).await, &folders).await).await;
}

#[tokio::test]
async fn a_step_runs_on_a_machine_that_did_not_change_yet() {
    let folders = [Folder::new(), Folder::new()];
    let Some(shipped) = Core::shipped(&folders[1]).await else { return };
    live(far(alone(&folders[0]).await, shipped, &folders).await).await;
}

#[tokio::test]
async fn a_machine_that_did_not_change_yet_has_a_step_run_here() {
    let folders = [Folder::new(), Folder::new()];
    let Some(shipped) = Core::shipped(&folders[0]).await else { return };
    live(far(shipped, alone(&folders[1]).await, &folders).await).await;
}

/// Whichever of the two ends on the way, the step runs once, and what it says is heard once.
#[tokio::test]
async fn a_step_goes_on_there_while_this_machine_is_away() {
    let folders = [Folder::new(), Folder::new()];
    let mut it = far(alone(&folders[0]).await, alone(&folders[1]).await, &folders).await;
    it.let_in().await;
    let machine = it.machine[..8].to_string();
    let steps = json!([
        { "id": "scan", "task": block(json!({ "files": ["a", "b"] })), "output": { "files": ["string"] } },
        { "id": "read", "machine": machine, "forEach": "scan.files", "task": block(json!({ "text": "It says {{item}}" })),
          "output": { "text": "string" } },
        { "id": "ask", "machine": machine, "after": ["read"], "output": { "is": "string" },
          "task": format!("/ask Which?\n/say {}", block(json!({ "is": 1 }))) },
        { "id": "report", "task": "{{ask.is}}" },
    ]);
    let run = it.run("Away", steps).await;
    it.question().await;
    it.near.crash().await;
    // Its answer has another shape than the one that was asked for, which it is told once this machine is back.
    answer(&it.far, "/say well").await;
    it.near = Core::start(&folders[0]).await;
    it.near.subscribe(it.parent).await;
    let over = it.when(&run, |run| run.nodes[2].status == StepStatus::Failed).await;
    assert_eq!(over.nodes[1].instances[1].output, Some(json!({ "text": "It says b" })));
    let one = &over.nodes[2].instances[0];
    assert_eq!((one.attempts, one.machine.as_ref().unwrap().corrections), (1, 1), "{one:?}");
    let there = it.steps().await;
    assert_eq!(there.len(), 3);
    let read = it.far.messages(there[2].id).await;
    let read: Vec<_> =
        read.iter().filter(|one| one.head.role != Role::Assistant).map(|one| words(&one.parts)).collect();
    let told = read.iter().filter(|text| text.contains("does not match this workflow step")).count();
    assert_eq!(told, 1, "{read:?}");
    assert!(!read[0].contains("boite workflow output"), "it cannot return it from there: {}", read[0]);
    assert_eq!(it.near.ask::<team::Get>(json!({ "threadId": it.parent })).await.agents.len(), 0);
}

#[tokio::test]
async fn an_agent_hears_that_a_step_there_works_for_long() {
    let folders = [Folder::new(), Folder::new()];
    let mut it = far(alone(&folders[0]).await, alone(&folders[1]).await, &folders).await;
    it.let_in().await;
    let task = "/compact\n/say half of it is there\n/compact\n/ask go on?";
    let plan = json!({ "name": "Long", "steps": [{ "id": "dig", "machine": it.machine[..8], "task": task }] });
    write(folders[0].path(), "project/plan.json", plan.to_string());
    it.near.turn(it.parent, &commands(["workflow run plan.json"])).await;
    it.woken("its context summed up 2 times").await;
    it.question().await;
    answer(&it.far, "yes").await;
    it.woken("Boite workflow done").await;
}
