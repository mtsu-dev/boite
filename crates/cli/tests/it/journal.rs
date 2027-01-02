//! The journal and the keys as a core finds them: held by another program, as one that looks into them or copies them may,
//! damaged, or copied without their log.

use crate::{
    core::{Core, Folder, soon},
    devices::{Phone, refusal},
    group::link,
    import::refused,
    threads::hasten,
};
use api::{
    Empty, Time,
    announcements::{List, MarkRead},
    code,
    core::Hello,
    devices,
    group::{AddDevice, Create, Get as GetGroup, Invite, Leave, NameParams},
    messages, projects,
    settings::Set,
    threads::{self, Get, Update},
    trash,
    turns::TurnStatus,
};
use client::Client;
use serde_json::json;
use std::{
    fs,
    time::{Duration, Instant},
};
use tokio::time::{sleep, sleep_until};

#[tokio::test]
async fn a_turn_outlasts_a_program_that_holds_the_journal() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let words = (0..60).map(|word| format!("w{word}")).collect::<Vec<_>>().join(" ");
    let turn = core.prompt(thread, &format!("/slow 20\n{words}")).await;
    core.hear::<messages::Delta>(|delta| delta.text.contains("w9 ")).await;

    let journal = folder.journal();
    journal.execute_batch("BEGIN IMMEDIATE").unwrap();
    let held = Instant::now();
    // Longer than whoever asks for a change waits, and than what the turn had left to say.
    let lets_go = (held + Duration::from_secs(13)).into();
    let refused = core.refused::<Update>(json!({ "threadId": thread, "title": "Too soon" })).await;
    assert_eq!(refused.code, code::UNAVAILABLE, "{}", refused.message);
    assert!(held.elapsed() < Duration::from_secs(12), "told after {:?}", held.elapsed());
    let asked = Instant::now();
    core.ask::<Get>(json!({ "threadId": thread })).await;
    assert!(asked.elapsed() < Duration::from_secs(1), "what is only read waited {:?}", asked.elapsed());
    sleep_until(lets_go).await;
    journal.execute_batch("ROLLBACK").unwrap();

    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    assert_eq!(core.last_words(thread).await, words, "every word, once");
    assert_eq!(core.change(thread, json!({ "title": "In time" })).await.title, "In time");
    core.stop().await;
}

/// The files of the journal, to the byte.
fn journal_files(folder: &Folder) -> Vec<Vec<u8>> {
    ["boite.db", "boite.db-wal"].map(|name| fs::read(folder.data().join(name)).unwrap_or_default()).to_vec()
}

#[tokio::test]
async fn a_document_that_nobody_can_read_keeps_no_core_from_starting() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.ask::<Set>(json!({ "muteAgents": false })).await;
    core.stop().await;

    let torn: [(&str, &[u8]); 3] = [("settings", b"{corrompu"), ("holds", b"{\"wrong\": tru"), ("group", b"[\xff\xfe")];
    let journal = folder.journal();
    let put =
        "INSERT INTO documents VALUES (?1, CAST(?2 AS TEXT)) ON CONFLICT (id) DO UPDATE SET data = CAST(?2 AS TEXT)";
    for (id, was) in torn {
        journal.execute(put, (id, was)).unwrap();
    }
    // What a start or a list looks for among the documents of everything.
    for name in ["copying", "removed", "left", "talk", "child", "model", "templates", "rewound", "changing"] {
        journal.execute(put, (format!("{name}/{thread}"), b"{corrompu")).unwrap();
    }
    // One that reads, and makes no sense.
    journal.execute(put, ("copying/thr_1", br#"["trn_1", 2]"#.as_slice())).unwrap();
    for name in ["paused", "providers", "projects", "categories", "removedAccounts", "announcements", "mochis"] {
        journal.execute(put, (name, b"{corrompu")).unwrap();
    }
    drop(journal);

    let core = Core::start(&folder).await;
    assert_eq!(core.row(thread).await.id, thread, "its conversations are there");
    let set = core.ask::<Set>(json!({ "muteAgents": true })).await;
    assert!(set.mute_agents, "{set:?}");
    let kept = fs::read_dir(folder.data().join("unreadable")).unwrap().flatten().map(|file| file.path());
    let kept: Vec<_> =
        kept.filter(|path| path.file_name().unwrap().to_string_lossy().starts_with("settings-")).collect();
    assert_eq!(kept.iter().map(|path| fs::read(path).unwrap()).collect::<Vec<_>>(), [b"{corrompu"]);
    let told = json!(core.ask::<List>(json!({})).await).to_string();
    let place = json!(folder.data().join("unreadable")).to_string();
    assert!(told.contains("local:unreadable-") && told.contains(place.trim_matches('"')), "{told}");
    core.stop().await;
}

/// Whoever kept everything has thirty days again with settings that nobody can read, and would lose what is older.
#[tokio::test]
async fn nothing_old_is_erased_while_the_settings_cannot_be_read() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let [deleted, done] = [core.thread(&folder).await.id, core.thread(&folder).await.id];
    core.ask::<threads::Remove>(json!({ "threadId": deleted })).await;
    core.ask::<threads::Archive>(json!({ "threadId": done, "onlyIfIdle": true })).await;
    core.stop().await;
    let journal = folder.journal();
    let old = "UPDATE trash SET at = 1; UPDATE threads SET data = json_set(data, '$.doneAt', 1) WHERE done > 0;
               INSERT INTO documents VALUES ('settings', '{corrompu') ON CONFLICT (id) DO UPDATE SET data = '{corrompu';
               UPDATE timers SET at = 0";
    journal.execute_batch(old).unwrap();

    let core = Core::start(&folder).await;
    let looked = "SELECT count(*) FROM timers WHERE what = '\"Tidy\"' AND at > 0";
    let count = |sql: &str| journal.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
    soon("it looks for what is old", async || count(looked) == 1).await;
    let trash = async || core.call::<trash::Deleted>(Empty {}).await.read().unwrap();
    sleep(Duration::from_millis(500)).await;
    let left = trash().await;
    assert_eq!(left.iter().map(|one| (one.thread.id, one.erased_at)).collect::<Vec<_>>(), [(deleted, None)]);
    assert!(core.row(done).await.done_at.is_some(), "it stays in the list of those that are done");

    // The settings are right again, and the person says so.
    core.ask::<Set>(json!({ "muteAgents": true })).await;
    fs::remove_dir_all(folder.data().join("unreadable")).unwrap();
    hasten(&core).await;
    soon("both go as the settings say", async || trash().await.iter().all(|one| one.thread.id == done)).await;
    core.stop().await;
}

/// The names of what the core keeps of documents that nobody can read.
fn set_aside(folder: &Folder) -> Vec<String> {
    let files = fs::read_dir(folder.data().join("unreadable")).into_iter().flatten().flatten();
    files.map(|file| file.file_name().to_string_lossy().into_owned()).collect()
}

/// A group begun in the place of one that nobody can read would send away every device of that one.
#[tokio::test]
async fn a_list_of_devices_that_nobody_can_read_is_replaced_once_its_person_says_so() {
    let (folder, phone) = (Folder::new(), Phone::new());
    let core = Core::start(&folder).await;
    let own = core.call::<Create>(NameParams { name: "Home".into() }).await.own;
    Client::open(&core.url, &phone.offer(&link(&core).await)).await.unwrap();
    core.stop().await;
    let tear = "UPDATE documents SET data = '{corrompu' WHERE id = 'group'";
    assert_eq!(folder.journal().execute(tear, []).unwrap(), 1);

    let core = Core::start(&folder).await;
    let create = json!({ "name": "Again" });
    let none = [
        core.refused::<Create>(create.clone()).await,
        core.refused::<Invite>(json!({})).await,
        core.refused::<AddDevice>(json!({})).await,
    ];
    let [file] = &*set_aside(&folder) else { panic!("{:?}", set_aside(&folder)) };
    for problem in none {
        assert!(file.starts_with("group-") && problem.message.contains(file), "{file}: {}", problem.message);
    }
    // One that hears that this machine has no group forgets it.
    assert_eq!(refusal(&core, &phone.proof(&own, Time::now())).await.code, code::UNAVAILABLE);

    core.ask::<Set>(json!({ "muteAgents": true })).await;
    fs::remove_dir_all(folder.data().join("unreadable")).unwrap();
    core.stop().await;
    let core = Core::start(&folder).await;
    assert!(core.call::<GetGroup>(Empty {}).await.is_none());
    core.ask::<Create>(create).await;
    assert_eq!(set_aside(&folder), [""; 0], "it is not found a second time");
    core.stop().await;
}

/// Its conversations know whose they are.
#[tokio::test]
async fn a_removed_project_comes_back_when_nobody_can_read_what_it_was() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let project = thread.project_id.unwrap();
    core.ask::<projects::Remove>(json!({ "projectId": project })).await;
    core.stop().await;
    let tear = "UPDATE documents SET data = '{corrompu' WHERE id GLOB 'removed/*'";
    assert_eq!(folder.journal().execute(tear, []).unwrap(), 1);

    let core = Core::start(&folder).await;
    let back = core.ask::<projects::Add>(json!({ "path": folder.path().join("project") })).await;
    assert_eq!((back.id, back.name.as_str()), (project, "project"));
    let archived = core.ask::<threads::ListArchived>(json!({ "projectId": project })).await.read().unwrap();
    assert_eq!(archived.iter().map(|thread| thread.id).collect::<Vec<_>>(), [thread.id]);
    assert!(matches!(&*set_aside(&folder), [file] if file.starts_with("removed.")), "{:?}", set_aside(&folder));
    core.stop().await;
}

#[tokio::test]
async fn a_damaged_journal_is_left_as_it_is_and_a_person_is_told() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    core.thread(&folder).await;
    core.stop().await;
    folder.journal().query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
    let path = folder.data().join("boite.db");
    let sentence = format!("boite-core: {} is damaged, so Boite cannot open your conversations.", path.display());

    let whole = fs::read(&path).unwrap();
    let lone = (Vec::new(), b"all that was said".to_vec());
    let halves = (whole[..whole.len() / 2].to_vec(), Vec::new());
    let other = (b"something else altogether, and long enough for a header of SQLite".repeat(99), Vec::new());
    for (file, log) in [halves, other, lone] {
        fs::write(&path, file).unwrap();
        fs::write(folder.data().join("boite.db-wal"), log).unwrap();
        let before = journal_files(&folder);
        let said = refused(&folder).await;
        assert!(said.lines().any(|line| line.starts_with(&sentence)), "{said}");
        let last = said.lines().last().unwrap();
        assert!(!last.contains("malformed") && !last.contains("Error code"), "{last}");
        assert!(journal_files(&folder) == before, "it was written to");
    }
    fs::write(&path, whole).unwrap();
    fs::write(folder.data().join("boite.db-wal"), "").unwrap();
    Core::start(&folder).await.stop().await;
}

/// Whoever copies `boite.db` alone has all of it.
#[tokio::test]
async fn a_core_that_ended_leaves_its_whole_journal_in_one_file() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.change(thread, json!({ "title": "Said last" })).await;
    core.stop().await;

    let data = folder.data();
    assert_eq!(fs::metadata(data.join("boite.db-wal")).map_or(0, |log| log.len()), 0);
    for log in ["boite.db-wal", "boite.db-shm"] {
        let _ = fs::remove_file(data.join(log));
    }
    let core = Core::start(&folder).await;
    assert_eq!(core.row(thread).await.title, "Said last");
    core.stop().await;
}

#[tokio::test]
async fn keys_that_nobody_can_read_keep_no_core_from_starting() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.stop().await;
    let path = folder.data().join("keys.json");
    let whole = fs::read(&path).unwrap();
    for torn in ["", "{pas du json", r#"{"own":"pas-une-cle"}"#, r#"{"own":"AAAA","push":"AAAA"}"#] {
        fs::write(&path, torn).unwrap();
        let core = Core::start(&folder).await;
        assert_eq!(core.row(thread).await.id, thread);
        let told = json!(core.ask::<List>(json!({})).await).to_string();
        let place = json!(path).to_string();
        assert!(told.contains("local:keys-unreadable") && told.contains(place.trim_matches('"')), "{told}");
        let read = core.ask::<MarkRead>(json!({ "ids": ["local:keys-unreadable"] })).await;
        assert!(read.items.iter().all(|told| told.read), "a person is done with it: {read:?}");
        let alone = core.refused::<Invite>(json!({})).await;
        assert!(alone.message.contains("keys.json"), "{}", alone.message);
        let stays = core.refused::<Leave>(json!({})).await;
        assert_eq!(stays.message, alone.message, "the others would not hear it");
        core.stop().await;
        assert_eq!(fs::read(&path).unwrap(), torn.as_bytes(), "it is not for the core to replace");
    }
    // One that does not open may be whole, and nobody is told to move it away.
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    let said = refused(&folder).await;
    assert!(said.contains("keys.json cannot be opened"), "{said}");
    fs::remove_dir(&path).unwrap();

    fs::write(&path, &whole).unwrap();
    Core::start(&folder).await.stop().await;
    assert_eq!(fs::read(&path).unwrap(), whole);
}

/// A phone that was lost is sent away all the same.
#[tokio::test]
async fn a_phone_known_here_alone_goes_while_nobody_can_read_the_keys() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    core.call::<Create>(NameParams { name: "Home".into() }).await;
    let link = core.call::<devices::Pair>(devices::PairParams::default()).await;
    let hello = Hello { device: None, nonce: None, ..Phone::new().offer(&link.grant) };
    Client::open(&core.url, &hello).await.unwrap();
    core.stop().await;
    fs::write(folder.data().join("keys.json"), "{pas du json").unwrap();

    let core = Core::start(&folder).await;
    let known = async || core.call::<devices::List>(Empty {}).await;
    let [phone] = &*known().await else { panic!("{:?}", known().await) };
    core.ask::<devices::Revoke>(json!({ "sessionId": phone.id })).await;
    assert!(known().await.is_empty(), "{:?}", known().await);
    core.stop().await;
}
