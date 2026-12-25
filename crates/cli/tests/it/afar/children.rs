//! Work that a mochi gives to another machine, as a child of its own or a step of a workflow.

use super::Pair;
use crate::{core::soon, mochis::snapshot, turns::turns};
use api::{
    ThreadId, Time,
    mochis::{Configure, GetConfig},
    moves, settings,
    team::{self, Child},
    threads::Snooze,
    turns::TurnStatus,
    workflows::{self, RunStatus},
};
use serde_json::{Value, json};

/// Its person lets a mochi have children, or has them stand still.
async fn delegation(pair: &Pair, paused: bool) {
    let core = &pair.near.core;
    let mut config = json!(core.ask::<GetConfig>(json!({ "agentId": pair.mochi })).await);
    (config["subagents"]["enabled"], config["subagents"]["paused"]) = (json!(true), json!(paused));
    let revision = snapshot(core).await.profiles.iter().find(|profile| profile.id == pair.mochi).unwrap().revision;
    core.ask::<Configure>(json!({ "agentId": pair.mochi, "expectedRevision": revision, "config": config })).await;
}

async fn delegates(near: bool, far: bool) {
    let Some(pair) = Pair::new(near, far).await else { return };
    delegation(&pair, false).await;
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

/// What it finds there comes back to where the mochi was. One that is told to stop holds it no more.
#[tokio::test]
async fn a_mochi_goes_once_nobody_works_for_it_on_another_machine() {
    let mut pair = Pair::new(false, false).await.unwrap();
    delegation(&pair, false).await;
    pair.lets(true).await;
    pair.far.core.set(json!({ "groupThreads": true })).await;
    let asked = json!({ "threadId": pair.own, "machine": pair.far.id, "project": "project", "requestId": "ink",
        "task": "/ask Which ink?" });
    let child = pair.near.core.ask::<team::Spawn>(asked).await.thread.read().unwrap().id;
    let there = json!({ "agentId": pair.mochi, "machine": pair.far.id });
    // Its memory may learn from its first turn until then.
    soon("only the child holds it", async || {
        let why = pair.near.core.refused::<moves::MoveMochi>(there.clone()).await;
        why.data.unwrap()["busyThreadId"] == json!(child)
    })
    .await;
    pair.near.core.ask::<moves::QueueMochi>(there).await;
    assert_eq!(json!(pair.near.core.row(pair.own).await.machine_move)["status"], "waiting");
    pair.near.core.ask::<team::StopTeam>(json!({ "threadId": pair.own, "agentId": child })).await;
    let moved = pair.near.settled(pair.own).await;
    assert_eq!(moved["status"], "moved", "{moved}");
}

/// Its plan is known where it runs, and whether it is still to go on where its parent is.
#[tokio::test]
async fn a_child_on_another_machine_goes_on_after_its_limit_if_it_is_still_wanted() {
    let pair = Pair::new(false, false).await.unwrap();
    let (near, far) = (&pair.near.core, &pair.far.core);
    delegation(&pair, false).await;
    pair.lets(true).await;
    far.set(json!({ "groupThreads": true })).await;
    let mut limited: Vec<ThreadId> = vec![];
    for request in ["wanted", "unwanted"] {
        let asked = json!({ "threadId": pair.own, "machine": pair.far.id, "project": "project", "requestId": request,
            "task": "half\n/limit 3600000" });
        let child = near.ask::<team::Spawn>(asked).await.thread.read().unwrap().id;
        soon("its plan is used up", async || far.row(child).await.retry.is_some()).await;
        limited.push(child);
    }
    // The plan is back. A timer that is set wakes the others.
    let sql = "UPDATE timers SET at = 0 WHERE what LIKE '%Retry%' || ?1 || '%'";
    assert_eq!(pair.far.folder.journal().execute(sql, [limited[0].to_string()]).unwrap(), 1);
    far.ask::<Snooze>(json!({ "threadId": pair.other, "until": Time::now().0 + 3_600_000 })).await;
    soon("it goes on", async || {
        let turns = turns(far, limited[0]).await;
        turns.len() == 2 && turns[1].status == TurnStatus::Done
    })
    .await;
    soon("its parent has the result", async || pair.told().await.contains("The subscription limit reset")).await;

    // A team that pauses stops it, before its plan is back.
    delegation(&pair, true).await;
    soon("it stays", async || far.row(limited[1]).await.retry.is_none()).await;
    assert_eq!(turns(far, limited[1]).await.len(), 1);
}
