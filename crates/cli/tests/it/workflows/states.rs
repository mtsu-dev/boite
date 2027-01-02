//! A run that waits for somebody, or has done all it may, and what can be done to it and around it then.

use super::{answer, asks, block, control, run, start, states, told, when};
use crate::core::{Folder, commands, git, holds, repository, shown, soon};
use api::{
    threads::{self, BackgroundWait, Updated},
    turns,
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
    // Whoever started it by hand sees in the panel that it waits for them, so its agent is not told.
    when(&mut core, &run, |run| run.nodes[0].status == StepStatus::Done).await;

    core.turn(thread, &commands(["thread done --now"])).await;
    assert!(!core.row(thread).await.archived);
    holds(&core.last_words(thread).await, &["it stays open: threadId: a workflow is still running; expected an idle"]);

    // One that somebody paused goes on for nobody else, so it ends with its conversation.
    control(&core, &run, "pause", None).await;
    core.turn(thread, &commands(["thread done --now"])).await;
    assert!(core.row(thread).await.archived);
    let over = when(&mut core, &run, |run| run.status == RunStatus::Stopped).await;
    assert_eq!(over.error.as_deref(), Some("The thread was archived."));
    assert_eq!(states(&over)[1], ("build", StepStatus::Stopped, 0));
}

#[tokio::test]
async fn a_round_whose_conversation_was_put_away_has_another() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let until = json!({ "path": "review.verdict", "equals": "yes" });
    let steps = json!([
        { "id": "fix", "task": "fix it" },
        { "id": "review", "after": ["fix"], "task": "/ask good?", "output": { "verdict": "string" },
          "repeat": { "from": "fix", "until": until, "max": 3 } },
    ]);
    let run = run(&core, thread, steps).await;
    let mut gone = vec![];
    for verdict in ["no", "still no", "yes"] {
        let asked = asks(&mut core, "good?").await;
        let now = when(&mut core, &run, |run| run.nodes[1].status == StepStatus::Running).await;
        let fix = &now.nodes[0].instances[0];
        assert!(!gone.contains(&fix.thread_id.unwrap()), "nobody looks at that one");
        assert_eq!(fix.previous_attempts.iter().map(|before| before.thread_id).collect::<Vec<_>>(), gone);
        gone.extend(fix.thread_id);
        core.ask::<threads::Archive>(json!({ "threadId": fix.thread_id })).await;
        core.reply(&asked, &block(json!({ "verdict": verdict }))).await;
    }
    let over = when(&mut core, &run, |run| run.delivered).await;
    assert_eq!((over.status, over.nodes[1].round), (RunStatus::Done, Some(3)));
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

/// The rounds of a loop go on in one conversation, and each has what it used itself.
#[tokio::test]
async fn each_round_of_a_loop_says_what_it_used() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let until = json!({ "path": "poll", "equals": "ready" });
    let steps = json!([{ "id": "poll", "task": "not yet", "repeat": { "from": "poll", "until": until, "max": 2 } }]);
    let run = run(&core, thread, steps).await;
    let over = when(&mut core, &run, |run| run.delivered).await;
    let poll = &over.nodes[0];
    let [before, now] = [&poll.previous.as_ref().unwrap()[0], &poll.instances[0]];
    assert_eq!(before.thread_id, now.thread_id);
    let [first, second] = [before, now].map(|one| one.usage.unwrap().output_tokens);
    assert!(first > 0 && second > 0, "{first} and {second}");
    assert_eq!(first + second, poll.usage.unwrap().output_tokens);

    // One that the round before left out has only what this one used.
    let more = json!({ "path": "pick.next", "equals": "work" });
    let until = json!({ "path": "end", "equals": "ready" });
    let steps = json!([
        { "id": "pick", "task": "/ask what now?", "output": { "next": "string" } },
        { "id": "work", "when": more, "task": "/say done" },
        { "id": "end", "after": ["work"], "task": "/say not yet", "repeat": { "from": "pick", "until": until, "max": 3 } },
    ]);
    let thread = core.thread(&folder).await.id;
    let run = super::run(&core, thread, steps).await;
    for now in ["work", "rest", "work"] {
        answer(&mut core, "what now?", &block(json!({ "next": now }))).await;
    }
    let over = when(&mut core, &run, |run| run.delivered).await;
    let work = &over.nodes[1];
    assert_eq!((work.round, work.previous.as_deref().map(<[_]>::len)), (Some(3), Some(0)));
    let used = work.instances[0].usage.unwrap().output_tokens;
    assert_eq!(2 * used, work.usage.unwrap().output_tokens);
}

#[tokio::test]
async fn what_a_step_left_running_ends_with_whoever_stops_it() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let steps = json!([
        { "id": "watch", "task": "/leave 600000 it passed\nit is on its way" },
        { "id": "end", "after": ["watch"], "task": "end" },
    ]);
    let run = run(&core, thread, steps).await;
    for whole in [false, true] {
        let waits = |event: &Updated| matches!(shown(event).background_wait, Some(BackgroundWait::Waiting { .. }));
        let step = shown(&core.hear::<Updated>(waits).await).id;
        assert_eq!(states(&when(&mut core, &run, |_| true).await)[0].1, StepStatus::Running, "that was no answer");
        if whole {
            control(&core, &run, "stop", None).await;
        } else {
            core.ask::<turns::Stop>(json!({ "threadId": step })).await;
        }
        let over = when(&mut core, &run, |run| run.status != RunStatus::Running).await;
        let (how, next) =
            if whole { (RunStatus::Stopped, StepStatus::Stopped) } else { (RunStatus::Failed, StepStatus::Waiting) };
        assert_eq!((over.status, states(&over)), (how, vec![("watch", StepStatus::Stopped, 0), ("end", next, 0)]));
        soon("its agent is gone", async || core.row(step).await.background_work.is_none()).await;
        if !whole {
            control(&core, &run, "retry", None).await;
        }
    }
}

#[tokio::test]
async fn a_turn_that_failed_goes_on_once_a_run_has_something_to_say() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let steps = json!([
        { "id": "look", "task": "/ask where?" },
        { "id": "build", "after": ["look"], "task": "build it {{look}}" },
    ]);
    let run = run(&core, thread, steps).await;
    let question = asks(&mut core, "where?").await;
    core.rests(thread).await;
    core.turn(thread, "go on\n/fail out of credit").await;
    assert!(core.row(thread).await.retry.is_some(), "it goes on by itself in a minute");
    assert_eq!(when(&mut core, &run, |_| true).await.status, RunStatus::Running, "that is no Stop of a person");
    core.reply(&question, "here").await;
    let goes_on = Some(turns::Operation::Resume);
    core.hear::<turns::Finished>(|event| event.0.thread_id == thread && event.0.execution.operation == goes_on).await;
    assert!(when(&mut core, &run, |_| true).await.delivered);
    let told = told(&core, thread).await;
    assert_eq!(told.len(), 1);
    holds(&told[0].1, &["build it"]);
    holds(&core.last_words(thread).await, &["Your previous turn ended on an error", "out of credit", &told[0].1]);
}

#[tokio::test]
async fn a_step_tried_again_starts_from_the_same_commit() {
    let folder = Folder::new();
    let project = repository(&folder);
    let mut core = start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let first = git(&project, &["rev-parse", "HEAD"]);
    let run = run(&core, thread, json!([{ "id": "build", "task": "/fail out of wood", "worktree": true }])).await;
    let mut tried = vec![];
    for _ in 0..2 {
        let over = when(&mut core, &run, |run| run.status == RunStatus::Failed).await;
        let step = over.nodes[0].instances[0].thread_id.unwrap();
        tried.push((step, core.row(step).await.worktree_start.unwrap().commit));
        git(&project, &["commit", "-q", "--allow-empty", "-m", "the conversation went on"]);
        control(&core, &run, "retry", None).await;
    }
    assert_ne!(tried[0].0, tried[1].0);
    assert_eq!([&tried[0].1, &tried[1].1], [&first; 2]);
}
