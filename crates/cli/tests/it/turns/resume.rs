//! What a person chooses as a conversation goes on after its plan was used up.

use super::{resume, turns};
use crate::core::{Core, Folder};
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
    assert_eq!(refused.message, "the provider does not offer this model");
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
    core.stop().await;
}
