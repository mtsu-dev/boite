//! What a person made of a mochi in the Boite before this one while they went back to it, and what it follows and reads
//! since. They did something else here before, and it is the last that counts.

use super::{
    Before,
    kept::{a_mailbox, a_mochi},
    next::all_here,
};
use crate::{
    core::{Core, Folder, soon, words, write},
    mochis::snapshot,
    mochis_mail::google::Google,
};
use api::{
    ThreadId, group, mails,
    mochis::{self, GetBrain, GetConfig, PutOnDesk, Standing},
};
use serde_json::{Value, json};
use std::fs;

/// Its name, what it runs on, what it may do, and where its memory is.
#[tokio::test]
async fn a_mochi_is_what_its_person_last_made_of_it() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let own = before.thread(1, 900);
    let (id, second) = (a_mochi(&before, own), "acc_00000000000000000002");
    let sql = "INSERT INTO accounts VALUES (?1, 'echo', 'Second', ?2, 'ok', NULL, 2)";
    before.db.execute(sql, [second, &folder.path().join("second").to_string_lossy()]).unwrap();
    for (name, words) in [("pixel", "Old notes.\n"), ("moved", "New notes.\n")] {
        write(folder.path(), &format!("notes/{name}/AGENTS.md"), words);
    }
    before.keep("agents:brain-root", &json!(folder.path().join("notes")));
    before.keep(&format!("agents:brain-dir:{id}"), &json!("pixel"));
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    let rename = async |core: &Core, name: &str| {
        let revision = snapshot(core).await.profiles[0].revision;
        let value = json!({ "name": name, "instructions": "Watch it here." });
        core.ask::<mochis::Save>(json!({ "id": id, "expectedRevision": revision, "value": value })).await;
    };
    rename(&core, "Here").await;
    core.stop().await;

    let route = |account: &str| {
        json!({ "providerId": "echo", "accountId": account, "model": "default", "effort": null,
            "permissionMode": "default" })
    };
    let before = Before::reopened(&folder);
    before.edit(&id, "name", json!("There"));
    before.edit(&id, "selection", route(second));
    let mut allowed = route(second);
    (allowed["id"], allowed["name"]) = (json!("default"), json!("Default"));
    let config = json!({ "defaultRoute": route(second), "allowedRoutes": [allowed], "dailyBudgetUsd": 2.5,
        "subagents": { "enabled": false, "paused": false, "profiles": [] } });
    before.change(&format!("agents:runtime:{id}"), &config);
    before.change("agents:account-grants", &json!([{ "accountId": second, "agentIds": [id] }]));
    before.change(&format!("agents:brain-dir:{id}"), &json!("moved"));
    before.left();
    let mut core = Core::start(&folder).await;
    let (now, thread) = (snapshot(&core).await, core.row(own).await);
    let profile = &now.profiles[0].own;
    assert_eq!((&*profile.name, &*profile.instructions, &*thread.title), ("There", "Watch it.", "There"));
    assert_eq!([profile.selection.account_id, thread.account_id].map(|id| id.to_string()), [second, second]);
    let grants = json!(now.account_grants);
    assert_eq!(grants, json!([{ "accountId": second, "agentIds": [id] }]));
    assert_eq!(core.ask::<GetConfig>(json!({ "agentId": id })).await.daily_budget_usd, Some(2.5));
    assert_eq!(core.ask::<GetBrain>(json!({ "agentId": id })).await.instructions, "New notes.\n");
    // Its new instructions may have woken it before.
    core.rests(own).await;
    core.turn(own, "and now").await;
    let told: Vec<_> = core.messages(own).await.iter().map(|message| words(&message.parts)).collect();
    assert!(told.iter().any(|told| told.contains("Watch it.")), "it goes on as the one of there: {told:#?}");
    assert!(told.last().unwrap().contains("and now"), "{told:#?}");
    rename(&core, "Here again").await;
    core.stop().await;

    Before::reopened(&folder).ran();
    let core = Core::start(&folder).await;
    let named = (snapshot(&core).await.profiles[0].own.name.clone(), core.row(own).await.title);
    assert_eq!(named, ("Here again".into(), "Here again".into()), "nothing moved there since");
    core.stop().await;

    let before = Before::reopened(&folder);
    before.edit(&id, "status", json!("archived"));
    before.set(own, "archived = 1");
    before.left();
    let core = Core::start(&folder).await;
    assert_eq!(snapshot(&core).await.profiles[0].own.status, Standing::Archived);
    assert!(core.row(own).await.archived, "its conversation goes with it");
    core.stop().await;
}

/// It is connected again there after it was given up here, and the other way round.
#[tokio::test]
async fn a_mailbox_is_read_where_its_person_last_said_so() {
    let (google, folder) = (Google::open().await, Folder::new());
    let before = Before::in_place(&folder);
    let own = before.thread(1, 900);
    let id = a_mochi(&before, own);
    let [mailbox, trigger] = a_mailbox(&before, &id);
    before.left();
    let core = google.core(&folder).await;
    all_here(&folder).await;
    core.ask::<mails::Disconnect>(json!({ "mailboxId": mailbox })).await;
    assert_eq!(snapshot(&core).await.mailboxes[0].status, mails::Access::Waiting);
    core.stop().await;

    let before = Before::reopened(&folder);
    before.edit(&mailbox, "connectedAt", json!(2));
    before.left();
    let core = google.core(&folder).await;
    let shown = snapshot(&core).await.mailboxes.remove(0);
    assert_eq!((shown.status, shown.connector.as_deref()), (mails::Access::Connected, Some("Gmail")));
    google.goes_by().await;
    google.comes("It came here", json!({ "id": "here" }));
    soon("its mail is told", async || core.was_told(own, "It came here").await == 1).await;
    core.ask::<mails::Disconnect>(json!({ "mailboxId": mailbox })).await;
    core.stop().await;

    Before::reopened(&folder).ran();
    let core = google.core(&folder).await;
    let is = snapshot(&core).await.mailboxes[0].status;
    assert_eq!(is, mails::Access::Waiting, "nothing moved there since");
    core.stop().await;

    let before = Before::reopened(&folder);
    for id in [&mailbox, &trigger] {
        before.db.execute("DELETE FROM agent_entities WHERE id = ?1", [id]).unwrap();
    }
    before.left();
    let core = google.core(&folder).await;
    let shown = snapshot(&core).await;
    assert_eq!((shown.mailboxes.len(), shown.triggers.len()), (0, 0));
    core.stop().await;
}

/// The conversations that a mochi follows: one that was taken away here and put back there, one that was taken away
/// there, one that was taken away here, and a new one.
#[tokio::test]
async fn a_desk_holds_what_was_last_put_on_it() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let [own, back, gone, away, new] = [1, 2, 3, 4, 5].map(|number| before.thread(number, 900 - number));
    let id = a_mochi(&before, own);
    let desk = |all: &[(ThreadId, i64)]| {
        let place = |at: i64| json!({ "at": at, "origin": "followed", "pr": null, "below": {} });
        Value::Object(all.iter().map(|(thread, at)| (thread.to_string(), place(*at))).collect())
    };
    let key = format!("resident-follow:{id}");
    before.keep(&key, &desk(&[(back, 5), (gone, 6), (away, 7)]));
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    let on_it = async |core: &Core| {
        let mut all = snapshot(core).await.watches.iter().map(|place| place.thread_id).collect::<Vec<_>>();
        all.sort();
        all
    };
    let put = async |core: &Core, thread: ThreadId, is_on: bool| {
        core.ask::<PutOnDesk>(json!({ "agentId": id, "watchThreadId": thread, "watched": is_on })).await;
    };
    assert_eq!(on_it(&core).await, [back, gone, away]);
    put(&core, back, false).await;
    put(&core, away, false).await;
    core.stop().await;

    let before = Before::reopened(&folder);
    before.change(&key, &desk(&[(back, 50), (away, 7), (new, 8)]));
    before.left();
    let core = Core::start(&folder).await;
    assert_eq!(on_it(&core).await, [back, new]);
    put(&core, gone, true).await;
    core.stop().await;

    Before::reopened(&folder).ran();
    let core = Core::start(&folder).await;
    assert_eq!(on_it(&core).await, [back, gone, new], "nothing moved there since");
    core.stop().await;
}

/// One mochi went from there to another machine, and another machine sent one there.
#[tokio::test]
async fn a_mochi_lives_on_one_machine() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    core.ask::<group::Create>(json!({ "name": "Home" })).await;
    core.stop().await;
    let list = "SELECT data FROM documents WHERE id = 'group'";
    let list = folder.journal().query_row(list, [], |row| row.get::<_, String>(0)).unwrap();
    for file in ["boite.db", "boite.db-wal", "boite.db-shm"] {
        drop(fs::remove_file(folder.data().join(file)));
    }
    let before = Before::in_place(&folder);
    let own = before.thread(1, 900);
    let id = a_mochi(&before, own);
    before.keep("group", &serde_json::from_str(&list).unwrap());
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    core.stop().await;

    let before = Before::reopened(&folder);
    let went = json!({ "agentId": id, "machine": "attic", "threadId": format!("thr_{:020}", 9), "projectIds": [],
        "groupProjects": [] });
    before.keep("agents:moved-out:one", &went);
    before.keep(
        "agents:moved-in:attic:two",
        &json!({ "agentId": format!("agt_profile_{:020}", 7),
        "threadId": format!("thr_{:020}", 8), "projectIds": [], "groupProjects": [] }),
    );
    before.db.execute("DELETE FROM agent_entities", []).unwrap();
    before.db.execute("DELETE FROM threads WHERE id = ?1", [own.to_string()]).unwrap();
    before.left();
    for _ in 1..=2 {
        let core = Core::start(&folder).await;
        let (shown, thread) = (snapshot(&core).await, core.row(own).await);
        assert!(shown.profiles.is_empty() && shown.sessions.is_empty(), "{:?}", shown.profiles);
        assert!(thread.archived, "what was said stays here to be read");
        assert_eq!(json!(core.messages(own).await).to_string().matches("Moved to attic").count(), 1);
        let came = "SELECT stage FROM arrivals WHERE id = 'attic/bot/two'";
        assert_eq!(folder.journal().query_row(came, [], |row| row.get::<_, String>(0)).unwrap(), "lives");
        core.stop().await;
        Before::reopened(&folder).ran();
    }
}
