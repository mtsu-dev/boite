//! A goal or a loop, and what goes on beside it.

use super::{GOAL, REACHED};
use crate::{
    commands::boite,
    core::{Core, Folder, PIXEL, words},
    team::spawn,
};
use api::{
    activity::SetActivity,
    code, questions,
    team::StopTeam,
    turns::{Finished, Operation, Stop, StopParams, TurnStatus},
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
async fn a_loop_goes_on_after_a_letter_that_failed() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let [other, id] = [core.thread(&folder).await.id, core.thread(&folder).await.id];
    core.sets(id, json!({ "loop": { "prompt": "tick", "intervalMs": 3_600_000 } })).await;
    core.comes(|now| now["loop"]["iterations"] == 1 && now["loop"]["nextRunAt"].is_number()).await;
    core.prompt(other, &format!("/run boite send {id} [error]")).await;
    let over =
        |event: &Finished| event.0.thread_id == id && event.0.execution.operation == Some(Operation::Coordination);
    assert_eq!(core.hear::<Finished>(over).await.0.status, TurnStatus::Error);
    let now = core.open(id).await["activity"]["loop"].take();
    assert!(now["status"] == "active" && now["nextRunAt"].is_number(), "{now}");
    core.stop().await;
}

/// A goal pauses after twenty turns that say nothing of it: the runs of a loop are not among them.
#[tokio::test]
async fn a_loop_that_goes_on_leaves_the_count_of_a_goal() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    core.sets(id, json!({ "goal": { "objective": GOAL } })).await;
    core.sets(id, json!({ "loop": { "prompt": "tick", "intervalMs": 3_600_000 } })).await;
    core.says("not yet").await;
    core.hear::<questions::Asked>(|_| true).await;
    core.control(id, "loop", "pause").await;
    assert_eq!(core.control(id, "loop", "resume").await["loop"]["iterations"], 1);
    let sql = "SELECT data FROM documents WHERE id = 'goal-since/' || ?1";
    let since: String = folder.journal().query_row(sql, [id.to_string()], |row| row.get(0)).unwrap();
    assert_eq!(since, "0", "counted from where the goal began");
    core.stop().await;
}

/// What a loop says was typed before that, and a script is nobody.
#[tokio::test]
async fn a_loop_is_no_word_of_whoever_stopped_the_team() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    spawn(&core, id, "/pause 60000").await;
    core.ask::<StopTeam>(json!({ "threadId": id })).await;
    let resume = "/run boite delegate resume";
    core.sets(id, json!({ "loop": { "prompt": resume, "intervalMs": 3_600_000 } })).await;
    core.comes(|now| now["loop"]["iterations"] == 1 && now["loop"]["nextRunAt"].is_number()).await;
    let held = "the owner stopped this conversation; once they write to it again, you may resume";
    assert!(core.last_words(id).await.contains(held), "{}", core.last_words(id).await);
    boite(&folder, &["send", &id.to_string(), resume]).unwrap();
    core.next_end(id).await;
    let said = core.last_words(id).await;
    assert!(said.contains("a script sent this") && said.contains(held), "{said}");
    core.turn(id, resume).await;
    assert!(core.last_words(id).await.contains("The team is no longer paused."));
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

#[tokio::test]
async fn a_picture_waits_for_the_first_turn_of_a_goal() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let picture = json!({ "kind": "image", "mimeType": "image/png", "data": PIXEL, "name": "dot.png" });
    let goal = || json!({ "goal": { "objective": GOAL }, "attachments": [picture] });
    let kept = || {
        let sql = "SELECT count(*) FROM documents WHERE id LIKE 'goal-files/%'";
        folder.journal().query_row(sql, [], |row| row.get::<_, u32>(0)).unwrap()
    };
    core.prompt(id, "/ask first?").await;
    core.hear::<questions::Asked>(|_| true).await;
    for other in [json!(null), json!({ "objective": "something else" })] {
        core.sets(id, goal()).await;
        assert_eq!(kept(), 1);
        core.sets(id, json!({ "goal": other })).await;
        assert_eq!(kept(), 0, "{other}");
    }
    for action in ["complete", "remove"] {
        core.sets(id, goal()).await;
        core.control(id, "goal", action).await;
        assert_eq!(kept(), 0, "{action}");
    }
    core.sets(id, goal()).await;
    core.stop().await;

    let mut core = Core::reopen(&folder, id).await;
    assert_eq!((&core.open(id).await["activity"]["goal"]["status"], kept()), (&json!("paused"), 1));
    core.control(id, "goal", "resume").await;
    core.says(REACHED).await;
    core.comes(|now| now["goal"]["status"] == "complete").await;
    let said = core.messages(id).await;
    assert!(said.iter().any(|said| words(&said.parts).contains("[image image/png")), "{said:?}");
    assert_eq!(kept(), 0);
    core.stop().await;
}
