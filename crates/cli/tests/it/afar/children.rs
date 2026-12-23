//! Work that a mochi gives to another machine, as a child of its own or a step of a workflow.

use super::Pair;
use crate::{core::soon, mochis::snapshot};
use api::{
    mochis::{Configure, GetConfig},
    settings,
    team::{self, Child},
    workflows::{self, RunStatus},
};
use serde_json::{Value, json};

/// Its person lets a mochi have children.
async fn may_delegate(pair: &Pair) {
    let core = &pair.near.core;
    let mut config = json!(core.ask::<GetConfig>(json!({ "agentId": pair.mochi })).await);
    (config["subagents"]["enabled"], config["subagents"]["paused"]) = (json!(true), json!(false));
    let revision = snapshot(core).await.profiles.iter().find(|profile| profile.id == pair.mochi).unwrap().revision;
    core.ask::<Configure>(json!({ "agentId": pair.mochi, "expectedRevision": revision, "config": config })).await;
}

async fn delegates(near: bool, far: bool) {
    let Some(pair) = Pair::new(near, far).await else { return };
    may_delegate(&pair).await;
    let task = |project: Option<&str>, request: &str| {
        let mut asked = json!({ "threadId": pair.own, "machine": pair.far.id, "task": "/say The ink is dry.",
            "title": "Ink", "requestId": request });
        if let Some(project) = project {
            asked["project"] = json!(project);
        }
        asked
    };
    let child = |child: Child| child.thread.read().unwrap().id;
    let step = |project: Option<&str>| {
        let mut step = json!({ "id": "look", "machine": pair.far.id, "task": "/say The ink is dry." });
        if let Some(project) = project {
            step["project"] = json!(project);
        }
        json!({ "threadId": pair.own, "plan": { "name": "Look", "steps": [step] } })
    };
    let refused = async |asked: Value| pair.near.core.refused::<team::Spawn>(asked).await.message;
    let why = refused(task(None, "nowhere")).await;
    assert!(why.contains("--project"), "{why}");
    let why = refused(task(Some("project"), "kept-out")).await;
    assert!(why.contains("groupBots"), "{why}");
    pair.lets(true).await;
    pair.far.core.ask::<settings::Set>(json!({ "groupThreads": false })).await;
    let why = refused(task(Some("project"), "no-work")).await;
    assert!(why.contains("groupThreads"), "{why}");
    pair.far.core.ask::<settings::Set>(json!({ "groupThreads": true })).await;
    let why = refused(task(Some("shed"), "no-shed")).await;
    assert!(why.contains("shed"), "{why}");
    let first = child(pair.near.core.ask::<team::Spawn>(task(Some("project"), "dry")).await);
    let project = pair.far.core.row(pair.other).await.project_id;
    assert_eq!(pair.far.core.row(first).await.project_id, project);

    let why = pair.near.core.refused::<workflows::Check>(step(None)).await.message;
    assert!(why.contains("project"), "{why}");
    let mut plan = step(Some("project"));
    plan["requestId"] = json!("look");
    let run = pair.near.core.ask::<workflows::Start>(plan).await;
    let asked = json!({ "threadId": pair.own, "runId": run.id });
    soon("the step runs there", async || {
        pair.near.core.ask::<workflows::Get>(asked.clone()).await.status == RunStatus::Done
    })
    .await;

    // What started is found again, whatever its owner allows since. It is given no more work.
    pair.lets(false).await;
    assert_eq!(child(pair.near.core.ask::<team::Spawn>(task(Some("project"), "dry")).await), first);
    let words = json!({ "threadId": pair.own, "toThreadId": first, "text": "Look again", "requestId": "again" });
    let why = pair.near.core.refused::<team::Send>(words).await.message;
    assert!(why.contains("groupBots"), "{why}");
}

#[tokio::test]
async fn a_mochi_has_a_child_on_another_machine() {
    delegates(false, false).await;
}

#[tokio::test]
async fn a_mochi_has_a_child_on_a_machine_that_did_not_change_yet() {
    delegates(false, true).await;
}

#[tokio::test]
async fn a_mochi_of_a_machine_that_did_not_change_yet_has_a_child_here() {
    delegates(true, false).await;
}
