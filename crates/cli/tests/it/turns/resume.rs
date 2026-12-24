//! What a person chooses as a conversation goes on after its plan was used up.

use super::{resume, turns};
use crate::{
    core::{Core, Folder},
    providers::describe,
};
use api::turns::{Operation, Resume, TurnStatus};
use serde_json::{Value, json};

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
