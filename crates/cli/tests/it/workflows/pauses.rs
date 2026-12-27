//! A team that was stopped with runs in it, and then goes on.

use super::{asks, control, run, start, states, when};
use crate::{
    core::{Folder, repository},
    team::spawn,
};
use api::{
    team::{Configure, ResumeTeam, StopTeam},
    workflows::{RunStatus, StepStatus},
};
use serde_json::json;

/// Its run said how it ended, and somebody may have tried it again in another conversation since.
#[tokio::test]
async fn a_team_that_goes_on_does_not_take_a_step_along_that_failed() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let steps = json!([
        { "id": "saw", "task": "/fail out of wood" },
        { "id": "build", "after": ["saw"], "task": "build it" },
    ]);
    let run = run(&core, thread, steps).await;
    when(&mut core, &run, |run| run.status == RunStatus::Failed).await;
    control(&core, &run, "retry", None).await;
    when(&mut core, &run, |run| run.status == RunStatus::Failed).await;

    let child = spawn(&core, thread, "/ask mine?").await;
    asks(&mut core, "mine?").await;
    let team = json!({ "threadId": thread });
    core.ask::<StopTeam>(team.clone()).await;
    let resumed = core.ask::<ResumeTeam>(team).await;
    assert_eq!((resumed.agents, resumed.runs), (vec![child], vec![]));
    let after = when(&mut core, &run, |_| true).await;
    assert_eq!((after.status, states(&after)[1].2), (RunStatus::Failed, 0));
}

/// Whoever has the run go on, or tries one of its steps again, lifts the pause of the team as well.
#[tokio::test]
async fn a_run_that_goes_on_takes_the_steps_along_that_a_pause_stopped() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    for (action, step, before) in [("resume", None, 0), ("retry", Some("saw"), 1)] {
        let thread = core.thread(&folder).await.id;
        let steps = json!([
            { "id": "saw", "task": "/fail out of wood" },
            { "id": "look", "task": "/ask where?" },
            { "id": "build", "after": ["look"], "task": "build it" },
        ]);
        let run = run(&core, thread, steps).await;
        let looks = asks(&mut core, "where?").await.thread_id;
        when(&mut core, &run, |run| run.nodes[0].status == StepStatus::Failed).await;
        core.ask::<StopTeam>(json!({ "threadId": thread })).await;
        let paused = when(&mut core, &run, |run| run.nodes[1].status == StepStatus::Stopped).await;
        assert_eq!(paused.status, RunStatus::Paused);

        control(&core, &run, action, step).await;
        let over = when(&mut core, &run, |run| run.finished_at.is_some()).await;
        assert_eq!(over.error.as_deref(), Some("saw: out of wood"));
        let ends = [("saw", StepStatus::Failed, 0), ("look", StepStatus::Done, 1), ("build", StepStatus::Done, 1)];
        assert_eq!(states(&over), ends);
        assert_eq!(over.nodes[0].instances[0].previous_attempts.len(), before);
        assert_eq!(over.nodes[1].instances[0].thread_id, Some(looks), "it goes on where it was");
    }
}

/// What became of the worktree of a step is looked at before its run hears that it ended.
#[tokio::test]
async fn a_step_that_goes_on_at_once_is_not_taken_for_a_stopped_one() {
    let folder = Folder::new();
    repository(&folder);
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let run = run(&core, thread, json!([{ "id": "saw", "task": "/ask which?", "worktree": true }])).await;
    asks(&mut core, "which?").await;
    core.ask::<StopTeam>(json!({ "threadId": thread })).await;
    core.ask::<ResumeTeam>(json!({ "threadId": thread })).await;
    let over = when(&mut core, &run, |run| run.finished_at.is_some()).await;
    assert_eq!((over.error.as_deref(), states(&over)), (None, vec![("saw", StepStatus::Done, 1)]));
}

/// Nobody would know why a run that is over says nothing.
#[tokio::test]
async fn a_run_whose_end_waits_for_a_paused_team_says_so() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let run = run(&core, thread, json!([{ "id": "saw", "task": "/ask which?" }])).await;
    let which = asks(&mut core, "which?").await;
    // Its conversation is at work, and hears nothing before it is done.
    core.prompt(thread, "/ask more?").await;
    let more = asks(&mut core, "more?").await;
    core.reply(&which, "that one").await;
    let over = when(&mut core, &run, |run| run.status == RunStatus::Done).await;
    assert_eq!((over.delivered, over.delivery_error), (false, None));
    let paused = json!({ "enabled": true, "paused": true, "profiles": [], "anyModel": true });
    core.ask::<Configure>(json!({ "threadId": thread, "config": paused })).await;
    core.reply(&more, "no").await;
    let held = when(&mut core, &run, |_| true).await;
    assert!(!held.delivered && held.delivery_error.is_some());
    core.ask::<ResumeTeam>(json!({ "threadId": thread })).await;
    let told = when(&mut core, &run, |run| run.delivered).await;
    assert_eq!(told.delivery_error, None);
}
