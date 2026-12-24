//! Updates that nobody asked for, and what agents left running or are to go on with.

use super::{behind, busy_with_an_update, is_time, is_updated, named, row, seen};
use crate::{
    core::{Core, Folder, script, soon},
    internet::Internet,
    providers::describe,
    team,
    turns::turns,
};
use api::{
    Empty, Refresh, ThreadId, Time,
    installs::{Skip, SkipParams, Update, UpdateState, Updates},
    providers::Reload,
    threads::{BackgroundChanged, Snooze, Updated},
};
use serde_json::json;
use std::fs;

/// An agent that updates itself once the file `go` is there, and a core where that happens by itself.
async fn start(folder: &Folder) -> Core {
    let at = folder.path().display();
    fs::write(folder.path().join("version"), "1.0.0").unwrap();
    let solo = format!(
        "case \"$1\" in\n\
         --version) read version < '{at}/version'; echo \"solo v$version\";;\n\
         check) echo '{{ \"latestVersion\": \"1.2.0\" }}';;\n\
         update) echo began >> '{at}/began'; while [ ! -e '{at}/go' ]; do /bin/sleep 0.02; done\n\
         echo 1.2.0 > '{at}/version';;\n\
         *) exec '{}' \"$@\";;\n\
         esac",
        env!("CARGO_BIN_EXE_boite")
    );
    script(&folder.path().join("bin/solo"), &solo);
    let update = json!({ "args": ["update"], "latestArgs": ["check"] });
    let profile = json!({ "executable": [{ "kind": "path", "value": "solo" }], "update": update });
    describe(folder, "solo", json!([]), json!({ "profiles": { std::env::consts::OS: profile } }));
    let core = super::start(folder, &Internet::new().await).await;
    core.set(json!({ "autoUpdateHarnesses": true })).await;
    core
}

/// A conversation at rest, whose agent left something running for longer than a test waits.
async fn left(core: &mut Core, folder: &Folder) -> ThreadId {
    let thread = core.thread_with(folder, "solo").await.id;
    core.turn(thread, "/leave 600000 the build\nstarted").await;
    thread
}

#[tokio::test]
async fn an_update_by_itself_waits_for_what_agents_left_running() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = left(&mut core, &folder).await;
    let began = || folder.path().join("began").exists();
    assert!(row(&core.call::<Updates>(Refresh { refresh: true }).await, "solo").pending);
    is_time(&core, &folder).await;
    let waiting = seen(&mut core, "solo", |row| row.waiting_for == Some(1)).await;
    assert_eq!((waiting.state, waiting.waiting_thread_ids), (UpdateState::Updating, Some(vec![thread])));

    // Nobody wants it any more: it goes, and what runs is not touched.
    let skip = |version: Option<&str>| SkipParams { provider_id: "solo".into(), version: version.map(Into::into) };
    core.call::<Skip>(skip(Some("1.2.0"))).await;
    let quiet = seen(&mut core, "solo", |row| row.state == UpdateState::Idle).await;
    assert_eq!((quiet.latest.as_deref(), quiet.pending, began()), (Some("1.2.0"), false, false));
    core.call::<Skip>(skip(None)).await;
    is_time(&core, &folder).await;
    seen(&mut core, "solo", |row| row.waiting_for == Some(1)).await;
    core.set(json!({ "autoUpdateHarnesses": false })).await;
    seen(&mut core, "solo", |row| row.state == UpdateState::Idle && row.pending).await;
    assert!(!began());
    assert_eq!(core.open(thread).await["backgroundWork"]["kinds"], json!(["shell"]));

    // Once it waits, a person who asks for it has it at once.
    core.set(json!({ "autoUpdateHarnesses": true })).await;
    is_time(&core, &folder).await;
    seen(&mut core, "solo", |row| row.waiting_for == Some(1)).await;
    core.heard();
    core.call::<Update>(named("solo")).await;
    let cut = core.hear::<BackgroundChanged>(|event| event.thread_id == thread).await;
    assert_eq!((cut.tasks.len(), json!(cut.history[0].reason)), (0, json!("session-ended")));
    fs::write(folder.path().join("go"), "").unwrap();
    seen(&mut core, "solo", |row| row.current.as_deref() == Some("1.2.0")).await;
    let said = "An update of solo ended your background work (the build). Check its result and start again what did \
                not finish, then go on with your task.";
    let messages = core.messages(thread).await;
    let note = messages.iter().find(|message| json!(message.parts[0])["text"] == said).expect("it is said");
    assert_eq!(json!(note.parts[0])["displayText"], "Background work ended by the solo update");
    // The new program is given what the old one left, without anybody asking.
    let review = format!("{said}\n\nReview the unfinished background work");
    soon("it looks at what is left", async || core.last_words(thread).await.starts_with(&review)).await;
    core.stop().await;
}

#[tokio::test]
async fn an_update_by_itself_is_dropped_once_its_agent_is_another_program() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    left(&mut core, &folder).await;
    core.call::<Updates>(Refresh { refresh: true }).await;
    is_time(&core, &folder).await;
    seen(&mut core, "solo", |row| row.waiting_for == Some(1)).await;

    script(&folder.path().join("bin/other"), "echo 'solo v1.1.0'");
    let profile = json!({ "executable": [{ "kind": "path", "value": "other" }], "update": { "args": ["update"] } });
    describe(&folder, "solo", json!([]), json!({ "profiles": { std::env::consts::OS: profile } }));
    core.call::<Reload>(Empty {}).await;
    seen(&mut core, "solo", |row| row.state == UpdateState::Idle && row.latest.is_none()).await;
    assert!(!folder.path().join("began").exists());
    core.stop().await;
}

#[tokio::test]
async fn a_subagent_whose_work_an_update_ended_goes_on_with_its_task() {
    let folder = Folder::new();
    let core = start(&folder).await;
    core.set(json!({ "autoUpdateHarnesses": false })).await;
    fs::write(folder.path().join("go"), "").unwrap();
    let parent = core.thread_with(&folder, "solo").await.id;
    let child = team::spawn(&core, parent, "/leave 60000 the checks\nstarted").await;
    let waits = async || core.open(child).await["backgroundWait"]["state"] == "waiting";
    soon("it waits for the checks", waits).await;
    assert!(row(&core.call::<Updates>(Refresh { refresh: true }).await, "solo").pending);
    core.call::<Update>(named("solo")).await;
    let lead = "Continue your task from where your last turn stopped (its background work ended without waking it).";
    soon("it goes on", async || core.last_words(child).await.contains(lead)).await;
    // Its parent hears of the result alone, not of an interruption that is over.
    let told = core.messages(parent).await;
    assert!(!told.iter().any(|message| json!(message.parts).to_string().contains("interrupted")), "{told:?}");
    core.stop().await;
}

/// What lets a conversation go on after its limit can change while it could not begin.
#[tokio::test]
async fn a_conversation_goes_on_after_its_limit_once_its_agent_is_there() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let mut core = behind(&folder, &internet).await;
    let thread = core.thread_with(&folder, "theirs").await.id;
    core.turn(thread, "/limit 3600000").await;
    is_updated(&core, &folder).await;

    // Its plan is back, while the agent is not there to go on.
    folder.journal().execute("UPDATE timers SET at = 0 WHERE what LIKE '%Retry%'", []).unwrap();
    let other = core.thread(&folder).await.id;
    core.open(other).await;
    core.ask::<Snooze>(json!({ "threadId": other, "until": Time::now().0 + 100 })).await;
    let is_awake = |told: &Updated| told.0.read().is_ok_and(|row| row.id == other && row.snoozed_until.is_none());
    core.hear::<Updated>(is_awake).await;
    core.set(json!({ "autoResumeLimitedThreads": false })).await;

    fs::write(folder.path().join("go"), "").unwrap();
    seen(&mut core, "theirs", |row| row.state != UpdateState::Updating).await;
    let row = core.row(thread).await;
    assert_eq!((turns(&core, thread).await.len(), row.retry), (1, None), "nobody wants it to go on by itself");
    assert!(row.recovery.is_some(), "a person still can");
    core.stop().await;
}

#[tokio::test]
async fn an_update_that_boite_was_closed_on_says_so() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    busy_with_an_update(&folder, &internet).await.stop().await;
    let core = super::start(&folder, &internet).await;
    let now = async || row(&core.call::<Updates>(Refresh::default()).await, "theirs");
    soon("it is known how it went", async || now().await.message.is_some()).await;
    let row = now().await;
    assert_eq!((row.state, row.message.as_deref()), (UpdateState::Failed, Some("Boite was closed before it was done")));
    core.stop().await;
}
