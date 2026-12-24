//! What a mochi may not go past: how much it is told, where its files are, what may wake it.

use crate::{
    core::{Folder, soon, words},
    mochis::{born, born_beside, count, routine, settle, snapshot, until, woken},
    team::alone,
};
use api::{
    accounts, code,
    mochis::{Configure, Ensure, GetBrain, NewSession, PassStatus, Profile, Save, SetLimits, Snapshot, Tell},
    notebooks::{Read, Write},
    projects,
    residents::Act,
    routines, triggers,
    turns::Operation,
};
use serde_json::{Value, json};
use std::fs;

#[tokio::test]
async fn a_long_event_from_outside_is_cut_and_one_too_many_is_refused() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    core.ask::<SetLimits>(json!({ "paused": true })).await;
    let event = |key: usize, text: &str| json!({ "agent": "pixel", "key": key.to_string(), "text": text });
    let kept = || folder.journal().query_row("SELECT text FROM facts", [], |row| row.get::<_, String>(0)).unwrap();

    let log = "x".repeat(15_000);
    core.ask::<Tell>(event(0, &log)).await;
    assert!(kept().ends_with(&format!("speaking to you: \"{log}\"")), "one that fits is whole");
    // As data, each of its lines takes one letter more.
    core.ask::<Tell>(event(0, &"y\n".repeat(7_999))).await;
    let cut = kept();
    assert!(cut.ends_with(" of 15997 characters)") && cut.contains("(cut by Boite at 1"), "{cut}");
    assert!((15_000..=16_000).contains(&cut.len()), "{}", cut.len());
    let why = core.refused::<Tell>(event(0, &"x".repeat(16_001))).await;
    assert!(why.message.contains("text: expected 1 to 16000 characters"), "{}", why.message);

    // An hour of the clock may begin meanwhile, and then more of them are heard.
    let mut refused = vec![];
    for key in 1..125 {
        refused.extend(core.attempt::<Tell>(event(key, "Ring.")).await.err());
    }
    assert!((4..=65).contains(&refused.len()), "{}", refused.len());
    let told = count(&folder, "SELECT count(*) FROM facts");
    assert_eq!(told as usize + refused.len(), 125, "who sent one that is dropped hears that it is");
    let why = &refused[0];
    assert_eq!((why.code, &why.data.as_ref().unwrap()["field"]), (code::REFUSED, &json!("agent")));
    assert_eq!(why.message, "agents.event: Pixel received too many events this hour; this one was dropped");
    let said = core.messages(thread).await.iter().map(|message| json!(message.parts).to_string()).collect::<String>();
    assert!(said.contains("Event dropped: more than 60 arrived this hour."), "{said}");
    core.ask::<Tell>(event(0, "Ring again.")).await;
    assert_eq!(count(&folder, "SELECT count(*) FROM facts"), told, "it takes the place of another of {id}");
    core.stop().await;
}

/// Each turn costs its person something, and what sends events may send many at once.
#[tokio::test]
async fn events_from_outside_that_come_together_wake_it_once() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (_, thread) = born(&mut core, &folder, "Pixel").await;
    for (key, text) in [("door", "it opened"), ("bell", "it rang"), ("door", "it closed")] {
        core.ask::<Tell>(json!({ "agent": "pixel", "key": key, "text": text })).await;
    }
    assert_eq!(count(&folder, "SELECT count(*) FROM facts WHERE turn IS NULL"), 2, "each waits for others");

    // Half a minute later, the end of a pause has the core look at them.
    folder.journal().execute_batch("UPDATE facts SET at = 0").unwrap();
    for paused in [true, false] {
        core.ask::<SetLimits>(json!({ "paused": paused })).await;
    }
    let (_, told) = woken(&mut core, thread, Operation::Event).await;
    assert!(told.contains("it closed") && told.contains("it rang") && !told.contains("it opened"), "{told}");
    assert_eq!(snapshot(&core).await.status[0].today.wakes, 1);
    core.stop().await;
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_leads_nowhere_out_of_the_folder_of_a_mochi() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let write = |text: &str| json!({ "threadId": thread, "name": "printer", "text": text });
    core.ask::<Write>(write("It is blue.")).await;
    let brain = std::path::PathBuf::from(core.ask::<GetBrain>(json!({ "agentId": id })).await.path);
    let away = folder.path().join("away");
    fs::rename(&brain, &away).unwrap();
    std::os::unix::fs::symlink(&away, &brain).unwrap();
    let link = format!("its folder {} is a symbolic link", brain.display());
    let read = core.refused::<Read>(json!({ "threadId": thread, "name": "printer" })).await;
    let written = core.refused::<Write>(write("It is red.")).await;
    assert!(read.message.contains(&link) && written.message.contains(&link), "{read:?} {written:?}");
    assert!(!fs::read_to_string(away.join("notebooks/printer.md")).unwrap().contains("red"));

    fs::remove_file(&brain).unwrap();
    fs::rename(&away, &brain).unwrap();
    let memory = brain.join("MEMORY.md");
    fs::remove_file(&memory).unwrap();
    assert!(std::process::Command::new("mkfifo").arg(&memory).status().unwrap().success());
    let pipe = core.refused::<GetBrain>(json!({ "agentId": id })).await;
    assert!(pipe.message.contains("it is not a regular file"), "nobody waits for it: {}", pipe.message);
    core.stop().await;
}

/// A person may move what holds that folder to another disk, and leave a link in its place.
#[cfg(unix)]
#[tokio::test]
async fn a_link_above_the_folder_of_all_mochis_is_the_affair_of_its_person() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let [notes, disk] = ["notes", "disk"].map(|name| folder.path().join(name));
    settle(&mut core, &notes.join("mochis")).await;
    fs::rename(&notes, &disk).unwrap();
    std::os::unix::fs::symlink(&disk, &notes).unwrap();
    let write = json!({ "threadId": thread, "name": "printer", "text": "It is blue." });
    core.ask::<Write>(write.clone()).await;
    core.ask::<GetBrain>(json!({ "agentId": id })).await;

    // In the place of that folder itself it may lead to the files of others.
    fs::rename(disk.join("mochis"), disk.join("others")).unwrap();
    std::os::unix::fs::symlink(disk.join("others"), disk.join("mochis")).unwrap();
    let why = core.refused::<GetBrain>(json!({ "agentId": id })).await.message;
    assert!(why.contains("mochis is a symbolic link"), "{why}");
    core.stop().await;
}

#[tokio::test]
async fn the_mochi_that_comes_with_boite_watches_no_project() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let other = core.thread(&folder).await;
    let (id, _) = born_beside(&mut core, &other, "Pixel").await;
    core.set(json!({ "contacts": true })).await;
    let own: Profile = core.ask::<Ensure>(json!({ "kind": "contacts" })).await;
    let project = core.ask::<projects::Add>(json!({ "path": folder.path().join("project") })).await.id;
    let sources = [
        json!({ "kind": "file", "projectId": project, "patterns": ["*.md"], "debounceMs": 500 }),
        json!({ "kind": "pr", "projectId": project, "events": ["merged"] }),
        json!({ "kind": "incidents", "projectId": project }),
    ];
    let save = |agent: Value, source: &Value| {
        json!({ "value": { "agentId": agent, "name": "News", "prompt": "Look.", "enabled": true, "cooldownSeconds": 60,
            "source": source } })
    };
    for source in &sources {
        let why = core.refused::<triggers::Save>(save(json!(own.id), source)).await.message;
        assert!(why.contains("source.projectId: expected an active local project outside drafts"), "{why}");
        core.ask::<triggers::Save>(save(json!(id), source)).await;
    }
    core.ask::<triggers::Save>(save(json!(own.id), &json!({ "kind": "webhook" }))).await;
    core.stop().await;
}

/// Its agent begins anew with the note alone, whichever account goes on with it.
#[tokio::test]
async fn a_new_conversation_knows_nothing_of_the_one_before() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let first = core.row(thread).await.account_id;
    let new = json!({ "providerId": "echo", "label": "Second", "useDefaultLocation": true });
    let second = core.ask::<accounts::Add>(new).await.id;
    let both = |config: &mut Value| {
        let mut other = config["allowedRoutes"][0].clone();
        (other["id"], other["accountId"]) = (json!("other"), json!(second));
        config["allowedRoutes"].as_array_mut().unwrap().push(other);
    };
    let asked = core.settings(id, both).await;
    core.ask::<Configure>(asked).await;
    core.turn(thread, "blue widgets").await;
    core.change(thread, json!({ "accountId": second })).await;
    let told = core.answer(thread, "red ones").await;
    assert!(told.contains("User: blue widgets"), "another account is told what was said: {told}");

    // Work that its agent lost is told in the next prompt, but for one that begins anew.
    core.turn(thread, "/leave 60000 the build\n/quit\n/fail No.").await;
    soon("it says so", async || core.last_words(thread).await.contains("did not finish")).await;

    core.ask::<NewSession>(json!({ "agentId": id, "note": "the toner is on its way" })).await;
    let told = core.answer(thread, "green ones").await;
    assert!(told.contains("the toner is on its way") && told.trim().ends_with("green ones"), "{told}");
    for old in ["blue widgets", "red ones", "<conversation-history>", "the build"] {
        assert!(!told.contains(old), "it was told to begin anew, not {old:?}: {told}");
    }

    // The first account has a session of before that, and must not go on in it.
    core.change(thread, json!({ "accountId": first })).await;
    let told = core.answer(thread, "back").await;
    assert!(told.contains("User: green ones"), "{told}");
    assert!(!told.contains("blue widgets") && !told.contains("red ones"), "{told}");
    core.stop().await;
}

/// A pause is for what happens around it. Its person goes on writing to it, and it goes on learning from them.
#[tokio::test]
async fn one_that_is_paused_learns_from_who_writes_to_it() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let last = |shown: &Snapshot| shown.status[0].memory.clone().filter(|last| last.status != PassStatus::Running);
    let before = last(&until(&mut core, |shown| last(shown).is_some()).await).unwrap().thread_id;
    let revision = snapshot(&core).await.profiles.iter().find(|own| own.id == id).map(|own| own.revision);
    core.ask::<Save>(json!({ "id": id, "expectedRevision": revision, "value": { "status": "paused" } })).await;
    core.ask::<SetLimits>(json!({ "paused": true })).await;

    core.turn(thread, "The ink is black.").await;
    let shown = until(&mut core, |shown| last(shown).is_some_and(|last| last.thread_id != before)).await;
    let read = core.messages(last(&shown).unwrap().thread_id).await;
    assert!(words(&read[0].parts).contains("The ink is black."), "{read:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_routine_that_ran_counts_again_once_it_has_another_date() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, _) = born(&mut core, &folder, "Pixel").await;
    let once = |at: i64| json!({ "kind": "once", "at": at });
    let ran = routine(&core, id, once(4_102_444_800_000), "Look at the tray.").await;
    let over = "UPDATE routines SET data = json_set(data, '$.lastScheduledAt', 1, '$.nextAt', null) WHERE id = ?1";
    assert_eq!(folder.journal().execute(over, [ran.id.to_string()]), Ok(1));
    let value = json!({ "agentId": id, "name": "Look", "prompt": "Look.", "enabled": true,
        "schedule": { "kind": "interval", "everyMinutes": 60 } });
    let mut last = None;
    let full = loop {
        match core.attempt::<routines::Save>(json!({ "value": value })).await {
            Ok(routine) => last = Some(routine.id),
            Err(why) => break why.message,
        }
    };
    assert!(full.contains("already has 50 routines"), "{full}");

    let change = |revision: u64, value: Value| json!({ "id": ran.id, "expectedRevision": revision, "value": value });
    let named = core.ask::<routines::Save>(change(ran.revision, json!({ "name": "Done" }))).await;
    let again = change(named.revision, json!({ "schedule": once(4_102_444_860_000) }));
    let why = core.refused::<routines::Save>(again.clone()).await;
    assert_eq!(why.message, full);
    core.ask::<routines::Remove>(json!({ "routineId": last })).await;
    assert!(core.ask::<routines::Save>(again).await.next_at.is_some());
    core.stop().await;
}

/// A wrong guess would have a conversation go on among the files of another project.
#[tokio::test]
async fn a_project_is_not_guessed_from_a_name_that_two_have() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (_, thread) = born(&mut core, &folder, "Pixel").await;
    let target = core.thread(&folder).await.id;
    let mut last = None;
    for place in ["one", "two"] {
        let path = folder.path().join(place).join("site");
        fs::create_dir_all(&path).unwrap();
        last = Some(core.ask::<projects::Add>(json!({ "path": path })).await);
    }
    let last = last.unwrap();
    let to = |project: &str| json!({ "threadId": thread, "target": target, "action": "move", "project": project });
    let why = core.refused::<Act>(to("Site")).await;
    assert!(why.message.contains("2 projects are named Site"), "{}", why.message);
    assert_eq!(core.ask::<Act>(to(&last.path)).await.thread.project_id, Some(last.id));
    core.stop().await;
}
