//! A run that waits for somebody, or has done all it may, and what can be done to it and around it then.

use super::{control, run, start, states, when};
use crate::core::{Folder, commands, holds};
use api::{
    turns::Finished,
    workflows::{RunStatus, StepStatus},
};
use serde_json::json;

#[tokio::test]
async fn an_agent_is_not_done_while_its_run_is_at_work() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let steps = json!([
        { "id": "look", "task": "all is in place", "checkpoint": true },
        { "id": "build", "after": ["look"], "task": "build" },
    ]);
    let run = run(&core, thread, steps).await;
    when(&mut core, &run, |run| !run.checkpoints_noticed.is_empty()).await;
    core.hear::<Finished>(|event| event.0.thread_id == thread).await;

    core.turn(thread, &commands(["thread done --now"])).await;
    assert!(!core.row(thread).await.archived);
    holds(&core.last_words(thread).await, &["it stays open: threadId: a workflow is still running; expected an idle"]);

    // One that somebody paused goes on for nobody else, so it ends with its conversation.
    control(&core, &run, "pause", None).await;
    core.turn(thread, &commands(["thread done --now"])).await;
    assert!(core.row(thread).await.archived);
    let over = when(&mut core, &run, |run| run.status == RunStatus::Stopped).await;
    assert_eq!(over.error.as_deref(), Some("The thread was archived."));
    assert_eq!(states(&over)[1], ("build", StepStatus::Waiting, 0));
}

#[tokio::test]
async fn a_loop_that_ran_out_of_rounds_has_one_more_for_each_retry() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let until = json!({ "path": "poll", "equals": "ready" });
    let steps = json!([
        { "id": "poll", "task": "not yet", "repeat": { "from": "poll", "until": until, "max": 2 } },
        { "id": "end", "after": ["poll"], "task": "end" },
    ]);
    let run = run(&core, thread, steps).await;
    for rounds in [2, 3] {
        let failed = when(&mut core, &run, |run| run.delivered && run.status == RunStatus::Failed).await;
        let poll = &failed.nodes[0];
        assert_eq!((poll.status, poll.round, poll.exhausted), (StepStatus::Failed, Some(rounds), Some(true)));
        holds(&failed.error.unwrap(), &[&format!("still did not hold after {rounds} rounds of the loop from poll")]);
        assert_eq!(failed.nodes[1].status, StepStatus::Waiting);
        control(&core, &run, "retry", Some("poll")).await;
    }
    let stopped = control(&core, &run, "stop", None).await;
    assert_eq!(stopped.status, RunStatus::Stopped);
}
