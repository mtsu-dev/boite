//! A prompt that takes no more words gives way to the message that waits: it ends once its tool did, and what it had not
//! answered yet is not lost.

use super::fakes::Scene;
use crate::{core::soon, team::spawn};
use api::{
    activity::{CourseStatus, SetActivity},
    team,
    turns::TurnStatus,
};
use serde_json::json;

#[tokio::test]
async fn a_prompt_that_takes_no_words_ends_for_the_message_that_waits() {
    let mut scene = Scene::open().await;
    let slow = scene.core.prompt(scene.thread, "slow step").await;
    scene.core.writes().await;
    scene.queue(false).await;
    assert_eq!(scene.count("session/cancel"), 0, "not in the middle of a call");
    scene.step().await;
    assert_eq!(scene.core.finished(slow.id).await.status, TurnStatus::Stopped);
    let next = scene.ends().await;
    assert_eq!((next.status, &*scene.core.last_words(scene.thread).await), (TurnStatus::Done, "Fine."));
    assert_eq!((scene.count("session/new"), scene.count("session/cancel")), (1, 1), "it is told in the same process");
    let heard = scene.heard();
    let last = heard.iter().rfind(|line| line.contains("session/prompt")).unwrap();
    assert!(!last.contains("slow step"), "this process has heard that already: {last}");
    scene.core.stop().await;
}

/// Whoever waits for what comes of a prompt has it whole: a loop would not go on after one that was cut, and a parent
/// would read half a result.
#[tokio::test]
async fn a_prompt_that_others_wait_for_ends_by_itself() {
    let mut scene = Scene::open().await;
    let thread = scene.thread;
    let every = json!({ "threadId": thread, "loop": { "prompt": "hello", "intervalMs": 3_600_000 } });
    scene.core.ask::<SetActivity>(every).await;
    assert_eq!(scene.ends().await.status, TurnStatus::Done);
    let own = scene.core.prompt(thread, "one step").await.id;
    scene.queue(false).await;
    scene.step().await;
    let ends = [scene.ends().await, scene.ends().await];
    assert_eq!((ends[0].id, ends.map(|turn| turn.status)), (own, [TurnStatus::Done; 2]));
    assert_eq!(scene.count("session/cancel"), 0);
    let activity = scene.core.ask::<SetActivity>(json!({ "threadId": thread })).await;
    assert_eq!(activity.r#loop.unwrap().course.status, CourseStatus::Active);

    // Its parent gave it this.
    let child = spawn(&scene.core, thread, "one step").await;
    scene.queue_in(child, false).await;
    scene.step().await;
    let ends = [scene.ends().await, scene.ends().await];
    assert_eq!(ends.map(|turn| (turn.thread_id, turn.status)), [(child, TurnStatus::Done); 2]);
    assert_eq!(scene.count("session/cancel"), 0);
    scene.core.stop().await;
}

/// The parent of a child hears what came of the message, and not of the prompt that gave way to it.
#[tokio::test]
async fn a_parent_hears_of_the_last_of_both() {
    let mut scene = Scene::open().await;
    let child = spawn(&scene.core, scene.thread, "hello").await;
    assert_eq!([scene.ends().await.thread_id, scene.ends().await.thread_id], [child, scene.thread]);
    scene.core.prompt(child, "slow step").await;
    scene.queue_in(child, false).await;
    scene.step().await;
    let ends = [scene.ends().await, scene.ends().await, scene.ends().await];
    let expected = [(child, TurnStatus::Stopped), (child, TurnStatus::Done), (scene.thread, TurnStatus::Done)];
    assert_eq!(ends.map(|turn| (turn.thread_id, turn.status)), expected);
    let team = scene.core.ask::<team::Get>(json!({ "threadId": scene.thread })).await;
    let told: Vec<_> = team.messages.iter().map(|letter| letter.text.lines().next().unwrap_or_default()).collect();
    assert_eq!(told, ["hello: done"; 2]);
    scene.core.stop().await;
}

/// The person pauses the queue, or stops, while the agent has not said yet that it gave way. Nothing goes by itself, and
/// the next prompt still carries the request that was cut, once.
#[tokio::test]
async fn a_queue_paused_while_a_prompt_gives_way_keeps_both_requests() {
    for is_stopped in [false, true] {
        let mut scene = Scene::open().await;
        std::fs::write(scene.folder.path().join("bin/fake.loads"), "").unwrap();
        let slow = scene.core.prompt(scene.thread, "it holds a slow step").await;
        scene.core.writes().await;
        scene.queue(false).await;
        scene.step().await;
        soon("the agent is asked to give way", async || scene.count("session/cancel") == 1).await;
        scene.queue(true).await;
        if is_stopped {
            let stop = json!({ "threadId": scene.thread });
            assert!(scene.core.ask::<api::turns::Stop>(stop).await.stopped);
        }
        scene.step().await;
        let ended = scene.core.finished(slow.id).await;
        let kept = ended.execution.queued_input_session.as_deref();
        assert_eq!((ended.status, kept), (TurnStatus::Stopped, (!is_stopped).then_some("s")));

        scene = scene.restart().await;
        assert_eq!(scene.count("session/prompt"), 1, "the queue waits for the person");
        scene.queue(false).await;
        let next = scene.ends().await;
        assert_eq!((next.status, scene.count("session/load")), (TurnStatus::Done, 1));
        let heard = scene.heard();
        let last = heard.iter().rfind(|line| line.contains("session/prompt")).unwrap();
        assert_eq!(last.matches("it holds a slow step").count(), 1, "{last}");
        assert!(last.contains("now"), "{last}");
        scene.core.stop().await;
    }
}
