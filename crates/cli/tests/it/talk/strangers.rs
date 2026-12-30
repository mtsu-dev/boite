//! Conversations without a project, as mochis have: that they both have none makes them no neighbours.

use super::said;
use crate::{
    core::{Folder, commands, holds, words},
    mochis::born_beside,
    team::alone,
};
use api::turns::Finished;
use serde_json::json;

#[tokio::test]
async fn two_without_a_project_find_each_other_only_across_projects() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let near = core.thread(&folder).await;
    let (_, own) = born_beside(&mut core, &near, "Pixel").await;
    let (_, other) = born_beside(&mut core, &near, "Vega").await;
    said(&mut core, other, "The tray is grey").await;

    let look = commands([
        "threads".into(),
        "threads find tray grey".into(),
        format!("threads read {other}"),
        format!("threads read @{other}"),
        format!("threads log {other}"),
    ]);
    let told = said(&mut core, own, &look).await;
    let unknown = format!("thread {other}: no reachable thread has this address");
    let refused = format!("error: target: {other} is not a contact this thread may reach; see boite threads\n");
    holds(&told, &["no reachable thread matches", &unknown, &refused]);
    let is_listed = |told: &str| told.lines().any(|line| line.starts_with(&other.to_string()));
    assert!(!is_listed(&told), "{told}");
    assert_eq!((told.matches(&refused).count(), told.matches(&unknown).count()), (2, 1), "{told}");
    assert!(!told.contains("The tray is grey"), "{told}");

    // A letter goes to whoever has the address.
    said(&mut core, own, &commands([format!("send @{other} Is it dry?")])).await;
    core.hear::<Finished>(|event| event.0.thread_id == other).await;
    let heard = core.messages(other).await.iter().map(|message| words(&message.parts)).collect::<String>();
    holds(&heard, &["Is it dry?"]);

    core.set(json!({ "coordinationReach": "machine" })).await;
    let told = said(&mut core, own, &look).await;
    holds(&told, &["The tray is grey", "Is it dry?"]);
    assert!(is_listed(&told) && !told.contains(&unknown) && !told.contains(&refused), "{told}");
    core.stop().await;
}
