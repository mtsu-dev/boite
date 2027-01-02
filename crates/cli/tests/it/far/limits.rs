//! Children elsewhere whose plan is used up: they wait there for a day, while the machine of their parent may be off.
//! And what a stop does where somebody has yet to hear of it, or of what came before it.

use super::{Far, far, id};
use crate::{
    core::{Core, Folder, soon},
    group::AsItIs,
    team::alone,
};
use api::{
    ThreadId, Time,
    team::{self, Child},
    threads::{self, ThreadStatus},
    turns,
};
use serde_json::json;

/// A child whose plan was used up asks its parent whether it is still to go on, once it can.
#[tokio::test]
async fn a_child_goes_on_after_its_limit_if_its_parent_wants_it() {
    let folders = [Folder::new(), Folder::new()];
    let shipped = Core::shipped(&folders[0]).await;
    let is_of_today = shipped.is_some();
    let near = match shipped {
        Some(shipped) => shipped,
        None => alone(&folders[0]).await,
    };
    let mut it = far(near, alone(&folders[1]).await, &folders).await;
    it.let_in().await;
    let child = it.spawn("[usage-limit:3600000] The shed is blue").await;
    let held = |child: &Child| child.thread.read().unwrap().retry.is_some();
    it.child(child, held).await;
    it.far = back(it.far, &folders[1]).await;
    soon("it goes on", async || goes_on(&it, child).await).await;
    if is_of_today {
        return; // The rest is written in a journal of ours.
    }

    // The team is held where the parent is, which nobody told the child.
    let (task, near) = (it.task("[usage-limit:3600000] The door is red"), &it.near);
    let is_known = async || near.attempt::<team::Spawn>(task.clone()).await.is_ok();
    soon("where that machine is now", is_known).await;
    let child = id(&it.near.ask::<team::Spawn>(task.clone()).await);
    it.child(child, held).await;
    // Whoever holds a team also stops its children, and one that hears that first has nothing left to ask.
    let mut config = it.team().await["config"].take();
    config["paused"] = json!(true);
    let held = (format!("team/{}", it.parent), config.to_string());
    folders[0].journal().execute("INSERT OR REPLACE INTO documents (id, data) VALUES (?1, ?2)", held).unwrap();
    it.far = back(it.far, &folders[1]).await;
    let rests = async || it.far.row(child).await.recovery.is_some_and(|recovery| recovery.detail.is_some());
    soon("it stays", rests).await;
    let row = it.far.row(child).await;
    assert_eq!(row.recovery.unwrap().detail.as_deref(), Some("the parent no longer accepts the subagent resume"));
    assert_eq!(row.retry, None);
}

/// The plan is back early where the child is, while its parent holds its team: the child still asks at the reset.
#[tokio::test]
async fn a_child_that_is_back_too_early_for_its_parent_keeps_its_hour() {
    let folders = [Folder::new(), Folder::new()];
    let mut it = far(alone(&folders[0]).await, alone(&folders[1]).await, &folders).await;
    it.let_in().await;
    let child = it.spawn("[usage-limit:3600000] The shed is blue").await;
    it.child(child, |child| child.thread.read().unwrap().retry.is_some()).await;
    let planned = it.far.row(child).await.retry;
    let mut config = it.team().await["config"].take();
    config["paused"] = json!(true);
    let held = (format!("team/{}", it.parent), config.to_string());
    folders[0].journal().execute("INSERT OR REPLACE INTO documents (id, data) VALUES (?1, ?2)", held).unwrap();
    let works = it.far.thread(&folders[1]).await.id;
    it.far.turn(works, "/used 100").await;
    it.far.turn(works, "/used 40").await;
    let tries = || {
        let sql = "SELECT data ->> '$.ahead.tries' FROM documents WHERE id = 'trouble/' || ?1";
        folders[1].journal().query_row(sql, [child.to_string()], |row| row.get::<_, i64>(0)).unwrap_or(0)
    };
    soon("it asked, and waits again", async || tries() == 1 && it.far.row(child).await.retry == planned).await;
    assert!(!goes_on(&it, child).await);
}

/// Whoever stops a child on a machine that is off reads that it did not hear yet.
#[tokio::test]
async fn a_stop_says_that_a_machine_did_not_hear_it() {
    let folders = [Folder::new(), Folder::new()];
    let mut it = far(alone(&folders[0]).await, alone(&folders[1]).await, &folders).await;
    it.let_in().await;
    let child = it.spawn("[usage-limit:3600000] The shed is blue").await;
    it.child(child, |child| child.thread.read().unwrap().retry.is_some()).await;
    it.far.crash().await;
    let (near, parent) = (&it.near, json!({ "threadId": it.parent }));
    let one = json!({ "threadId": it.parent, "agentId": child });
    let stop = async || near.ask::<AsItIs<team::StopTeam>>(one.clone()).await;
    soon("nobody answers there", async || stop().await == json!({ "stopped": 0, "pending": 1 })).await;
    assert_eq!(near.ask::<AsItIs<team::StopTeam>>(parent.clone()).await, json!({ "stopped": 0, "pending": 1 }));
    assert_eq!(near.ask::<AsItIs<turns::Stop>>(parent.clone()).await["pending"], 1);
    let archive = async || near.ask::<AsItIs<threads::Archive>>(parent.clone()).await["pendingRemoteStops"].take();
    assert_eq!(archive().await, 1);
    let far = Core::start(&folders[1]).await;
    soon("that machine hears it", async || archive().await.is_null()).await;
    soon("the child rests", async || far.row(child).await.archived).await;
}

/// What a child elsewhere has yet to read does not start it again once it is stopped.
#[tokio::test]
async fn a_child_elsewhere_that_is_stopped_reads_nothing_more() {
    let folders = [Folder::new(), Folder::new()];
    let it = far(alone(&folders[0]).await, alone(&folders[1]).await, &folders).await;
    it.let_in().await;
    let child = it.spawn("/alone\n/allow rest").await;
    soon("it works", async || it.far.row(child).await.status == ThreadStatus::Waiting).await;
    let more = json!({ "threadId": it.parent, "toThreadId": child, "text": "and the tests?", "requestId": "more" });
    it.near.ask::<AsItIs<team::Send>>(more).await;
    let status = || {
        let sql = "SELECT data ->> '$.status' FROM letters WHERE data ->> '$.text' = 'and the tests?'";
        folders[1].journal().query_row(sql, [], |row| row.get::<_, String>(0)).unwrap_or_default()
    };
    soon("it has the letter", async || status() == "received").await;
    it.near.ask::<AsItIs<team::StopTeam>>(json!({ "threadId": it.parent, "agentId": child })).await;
    soon("it rests", async || it.far.row(child).await.status == ThreadStatus::Idle).await;
    assert_eq!(status(), "rejected");
}

/// A core that starts again when all that it waited for is due.
async fn back(core: Core, folder: &Folder) -> Core {
    core.crash().await;
    folder.journal().execute("UPDATE timers SET at = 0", []).unwrap();
    Core::start(folder).await
}

/// A laptop is off for the night, and the plan comes back before it does. However often nobody answers, the child asks
/// again, and does not end as one that is not wanted.
#[tokio::test]
async fn a_child_waits_for_a_parent_that_is_off_for_long() {
    let folders = [Folder::new(), Folder::new()];
    let mut it = far(alone(&folders[0]).await, alone(&folders[1]).await, &folders).await;
    it.let_in().await;
    let child = it.spawn("[usage-limit:3600000] The shed is blue").await;
    it.child(child, |child| child.thread.read().unwrap().retry.is_some()).await;
    let it_was = it.near.url.clone();
    it.near.crash().await;
    for _ in 0..4 {
        it.far = back(it.far, &folders[1]).await;
        let asks_later = "SELECT at FROM timers WHERE what LIKE '%Retry%'";
        let later = || folders[1].journal().query_row(asks_later, [], |row| row.get::<_, i64>(0)).unwrap_or(0);
        soon("it asks again later", async || later() > Time::now().0).await;
        assert!(it.far.row(child).await.recovery.unwrap().detail.is_none());
    }
    // The same address again, or neither would find the other.
    let port = it_was.rsplit(':').next().unwrap();
    it.near = Core::start_as(&folders[0], &["--port", port], []).await;
    it.far = back(it.far, &folders[1]).await;
    soon("it goes on", async || goes_on(&it, child).await).await;
}

async fn goes_on(it: &Far, child: ThreadId) -> bool {
    let row = it.far.open(child).await;
    row["turns"].as_array().unwrap().iter().any(|turn| turn["execution"]["operation"] == "resume")
}
