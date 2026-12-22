//! Workflows: plans whose steps are subagents, and what happens to a run on its way.

use crate::{
    core::{Core, Folder, words},
    workspace::{ask, refused},
};
use api::{
    ThreadId,
    messages::Role,
    questions::{self, Asked},
    team::{self, PauseOrigin},
    threads::{self, ThreadParams},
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
    ask::<workflows::Start>(core, json!({ "threadId": thread, "plan": plan, "requestId": "1" })).await
}

async fn control(core: &Core, run: &Run, action: &str, step: Option<&str>) -> Run {
    let mut asked = json!({ "threadId": run.root_thread_id, "runId": run.id, "action": action });
    if let Some(step) = step {
        asked["stepId"] = step.into();
    }
    ask::<workflows::Control>(core, asked).await
}

/// The run, once it is as `wanted`.
async fn when(core: &mut Core, run: &Run, wanted: impl Fn(&Run) -> bool) -> Run {
    loop {
        let now = ask::<workflows::Get>(core, json!({ "threadId": run.root_thread_id, "runId": run.id })).await;
        if wanted(&now) {
            return now;
        }
        core.hear::<Changed>(|event| event.run_id == run.id).await;
    }
}

/// Answers the next question that a step asks in these words.
async fn answer(core: &mut Core, question: &str, text: &str) -> ThreadId {
    let asked = core.hear::<Asked>(|event| event.0.text == question).await.0;
    let given = json!({ "threadId": asked.thread_id, "questionId": asked.id, "optionIds": [], "text": text });
    ask::<questions::Answer>(core, given).await;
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

/// How many conversations the steps of its runs had. None of them is one of its subagents.
async fn conversations(core: &Core, thread: ThreadId) -> usize {
    assert!(ask::<team::Get>(core, json!({ "threadId": thread })).await.agents.is_empty());
    let threads = ask::<threads::List>(core, json!({})).await.read().unwrap();
    threads.iter().filter(|one| one.parent_thread_id == Some(thread)).count()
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
    let checked = ask::<workflows::Check>(&core, json!({ "threadId": thread, "plan": plan })).await;
    assert_eq!(checked.levels, [vec!["scan"], vec!["review"], vec!["fix"], vec!["one", "two"], vec!["report"]]);
    let started = json!({ "threadId": thread, "plan": plan, "requestId": "1" });
    let run = ask::<workflows::Start>(&core, started.clone()).await;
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
    assert_eq!(ask::<workflows::Start>(&core, started.clone()).await.id, run.id);
    let mut other = started;
    other["plan"]["name"] = "Other".into();
    let why = refused::<workflows::Start>(&core, other).await.message;
    assert_eq!(why, "requestId already used for different content");
    let step = run.nodes[0].instances[0].thread_id;
    let nested = json!({ "threadId": step, "plan": plan, "requestId": "2" });
    let why = refused::<workflows::Start>(&core, nested).await.message;
    assert_eq!(why, "a workflow step or delegated agent cannot start a workflow; ask its parent");
    let wrong = json!({ "threadId": thread, "plan": { "name": "x", "steps": [{ "id": "a", "task": "{{b}}" }] } });
    assert_eq!(refused::<workflows::Check>(&core, wrong).await.message, "steps[0].task: no step \"b\"");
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

    ask::<questions::Answer>(&core, {
        let asked = ask::<questions::List>(&core, json!({})).await.remove(0);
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
    core.call::<threads::Subscribe>(ThreadParams { thread_id: thread }).await;
    let mut waiting = ask::<questions::List>(&core, json!({})).await;
    if waiting.is_empty() {
        waiting.push(core.hear::<Asked>(|_| true).await.0);
    }
    core.crash().await;
    let mut core = start(&folder).await;
    core.call::<threads::Subscribe>(ThreadParams { thread_id: thread }).await;
    let given =
        json!({ "threadId": waiting[0].thread_id, "questionId": waiting[0].id, "optionIds": [], "text": "yes" });
    ask::<questions::Answer>(&core, given).await;
    // A core that somebody closes takes its agents with it: what they did waits for a person.
    core.hear::<Asked>(|event| event.0.text == "d?").await;
    core.stop().await;
    let mut core = start(&folder).await;
    core.call::<threads::Subscribe>(ThreadParams { thread_id: thread }).await;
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
    ask::<team::StopTeam>(&core, json!({ "threadId": thread })).await;
    let paused = when(&mut core, &run, |run| run.status == RunStatus::Paused).await;
    assert_eq!(paused.nodes[1].instances[0].status, StepStatus::Stopped);
    let resumed = ask::<team::ResumeTeam>(&core, json!({ "threadId": thread })).await;
    assert_eq!((resumed.runs, resumed.agents.len()), (vec![run.id], 1));
    let over = when(&mut core, &run, |run| run.delivered).await;
    assert_eq!((over.status, states(&over)[1]), (RunStatus::Done, ("b", StepStatus::Done, 1)));

    // A person who stops the conversation, or puts it away, ends what it had on its way.
    core.hear::<Finished>(|event| event.0.thread_id == thread).await;
    let again = json!({ "threadId": thread, "plan": run.plan, "requestId": "2" });
    let next = ask::<workflows::Start>(&core, again).await;
    core.hear::<Asked>(|event| event.0.text == "a?").await;
    assert!(ask::<turns::Stop>(&core, json!({ "threadId": thread })).await.stopped);
    let stopped = when(&mut core, &next, |run| run.status == RunStatus::Stopped).await;
    assert_eq!(stopped.error.as_deref(), Some("Stopped with its thread"));
    let paused = json!({ "threadId": thread, "plan": run.plan, "requestId": "3" });
    let why = refused::<workflows::Start>(&core, paused).await.message;
    assert_eq!(why, "subagents are paused for this thread; the owner resumes them in Subagents > Settings");
    control(&core, &next, "retry", None).await;
    core.hear::<Asked>(|event| event.0.text == "a?").await;
    ask::<threads::Archive>(&core, json!({ "threadId": thread })).await;
    let stopped = when(&mut core, &next, |run| run.status == RunStatus::Stopped).await;
    assert_eq!(stopped.error.as_deref(), Some("The thread was archived."));
    assert_eq!(told(&core, thread).await.len(), 1, "whoever stopped it knows");
}

#[tokio::test]
async fn a_loop_runs_until_its_condition_holds() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let steps = json!([
        { "id": "fix", "task": "fix it" },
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

    control(&core, &run, "retry", None).await;
    assert_ne!(answer(&mut core, "good?", &verdict("yes")).await, first, "a round more starts afresh");
    let over = when(&mut core, &run, |run| run.delivered).await;
    assert_eq!((over.status, over.nodes[1].round), (RunStatus::Done, Some(3)));
    assert_eq!(over.nodes[2].instances[0].task.as_deref(), Some("yes"));
    assert!(over.nodes[0].usage.is_some_and(|usage| usage.output_tokens > 0));
}

/// What the agent of a conversation prints when it runs these commands.
async fn typed(core: &mut Core, thread: ThreadId, lines: &[String]) -> String {
    let prompt = lines.iter().map(|line| format!("/run boite workflow {line}\n")).collect::<String>();
    let turn = core.prompt(thread, &prompt).await.id;
    core.finished(turn).await;
    let messages = core.messages(thread).await;
    words(&messages.iter().rfind(|message| message.head.turn_id == turn).unwrap().parts)
}

#[tokio::test]
async fn an_agent_plans_and_changes_its_plan_from_a_terminal() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let plan = json!({ "name": "Ship", "steps": [
        { "id": "look", "task": "/run boite workflow output {\"n\":4}", "output": { "n": "number" }, "checkpoint": true },
        { "id": "build", "after": ["look"], "task": "build" },
        { "id": "clean", "after": ["build"], "task": "clean" },
    ] });
    std::fs::write(folder.path().join("project/plan.json"), plan.to_string()).unwrap();
    let said = typed(&mut core, thread, &["check plan.json".into(), "run plan.json".into(), "list".into()]).await;
    let run = ask::<workflows::List>(&core, json!({ "threadId": thread })).await.remove(0);
    let id = run.id;
    for expected in [
        "plan: valid\ncolumn 1: look\ncolumn 2: build\ncolumn 3: clean\n",
        &format!(
            "run: {id}\nname: Ship\nstatus: running\nexecutions: 1/24\n[>] look running\n[ ] build waiting\n[ ] clean waiting\nThe results arrive as one message"
        ),
        &format!("\n{id} running \"Ship\" 0/3 steps\n"),
    ] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }

    let held = when(&mut core, &run, |run| !run.checkpoints_noticed.is_empty()).await;
    assert_eq!(held.nodes[0].instances[0].output, Some(json!({ "n": 4 })));
    core.hear::<Finished>(|event| event.0.thread_id == thread).await;
    let news = told(&core, thread).await;
    assert_eq!(news[0].0, "Workflow \"Ship\" waits after look");
    let said = typed(
        &mut core,
        thread,
        &[
            format!("show {id}"),
            format!("edit {id} {}", json!({ "id": "build", "task": "build {{look.n}} times", "title": "Make" })),
            format!("skip {id} clean"),
            format!("extend {id} {}", json!([{ "id": "end", "after": ["clean"], "task": "end" }])),
            format!("edit {id} {}", json!({ "id": "look", "task": "x" })),
            format!("continue {id} look"),
        ],
    )
    .await;
    for expected in [
        "[x] look done checkpoint: waiting for boite workflow continue\n    look done thread=thr_",
        "\n[-] clean skipped error=\"Skipped on request\"\n",
        "\n[ ] end waiting\n",
        "error: step look is done; only a step that has not started changes\n",
        "\n[>] build running\n",
    ] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }
    let over = when(&mut core, &run, |run| run.delivered).await;
    assert_eq!(over.nodes[1].instances[0].task.as_deref(), Some("build 4 times"));
    let done = StepStatus::Done;
    assert_eq!(
        states(&over),
        [("look", done, 1), ("build", done, 1), ("clean", StepStatus::Skipped, 0), ("end", done, 1)]
    );
    let said = typed(&mut core, thread, &[format!("show {id} look"), "output 1".into(), format!("stop {id}")]).await;
    for expected in [
        "\n      {\"n\":4}\n",
        "error: boite workflow output works only inside a workflow step\n",
        "error: the run is done already\n",
    ] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }
}

#[tokio::test]
async fn a_plan_is_kept_for_its_project_and_runs_by_its_name() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let plan = |task: &str| json!({ "name": "Any", "steps": [{ "id": "one", "task": task }] }).to_string();
    let lines = ["save Nightly plan.json", "save Nightly plan.json", "templates", "start nightly", "start Other"];
    std::fs::write(folder.path().join("project/plan.json"), plan("first")).unwrap();
    let said = typed(&mut core, thread, &lines.map(String::from)).await;
    let kept = ask::<workflows::ListTemplates>(&core, json!({ "threadId": thread })).await.remove(0);
    for expected in [
        &format!("template: {}\nname: Nightly\n", kept.id),
        "a template named \"Nightly\" already exists in this project; save the plan under a new name",
        &format!("{} \"Nightly\" 1 steps\n", kept.id),
        "\nname: Nightly\nstatus: running\n",
        "no template \"Other\"; boite workflow templates lists them",
    ] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }

    // Its owner may change one, and every window hears of it.
    let asked = |plan: String| json!({ "threadId": thread, "name": "Nightly", "plan": serde_json::from_str::<Value>(&plan).unwrap() });
    let changed = ask::<workflows::SaveTemplate>(&core, asked(plan("second"))).await;
    assert_eq!((&changed.id, changed.created_at), (&kept.id, kept.created_at));
    core.hear::<workflows::TemplatesChanged>(|event| event.templates_project_id == kept.project_id).await;
    let wrong = refused::<workflows::SaveTemplate>(&core, asked(json!({ "name": "x", "steps": [] }).to_string())).await;
    assert!(wrong.message.contains("steps"), "{}", wrong.message);
    let gone = json!({ "threadId": thread, "templateId": kept.id });
    assert!(ask::<workflows::RemoveTemplate>(&core, gone).await.removed);
    assert!(ask::<workflows::ListTemplates>(&core, json!({ "threadId": thread })).await.is_empty());
    core.stop().await;
}
