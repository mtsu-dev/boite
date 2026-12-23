//! A step that runs once for each item of a list, and what its conversations are to the run afterwards.

use super::{answer, asks, block, run, start, states, told, when};
use crate::core::{Core, Folder, holds, soon};
use api::{
    ThreadId,
    letters::Origin,
    team,
    workflows::{self, Run, RunStatus, StepStatus},
};
use serde_json::json;

/// What the steps of a run said to whoever started it, outside of the run.
async fn results(core: &Core, thread: ThreadId) -> Vec<String> {
    let team = core.ask::<team::Get>(json!({ "threadId": thread })).await;
    let results = team.messages.into_iter().filter(|letter| letter.origin == Origin::Result);
    results.map(|letter| letter.text).collect()
}

#[tokio::test]
async fn an_item_that_fails_holds_up_no_other() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let steps = json!([
        { "id": "list", "task": block(json!({ "items": ["/fail no luck", "/ask two?", "/ask three?"] })),
          "output": { "items": ["string"] } },
        { "id": "each", "forEach": "list.items", "task": "{{item}}" },
    ]);
    let plan = json!({ "name": "Test", "steps": steps, "limits": { "maxConcurrent": 2 } });
    let run = core.ask::<workflows::Start>(json!({ "threadId": thread, "plan": plan, "requestId": "1" })).await;
    let two = answer(&mut core, "two?", "yes").await;
    let three = asks(&mut core, "three?").await;
    // It is told while the others work, with what can be done about it.
    let failed = when(&mut core, &run, |run| !run.failures_noticed.is_empty()).await;
    assert_eq!(failed.status, RunStatus::Running);
    let asks = format!("boite workflow retry {} each", run.id);
    let news = told(&core, thread).await.remove(0).1;
    holds(&news, &["Other steps and fan-out items continue.", &asks]);
    core.reply(&three, "yes").await;
    let over = when(&mut core, &run, |run| run.delivered).await;
    assert_eq!((over.status, states(&over)[1]), (RunStatus::Failed, ("each", StepStatus::Failed, 2)));
    let items = &over.nodes[1].instances;
    assert_eq!((items[0].status, items[1].thread_id), (StepStatus::Failed, Some(two)));
    let first = items[0].thread_id.unwrap();

    super::control(&core, &run, "retry", None).await;
    let over =
        when(&mut core, &run, |run| run.delivered && !run.nodes[1].instances[0].previous_attempts.is_empty()).await;
    let again = &over.nodes[1].instances;
    assert_ne!(again[0].thread_id, Some(first), "it starts afresh");
    assert_eq!(again[1].thread_id, Some(two), "what is done is done");

    // Both conversations can be given more, which is between them and whoever gives it.
    for (at, (to, text)) in [(first, "what was wrong?"), (two, "and the next?")].into_iter().enumerate() {
        let params = json!({ "threadId": thread, "toThreadId": to, "text": text, "requestId": text });
        core.ask::<team::Send>(params).await;
        soon("its result", async || results(&core, thread).await.len() == at + 1).await;
        let told = results(&core, thread).await;
        assert!(told.iter().any(|said| said.contains(text)), "{told:?}");
    }
    let still = when(&mut core, &run, |_| true).await;
    let kept = |run: &Run| {
        let steps = run.nodes.iter().flat_map(|node| &node.instances);
        steps.map(|one| (one.status, one.thread_id, one.result.clone(), one.finished_at)).collect::<Vec<_>>()
    };
    assert_eq!((still.status, kept(&still)), (over.status, kept(&over)), "it only costs more");
}

#[tokio::test]
async fn a_step_that_never_ran_is_told_too() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let steps = json!([
        { "id": "long", "task": "/ask long?" },
        { "id": "list", "task": block(json!({ "items": "not a list" })), "output": { "items": "any" } },
        { "id": "each", "forEach": "list.items", "task": "do {{item}}" },
    ]);
    let run = run(&core, thread, steps).await;
    let long = asks(&mut core, "long?").await;
    let failed = when(&mut core, &run, |run| !run.failures_noticed.is_empty()).await;
    assert_eq!((failed.status, failed.nodes[2].status), (RunStatus::Running, StepStatus::Failed));
    holds(&told(&core, thread).await.remove(0).1, &[r#""step":"each""#]);
    core.reply(&long, "yes").await;
    assert_eq!(when(&mut core, &run, |run| run.delivered).await.status, RunStatus::Failed);
}
