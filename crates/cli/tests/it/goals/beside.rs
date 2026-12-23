//! A goal or a loop, and what goes on beside it.

use crate::core::{Core, Folder};
use api::{
    activity::SetActivity,
    code, questions,
    turns::{Stop, StopParams, TurnStatus},
    wakes::JobWake,
};
use serde_json::json;

#[tokio::test]
async fn a_loop_waits_for_whoever_stopped_a_turn_beside_it() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    core.sets(id, json!({ "loop": { "prompt": "tick", "intervalMs": 3_600_000 } })).await;
    core.comes(|now| now["loop"]["iterations"] == 1 && now["loop"]["nextRunAt"].is_number()).await;
    core.ask::<JobWake>(json!({ "threadId": id, "job": "j1", "text": "/ask ready?" })).await;
    core.hear::<questions::Asked>(|_| true).await;
    core.call::<Stop>(StopParams { thread_id: id, expected_turn_id: None }).await;
    assert_eq!(core.paused("loop").await["error"], "Turn stopped. Resume to continue.");

    core.control(id, "loop", "resume").await;
    core.comes(|now| now["loop"]["iterations"] == 2 && now["loop"]["nextRunAt"].is_number()).await;
    // What a person asked is theirs, whatever becomes of the loop.
    let own = core.prompt(id, "/ask and now?").await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    core.control(id, "loop", "remove").await;
    core.reply(&asked, "yes").await;
    assert_eq!(core.finished(own.id).await.status, TurnStatus::Done);
    core.stop().await;
}

#[tokio::test]
async fn a_goal_that_others_were_to_review_is_refused() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let old = json!({ "threadId": id, "goal": { "objective": "win", "review": true } });
    let refused = core.refused::<SetActivity>(old).await;
    assert_eq!((refused.code, &refused.data.unwrap()["field"]), (code::REFUSED, &json!("goal.review")));
    assert!(core.open(id).await["activity"]["goal"].is_null());
    core.stop().await;
}
