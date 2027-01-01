//! Plans that an agent makes and changes from its terminal.

use super::{control, start, states, told, when};
use crate::core::{Core, Folder, commands, holds, write};
use api::{
    ThreadId,
    questions::Asked,
    turns::Finished,
    workflows::{self, RunStatus, StepStatus},
};
use serde_json::{Value, json};

/// What the agent of a conversation prints when it runs these commands.
async fn typed(core: &mut Core, thread: ThreadId, lines: &[String]) -> String {
    let lines = lines.iter().map(|line| format!("workflow {line}"));
    core.rests(thread).await;
    core.answer(thread, &commands(lines)).await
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
    let run = core.ask::<workflows::List>(json!({ "threadId": thread })).await.remove(0);
    let id = run.id;
    for expected in [
        "plan: valid\ncolumn 1: look\ncolumn 2: build\ncolumn 3: clean\n",
        &format!(
            "run: {id}\nname: Ship\nstatus: running\nexecutions: 1/24\n[>] look running echo/echo\n[ ] build waiting\n[ ] clean waiting\nshown to the user: yes\nThe results arrive as one message"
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
        "[x] look done checkpoint: waiting for boite workflow continue echo/echo\n    look done thread=thr_",
        "\n[-] clean skipped error=\"Skipped on request\"\n",
        "\n[ ] end waiting\n",
        "error: step look is done; only a step that has not started changes\n",
        "\n[>] build running echo/echo\n",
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
    let kept = core.ask::<workflows::ListTemplates>(json!({ "threadId": thread })).await.remove(0);
    for expected in [
        &format!("template: {}\nname: Nightly\n", kept.id),
        "a template named \"Nightly\" already exists in this project; save the plan under a new name",
        &format!("{} \"Nightly\" 1 steps\n", kept.id),
        "\nname: Nightly\nstatus: running\n",
        "no template \"Other\"; boite workflow templates lists them",
    ] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }

    let run = core.ask::<workflows::List>(json!({ "threadId": thread })).await.remove(0);
    assert_eq!(run.template_id.as_ref(), Some(&kept.id));
    when(&mut core, &run, |run| run.delivered).await;
    let said = typed(&mut core, thread, &[format!("save Again {}", run.id)]).await;
    assert!(said.contains("name: Again\n"), "{said}");
    let mut kept_too = core.ask::<workflows::ListTemplates>(json!({ "threadId": thread })).await;
    let again = kept_too.remove(0);
    assert_eq!((again.plan.steps[0].task.as_str(), kept_too.len()), ("first", 1));
    core.ask::<workflows::RemoveTemplate>(json!({ "threadId": thread, "templateId": again.id })).await;
    let gone = json!({ "threadId": thread, "plan": run.plan, "requestId": "gone", "templateId": again.id });
    let refused = core.refused::<workflows::Start>(gone).await;
    assert_eq!(refused.message, format!("templateId: no template {}", again.id));

    // Its owner may change one, and every window hears of it.
    let asked = |plan: String| json!({ "threadId": thread, "name": "Nightly", "plan": serde_json::from_str::<Value>(&plan).unwrap() });
    let changed = core.ask::<workflows::SaveTemplate>(asked(plan("second"))).await;
    assert_eq!((&changed.id, changed.created_at), (&kept.id, kept.created_at));
    core.hear::<workflows::TemplatesChanged>(|event| event.templates_project_id == kept.project_id).await;
    let wrong = core.refused::<workflows::SaveTemplate>(asked(json!({ "name": "x", "steps": [] }).to_string())).await;
    assert!(wrong.message.contains("steps"), "{}", wrong.message);
    let gone = json!({ "threadId": thread, "templateId": kept.id });
    assert!(core.ask::<workflows::RemoveTemplate>(gone).await.removed);
    let left = core.ask::<workflows::ListTemplates>(json!({ "threadId": thread })).await;
    assert!(left.is_empty(), "both plans were removed");
    core.stop().await;
}

/// Windows writes the mark of its editor at the start of a file, and a script pipes what it makes.
#[tokio::test]
async fn a_plan_is_read_with_its_mark_and_from_a_pipe() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let plan = json!({ "name": "Any", "steps": [{ "id": "one", "task": "one" }] });
    write(folder.path(), "project/plan.json", format!("\u{FEFF}{plan}"));
    write(folder.path(), "project/piped", "boite workflow check - < plan.json");
    let said = core.answer(thread, "/run boite workflow check plan.json\n/run sh piped").await;
    assert_eq!(said.matches("plan: valid\ncolumn 1: one\n").count(), 2, "{said}");
    core.stop().await;
}

#[tokio::test]
async fn a_milestone_tells_its_agent_while_the_run_goes_on() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let plan = json!({ "name": "Ship", "steps": [
        { "id": "v0", "task": "/say it opens", "milestone": true },
        { "id": "v1", "after": ["v0"], "task": "/ask which color?" },
    ] });
    std::fs::write(folder.path().join("project/plan.json"), plan.to_string()).unwrap();
    typed(&mut core, thread, &["run plan.json".into()]).await;
    let run = core.ask::<workflows::List>(json!({ "threadId": thread })).await.remove(0);
    let asked = core.hear::<Asked>(|event| event.0.text == "which color?").await.0;
    when(&mut core, &run, |run| !run.checkpoints_noticed.is_empty()).await;
    core.rests(thread).await;
    let news = told(&core, thread).await;
    assert_eq!(news[0].0, "Workflow \"Ship\": v0 delivered");
    holds(&news[0].1, &["the run goes on without waiting for you", "it opens", "\"running\":[\"v1\"]"]);
    core.reply(&asked, "red").await;
    when(&mut core, &run, |run| run.delivered).await;
    core.rests(thread).await;
    let news = told(&core, thread).await;
    assert_eq!(
        news.iter().map(|one| &*one.0).collect::<Vec<_>>(),
        ["Workflow \"Ship\": v0 delivered", "Workflow \"Ship\" finished"]
    );
    core.stop().await;
}

#[tokio::test]
async fn a_milestone_that_the_end_of_its_run_told_is_no_news_after_a_retry() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let plan = json!({ "name": "Ship", "steps": [
        { "id": "v0", "task": "/say it opens", "milestone": true },
        { "id": "v1", "after": ["v0"], "task": "/fail no paint" },
    ] });
    write(folder.path(), "project/plan.json", plan.to_string());
    core.prompt(thread, &format!("{}\n/ask ready?", commands(["workflow run plan.json"]))).await;
    let asked = core.hear::<Asked>(|event| event.0.text == "ready?").await.0;
    let run = core.ask::<workflows::List>(json!({ "threadId": thread })).await.remove(0);
    when(&mut core, &run, |run| run.status == RunStatus::Failed).await;
    core.reply(&asked, "yes").await;
    when(&mut core, &run, |run| run.delivered).await;
    core.rests(thread).await;
    control(&core, &run, "retry", Some("v1")).await;
    when(&mut core, &run, |run| run.delivered).await;
    core.rests(thread).await;
    let news = told(&core, thread).await;
    assert_eq!(news.iter().map(|one| &*one.0).collect::<Vec<_>>(), ["Workflow \"Ship\" failed"; 2]);
    core.stop().await;
}
