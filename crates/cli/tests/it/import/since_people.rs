//! What a person does in the Boite before this one with other persons and with their other machines, when they go back
//! to it for a while. It counts, and all else stays as it is here.

use super::{
    Before,
    next::all_here,
    people::contact,
    shared::{Friends, access, count, jobs, status, with},
};
use crate::{
    core::{Core, Folder, repository},
    devices::Phone,
    group::AsItIs,
};
use api::{
    Empty, Time,
    contacts::{Configure as Choose, CutRelation, Decide, Get, History, MarkRead, Remove, Say, Update},
    group,
    shared::{Configure, Get as Look, Revoke},
    talk::{self, Untrust},
};
use rusqlite::params;
use serde_json::{Value, json};
use std::fs;

const TALK: &str = "
    CREATE TABLE contact_messages (seq INTEGER PRIMARY KEY, peer, id, direction, text, at, status, unread, chat);
    CREATE TABLE contact_chat_wakes (seq INTEGER PRIMARY KEY);
    CREATE TABLE contact_chat_work (seq INTEGER PRIMARY KEY, outcome, project, brief, threadId);";

fn person(letter: &str, name: &str) -> Value {
    with(contact(&letter.repeat(64)), json!({ "name": name, "capabilities": { "directMessages": 1 } }))
}

/// A conversation of Bob's.
fn theirs() -> Value {
    json!({ "coreId": "b".repeat(64), "threadId": "thr_00000000000000000077", "title": "Theirs", "machine": "bobs",
        "resources": "", "status": "idle", "mode": "brief" })
}

/// A message, which has its number for a name.
fn say(before: &Before, seq: i64, from: &str, direction: &str, text: &str, status: &str) {
    let sql = "INSERT INTO contact_messages VALUES (?1, ?2, 'm' || ?1, ?3, ?4, ?5, ?6, ?3 = 'in', ?7)";
    let chat = text.contains("Operator").then_some("mention");
    let row = params![seq, from.repeat(64), direction, text, Time::now().0, status, chat];
    before.db.execute(sql, row).unwrap();
}

/// What is said with somebody, how each stands, and how many are unread.
async fn talk(core: &Core, with: &str) -> (Vec<String>, u32) {
    let id = with.repeat(64);
    let page = core.ask::<History>(json!({ "coreId": id })).await;
    let state = core.call::<Get>(Empty {}).await;
    let known = state.contacts.into_iter().find(|known| known.core_id == id).unwrap();
    let said = page.messages.iter().map(|one| format!("{} {}", one.text, json!(one.status).as_str().unwrap()));
    (said.collect(), known.latest.map_or(0, |latest| latest.unread))
}

#[tokio::test]
async fn what_two_owners_wrote_there_comes_after_what_is_here() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let thread = before.thread(1, 900);
    before.keep("contacts", &json!([person("b", "Bob"), person("e", "Eve")]));
    before.db.execute_batch(TALK).unwrap();
    say(&before, 1, "b", "in", "Is it dry?", "delivered");
    say(&before, 2, "b", "out", "Not yet", "pending");
    say(&before, 3, "e", "in", "Hello", "delivered");
    say(&before, 4, "b", "in", "Operator, look", "delivered");
    before.db.execute("INSERT INTO contact_chat_wakes VALUES (4)", []).unwrap();
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    core.ask::<Say>(json!({ "coreId": "b".repeat(64), "requestId": "here", "text": "Of here" })).await;
    core.ask::<Remove>(json!({ "coreId": "e".repeat(64) })).await;
    core.stop().await;

    let before = Before::reopened(&folder);
    // It was read there, went out, and the Operator heard it. Two ask for the Operator since, and one led to work.
    before.db.execute("UPDATE contact_messages SET unread = 0, status = 'delivered' WHERE seq < 3", []).unwrap();
    before.db.execute("DELETE FROM contact_chat_wakes", []).unwrap();
    say(&before, 5, "b", "in", "Operator, mend it", "delivered");
    say(&before, 6, "b", "in", "Operator, paint it", "delivered");
    say(&before, 7, "b", "out", "Of there", "pending");
    say(&before, 8, "e", "in", "Are you there?", "delivered");
    before.db.execute("INSERT INTO contact_chat_wakes VALUES (6)", []).unwrap();
    let work = "INSERT INTO contact_chat_work VALUES (5, 'started', NULL, 'Mend it.', ?1)";
    before.db.execute(work, [thread.to_string()]).unwrap();
    before.left();
    let all = ["Is it dry? delivered", "Not yet delivered", "Operator, look delivered", "Of here pending"];
    let all = [&all[..], &["Operator, mend it delivered", "Operator, paint it delivered", "Of there pending"]].concat();
    for (round, unread) in [(1, 3), (2, 0)] {
        let core = Core::start(&folder).await;
        let (said, left) = talk(&core, "b").await;
        assert_eq!((said, left), (all.iter().map(ToString::to_string).collect(), unread), "the {round}. time");
        assert_eq!(core.call::<Get>(Empty {}).await.contacts.len(), 1, "whoever was removed here stays out");
        core.ask::<MarkRead>(json!({ "coreId": "b".repeat(64), "through": i64::from(u32::MAX) })).await;
        core.stop().await;
        let of = |table: &str| {
            let sql = format!("SELECT group_concat(text) FROM contact_messages JOIN {table} USING (seq)");
            folder.journal().query_row(&sql, [], |row| row.get::<_, Option<String>>(0)).unwrap()
        };
        assert_eq!(of("contact_chat_wakes").as_deref(), Some("Operator, paint it"));
        assert_eq!(of("contact_chat_work").as_deref(), Some("Operator, mend it"));
        assert_eq!(count(&folder, "SELECT count(*) FROM contact_messages"), 7, "none of those that nobody has");
        Before::reopened(&folder).ran();
    }
}

#[tokio::test]
async fn the_contacts_are_those_that_were_left_there() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let near = json!({ "threadId": before.thread(1, 900), "title": "Before 1" });
    let touch = |id: &str, letter: &str, name: &str| {
        let of = json!({ "coreId": letter.repeat(64) });
        let more = json!({ "id": id, "contact": name, "local": near, "remote": with(theirs(), of.clone()),
            "requestId": id, "createdAt": 5 });
        with(of, more)
    };
    let [bob, eve, ann, dan] = [("b", "Bob"), ("e", "Eve"), ("a", "Ann"), ("d", "Dan")].map(|(id, of)| person(id, of));
    let at = |url: &str| json!({ "role": "guest", "url": url, "announced": url, "lastSeenAt": Time::now().0 });
    let bob = with(bob, at("http://127.0.0.1:9"));
    before.keep("contacts", &json!([bob, eve, ann, dan]));
    before.keep("contacts:settings", &json!({ "minTier": 3 }));
    before.keep("contacts:relations", &json!([touch("one", "e", "Eve"), touch("two", "b", "Bob")]));
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    core.ask::<Update>(json!({ "coreId": "b".repeat(64), "name": "Bob of here" })).await;
    core.ask::<Update>(json!({ "coreId": "e".repeat(64), "name": "Eve of here" })).await;
    core.ask::<Remove>(json!({ "coreId": "d".repeat(64) })).await;
    core.ask::<CutRelation>(json!({ "id": "one" })).await;
    core.stop().await;

    // One is called something else there, one is gone, one that is gone here is trusted there, and one is new. The
    // first was seen there and moved, which is nothing that anybody did.
    let before = Before::reopened(&folder);
    let (bob, eve) = (with(bob, at("http://127.0.0.1:10")), with(eve, json!({ "name": "Eve of there" })));
    let dan = with(dan, json!({ "trusted": true }));
    before.change("contacts", &json!([bob, eve, dan, person("f", "Fay")]));
    before.change("contacts:settings", &json!({ "minTier": 2 }));
    let one = touch("one", "e", "Eve of there");
    before.change("contacts:relations", &json!([one, touch("two", "b", "Bob"), touch("three", "b", "Bob")]));
    let project = json!(["e".repeat(64), "prj_00000000000000000001"]);
    before.keep(&format!("contact-policy-revoked:{project}"), &json!(true));
    before.left();
    for (round, eve, tier) in [(1, "Eve of there", 2), (2, "Eve again", 3)] {
        let core = Core::start(&folder).await;
        let state = core.call::<Get>(Empty {}).await;
        let mut names: Vec<_> = state.contacts.iter().map(|known| (known.name.as_str(), known.trusted)).collect();
        names.sort_unstable();
        let known = [("Bob of here", false), ("Dan", true), (eve, false), ("Fay", false)];
        assert_eq!(names, known, "the {round}. time");
        let bob = state.contacts.iter().find(|known| known.name == "Bob of here").unwrap();
        assert_eq!(bob.url.as_deref(), Some("http://127.0.0.1:10"));
        let near: Vec<_> = state.relations.iter().map(|one| one.id.as_str()).collect();
        assert_eq!((near, state.settings.min_tier), (vec!["two", "three"], tier));
        core.ask::<Update>(json!({ "coreId": "e".repeat(64), "name": "Eve again" })).await;
        core.ask::<Choose>(json!({ "settings": { "minTier": 3 } })).await;
        core.stop().await;
        let closed = "SELECT data FROM documents WHERE id = 'contacts:barred'";
        let closed: String = folder.journal().query_row(closed, [], |row| row.get(0)).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&closed).unwrap(), json!([project]));
        Before::reopened(&folder).ran();
    }
}

#[tokio::test]
async fn what_a_contact_asked_is_as_it_was_answered_there() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    before.thread(1, 900);
    let now = Time::now().0;
    let one = |id: &str, more: Value| {
        let of = json!({ "id": id, "coreId": "b".repeat(64), "contact": "Bob", "createdAt": now, "at": now });
        with(of, more)
    };
    let asked = |id: &str, status: &str| {
        let more = json!({ "direction": "in", "want": "talk", "stage": "owner", "from": theirs(), "text": "May I?",
            "status": status });
        one(id, more)
    };
    let warns =
        |id: &str, status: &str| one(id, json!({ "kind": "destructive", "reason": "It erases.", "status": status }));
    before.keep("contacts", &json!([person("b", "Bob")]));
    before.keep("contacts:requests", &json!([asked("yes", "pending"), asked("no", "pending")]));
    before.keep("contacts:flags", &json!([warns("first", "open"), warns("second", "open")]));
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    let no = |id: &str| json!({ "id": id, "accept": false, "reason": "Not now" });
    core.ask::<AsItIs<Decide>>(no("no")).await;
    core.stop().await;

    let before = Before::reopened(&folder);
    let answered = with(asked("yes", "accepted"), json!({ "decidedAt": now }));
    before.change("contacts:requests", &json!([answered, asked("no", "pending"), asked("new", "pending")]));
    before.change("contacts:flags", &json!([warns("first", "refused"), warns("second", "open")]));
    before.left();
    for new in ["pending", "refused"] {
        let core = Core::start(&folder).await;
        let state = core.call::<AsItIs<Get>>(Empty {}).await;
        let each = |list: &str| {
            let of = |one: &Value| format!("{} {}", one["id"].as_str().unwrap(), one["status"].as_str().unwrap());
            let mut each: Vec<_> = state[list].as_array().unwrap().iter().map(of).collect();
            each.sort_unstable();
            each
        };
        assert_eq!(each("requests"), [&*format!("new {new}"), "no refused", "yes accepted"]);
        assert_eq!(each("flags"), ["first refused", "second open"]);
        if new == "pending" {
            core.ask::<AsItIs<Decide>>(no("new")).await;
        }
        core.stop().await;
        Before::reopened(&folder).ran();
    }
}

#[tokio::test]
async fn the_machines_are_linked_that_were_linked_there() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    before.thread(1, 900);
    let [shed, barn, mill, attic] = ["Shed", "Barn", "Mill", "Attic"].map(|name| {
        let key = Phone::new();
        json!({ "coreId": key.core_id(), "name": name, "url": "https://shed.example", "publicKey": key.public_pem(),
            "readThreads": true, "viaClient": false })
    });
    before.keep("coordination:peers", &json!([shed, barn, mill]));
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    core.ask::<Untrust>(json!({ "coreId": barn["coreId"] })).await;
    core.stop().await;

    let before = Before::reopened(&folder);
    let mill = with(mill, json!({ "readThreads": false }));
    before.change("coordination:peers", &json!([barn, mill, attic]));
    before.left();
    for known in [&[("Mill", Some(false)), ("Attic", Some(true))][..], &[("Mill", Some(false))]] {
        let core = Core::start(&folder).await;
        let links = core.call::<talk::Peers>(Empty {}).await;
        let links: Vec<_> = links.iter().map(|link| (link.name.as_str(), link.read_threads)).collect();
        assert_eq!(links, known);
        core.ask::<Untrust>(json!({ "coreId": attic["coreId"] })).await;
        core.stop().await;
        Before::reopened(&folder).ran();
    }
}

/// The group as this machine keeps it now.
fn list(folder: &Folder) -> Value {
    let sql = "SELECT data FROM documents WHERE id = 'group'";
    serde_json::from_str(&folder.journal().query_row(sql, [], |row| row.get::<_, String>(0)).unwrap()).unwrap()
}

async fn name(core: &Core) -> Option<String> {
    core.call::<group::Get>(Empty {}).await.map(|group| group.name)
}

#[tokio::test]
async fn the_group_is_the_one_that_it_is_in_there() {
    let folder = Folder::new();
    let named = |name: &str| json!({ "name": name });
    // The list of a group is written the same in both.
    let core = Core::start(&folder).await;
    core.ask::<group::Create>(named("Another")).await;
    let another = list(&folder);
    core.call::<group::Leave>(Empty {}).await;
    let own = core.ask::<group::Create>(named("Home")).await.own;
    let home = list(&folder);
    core.ask::<group::Rename>(named("Farm")).await;
    let farm = list(&folder);
    core.stop().await;
    for file in ["boite.db", "boite.db-wal", "boite.db-shm"] {
        let _ = fs::remove_file(folder.data().join(file));
    }
    let before = Before::in_place(&folder);
    before.thread(1, 900);
    before.keep("group", &home);
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    assert_eq!(name(&core).await.as_deref(), Some("Home"));
    core.ask::<group::SetSettingsHome>(json!({ "coreId": own })).await;
    core.stop().await;

    // In the same one, what was changed here and what was changed there both count.
    let before = Before::reopened(&folder);
    before.change("group", &farm);
    before.left();
    let core = Core::start(&folder).await;
    let now = core.call::<group::Get>(Empty {}).await.unwrap();
    assert_eq!((&*now.name, now.settings_home.as_ref()), ("Farm", Some(&own)));
    core.ask::<group::Rename>(named("Yard")).await;
    core.stop().await;
    Before::reopened(&folder).ran();
    let core = Core::start(&folder).await;
    assert_eq!(name(&core).await.as_deref(), Some("Yard"));
    core.stop().await;

    let before = Before::reopened(&folder);
    before.db.execute("DELETE FROM settings WHERE key = 'group'", []).unwrap();
    before.left();
    let core = Core::start(&folder).await;
    assert_eq!(name(&core).await, None, "it left it there");
    core.stop().await;
    // One that no machine would write holds up nothing.
    for (list, is) in [(another.clone(), Some("Another")), (with(another, json!({ "name": "" })), Some("Another"))] {
        let before = Before::reopened(&folder);
        before.change("group", &list);
        before.left();
        let core = Core::start(&folder).await;
        assert_eq!(name(&core).await.as_deref(), is);
        core.stop().await;
    }
}

#[tokio::test]
async fn the_projects_that_belong_together_are_those_of_there() {
    let folder = Folder::new();
    repository(&folder);
    let friends = Friends::new(&folder).await;
    let (before, here, there) = (&friends.before, friends.here(), friends.there());
    let own = before.thread(1, 900);
    let talk = json!({ "mode": "team", "resources": "", "remote": true, "paused": false });
    before.keep(&format!("coordination:{own}"), &talk);
    before.keep("shared-compute-host:shp_own", &json!(own));
    for id in ["shp_own", "shp_two", "shp_three", "shp_four"] {
        friends.associates(id, [here.clone(), there.clone()], "active");
    }
    let job = friends.job("scj_one", "source", "running", json!({}));
    friends.has_job("source", &job, json!({}));
    let Friends { before, bob, .. } = friends;
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    let lends = |many: u64| with(access(&here, 3)["compute"].clone(), json!({ "maxConcurrent": many }));
    let asked = json!({ "sharedProjectId": "shp_own", "compute": lends(2) });
    assert_eq!(core.ask::<AsItIs<Configure>>(asked).await["shared"]["access"][0]["revision"], 4);
    let end = |id: &str| json!({ "sharedProjectId": id, "requestId": format!("end {id}") });
    core.ask::<AsItIs<Revoke>>(end("shp_two")).await;
    core.stop().await;

    // There one lends more, one ended, one is gone, one is new, and a job is done.
    let before = Before::reopened(&folder);
    let friends = Friends { before, bob, me: here["coreId"].as_str().unwrap().into() };
    let before = &friends.before;
    let set = |id: &str, path: &str, value: Value| {
        let sql = "UPDATE shared_projects SET data = json_set(data, ?2, json(?3)) WHERE id = ?1";
        assert_eq!(before.db.execute(sql, params![id, path, value.to_string()]).unwrap(), 1);
    };
    set("shp_own", "$.access[0].compute", lends(3));
    set("shp_own", "$.access[0].revision", json!(4));
    set("shp_three", "$.state", json!("revoked"));
    before.db.execute("DELETE FROM shared_projects WHERE id = 'shp_four'", []).unwrap();
    friends.associates("shp_new", [here.clone(), there.clone()], "active");
    let result = json!({ "repository": "example.com/ada/shed", "branch": "boite/sub-1", "baseCommit": "a".repeat(40),
        "commit": "b".repeat(40), "dirty": false, "text": "The door is blue" });
    before.db.execute("DELETE FROM shared_compute_jobs", []).unwrap();
    let done = friends.job("scj_one", "source", "done", json!({ "result": result, "revision": 5 }));
    friends.has_job("source", &done, json!({}));
    let deed = json!({ "id": "sae_1", "sharedProjectId": "shp_own", "action": "read",
        "actor": { "kind": "human", "project": there }, "decision": "allowed", "reason": "scoped-request",
        "classification": null, "jobId": null, "at": 1 });
    let sql = "INSERT INTO shared_access_events VALUES (1, 'sae_1', 'shp_own', ?1)";
    before.db.execute(sql, [deed.to_string()]).unwrap();
    friends.before.left();
    for (round, new) in [(1, "active"), (2, "revoked")] {
        let core = Core::start(&folder).await;
        let seen = async |id: &str| {
            let asked = json!({ "threadId": own, "sharedProjectId": id });
            core.ask::<AsItIs<Look>>(asked).await["shared"].take()
        };
        let lent = seen("shp_own").await["access"][0].take();
        // Bob heard of a fourth change from here, and takes no other one by that number.
        assert_eq!((&lent["compute"], &lent["revision"]), (&lends(3), &json!(5)), "the {round}. time");
        let states = [seen("shp_two").await, seen("shp_three").await, seen("shp_new").await];
        assert_eq!(states.map(|shared| shared["state"].clone()), ["revoked", "revoked", new]);
        assert_eq!(status(&jobs(&core, own).await, "scj_one"), ("done", None));
        core.ask::<AsItIs<Revoke>>(end("shp_new")).await;
        core.stop().await;
        let told = "SELECT count(*) FROM shared_queue WHERE data ->> '$.params.access.revision' = 5";
        assert_eq!(count(&folder, told), 1, "Bob is to hear of it");
        assert_eq!(count(&folder, "SELECT count(*) FROM shared_projects"), 4, "all but the one that is gone");
        assert_eq!(count(&folder, "SELECT count(*) FROM shared_deeds"), 1);
        Before::reopened(&folder).ran();
    }
}
