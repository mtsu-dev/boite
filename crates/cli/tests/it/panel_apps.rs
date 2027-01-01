//! The pages of the panel that agents keep: who writes and sees them, and what they show of the world.

use crate::{
    commands::boite,
    core::{Core, Folder, commands, holds, soon, write},
    internet::Internet,
    mochis::born,
    workspace::{add_project, converse},
};
use api::{
    Empty,
    panel_apps::{
        Allow, Ask, Change, Changed, Create, List, Open, PanelApp, Pin, Read, Remove, Restore, Revoke, Save, Update,
    },
    projects,
    threads::{self, Archive, Thread},
    trash,
};
use serde_json::{Value, from_str, json};
#[cfg(unix)]
use std::os::unix::fs::symlink;
use std::{
    fs,
    time::{Duration, Instant},
};
use tokio::time::{sleep, timeout};

async fn start(folder: &Folder, internet: &Internet) -> Core {
    let core = Core::start_with(folder, [("BOITE_WEB", internet.address.clone())]).await;
    core.ask::<api::settings::Set>(json!({ "panelApps": true })).await;
    core
}

fn clock(thread: &Thread) -> Value {
    json!({ "threadId": thread.id, "name": " Sun\n dial ", "mission": "Tell the time", "html": "<b>12</b>", "state": 3 })
}

/// How a call names one, and what else it says.
fn of(thread: &Thread, app: &PanelApp, more: Value) -> Value {
    let mut asked = json!({ "threadId": thread.id, "id": app.summary.id });
    asked.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    asked
}

#[tokio::test]
async fn whoever_writes_from_an_older_version_is_refused() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let mut core = Core::start_with(&folder, [("BOITE_WEB", internet.address.clone())]).await;
    let (own, other) = (core.thread(&folder).await, core.thread(&folder).await);
    let off = core.refused::<List>(json!({ "threadId": own.id })).await.message;
    assert_eq!(off, "Panel apps are off in Settings > Experiments");
    core.ask::<api::settings::Set>(json!({ "panelApps": true })).await;

    let app = core.ask::<Create>(clock(&own)).await;
    assert_eq!((&*app.summary.name, app.summary.version, &app.state), ("Sun dial", 1, &json!(3)));
    core.hear::<Changed>(|told| told.id == app.summary.id && told.change == Change::Open).await;
    let with = |more: Value| of(&own, &app, more);
    let known = core.ask::<Read>(with(json!({ "knownVersion": 1 }))).await;
    assert_eq!((&*known.html, known.state), ("", json!(3)));
    core.ask::<Save>(with(json!({ "version": 1, "stateVersion": 1, "state": { "hours": 5 } }))).await;
    let late = core.refused::<Save>(with(json!({ "version": 1, "stateVersion": 1, "state": null }))).await.message;
    assert!(late.starts_with("stateVersion: "), "{late}");
    let next = with(json!({ "version": 1, "html": "<svg></svg>" }));
    let second = core.ask::<Update>(next.clone()).await;
    assert_eq!((second.summary.version, &second.state), (2, &json!({ "hours": 5 })), "code and state are apart");
    assert!(core.refused::<Update>(next).await.message.starts_with("version: "));
    let third = core.ask::<Restore>(with(json!({ "version": 2, "restore": 1 }))).await;
    assert_eq!((third.summary.version, &*third.html, &third.state), (3, "<b>12</b>", &json!({ "hours": 5 })));
    assert!(
        core.refused::<Restore>(with(json!({ "version": 3, "restore": 3 }))).await.message.starts_with("restore: ")
    );

    // The other conversations see it once it is pinned, and while its own is there.
    let there = |more: Value| of(&other, &app, more);
    assert!(core.refused::<Read>(there(json!({}))).await.message.starts_with("id: "));
    core.ask::<Pin>(with(json!({ "pinned": true }))).await;
    assert_eq!(core.ask::<Open>(there(json!({}))).await.thread_id, own.id);
    let told = core.hear::<Changed>(|told| told.change == Change::Open).await;
    assert_eq!(told.thread_id, other.id);
    core.ask::<Archive>(json!({ "threadId": own.id, "archived": true })).await;
    core.hear::<Changed>(|told| told.change == Change::Remove).await;
    assert!(core.ask::<List>(json!({ "threadId": other.id })).await.is_empty());
    core.ask::<Archive>(json!({ "threadId": own.id, "archived": false })).await;
    core.hear::<Changed>(|told| told.change == Change::Update).await;
    core.ask::<Remove>(there(json!({ "version": 3 }))).await;
    assert!(core.ask::<List>(json!({ "threadId": own.id })).await.is_empty());
    let left: u32 = folder.journal().query_row("SELECT count(*) FROM panel_pages", [], |row| row.get(0)).unwrap();
    assert_eq!(left, 0);
    core.stop().await;
}

/// Whoever takes the conversation, or its project, back finds them as they were.
#[tokio::test]
async fn they_come_back_with_their_conversation() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let mut core = start(&folder, &internet).await;
    let own = core.thread(&folder).await;
    let app = core.ask::<Create>(clock(&own)).await;
    let with = |more: Value| of(&own, &app, more);
    core.ask::<Ask>(with(json!({ "spec": { "kind": "thread" } }))).await;
    core.ask::<Update>(with(json!({ "version": 1, "html": "<svg></svg>" }))).await;
    let read = async |core: &Core| json!(core.ask::<Read>(with(json!({}))).await);
    let before = read(&core).await;
    let its = json!({ "threadId": own.id });
    core.ask::<threads::Remove>(its.clone()).await;
    core.hear::<Changed>(|told| told.change == Change::Remove).await;
    core.ask::<trash::Restore>(its.clone()).await;
    core.hear::<Changed>(|told| told.change == Change::Update).await;
    assert_eq!(read(&core).await, before);
    core.ask::<projects::Remove>(json!({ "projectId": own.project_id })).await;
    core.ask::<projects::Add>(json!({ "path": own.cwd })).await;
    assert_eq!(read(&core).await, before);
    let first = core.ask::<Restore>(with(json!({ "version": 2, "restore": 1 }))).await;
    assert_eq!(first.html, "<b>12</b>");
    let kept = "SELECT count(*) FROM documents WHERE id LIKE 'panel-apps/%'";
    let kept = || folder.journal().query_row(kept, [], |row| row.get::<_, u32>(0)).unwrap();
    assert_eq!(kept(), 0);
    core.ask::<threads::Remove>(its).await;
    assert_eq!(kept(), 1);
    core.stop().await;
}

#[tokio::test]
async fn a_source_shows_only_once_allowed_and_stays_true() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let mut core = start(&folder, &internet).await;
    let own = core.thread(&folder).await;
    let app = core.ask::<Create>(clock(&own)).await;
    let with = |more: Value| of(&own, &app, more);
    let project = own.cwd.clone();
    write(project.as_ref(), "items.json", r#"{"items":[1]}"#);
    internet.put("8.8.8.8/items", r#"{"ok":true}"#);
    for spec in [
        json!({ "kind": "thread" }),
        json!({ "kind": "file", "path": "items.json" }),
        json!({ "kind": "https", "url": "HTTPS://8.8.8.8:443/items" }),
    ] {
        core.ask::<Ask>(with(json!({ "spec": spec }))).await;
    }
    let refused = core.refused::<Ask>(with(json!({ "spec": { "kind": "file", "path": ".env" } }))).await.message;
    assert_eq!(refused, "spec.path: expected a relative path inside the folder, and no sensitive file");
    let all = core.ask::<Read>(with(json!({}))).await.sources;
    assert!(all.len() == 3 && all.iter().all(|one| !one.approved && one.value.is_none()), "{all:?}");
    for one in &all {
        core.ask::<Allow>(with(json!({ "sourceId": one.id }))).await;
    }
    let value = async |core: &Core, i: usize| core.ask::<Read>(with(json!({}))).await.sources[i].value.clone();
    soon("they are read", async || value(&core, 0).await.is_some() && value(&core, 1).await.is_some()).await;
    assert_eq!(value(&core, 0).await.unwrap()["status"], "idle");
    assert_eq!(value(&core, 1).await, Some(json!({ "items": [1] })));
    let far = async || core.ask::<Read>(with(json!({}))).await.sources[2].clone();
    soon("it comes from the internet", async || far().await.value.is_some() || far().await.error.is_some()).await;
    let far = far().await;
    assert_eq!(
        (&far.value, &far.error),
        (&Some(json!({ "ok": true })), &None),
        "{:?}",
        internet.asked("8.8.8.8/items")
    );

    // It follows what happens, over the end of the core too.
    core.answer(own.id, "hello").await;
    let row = core.row(own.id).await;
    soon("it follows its conversation", async || value(&core, 0).await.unwrap()["updatedAt"] == json!(row.updated_at))
        .await;
    core.stop().await;
    write(project.as_ref(), "items.json", r#"{"items":[2]}"#);
    let mut core = start(&folder, &internet).await;
    soon("a file is read again", async || value(&core, 1).await == Some(json!({ "items": [2] }))).await;
    // It is heard when it changes: it is not read again before a minute.
    write(project.as_ref(), "items.json", r#"{"items":[3]}"#);
    let heard = soon("it changed", async || value(&core, 1).await == Some(json!({ "items": [3] })));
    timeout(Duration::from_secs(30), heard).await.expect("a file that changes is heard");
    core.ask::<Revoke>(with(json!({ "sourceId": all[1].id }))).await;
    assert_eq!(core.ask::<Read>(with(json!({}))).await.sources.len(), 2);

    // What looks like a secret does not reach the page.
    write(project.as_ref(), "items.json", r#"{"user":{"accessToken":"private"}}"#);
    let asked = core.ask::<Ask>(with(json!({ "spec": { "kind": "file", "path": "items.json" } }))).await;
    core.heard();
    core.ask::<Allow>(with(json!({ "sourceId": asked.sources[2].id }))).await;
    soon("it is unavailable", async || {
        let one = &core.ask::<Read>(with(json!({}))).await.sources[2];
        one.error.as_deref() == Some("unavailable") && one.value.is_none()
    })
    .await;
    core.stop().await;
}

/// One that never rests is read once a second, not at each of its changes.
#[tokio::test]
async fn a_file_that_never_rests_is_read_now_and_then() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let mut core = start(&folder, &internet).await;
    let own = core.thread(&folder).await;
    let app = core.ask::<Create>(clock(&own)).await;
    write(own.cwd.as_ref(), "items.json", "[0]");
    let asked = core.ask::<Ask>(of(&own, &app, json!({ "spec": { "kind": "file", "path": "items.json" } }))).await;
    core.ask::<Allow>(of(&own, &app, json!({ "sourceId": asked.sources[0].id }))).await;
    let value = async |core: &Core| core.ask::<Read>(of(&own, &app, json!({}))).await.sources[0].value.clone();
    soon("it is read", async || value(&core).await.is_some()).await;
    core.heard();
    let since = Instant::now();
    for i in 1..=60 {
        write(own.cwd.as_ref(), "items.json", format!("[{i}]"));
        sleep(Duration::from_millis(50)).await;
    }
    let most = since.elapsed().as_secs() as usize + 2;
    let read = core.heard().iter().filter(|told| told.is::<Changed>()).count();
    assert!((1..=most).contains(&read), "{read} times");
    let last = async || value(&core).await == Some(json!([60]));
    soon("the last change is read too", last).await;
    core.stop().await;
}

/// The system tells nothing of a folder that a link leads to once the link leads elsewhere.
#[cfg(unix)]
#[tokio::test]
async fn a_source_behind_a_link_is_read_often() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let [work, one, two] = ["work", "one", "two"].map(|name| folder.path().join(name));
    for (place, items) in [(&work, "[1]"), (&two, "[2]")] {
        write(place, "site/items.json", items);
    }
    let core = start(&folder, &internet).await;
    let project = add_project(&core, &work.join("site")).await;
    let own = converse(&core, &project, json!({})).await.unwrap();
    let app = core.ask::<Create>(clock(&own)).await;
    let asked = core.ask::<Ask>(of(&own, &app, json!({ "spec": { "kind": "file", "path": "items.json" } }))).await;
    core.ask::<Allow>(of(&own, &app, json!({ "sourceId": asked.sources[0].id }))).await;
    core.stop().await;
    fs::rename(&work, &one).unwrap();
    symlink(&one, &work).unwrap();
    let core = start(&folder, &internet).await;
    let value = async || core.ask::<Read>(of(&own, &app, json!({}))).await.sources[0].value.clone();
    soon("it is read", async || value().await == Some(json!([1]))).await;
    // As long as it takes to be watched.
    sleep(Duration::from_secs(2)).await;
    fs::remove_file(&work).unwrap();
    symlink(&two, &work).unwrap();
    let elsewhere = soon("it is another", async || value().await == Some(json!([2])));
    timeout(Duration::from_secs(30), elsewhere).await.expect("it is read before its minute is over");
    core.stop().await;
}

/// What cannot be read is tried again in its time, not as fast as the machine can.
#[tokio::test]
async fn a_damaged_app_does_not_keep_the_core_busy() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let core = start(&folder, &internet).await;
    let own = core.thread(&folder).await;
    let app = core.ask::<Create>(clock(&own)).await;
    write(own.cwd.as_ref(), "items.json", "[1]");
    let asked = core.ask::<Ask>(of(&own, &app, json!({ "spec": { "kind": "file", "path": "items.json" } }))).await;
    core.ask::<Allow>(of(&own, &app, json!({ "sourceId": asked.sources[0].id }))).await;
    let is_read = async || core.ask::<Read>(of(&own, &app, json!({}))).await.sources[0].value.is_some();
    soon("it is read", is_read).await;
    folder.journal().execute("UPDATE panel_apps SET sources = '['", []).unwrap();
    let log = folder.data().join("logs/core.ndjson");
    let failed = || fs::read_to_string(&log).unwrap().matches("the panel apps: ").count();
    soon("nobody can read it any more", async || failed() > 0).await;
    sleep(Duration::from_millis(500)).await;
    assert!(failed() < 4, "{}", failed());
    core.stop().await;
}

#[tokio::test]
async fn an_agent_keeps_its_apps_with_the_command_line() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let mut core = start(&folder, &internet).await;
    let help = boite(&folder, &["app"]).unwrap();
    holds(&help, &["  create <name> <file.html|->", "window.boiteApp.save(state)", "Only the owner can approve"]);
    let own = core.thread(&folder).await;
    write(own.cwd.as_ref(), "first.html", "<p>First</p>");
    let said =
        core.answer(own.id, &commands(["app create Board first.html --mission Tasks --state [1]", "app list"])).await;
    holds(&said, &[" Board (version 1, stateVersion 1)"]);
    let app = core.ask::<List>(json!({ "threadId": own.id })).await.remove(0);
    let id = app.id;
    let lines = [
        format!("app save {id} --version 1 --state-version 1 --state [2]"),
        format!("app update {id} --name Items --version 1"),
        format!("app update {id} --name Items"),
        format!("app restore {id} 1 --version 2"),
        format!("app pin {id}"),
        format!("app request {id} file items.json"),
        format!("app allow {id} src_1"),
        format!("app read {id}"),
    ];
    let said = core.answer(own.id, &commands(lines.iter().map(String::as_str))).await;
    let expected = [
        "Board (version 1, stateVersion 2)",
        "Items (version 2, stateVersion 2)",
        "--version needs a positive integer",
        "Items (version 3, stateVersion 2)",
        "Items (version 3, stateVersion 2, pinned)",
        "awaiting owner approval",
        "Only the owner can approve a source in the panel",
        "\"html\": \"<p>First</p>\"",
    ];
    holds(&said, &expected);

    // Its agent is told what it keeps, and no other one is.
    core.keep_agents().await;
    let other = core.thread(&folder).await;
    let sql = "SELECT data ->> '$.session.instructions' FROM runs WHERE id = ?1";
    for (thread, is_own) in [(own.id, true), (other.id, false)] {
        core.ask::<threads::Update>(json!({ "threadId": thread, "title": "Boards" })).await;
        core.answer(thread, "hello").await;
        let told: String = folder.journal().query_row(sql, [thread.to_string()], |row| row.get(0)).unwrap();
        assert!(told.contains("`boite app help`") && told.contains("\"mission\":\"Tasks\"") == is_own, "{told}");
    }
    let said = core.answer(own.id, &commands([&*format!("app remove {id} --version 3")])).await;
    holds(&said, &[&format!("removed {id}")]);
    core.call::<api::accounts::List>(Empty {}).await;
    core.stop().await;
}

/// The conversation of a mochi is in no project: what it keeps is its own, and shows the files of its folder.
#[tokio::test]
async fn a_mochi_keeps_its_own() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let mut core = start(&folder, &internet).await;
    let (_, olive) = born(&mut core, &folder, "Olive").await;
    let (_, basil) = born(&mut core, &folder, "Basil").await;
    let own = core.row(olive).await;
    assert_eq!(own.project_id, None);
    write(own.cwd.as_ref(), "ink.html", "<p>Ink</p>");
    write(own.cwd.as_ref(), "ink.json", "[7]");
    let said = core.answer(olive, &commands(["app create Ink ink.html --mission Cartridges", "app list"])).await;
    assert_eq!(said.matches(" Ink (version 1, stateVersion 1)").count(), 2, "{said}");
    let id = core.ask::<List>(json!({ "threadId": olive })).await.remove(0).id;
    let asked = ["ink.json", "../ink.json"].map(|file| format!("app request {id} file {file}"));
    let said = core.answer(olive, &commands(asked.into_iter().chain([format!("app pin {id}")]))).await;
    let refused = ["spec.path: expected a relative path inside the folder", "pinned: expected an app of a project"];
    holds(&said, &[&["awaiting owner approval"], &refused[..]].concat());
    // Another mochi that knows its name neither reads nor ends it.
    let said = core.answer(basil, &commands([format!("app read {id}"), format!("app remove {id} --version 1")])).await;
    assert_eq!(said.matches("id: expected an app accessible from this conversation").count(), 2, "{said}");

    let app = core.ask::<Read>(json!({ "threadId": olive, "id": id })).await;
    core.ask::<Allow>(of(&own, &app, json!({ "sourceId": app.sources[0].id }))).await;
    let value = async || core.ask::<Read>(of(&own, &app, json!({}))).await.sources[0].value.clone();
    soon("the file of its folder is read", async || value().await == Some(json!([7]))).await;
    assert!(core.ask::<List>(json!({ "threadId": basil })).await.is_empty(), "another mochi has none of them");

    // It keeps it while it is put away, and nobody sees it then.
    let put_away = |archived: bool| json!({ "threadId": olive, "archived": archived });
    core.ask::<Archive>(put_away(true)).await;
    let why = core.refused::<Read>(json!({ "threadId": olive, "id": id })).await.message;
    assert_eq!(why, "threadId: expected an active conversation");
    core.ask::<Archive>(put_away(false)).await;
    assert_eq!(core.ask::<List>(json!({ "threadId": olive })).await.len(), 1);

    // Only the one that keeps it is told of it.
    core.keep_agents().await;
    for (thread, is_own) in [(olive, true), (basil, false)] {
        core.answer(thread, "hello").await;
        let sql = "SELECT data FROM runs WHERE id = ?1";
        let run: String = folder.journal().query_row(sql, [thread.to_string()], |row| row.get(0)).unwrap();
        let run = from_str::<Value>(&run).unwrap();
        let told = run["session"]["instructions"].as_str().unwrap();
        assert!(told.contains("`boite app help`") && told.contains("\"mission\":\"Cartridges\"") == is_own, "{told}");
    }
    core.ask::<Remove>(of(&own, &app, json!({ "version": 1 }))).await;
    assert!(core.ask::<List>(json!({ "threadId": olive })).await.is_empty());
    core.stop().await;
}
