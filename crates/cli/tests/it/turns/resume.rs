//! What a person chooses as a conversation goes on after its plan was used up.

use super::{resume, turns, wind};
use crate::{
    core::{Core, Folder},
    providers::describe,
};
use api::{
    Time,
    turns::{CancelRetry, Operation, Resume, Stop, TurnStatus},
};
use serde_json::{Value, json};

#[tokio::test]
async fn a_limit_that_outlasts_its_reset_gets_three_more_tries() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let prompt = "/limit 30000";
    core.turn(thread, prompt).await;
    let first = core.row(thread).await.retry.unwrap();
    assert_eq!((first.attempt, first.attempts), (1, 4));
    let margin = first.at.0 - first.resets_at.unwrap().0;
    assert!((60_000..90_000).contains(&margin));

    // Let each timer fire in a fresh core, with the agent still refusing the same window.
    for (attempt, minutes) in [(2, 2), (3, 5), (4, 15), (5, 0)] {
        core.stop().await;
        wind(&folder);
        core = Core::start(&folder).await;
        let resumed = turns(&core, thread).await.pop().unwrap();
        assert_eq!(resumed.execution.operation, Some(Operation::Resume));
        let refused = core.finished_since(&resumed).await;
        assert_eq!(refused.status, TurnStatus::Error);
        let row = core.row(thread).await;
        assert_eq!(row.recovery.unwrap().turn_id, refused.id);
        if minutes == 0 {
            assert_eq!(row.retry, None);
            break;
        }
        let retry = row.retry.expect("another try after the reset");
        assert_eq!((retry.attempt, retry.attempts), (attempt, 4));
        assert_eq!(retry.resets_at, first.resets_at);
        assert_eq!(retry.at.0 - refused.finished_at.unwrap().0, minutes * 60_000);
    }

    // A new user message resets the count.
    core.turn(thread, prompt).await;
    assert_eq!(core.row(thread).await.retry.unwrap().attempt, 1, "a new message starts over");

    // A successful resumed turn also resets the count for a later refusal.
    core.turn(thread, "half\n/limit 30000").await;
    core.stop().await;
    wind(&folder);
    core = Core::start(&folder).await;
    let resumed = turns(&core, thread).await.pop().unwrap();
    assert_eq!(core.finished_since(&resumed).await.status, TurnStatus::Done);
    core.turn(thread, prompt).await;
    assert_eq!(core.row(thread).await.retry.unwrap().attempt, 1, "a finished turn starts over");
    core.stop().await;
}

#[tokio::test]
async fn a_past_structured_reset_after_resume_triggers_bounded_retries() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    // First turn hits a future reset, then we rewrite the stored prompt so the resumed turn emits a past reset.
    core.turn(thread, "/limit 30000").await;
    let first = core.row(thread).await.retry.unwrap();
    assert_eq!((first.attempt, first.attempts), (1, 4));
    core.stop().await;

    folder.journal().execute("UPDATE messages SET data = replace(data, '/limit 30000', '/limit -1000')", []).unwrap();
    wind(&folder);
    core = Core::start(&folder).await;
    let resumed = turns(&core, thread).await.pop().unwrap();
    let refused = core.finished_since(&resumed).await;
    assert_eq!(refused.status, TurnStatus::Error);
    let row = core.row(thread).await;
    let retry = row.retry.expect("past structured reset still schedules retry 2");
    assert_eq!((retry.attempt, retry.attempts, retry.resets_at), (2, 4, first.resets_at));
    assert_eq!(retry.at.0 - refused.finished_at.unwrap().0, 2 * 60_000);
    // Recovery does not claim a past reset time in the future.
    assert_eq!(row.recovery.unwrap().resets_at, Some(None));
    core.stop().await;
}

#[tokio::test]
async fn a_later_reset_replaces_same_window_retries() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.turn(thread.id, "/limit 30000").await;
    core.stop().await;
    wind(&folder);
    core = Core::start(&folder).await;
    let resumed = turns(&core, thread.id).await.pop().unwrap();
    core.finished_since(&resumed).await;
    let second = core.row(thread.id).await.retry.unwrap();
    assert_eq!((second.attempt, second.attempts), (2, 4));
    core.stop().await;

    // A newer spent window appears in the account's limits before the next retry fires.
    let later = Time(Time::now().0 + 7_200_000);
    let reading = json!({
        "limits": {
            "provider": "echo",
            "windows": [{ "id": "weekly", "label": "Weekly", "usedPercent": 100.0, "resetsAt": later.0 }]
        },
        "at": Time::now().0
    });
    let sql = "INSERT INTO documents (id, data) VALUES ('limits/' || ?1, ?2) ON CONFLICT DO UPDATE SET data = ?2";
    folder.journal().execute(sql, [thread.account_id.to_string(), reading.to_string()]).unwrap();
    wind(&folder);
    core = Core::start(&folder).await;
    let retry = core.row(thread.id).await.retry.expect("waits for the later reset");
    assert_eq!((retry.attempt, retry.attempts, retry.resets_at), (1, 4, Some(later)));
    assert_eq!(retry.at.0 - later.0, 60_000);
    core.stop().await;
}

#[tokio::test]
async fn many_threads_on_one_limit_do_not_resume_on_the_same_second() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let mut ids = Vec::new();
    let mut planned = Vec::new();
    for _ in 0..4 {
        let thread = core.thread(&folder).await.id;
        core.turn(thread, "/limit 3600000").await;
        ids.push(thread);
        planned.push(core.row(thread).await.retry.unwrap().at.0);
    }
    planned.sort_unstable();
    for pair in planned.windows(2) {
        assert!(pair[1] - pair[0] >= 5_000, "planned resumes too close: {planned:?}");
    }

    // Even if all four timers become overdue together (e.g. after sleep or restart), only one resumes immediately and
    // the remaining three are re-spaced at least 5 s apart.
    core.stop().await;
    wind(&folder);
    core = Core::start(&folder).await;
    let mut resumed_now = 0;
    let mut deferred = Vec::new();
    for &thread in &ids {
        if turns(&core, thread).await.iter().any(|turn| turn.execution.operation == Some(Operation::Resume)) {
            resumed_now += 1;
        } else if let Some(retry) = core.row(thread).await.retry {
            deferred.push(retry.at.0);
        }
    }
    assert_eq!(resumed_now, 1, "only one overdue thread resumes in the same pass");
    assert_eq!(deferred.len(), 3, "the other three stay deferred");
    deferred.sort_unstable();
    for pair in deferred.windows(2) {
        assert!(pair[1] - pair[0] >= 5_000, "deferred overdue resumes too close: {deferred:?}");
    }
    core.stop().await;
}

#[tokio::test]
async fn stop_cancel_and_setting_still_stop_post_reset_retries() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let mut threads_ids = Vec::new();
    for _ in 0..3 {
        let thread = core.thread(&folder).await.id;
        core.turn(thread, "/limit 30000").await;
        threads_ids.push(thread);
    }
    // Fire each thread's initial reset resume one by one (winding both timers and pace so no real 5 s sleep occurs).
    for &thread in &threads_ids {
        core.stop().await;
        folder
            .journal()
            .execute_batch(&format!(
                "DELETE FROM documents WHERE id = 'limit-pace/all';
                 UPDATE timers SET at = 0 WHERE what LIKE '%{thread}%'"
            ))
            .unwrap();
        core = Core::start(&folder).await;
        let resumed = turns(&core, thread).await.pop().unwrap();
        core.finished_since(&resumed).await;
        assert_eq!(core.row(thread).await.retry.unwrap().attempt, 2);
    }

    assert!(core.ask::<CancelRetry>(json!({ "threadId": threads_ids[0] })).await.cancelled);
    assert!(core.ask::<Stop>(json!({ "threadId": threads_ids[1] })).await.stopped);
    core.set(json!({ "autoResumeLimitedThreads": false })).await;

    for &thread in &threads_ids {
        let row = core.row(thread).await;
        assert_eq!(row.retry, None, "{thread}");
        assert!(row.recovery.is_some(), "{thread}");
    }
    core.stop().await;
}

#[tokio::test]
async fn only_what_the_account_has_can_take_over_from_a_used_up_plan() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.set(json!({ "autoResumeLimitedThreads": false })).await;
    let with = |turn: &api::turns::Turn, model: Value, effort: Value| {
        let mut asked = json!(resume(turn));
        for (name, value) in [("model", model), ("effort", effort)] {
            if value != json!("as it is") {
                asked[name] = value;
            }
        }
        asked
    };

    // An ordinary failure is no reason to change.
    let failed = core.turn(thread, "/fail no").await;
    let refused = core.refused::<Resume>(with(&failed, json!("another"), json!("as it is"))).await;
    assert!(refused.message.contains("after a usage limit"), "{}", refused.message);

    let limited = core.turn(thread, "/limit 3600000").await;
    assert_eq!(limited.status, TurnStatus::Error);
    let late = core.refused::<Resume>(json!(resume(&failed))).await;
    assert!(late.message.starts_with("turnId must name the latest"), "{}", late.message);
    assert_eq!(late.data.unwrap()["field"], "turnId");
    let refused = core.refused::<Resume>(with(&limited, json!("nobody-has-it"), json!("as it is"))).await;
    assert!(refused.message.contains("does not offer nobody-has-it"), "{}", refused.message);
    assert_eq!((turns(&core, thread).await.len(), core.row(thread).await.selection_version), (2, 0));

    // The same choice said out loud changes nothing.
    let same = core.ask::<Resume>(with(&limited, json!("echo"), Value::Null)).await;
    assert_eq!((same.execution.operation, core.row(thread).await.selection_version), (Some(Operation::Resume), 0));
    let refused = core.refused::<Resume>(with(&limited, json!("another"), json!("as it is"))).await;
    assert_eq!(refused.message, "this turn already resumed on another model");
    let refused = core.refused::<Resume>(with(&limited, json!("as it is"), json!("low"))).await;
    assert_eq!(refused.message, "this turn already resumed with another reasoning effort");
    assert_eq!(core.ask::<Resume>(json!(resume(&limited))).await.id, same.id);
    core.finished(same.id).await;

    // Another choice is for this turn alone.
    let limited = core.turn(thread, "/limit 3600000").await;
    let other = core.ask::<Resume>(with(&limited, json!("as it is"), json!("high"))).await;
    assert_eq!((other.execution.effort.as_deref(), other.execution.frozen_selection), (Some("high"), Some(true)));
    core.finished(other.id).await;
    let row = core.row(thread).await;
    assert_eq!((row.effort, row.selection_version), (None, 0));
    core.stop().await;
}

#[tokio::test]
async fn another_name_of_a_model_says_its_effort_too() {
    let folder = Folder::new();
    let levels = json!({ "levels": [{ "id": "low", "label": "Low" }, { "id": "high", "label": "High" }],
        "default": "low" });
    let other = json!([{ "id": "broad-high", "effort": "high" }, { "id": "wide" }]);
    let models = json!([
        { "id": "tiny", "name": "Tiny", "default": true },
        { "id": "broad", "name": "Broad", "effort": levels, "aliases": other },
    ]);
    let boite = json!([{ "kind": "file", "value": env!("CARGO_BIN_EXE_boite") }]);
    describe(&folder, "painter", boite, json!({ "models": models }));
    let mut core = Core::start(&folder).await;
    let thread = core.thread_with(&folder, "painter").await.id;
    let limited = core.turn(thread, "/limit 3600000").await;
    let on = |more: Value| {
        let mut asked = json!(resume(&limited));
        asked.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        asked
    };

    let ran = core.ask::<Resume>(on(json!({ "model": "broad-high" }))).await;
    assert_eq!((ran.execution.model.as_deref(), ran.execution.effort.as_deref()), (Some("broad"), Some("high")));
    for same in [json!({ "model": "broad-high" }), json!({ "model": "wide" }), json!({ "effort": "high" })] {
        assert_eq!(core.ask::<Resume>(on(same)).await.id, ran.id);
    }
    let refused = core.refused::<Resume>(on(json!({ "model": "broad-high", "effort": "low" }))).await;
    assert_eq!(refused.message, "this turn already resumed with another reasoning effort");
    core.finished(ran.id).await;
    assert_eq!(core.row(thread).await.model.as_deref(), Some("tiny"));
    core.stop().await;
}
