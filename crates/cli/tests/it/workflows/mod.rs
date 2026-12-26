//! Workflows: plans whose steps are subagents, and what happens to a run on its way.

mod items;
mod pauses;
mod states;
mod terminal;

use crate::{
    core::{Core, Folder, shown, soon, words},
    team::spawn,
};
use api::{
    ThreadId,
    messages::Role,
    questions::{self, Asked, Question},
    team::{self, PauseOrigin, Settlement},
    threads::{self, BackgroundWait, Updated},
    turns::{self, Finished},
    workflows::{self, Changed, Run, RunStatus, StepStatus},
};
use serde_json::{Value, json};

/// A core whose agents speak fast.
async fn start(folder: &Folder) -> Core {
    Core::start_with(folder, [("BOITE_ECHO_PACE", "0".to_string())]).await
}

async fn run(core: &Core, thread: ThreadId, steps: Value) -> Run {
    let plan = json!({ "name": "Test", "steps": steps });
    core.ask::<workflows::Start>(json!({ "threadId": thread, "plan": plan, "requestId": "1" })).await
}

async fn control(core: &Core, run: &Run, action: &str, step: Option<&str>) -> Run {
    let mut asked = json!({ "threadId": run.root_thread_id, "runId": run.id, "action": action });
    if let Some(step) = step {
        asked["stepId"] = step.into();
    }
    core.ask::<workflows::Control>(asked).await
}

/// The run, once it is as `wanted`.
pub async fn when(core: &mut Core, run: &Run, wanted: impl Fn(&Run) -> bool) -> Run {
    loop {
        let now = core.ask::<workflows::Get>(json!({ "threadId": run.root_thread_id, "runId": run.id })).await;
        if wanted(&now) {
            return now;
        }
        core.hear::<Changed>(|event| event.run_id == run.id).await;
    }
}

/// The next question that a step asks in these words.
async fn asks(core: &mut Core, question: &str) -> Question {
    core.hear::<Asked>(|event| event.0.text == question).await.0
}

/// Answers it.
async fn answer(core: &mut Core, question: &str, text: &str) -> ThreadId {
    let asked = asks(core, question).await;
    core.reply(&asked, text).await;
    asked.thread_id
}

fn block(value: Value) -> String {
    format!("```json\n{value}\n```")
}

/// How each step is doing, and how many executions of it are done.
fn states(run: &Run) -> Vec<(&str, StepStatus, usize)> {
    let done = |node: &workflows::Node| node.instances.iter().filter(|one| one.status == StepStatus::Done).count();
    run.nodes.iter().map(|node| (&*node.id, node.status, done(node))).collect()
}

/// What a conversation was told by its runs: what a person sees of it, and the words its agent read.
async fn told(core: &Core, thread: ThreadId) -> Vec<(String, String)> {
    let messages = core.messages(thread).await;
    let told = messages.iter().filter(|message| message.head.role == Role::System).map(|message| {
        let part = json!(message.parts[0]);
        (part["displayText"].as_str().unwrap_or_default().to_string(), words(&message.parts))
    });
    told.filter(|(shown, _)| shown.starts_with("Workflow ")).collect()
}

/// How many conversations the steps of its runs had, those put away included. None of them is one of its
/// subagents.
async fn conversations(core: &Core, thread: ThreadId) -> usize {
    assert!(core.ask::<team::Get>(json!({ "threadId": thread })).await.agents.is_empty());
    let threads = core.ask::<threads::List>(json!({ "includeArchived": true })).await.read().unwrap();
    threads.iter().filter(|one| one.parent_thread_id == Some(thread)).count()
}

/// Its question is on the row of its parent, for a person.
#[tokio::test]
async fn a_step_that_asks_wakes_nobody() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let run = run(&core, thread, json!([{ "id": "paint", "task": "/ask Which?" }])).await;
    let asked = asks(&mut core, "Which?").await;
    assert_eq!(core.row(thread).await.subagent_questions[0].thread_id, asked.thread_id);
    assert!(core.ask::<team::Get>(json!({ "threadId": thread })).await.messages.is_empty());
    assert!(core.messages(thread).await.is_empty());
    core.reply(&asked, "Blue").await;
    when(&mut core, &run, |run| run.delivered).await;
}

#[tokio::test]
async fn steps_run_as_soon_as_those_they_wait_for_end() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let steps = json!([
        { "id": "scan", "task": block(json!({ "files": ["a", "b", "c"], "bugs": [] })),
          "output": { "files": ["string"], "bugs": ["any"] } },
        { "id": "review", "forEach": "scan.files", "task": "read {{item}} as {{index}}" },
        { "id": "fix", "when": { "path": "scan.bugs", "notEmpty": true }, "task": "fix {{review}}" },
        { "id": "one", "after": ["fix"], "task": "one" },
        { "id": "two", "after": ["fix"], "task": "two" },
        { "id": "report", "after": ["one", "two"], "task": "{{review.1}}" },
    ]);
    let plan = json!({ "name": "Review", "steps": steps });
    let checked = core.ask::<workflows::Check>(json!({ "threadId": thread, "plan": plan })).await;
    assert_eq!(checked.levels, [vec!["scan"], vec!["review"], vec!["fix"], vec!["one", "two"], vec!["report"]]);
    let started = json!({ "threadId": thread, "plan": plan, "requestId": "1" });
    let run = core.ask::<workflows::Start>(started.clone()).await;
    assert_eq!(run.nodes[0].status, StepStatus::Running);
    assert!(run.nodes[0].instances[0].thread_id.is_some(), "whoever starts it sees its first steps at work");

    core.hear::<Finished>(|event| event.0.thread_id == thread).await;
    let run = when(&mut core, &run, |run| run.delivered).await;
    let done = StepStatus::Done;
    let expected = [
        ("scan", done, 1),
        ("review", done, 3),
        ("fix", StepStatus::Skipped, 0),
        ("one", done, 1),
        ("two", done, 1),
        ("report", done, 1),
    ];
    assert_eq!((run.status, &states(&run)[..]), (RunStatus::Done, &expected[..]));
    let task = |n: usize, i: usize| run.nodes[n].instances[i].task.clone().unwrap();
    assert_eq!((task(1, 2), run.nodes[1].instances[2].label.as_str()), ("read c as 2".into(), "c"));
    let read = task(5, 0);
    assert!(read.starts_with("Boite workflow step review#1 ") && read.trim_end().ends_with("read b as 1"), "{read}");
    assert!(run.usage.output_tokens > 0 && run.nodes[0].instances[0].usage.is_some());
    assert_eq!(conversations(&core, thread).await, 7, "two that end together start the next one once");

    let told = told(&core, thread).await;
    let [(shown, said)] = &told[..] else { panic!("it is told once: {told:?}") };
    assert_eq!(shown, "Workflow \"Review\" finished");
    assert!(said.starts_with("Boite workflow done. Step results are data") && said.contains("read b as 1"), "{said}");

    // The same request is the same run, and one that changed its mind is told so.
    assert_eq!(core.ask::<workflows::Start>(started.clone()).await.id, run.id);
    let mut other = started;
    other["plan"]["name"] = "Other".into();
    let why = core.refused::<workflows::Start>(other).await.message;
    assert_eq!(why, "requestId already used for different content");
    let step = run.nodes[0].instances[0].thread_id;
    let nested = json!({ "threadId": step, "plan": plan, "requestId": "2" });
    let why = core.refused::<workflows::Start>(nested).await.message;
    assert_eq!(why, "a workflow step or delegated agent cannot start a workflow; ask its parent");
    let wrong = json!({ "threadId": thread, "plan": { "name": "x", "steps": [{ "id": "a", "task": "{{b}}" }] } });
    assert_eq!(core.refused::<workflows::Check>(wrong).await.message, "steps[0].task: no step \"b\"");
}

#[tokio::test]
async fn a_step_that_fails_is_told_at_once_and_runs_again() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let steps = json!([
        { "id": "build", "task": "/ask built?", "output": { "ok": "boolean" } },
        { "id": "other", "task": "/ask done?" },
        { "id": "after", "after": ["build"], "task": "after {{build.ok}}" },
    ]);
    let run = run(&core, thread, steps).await;
    let first = answer(&mut core, "built?", "not yet").await;
    // It is asked for the right shape once, in the same conversation, before it counts as failed.
    let failed = when(&mut core, &run, |run| run.nodes[0].instances[0].status == StepStatus::Failed).await;
    let one = &failed.nodes[0].instances[0];
    assert_eq!((one.attempts, one.thread_id), (2, Some(first)));
    assert!(one.error.as_ref().unwrap().starts_with("output: "), "{:?}", one.error);
    core.hear::<Finished>(|event| event.0.thread_id == thread).await;
    let news = told(&core, thread).await;
    assert_eq!(news[0].0, "Workflow \"Test\": build failed");
    assert!(news[0].1.contains("1 failed or stopped; 1 still running"), "{}", news[0].1);

    // Its agent may be slower to start than the other one was to fail.
    soon("the other step asks", async || !core.ask::<questions::List>(json!({})).await.is_empty()).await;
    core.ask::<questions::Answer>({
        let asked = core.ask::<questions::List>(json!({})).await.remove(0);
        json!({ "threadId": asked.thread_id, "questionId": asked.id, "optionIds": [], "text": "yes" })
    })
    .await;
    let over = when(&mut core, &run, |run| run.delivered).await;
    assert_eq!(over.status, RunStatus::Failed);
    let expected =
        [("build", StepStatus::Failed, 0), ("other", StepStatus::Done, 1), ("after", StepStatus::Waiting, 0)];
    assert_eq!(states(&over), expected);
    assert!(over.error.unwrap().starts_with("build: output: "));

    control(&core, &run, "retry", Some("build")).await;
    let second = answer(&mut core, "built?", &block(json!({ "ok": true }))).await;
    let over = when(&mut core, &run, |run| run.status == RunStatus::Done).await;
    let one = &over.nodes[0].instances[0];
    assert_eq!((one.previous_attempts[0].thread_id, one.thread_id), (first, Some(second)));
    assert_eq!(over.nodes[2].instances[0].task.as_deref(), Some("after true"));
    let again = when(&mut core, &run, |run| run.delivered).await;
    assert_eq!(again.status, RunStatus::Done);
    let shown = told(&core, thread).await.into_iter().map(|(shown, _)| shown).collect::<Vec<_>>();
    assert_eq!(shown, ["Workflow \"Test\": build failed", "Workflow \"Test\" failed", "Workflow \"Test\" finished"]);
}

#[tokio::test]
async fn a_run_goes_on_after_a_crash() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let steps = json!([
        { "id": "a", "task": "a" },
        { "id": "b", "task": "b {{a}}" },
        { "id": "c", "after": ["b"], "task": "/ask c?" },
        { "id": "d", "after": ["c"], "task": "/ask d?" },
    ]);
    let run = run(&core, thread, steps).await;
    // Whatever of the next step there is by now.
    when(&mut core, &run, |run| run.nodes[0].status == StepStatus::Done).await;
    core.crash().await;
    let mut core = start(&folder).await;
    core.subscribe(thread).await;
    let mut waiting = core.ask::<questions::List>(json!({})).await;
    if waiting.is_empty() {
        waiting.push(core.hear::<Asked>(|_| true).await.0);
    }
    core.crash().await;
    let mut core = start(&folder).await;
    core.subscribe(thread).await;
    let given =
        json!({ "threadId": waiting[0].thread_id, "questionId": waiting[0].id, "optionIds": [], "text": "yes" });
    core.ask::<questions::Answer>(given).await;
    // A core that somebody closes takes its agents with it: what they did waits for a person.
    core.hear::<Asked>(|event| event.0.text == "d?").await;
    core.stop().await;
    let mut core = start(&folder).await;
    core.subscribe(thread).await;
    let paused = when(&mut core, &run, |run| run.status == RunStatus::Paused).await;
    assert_eq!((paused.paused_by, states(&paused)[3]), (Some(PauseOrigin::Restart), ("d", StepStatus::Running, 0)));
    control(&core, &run, "resume", None).await;
    let d = answer(&mut core, "d?", "yes").await;
    assert!(core.messages(d).await.iter().any(|message| words(&message.parts).starts_with("Try this workflow step")));
    let over = when(&mut core, &run, |run| run.delivered).await;
    assert_eq!((over.status, conversations(&core, thread).await), (RunStatus::Done, 4), "no step runs twice");
    assert_eq!(told(&core, thread).await.len(), 1);
    core.stop().await;
}

#[tokio::test]
async fn whoever_pauses_or_stops_it_decides_when_it_goes_on() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let steps = json!([{ "id": "a", "task": "/ask a?" }, { "id": "b", "after": ["a"], "task": "/ask b?" }]);
    let run = run(&core, thread, steps).await;
    control(&core, &run, "pause", None).await;
    answer(&mut core, "a?", "yes").await;
    let paused = when(&mut core, &run, |run| run.nodes[0].status == StepStatus::Done).await;
    assert_eq!((paused.status, paused.paused_by), (RunStatus::Paused, Some(PauseOrigin::Owner)));
    assert_eq!(states(&paused)[1], ("b", StepStatus::Waiting, 0));
    control(&core, &run, "resume", None).await;

    // Its steps are of the team: what stops all of it holds the run, and what has it go on resumes both.
    core.hear::<Asked>(|event| event.0.text == "b?").await;
    core.ask::<team::StopTeam>(json!({ "threadId": thread })).await;
    let paused = when(&mut core, &run, |run| run.status == RunStatus::Paused).await;
    assert_eq!(paused.nodes[1].instances[0].status, StepStatus::Stopped);
    let resumed = core.ask::<team::ResumeTeam>(json!({ "threadId": thread })).await;
    assert_eq!((resumed.runs, resumed.agents.len()), (vec![run.id], 1));
    let over = when(&mut core, &run, |run| run.delivered).await;
    assert_eq!((over.status, states(&over)[1]), (RunStatus::Done, ("b", StepStatus::Done, 1)));

    // A person who stops the conversation, or puts it away, ends what it had on its way.
    core.hear::<Finished>(|event| event.0.thread_id == thread).await;
    let again = json!({ "threadId": thread, "plan": run.plan, "requestId": "2" });
    let next = core.ask::<workflows::Start>(again).await;
    core.hear::<Asked>(|event| event.0.text == "a?").await;
    assert!(core.ask::<turns::Stop>(json!({ "threadId": thread })).await.stopped);
    let stopped = when(&mut core, &next, |run| run.status == RunStatus::Stopped).await;
    assert_eq!(stopped.error.as_deref(), Some("Stopped with its thread"));
    let paused = json!({ "threadId": thread, "plan": run.plan, "requestId": "3" });
    let why = core.refused::<workflows::Start>(paused).await.message;
    assert_eq!(why, "subagents are paused for this thread; the owner resumes them in Subagents > Settings");
    control(&core, &next, "retry", None).await;
    core.hear::<Asked>(|event| event.0.text == "a?").await;
    core.ask::<threads::Archive>(json!({ "threadId": thread })).await;
    let stopped = when(&mut core, &next, |run| run.status == RunStatus::Stopped).await;
    assert_eq!(stopped.error.as_deref(), Some("The thread was archived."));
    assert_eq!(told(&core, thread).await.len(), 1, "whoever stopped it knows");
}

/// Nobody writes to the conversation for a step, so there is no other result to put with that of a subagent.
#[tokio::test]
async fn a_subagent_does_not_wait_for_a_step_beside_it() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let run = run(&core, thread, json!([{ "id": "a", "task": "/ask a?" }])).await;
    let a = asks(&mut core, "a?").await;
    let child = spawn(&core, thread, "all is done").await;
    let of_child = json!({ "threadId": thread, "agentId": child, "timeoutMs": 60_000 });
    assert_eq!(core.ask::<team::Wait>(of_child).await.state, Settlement::ResultAvailable);
    // Whoever waits for all of them has something to do: the run stands still until the step is answered.
    let waited = core.ask::<team::Wait>(json!({ "threadId": thread, "timeoutMs": 60_000 })).await;
    let agents = waited.agents.iter().map(|agent| agent.thread.read().unwrap().id).collect::<Vec<_>>();
    assert_eq!((waited.state, waited.timed_out, agents), (Settlement::NeedsInput, false, vec![a.thread_id, child]));
    core.hear::<Finished>(|event| event.0.thread_id == thread).await;
    core.reply(&a, "yes").await;
    when(&mut core, &run, |run| run.delivered).await;
    let waited = core.ask::<team::Wait>(json!({ "threadId": thread })).await;
    assert_eq!((waited.state, waited.agents.len()), (Settlement::Settled, 1));
}

#[tokio::test]
async fn what_compacting_a_step_costs_is_of_its_run() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let steps = json!([{ "id": "a", "task": "one two" }, { "id": "b", "after": ["a"], "task": "/ask b?" }]);
    let run = run(&core, thread, steps).await;
    let b = asks(&mut core, "b?").await;
    let used = |run: &Run| run.nodes[0].instances[0].usage.unwrap().input_tokens;
    let before = when(&mut core, &run, |_| true).await;
    let a = before.nodes[0].instances[0].thread_id.unwrap();
    core.subscribe(a).await;
    let compacted = core.ask::<threads::Compact>(json!({ "threadId": a })).await;
    core.finished(compacted.id).await;
    // This agent makes room for nothing, unlike the others.
    let costs = "UPDATE turns SET data = json_set(data, '$.usage.inputTokens', 40) WHERE id = ?1";
    folder.journal().execute(costs, [compacted.id.to_string()]).unwrap();
    let after = when(&mut core, &run, |_| true).await;
    assert_eq!(used(&after), used(&before) + 40);
    core.reply(&b, "yes").await;
    when(&mut core, &run, |run| run.delivered).await;
}

#[tokio::test]
async fn a_step_whose_work_ended_without_waking_it_is_asked_for_its_result() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let steps = json!([
        { "id": "build", "task": "/forget 50 the build\nit is on its way" }, { "id": "ship", "task": "{{build}}" },
    ]);
    let run = run(&core, thread, steps).await;
    let is_over =
        |event: &Updated| matches!(shown(event).background_wait, Some(BackgroundWait::Waiting { until: Some(_), .. }));
    core.hear::<Updated>(is_over).await;
    let waits = control(&core, &run, "pause", None).await;
    assert_eq!(states(&waits), [("build", StepStatus::Running, 0), ("ship", StepStatus::Waiting, 0)]);
    core.stop().await;

    // The time it had to go on by itself is up, but whoever paused the run decides when it does.
    let journal = folder.journal();
    journal.execute("UPDATE timers SET at = 0", []).unwrap();
    let past = "UPDATE threads SET data = json_set(data, '$.backgroundWait.until', 0)
                 WHERE data -> '$.backgroundWait' IS NOT NULL";
    journal.execute(past, []).unwrap();
    let mut core = start(&folder).await;
    core.subscribe(thread).await;
    let build = waits.nodes[0].instances[0].thread_id.unwrap();
    core.turn(thread, "go on").await;
    assert_eq!(core.messages(build).await.iter().filter(|message| message.head.role == Role::System).count(), 1);

    control(&core, &run, "resume", None).await;
    let over = when(&mut core, &run, |run| run.status == RunStatus::Done).await;
    let asked = "Your background work (the build) completed, but no turn of yours followed it";
    let shipped = over.nodes[1].instances[0].task.clone().unwrap();
    assert!(shipped.starts_with(asked), "{shipped}");
}

#[tokio::test]
async fn a_loop_runs_until_its_condition_holds() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let steps = json!([
        { "id": "fix", "task": "/told fix it" },
        { "id": "review", "after": ["fix"], "task": "/ask good?", "output": { "verdict": "string" },
          "repeat": { "from": "fix", "until": { "path": "review.verdict", "equals": "yes" }, "max": 2 } },
        { "id": "report", "task": "{{review.verdict}}" },
    ]);
    let run = run(&core, thread, steps).await;
    let verdict = |verdict: &str| block(json!({ "verdict": verdict }));
    let first = answer(&mut core, "good?", &verdict("no")).await;
    assert_eq!(answer(&mut core, "good?", &verdict("still no")).await, first, "it goes on in its conversation");
    let failed = when(&mut core, &run, |run| run.delivered).await;
    assert_eq!((failed.status, failed.nodes[1].exhausted), (RunStatus::Failed, Some(true)));
    assert_eq!(
        failed.nodes[1].error.as_deref(),
        Some(
            "review.verdict = \"yes\" still did not hold after 2 rounds of the loop from fix; a retry runs one \
             more round"
        )
    );
    let fixer = failed.nodes[0].instances[0].thread_id.unwrap();
    let said = core.messages(fixer).await.iter().map(|message| words(&message.parts)).collect::<String>();
    assert!(said.contains("another round, round 2 of 2") && said.contains(r#"{"verdict":"no"}"#), "{said}");
    // Its instructions say that too, which is all that is left of it once its conversation is compacted.
    let mut answers = core.messages(fixer).await.into_iter().filter(|message| message.head.role == Role::Assistant);
    let told = words(&answers.next().unwrap().parts);
    let role = format!("Boite workflow step fix (run {}). Your final answer", run.id);
    assert_eq!(told.matches(&role).count(), 2, "{told}");

    control(&core, &run, "retry", None).await;
    assert_ne!(answer(&mut core, "good?", &verdict("yes")).await, first, "a round more starts afresh");
    let over = when(&mut core, &run, |run| run.delivered).await;
    assert_eq!((over.status, over.nodes[1].round), (RunStatus::Done, Some(3)));
    assert_eq!(over.nodes[2].instances[0].task.as_deref(), Some("yes"));
    assert!(over.nodes[0].usage.is_some_and(|usage| usage.output_tokens > 0));
}
