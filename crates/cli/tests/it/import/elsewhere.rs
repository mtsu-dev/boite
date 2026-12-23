//! What the Boite before this one had going on the other machines of its person.

use super::{Before, kept::a_mochi, logged, next::all_here};
use crate::{
    core::{Core, Folder, soon},
    far::{Far, far, is_over, status},
    team::alone,
};
use api::{ThreadId, Time, team, turns::TurnStatus};
use serde_json::{Value, json};
use std::fs;

const WAITS: [&str; 2] = ["/allow rest\nall is done", "/allow rest\nthat was all"];
const WORKS: &str = "/pause 3000\n/say The shed is blue";

/// A core as the Boite before this one: what it knew of its group and of the work there goes into a journal of its own.
async fn as_before(it: Far, folder: &Folder) -> (Core, ThreadId, Before, Vec<Value>) {
    let Far { near, far, parent, .. } = it;
    near.crash().await;
    let journal = folder.journal();
    let read = |sql: &str| -> Vec<Value> {
        let mut rows = journal.prepare(sql).unwrap();
        let rows = rows.query_map([], |row| row.get::<_, String>(0)).unwrap();
        rows.map(|row| serde_json::from_str(&row.unwrap()).unwrap()).collect()
    };
    let group = read("SELECT data FROM documents WHERE id = 'group'").remove(0);
    let away = read("SELECT data FROM away");
    drop(journal);
    for file in fs::read_dir(folder.data()).unwrap() {
        let file = file.unwrap();
        if file.file_name().to_string_lossy().starts_with("boite.db") {
            fs::remove_file(file.path()).unwrap();
        }
    }
    let before = Before::in_place(folder);
    before.keep("group", &group);
    before.thread(1, 900);
    before.db.execute("UPDATE threads SET id = ?1", [parent.to_string()]).unwrap();
    (far, parent, before, away)
}

/// One works on and tells its parent, though that Boite ended before it knew that it is there. One was stopped while its
/// machine was off, and one was put away with a parent that is gone: that machine hears of both.
#[tokio::test]
async fn children_there_go_on_or_hear_that_they_were_stopped() {
    let folders = [Folder::new(), Folder::new()];
    let mut it = far(alone(&folders[0]).await, alone(&folders[1]).await, &folders).await;
    it.let_in().await;
    let gone = it.near.thread(&folders[0]).await.id;
    let ask = json!({ "threadId": gone, "task": WAITS[1], "title": "Shed", "requestId": "3", "machine": it.machine });
    let orphan = it.near.ask::<team::Spawn>(ask).await.thread.read().unwrap().id;
    let stopped = it.spawn(WAITS[0]).await;
    it.child(stopped, |child| !child.needs_input.is_empty()).await;
    let unheard = it.spawn(WORKS).await;
    let machine = it.machine.clone();

    let (far, parent, before, away) = as_before(it, &folders[0]).await;
    let child = |id: ThreadId, is_known: bool| {
        let own = away.iter().find(|away| away["child"] == json!(id)).expect("its parent knows it");
        json!({ "coreId": machine, "machine": "Attic", "childId": is_known.then_some(id), "requestId": own["request"],
            "fingerprint": own["print"], "task": own["task"], "profileId": own["profile"], "title": "Shed",
            "state": null, "at": 0, "createdAt": 5 })
    };
    let children = json!([child(stopped, true), child(unheard, false)]);
    before.keep(&format!("remote-delegates:{parent}"), &children);
    let now = Time::now().0;
    let stops = json!([
        { "key": "one", "seq": now, "parentId": parent, "childId": stopped },
        { "key": "two", "seq": now, "parentId": gone, "childId": orphan, "silent": true, "retire": true },
        { "key": "three" }]);
    before.keep(&format!("remote-delegation-stops:{machine}"), &stops);
    before.left();

    let near = Core::start(&folders[0]).await;
    near.subscribe(parent).await;
    all_here(&folders[0]).await;
    let mut it = Far { near, far, parent, machine };
    it.child(stopped, |child| status(child) == Some(TurnStatus::Stopped)).await;
    let done = it.child(unheard, is_over).await;
    assert_eq!(done.result.as_deref().map(str::trim), Some("The shed is blue"));
    soon("it is put away with its parent", async || it.far.row(orphan).await.archived).await;
    assert!(!it.far.row(stopped).await.archived, "its parent is still there");
    it.near.stop().await;
    it.far.stop().await;
    assert!(logged(&folders[0]).contains("the stop of a subagent on another machine stays there: "));
}

/// One that waited to go to another machine still goes there. One that was sent, and of which that machine said nothing
/// more, may live at both: nothing here can tell, so it is said.
#[tokio::test]
async fn a_mochi_that_was_to_leave_does() {
    let folders = [Folder::new(), Folder::new()];
    let it = far(alone(&folders[0]).await, alone(&folders[1]).await, &folders).await;
    let machine = it.machine.clone();
    let (far, parent, before, _) = as_before(it, &folders[0]).await;
    let mochi = a_mochi(&before, parent);
    let leaves = json!({ "agentId": mochi, "machine": machine, "requestId": "mov_1", "at": 5 });
    before.keep(&format!("agents:move-queued:{mochi}"), &leaves);
    let other = format!("agt_profile_{:020}", 7);
    for (request, mochi) in [("mov_1", &mochi), ("mov_2", &other)] {
        before.keep(&format!("agents:moving-out:{request}"), &json!({ "agentId": mochi, "machine": machine }));
    }
    before.left();

    let near = Core::start(&folders[0]).await;
    all_here(&folders[0]).await;
    let now = async || json!(near.row(parent).await)["machineMove"].clone();
    soon("it lives there", async || now().await["status"] == "moved").await;
    assert_eq!(now().await["target"]["coreId"], json!(machine));
    near.stop().await;
    far.stop().await;
    let log = logged(&folders[0]);
    assert!(log.contains(&format!("never said whether {other} lives there now")), "{log}");
    assert_eq!(log.matches("never said whether").count(), 1, "the other goes there: {log}");
}
