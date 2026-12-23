//! A prompt that takes no more words gives way to the message that waits: it ends once its tool did, and what it had not
//! answered yet is not lost.

use super::fakes::Scene;
use crate::{
    core::{PIXEL, soon},
    drafts::{keep, key, waiting},
    team::spawn,
};
use api::{
    ThreadId,
    composer::{self, Section},
    team,
    threads::ThreadStatus,
    turns::{Finished, TurnStatus},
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
    let next = scene.core.hear::<Finished>(|_| true).await.0;
    assert_eq!((next.status, &*scene.core.last_words(scene.thread).await), (TurnStatus::Done, "Fine."));
    assert_eq!((scene.count("session/new"), scene.count("session/cancel")), (1, 1), "it is told in the same process");
    let heard = scene.heard();
    let last = heard.iter().rfind(|line| line.contains("session/prompt")).unwrap();
    assert!(!last.contains("slow step"), "this process has heard that already: {last}");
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
            let stop = serde_json::json!({ "threadId": scene.thread });
            assert!(scene.core.ask::<api::turns::Stop>(stop).await.stopped);
        }
        scene.step().await;
        let ended = scene.core.finished(slow.id).await;
        let kept = ended.execution.queued_input_session.as_deref();
        assert_eq!((ended.status, kept), (TurnStatus::Stopped, (!is_stopped).then_some("s")));

        scene = scene.restart().await;
        assert_eq!(scene.count("session/prompt"), 1, "the queue waits for the person");
        scene.queue(false).await;
        let next = scene.core.hear::<Finished>(|_| true).await.0;
        assert_eq!((next.status, scene.count("session/load")), (TurnStatus::Done, 1));
        let heard = scene.heard();
        let last = heard.iter().rfind(|line| line.contains("session/prompt")).unwrap();
        assert_eq!(last.matches("it holds a slow step").count(), 1, "{last}");
        assert!(last.contains("now"), "{last}");
        scene.core.stop().await;
    }
}

/// It says so before it takes the place of what runs, which goes on.
#[tokio::test]
async fn a_picture_for_an_agent_that_takes_none_stops_nothing() {
    let mut scene = Scene::open().await;
    let slow = scene.core.prompt(scene.thread, "slow step").await;
    scene.core.writes().await;
    let picture = json!({ "kind": "image", "mimeType": "image/png", "data": PIXEL, "name": "door.png" });
    let picture = keep(&scene.core, serde_json::from_value(picture).unwrap()).await;
    scene.waits(json!([{ "id": "next", "text": "Look", "attachments": [picture] }]), false).await;
    scene.step().await;
    let input = key(Section::Inputs, scene.thread);
    soon("it says why it stays", async || {
        let record = scene.core.call::<composer::Get>(input.clone()).await;
        waiting(&record).1.is_some_and(|why| why.ends_with("takes no images"))
    })
    .await;
    assert_eq!(scene.count("session/cancel"), 0, "the turn goes on");
    assert_eq!(scene.core.row(scene.thread).await.status, ThreadStatus::Running);
    scene.core.stop_turn(&slow).await;
    scene.core.stop().await;
}

/// A subagent that gives way to its person has no result yet. Its parent hears what comes of their message, or how it
/// ended once that message is gone.
#[tokio::test]
async fn a_parent_hears_what_comes_of_the_message_its_child_gave_way_to() {
    for is_paused in [false, true] {
        let mut scene = Scene::open().await;
        let parent = scene.thread;
        scene.thread = spawn(&scene.core, parent, "Look around").await;
        soon("its first result", async || results(&scene, parent).await.len() == 1).await;
        let slow = scene.core.prompt(scene.thread, "it holds a slow step").await;
        scene.queue(false).await;
        scene.step().await;
        soon("the agent is asked to give way", async || scene.count("session/cancel") == 1).await;
        if is_paused {
            scene.queue(true).await;
        }
        scene.step().await;
        assert_eq!(scene.core.finished(slow.id).await.status, TurnStatus::Stopped);
        if is_paused {
            assert_eq!(results(&scene, parent).await.len(), 1, "it may still go on");
            scene.waits(json!([]), true).await;
        }
        soon("its second result", async || results(&scene, parent).await.len() > 1).await;
        let [_, told] = &results(&scene, parent).await[..] else { panic!("one result for each") };
        assert_eq!(told.contains(": stopped"), is_paused, "{told}");
        scene.core.stop().await;
    }
}

async fn results(scene: &Scene, parent: ThreadId) -> Vec<String> {
    let team = scene.core.ask::<team::Get>(json!({ "threadId": parent })).await;
    let results = team.messages.into_iter().filter(|letter| letter.id.starts_with("result:"));
    results.map(|letter| letter.text).collect()
}
