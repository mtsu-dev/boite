//! What a mochi had beside its profile: its desk, what its person answered it, its nights, and what it was made of.

use super::{
    Before,
    kept::a_mochi,
    logged,
    next::{MINUTE, all_here},
};
use crate::core::{Core, Folder, write};
use api::{
    Time,
    merges::Undo,
    mochis::{Get, GetBrain, GetParams, Origin, SetRoot, Standing},
    notebooks::{ListTidies, UndoTidy},
    questions::Ask,
};
use rusqlite::params;
use serde_json::json;

#[tokio::test]
async fn a_mochi_keeps_its_desk_and_what_its_person_answered() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let [own, started, given, gone] = [1, 2, 3, 4].map(|number| before.thread(number, 900 - number));
    let id = a_mochi(&before, own);
    let now = Time::now().0;
    before.turn(own, 1, "done", "good morning");
    // Nothing wakes it here, so that nothing more is unread.
    before.db.execute("DELETE FROM settings WHERE key LIKE 'agents:pending:%'", []).unwrap();
    before.keep(&format!("agents:unread:{own}"), &json!(3));
    let url = "https://github.com/o/r/pull/7";
    let pull = json!({ "number": 7, "url": url, "state": "open", "checks": "passing" });
    // The Boite of some time ago only said since when.
    let desk = json!({
        (started.to_string()): { "at": 5, "origin": "started", "pr": pull, "below": {} },
        (given.to_string()): { "at": 6, "origin": "followed", "owner": true, "lent": true, "pr": null, "below": {} },
        (gone.to_string()): 7,
    });
    before.keep(&format!("resident-follow:{id}"), &desk);
    // It had nothing to say of the first of late, and of the second long ago.
    let steps = json!({ (started.to_string()): { "step": 2, "at": now }, (given.to_string()): { "step": 3, "at": 5 } });
    before.keep(&format!("agents:pace:{id}"), &json!({ "steps": steps, "wakes": {} }));
    before.keep(&format!("agents:spotted:{id}"), &json!({ "at": 8, "turnId": format!("trn_{:020}", 1) }));
    before.keep("agents:entrusted", &json!([{ "threadId": given, "agentId": id, "objective": "Mend it.", "at": 6 }]));
    before.db.execute("DELETE FROM threads WHERE id = ?1", [gone.to_string()]).unwrap();
    let card = json!({ "id": format!("qst_{:020}", 1), "title": "Publish?", "lines": ["site:ink.dev"],
        "notDone": "The mail.", "answer": "later", "answeredAt": now - MINUTE });
    before.keep(&format!("agents:decisions:{id}"), &json!({ "decisions": [card], "refusedAlone": ["Send mail"] }));
    let night = json!({ "at": 9, "status": "done", "note": "Two lines became one.", "files": ["MEMORY.md"],
        "backup": "/copies/9" });
    before.keep(&format!("agents:tidy:{id}"), &json!({ "end": 9, "tried": 9, "notes": [night] }));
    let handoff = json!({ "by": "user", "note": "Look at the ink first", "turnId": null });
    before.keep(&format!("agents:handoff:{own}"), &handoff);
    // The conversation began anew at the second of these, and was made shorter three times since.
    let sql = "CREATE TABLE message_compactions (message_id TEXT PRIMARY KEY, thread_id, count)";
    before.db.execute(sql, []).unwrap();
    for (number, count) in [(11, 4), (12, 0), (13, 2), (14, 1)] {
        let row = params![format!("msg_{number:020}"), own.to_string(), format!("trn_{:020}", 1), number];
        let sql = "INSERT INTO messages VALUES (?1, ?2, ?3, 'system', '[]', 'complete', ?4)";
        before.db.execute(sql, row).unwrap();
        let sql = "INSERT INTO message_compactions VALUES (?1, ?2, ?3)";
        before.db.execute(sql, params![format!("msg_{number:020}"), own.to_string(), count]).unwrap();
    }
    let began =
        json!({ "messageId": format!("msg_{:020}", 12), "turnId": format!("trn_{:020}", 1), "at": 12, "by": "user" });
    before.keep(&format!("history-start:{own}"), &began);
    before.left();

    let mut core = Core::start(&folder).await;
    all_here(&folder).await;
    let shown = core.call::<Get>(GetParams::default()).await;
    let quiet = "SELECT group_concat(quiet) FROM (SELECT quiet FROM desk ORDER BY since)";
    assert_eq!(folder.journal().query_row(quiet, [], |row| row.get::<_, String>(0)).unwrap(), "2,0");
    let find = "SELECT data FROM documents WHERE id = 'spotted/' || ?1";
    assert_eq!(folder.journal().query_row(find, [own], |row| row.get::<_, String>(0)).unwrap(), "8");
    let on_desk = |thread| shown.watches.iter().find(|watch| watch.thread_id == thread);
    let (started, given) = (on_desk(started).expect("it started it"), on_desk(given).expect("it was given it"));
    assert_eq!((started.origin, started.since, given.origin), (Origin::Started, Time(5), Origin::Entrusted));
    assert_eq!((shown.watches.len(), shown.entrusted.len()), (2, 1));
    assert_eq!(shown.entrusted[0].objective, "Mend it.");
    assert_eq!(shown.status[0].unread, 3);
    let about = json!({ "agentId": id });
    let nights = core.ask::<ListTidies>(about.clone()).await;
    assert!(json!(nights).to_string().contains("Two lines became one."), "{nights:?}");
    let why = core.refused::<UndoTidy>(about).await.message;
    assert!(why.ends_with("its files as they were are in /copies/9"), "nothing here says what it changed: {why}");
    let same = json!({ "threadId": own, "text": "Publish?",
        "decision": { "lines": ["site:ink.dev"], "notDone": "The mail." } });
    let why = core.refused::<Ask>(same).await.message;
    assert!(why.contains("the user answered Not yet to this same card"), "{why}");

    core.turn(own, "and now").await;
    let told = core.last_words(own).await;
    assert!(told.contains("Look at the ink first"), "its new session is told what it was to be told: {told}");
    // Twelve milliseconds after 1970 began, which west of Greenwich was still the day before.
    let since = |day| told.contains(&format!("compacted 3 times since your last new conversation ({day})"));
    assert!(since("1970-01-01") || since("1969-12-31"), "{told}");
    core.stop().await;
    assert!(logged(&folder).contains("1 conversations left the desks of the mochis"));
}

/// One from before a mochi had a prompt of its own, whose Boite told nothing of that yet or had done so.
#[tokio::test]
async fn a_mochi_hears_once_which_instructions_no_longer_reach_it() {
    for is_told in [false, true] {
        let folder = Folder::new();
        let before = Before::in_place(&folder);
        let own = before.thread(1, 900);
        let id = a_mochi(&before, own);
        before.db.execute("DELETE FROM settings WHERE key LIKE 'agents:pending:%'", []).unwrap();
        let rules = folder.path().join("rules");
        write(&rules, "AGENTS.md", "Always say please.\n");
        before.keep("brain", &json!({ "path": rules, "enabled": true }));
        if is_told {
            before.keep(&format!("agents:own-prompt:{id}"), &json!({ "turnId": null }));
        }
        before.left();

        let mut core = Core::start(&folder).await;
        core.turn(own, "and now").await;
        let told = core.last_words(own).await;
        let file = host::real(rules.join("AGENTS.md")).unwrap();
        let line = format!("no longer reach you; you work from your own brain. They are in:\n- {}\n", file.display());
        assert_eq!(told.contains(&line), !is_told, "{told}");
        core.turn(own, "and then").await;
        let told = core.last_words(own).await;
        assert!(told.contains("and then") && !told.contains("no longer reach you"), "{told}");
        core.stop().await;
    }
}

/// Those that its agent found by itself in the folder of its person are named too.
#[tokio::test]
async fn a_mochi_hears_of_the_instructions_that_its_agent_read_by_itself() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let own = before.thread(1, 900);
    a_mochi(&before, own);
    before.db.execute("DELETE FROM settings WHERE key LIKE 'agents:pending:%'", []).unwrap();
    let claude = "UPDATE agent_entities SET data = json_set(data, '$.selection.providerId', 'claude')";
    before.db.execute(&format!("{claude} WHERE kind = 'profile'"), []).unwrap();
    let home = folder.path().join("home").join(".claude");
    write(&home, "CLAUDE.md", "Always say please.\n");
    before.left();

    let core = Core::start(&folder).await;
    all_here(&folder).await;
    let told = "SELECT data FROM documents WHERE id = 'told/' || ?1";
    let told = folder.journal().query_row(told, [own], |row| row.get::<_, String>(0)).unwrap();
    let file = json!(format!("- {}", host::real(home.join("CLAUDE.md")).unwrap().display())).to_string();
    assert!(told.contains(file.trim_matches('"')), "{told}");
    core.stop().await;
}

/// The folder that a person chose for them went to another disk since, and a link stands where it was.
#[cfg(unix)]
#[tokio::test]
async fn a_mochi_finds_its_folder_behind_a_link() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let own = before.thread(1, 900);
    let id = a_mochi(&before, own);
    before.db.execute("DELETE FROM settings WHERE key LIKE 'agents:pending:%'", []).unwrap();
    let [disk, link] = ["disk", "notes"].map(|name| folder.path().join(name));
    write(&disk, "mochis/pixel/AGENTS.md", "Always say please.\n");
    std::os::unix::fs::symlink(&disk, &link).unwrap();
    before.keep("agents:brain-root", &json!(link.join("mochis")));
    before.keep(&format!("agents:brain-dir:{id}"), &json!("pixel"));
    before.left();

    let mut core = Core::start(&folder).await;
    let brain = core.ask::<GetBrain>(json!({ "agentId": id })).await;
    assert_eq!(brain.instructions, "Always say please.\n");
    core.turn(own, "and now").await;
    let told = core.last_words(own).await;
    assert!(told.contains("Always say please."), "{told}");
    core.stop().await;
}

/// It is still the one that they see and can change, and all of them can go back to where they would be without it.
#[tokio::test]
async fn the_folder_that_a_person_chose_for_mochis_is_still_chosen() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let id = a_mochi(&before, before.thread(1, 900));
    before.db.execute("DELETE FROM settings WHERE key LIKE 'agents:pending:%'", []).unwrap();
    write(folder.path(), "notes/pixel/AGENTS.md", "Always say please.\n");
    let notes = host::real(folder.path().join("notes")).unwrap();
    before.keep("agents:brain-root", &json!(notes));
    before.keep(&format!("agents:brain-dir:{id}"), &json!("pixel"));
    before.left();

    let core = Core::start(&folder).await;
    let root = core.call::<Get>(GetParams::default()).await.brain_root;
    assert_eq!((&*root.path, root.custom), (notes.to_str().unwrap(), true));
    let root = core.ask::<SetRoot>(json!({ "path": null })).await;
    let brain = core.ask::<GetBrain>(json!({ "agentId": id })).await;
    assert!(!root.custom && brain.path.starts_with(&root.path), "{}", brain.path);
    assert_eq!(brain.instructions, "Always say please.\n");
    assert!(!notes.join("pixel").exists());
    core.stop().await;
}

/// The one that it was made of is as it was, and has what came on the desk since.
#[tokio::test]
async fn a_merge_that_was_made_there_can_be_undone_here() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let [own, other, followed] = [1, 2, 3].map(|number| before.thread(number, 900 - number));
    let id = a_mochi(&before, own);
    before.db.execute("DELETE FROM settings WHERE key LIKE 'agents:pending:%'", []).unwrap();
    let [old, session] = ["profile", "session"].map(|kind| format!("agt_{kind}_{:020}", 2));
    let copy = "INSERT INTO agent_entities SELECT kind, ?1, revision, created_at, updated_at,
        json_set(data, '$.id', ?1, '$.name', 'Bit', '$.status', 'archived') FROM agent_entities WHERE kind = 'profile'";
    before.db.execute(copy, [&old]).unwrap();
    before.entity("session", &session, json!({ "agentId": old, "threadId": other }));
    before.set(other, &format!("agent_session_id = '{session}', archived = 1"));
    let from = json!({ "agentId": old, "name": "Bit", "status": "active", "threadId": other });
    let merge = json!({ "v": 1, "at": 5, "agentId": id, "into": old, "from": [from], "triggers": [], "entrusted": [],
        "follows": [] });
    before.keep(&format!("agents:merge:{id}"), &merge);
    let desk =
        json!({ (followed.to_string()): { "at": 6, "origin": "followed", "owner": true, "pr": null, "below": {} } });
    before.keep(&format!("resident-follow:{id}"), &desk);
    before.left();

    let core = Core::start(&folder).await;
    all_here(&folder).await;
    let shown = core.call::<Get>(GetParams::default()).await;
    let merged = shown.status.iter().find(|status| status.agent_id.to_string() == id).unwrap().merged.clone();
    let merged = merged.expect("it was made of another one");
    assert_eq!((merged.at, &*merged.from[0].name, merged.undo), (Time(5), "Bit", None));
    core.ask::<Undo>(json!({ "agentId": id })).await;
    let shown = core.call::<Get>(GetParams::default()).await;
    let standing = |id: &String| shown.profiles.iter().find(|own| own.id.to_string() == *id).unwrap().own.status;
    assert_eq!((standing(&id), standing(&old)), (Standing::Archived, Standing::Active));
    let mut follow = shown.watches.iter().filter(|place| place.thread_id == followed);
    assert!(follow.any(|place| place.agent_id.to_string() == old), "{:?}", shown.watches);
    core.stop().await;
}
