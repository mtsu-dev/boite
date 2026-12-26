//! A person goes back to the Boite before this one, and comes again: what was done in either counts.

use super::{
    Before,
    next::{MINUTE, all_here, to_come},
};
use crate::{
    core::{Core, Folder, soon, words},
    group::AsItIs,
};
use api::{
    Empty, Time, settings,
    threads::{self, ThreadParams},
    transcripts, trash,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    time::{Duration, SystemTime},
};

/// The index of what the old Boite packed, with one conversation.
const PACKED: &str = "
    CREATE TABLE threads (id TEXT PRIMARY KEY, title, project_path, provider, model, created_at, updated_at, deleted_at,
      compacted_at, erased_at, images_erased_at);
    CREATE TABLE sessions (thread_id, id, file, records, first_at);
    CREATE TABLE failures (thread_id, session_id, line, at, kind, tool, text);
    CREATE TABLE blobs (sha256 TEXT PRIMARY KEY, ext);
    CREATE TABLE blob_refs (sha256, thread_id);
    INSERT INTO threads VALUES ('thr_00000000000000000009', 'Long gone', '/here', 'claude', 'opus', 1, 2, 4, 5, NULL, NULL),
      ('thr_00000000000000000008', 'Erased', '/here', 'claude', 'opus', 1, 2, 4, 5, 6, NULL);
    INSERT INTO sessions VALUES ('thr_00000000000000000009', 'one',
      'sessions/thr_00000000000000000009/one.jsonl.zst', 2, 5);
    INSERT INTO failures VALUES ('thr_00000000000000000009', 'one', 2, 6, 'tool', 'Bash', 'no such file');
    INSERT INTO blobs VALUES ('abcd', 'png');
    INSERT INTO blob_refs VALUES ('abcd', 'thr_00000000000000000009');";

impl Before {
    /// A person went back to that Boite, and something happens there once more.
    fn again(folder: &Folder) -> Self {
        let folder = folder.data();
        let db = Connection::open(folder.join("journal.db")).unwrap();
        let sql = "INSERT INTO events (ts, type, version, payload) VALUES (?1, 'x', 1, '{}')";
        db.execute(sql, [Time::now().0 - MINUTE]).unwrap();
        Self { folder, db }
    }
}

/// In both directions, and what this one deleted stays so.
#[tokio::test]
async fn what_was_deleted_or_restored_there_is_so_here() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let [restored, deleted, gone] = [1, 2, 3].map(|number| before.thread(number, 900 - number));
    for (number, thread) in (1..).zip([restored, deleted, gone]) {
        before.turn(thread, number, "done", "first");
    }
    before.deleted(restored, restored, 1);
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    core.call::<threads::Remove>(ThreadParams { thread_id: gone }).await;
    core.stop().await;

    let before = Before::again(&folder);
    for (number, thread) in (11..).zip([restored, deleted, gone]) {
        before.turn(thread, number, "done", "said there");
        before.set(thread, "updated_at = updated_at + 1000");
    }
    before.db.execute("DELETE FROM thread_deletions", []).unwrap();
    before.deleted(deleted, deleted, 1);
    before.left();
    let core = Core::start(&folder).await;
    soon("what went on there comes in", async || to_come(&folder) == 0).await;
    let listed = core.threads().await.iter().map(|thread| thread.id).collect::<Vec<_>>();
    assert_eq!(listed, [restored]);
    assert_eq!((&*core.last_words(restored).await, core.messages(restored).await.len()), ("said there", 2));
    let trash = core.call::<trash::Deleted>(Empty {}).await.read().unwrap();
    assert_eq!(trash.len(), 2, "each of them once: {trash:?}");
    for (thread, words) in [(deleted, "said there"), (gone, "first")] {
        core.ask::<trash::Restore>(json!({ "threadId": thread })).await;
        assert_eq!(core.last_words(thread).await, words);
    }
    core.stop().await;
}

/// That Boite gives the place of a message that was taken back to the next one of any conversation, and the one it was
/// taken back in may be here with it.
#[tokio::test]
async fn what_is_said_there_after_words_were_taken_back_comes_in_whole() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let [used, other] = [1, 2].map(|number| before.thread(number, 900 - number));
    before.turn(other, 1, "done", "first");
    before.turn(used, 2, "done", "taken back");
    before.turn(used, 3, "done", "and this too");
    before.left();
    let mut core = Core::start(&folder).await;
    all_here(&folder).await;
    core.turn(used, "said here").await;
    core.stop().await;

    let before = Before::again(&folder);
    before.db.execute("DELETE FROM messages WHERE thread_id = ?1", [used.to_string()]).unwrap();
    before.turn(other, 11, "done", "said there");
    before.turn(other, 12, "done", "to the end");
    before.set(other, "updated_at = updated_at + 1000");
    before.left();
    let core = Core::start(&folder).await;
    soon("what went on there comes in", async || to_come(&folder) == 0).await;
    let said = async |thread| core.messages(thread).await.iter().map(|one| words(&one.parts)).collect::<Vec<_>>();
    assert_eq!(said(other).await, ["first", "said there", "to the end"]);
    assert_eq!(said(used).await[..3], ["taken back", "and this too", "said here"]);
    core.stop().await;
}

/// The two never run at once, so what is said in one comes after all that was said in the other before.
#[tokio::test]
async fn what_went_on_in_both_is_told_in_its_order() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let thread = before.thread(1, 10);
    before.turn(thread, 1, "done", "first");
    before.left();
    let said = async |core: &Core| core.messages(thread).await.iter().map(|one| words(&one.parts)).collect::<Vec<_>>();
    let mut core = Core::start(&folder).await;
    all_here(&folder).await;
    for (number, there) in [(2000, "said there"), (3000, "and there again"), (4000, "and once more")] {
        core.turn(thread, "said here").await;
        let mut all = said(&core).await;
        core.stop().await;
        if number == 4000 {
            // As one that was just taken out of the trash, whose core ended before what was kept beside it had come.
            let marked = "UPDATE documents SET data = '2' WHERE id = ?1";
            assert_eq!(folder.journal().execute(marked, [format!("imported:{thread}")]).unwrap(), 1);
        }
        let before = Before::again(&folder);
        before.turn(thread, number, "done", there);
        before.set(thread, &format!("updated_at = {number}"));
        before.left();
        core = Core::start(&folder).await;
        all_here(&folder).await;
        all.push(there.into());
        assert_eq!(said(&core).await, all);
    }
    core.stop().await;
}

/// What the old Boite packed is read here too, and what this one erases of it stays there.
#[tokio::test]
async fn what_was_packed_is_not_copied_and_not_lost() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    before.thread(1, 1);
    let there = folder.data().join("transcripts");
    let gone = "thr_00000000000000000009";
    let (file, image) = (there.join("sessions").join(gone).join("one.jsonl.zst"), there.join("blobs/ab/abcd.png"));
    for file in [&file, &image] {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
    }
    let lines = "{\"k\":\"user\",\"t\":5,\"text\":\"hello\"}\n{\"k\":\"result\",\"t\":6,\"error\":true}\n";
    fs::write(&file, zstd::encode_all(lines.as_bytes(), 3).unwrap()).unwrap();
    fs::write(&image, b"an image").unwrap();
    let index = Connection::open(there.join("index.db")).unwrap();
    index.execute_batch(PACKED).unwrap();
    index.close().unwrap();
    before.keep("settings", &json!({ "transcriptStorage": { "mode": "classic" } }));
    let whole = files(&there);
    drop(before);

    let mut core = Core::start(&folder).await;
    all_here(&folder).await;
    let packed = async || core.ask::<transcripts::List>(json!({})).await.pop();
    soon("what was packed is here", async || packed().await.is_some()).await;
    let one = packed().await.unwrap();
    assert_eq!((one.thread_id.as_str(), one.title.as_str(), one.sessions), (gone, "Long gone", 1));
    assert_eq!((one.records, one.failures, one.deleted_at), (2, 1, Some(Time(4))));
    let wrong = core.ask::<transcripts::Failures>(json!({ "query": "no such" })).await.pop().unwrap();
    assert_eq!((wrong.line, wrong.tool.as_deref()), (2, Some("Bash")));
    let page = core.ask::<transcripts::Open>(json!({ "conversation": gone, "kinds": ["user"] })).await;
    assert_eq!((page.records.len(), &page.records[0].record["text"]), (1, &json!("hello")));
    let here = folder.data().join("packed").join(gone);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let place = |file: &Path| fs::metadata(file).unwrap().ino();
        assert_eq!(place(&here.join("one.jsonl.zst")), place(&file), "it takes its room once");
    }

    // By its age it is due for all of it.
    let policy =
        json!({ "idleCompactDays": null, "deletedCompactDays": null, "deletedEraseDays": 1, "imagesEraseDays": null });
    core.ask::<settings::Set>(json!({ "transcriptStorage": { "mode": "custom", "custom": policy } })).await;
    core.hear::<transcripts::Progress>(|progress| !progress.running).await;
    assert!(!here.exists() && files(&there) == whole);
    core.stop().await;

    // The person goes back for a while, and that Boite packs one more.
    let later = "thr_00000000000000000007";
    fs::create_dir(there.join("sessions").join(later)).unwrap();
    fs::copy(&file, there.join("sessions").join(later).join("one.jsonl.zst")).unwrap();
    let index = Connection::open(there.join("index.db")).unwrap();
    let more =
        "INSERT INTO threads SELECT ?1, 'Later', project_path, provider, model, 1, 2, ?2, 5, NULL, NULL FROM threads
        WHERE erased_at IS NULL";
    index.execute(more, params![later, Time::now()]).unwrap();
    let more = "INSERT INTO sessions SELECT ?1, id, replace(file, thread_id, ?1), records, first_at FROM sessions";
    index.execute(more, [later]).unwrap();
    index.close().unwrap();
    Before::again(&folder).left();
    let core = Core::start(&folder).await;
    let packed = async || core.ask::<transcripts::List>(json!({})).await;
    soon("the later one comes too", async || !packed().await.is_empty()).await;
    let packed = packed().await.into_iter().map(|one| one.title).collect::<Vec<_>>();
    assert_eq!(packed, ["Later"], "what was erased does not come back");
    core.stop().await;
}

/// On a trial, that Boite goes on from what the agents keep beside their usual login.
#[tokio::test]
async fn the_usual_login_of_an_agent_is_left_alone_on_a_trial() {
    for is_trial in [true, false] {
        let folder = Folder::new();
        let before = if is_trial { Before::new(&folder) } else { Before::in_place(&folder) };
        let thread = before.thread(1, 1);
        let usual = "INSERT INTO accounts VALUES ('acc_00000000000000000002', 'claude', 'Usual', NULL, 'ok', NULL, 1)";
        before.db.execute(usual, []).unwrap();
        let agent = "provider_id = 'claude', account_id = 'acc_00000000000000000002', session_id = 'said'";
        before.set(thread, &format!("{agent}, status = 'idle'"));
        let home = folder.home().join(".claude/projects/here");
        fs::create_dir_all(&home).unwrap();
        // The other is of a conversation that only that Boite may have.
        let files = ["said", "other"].map(|session| home.join(format!("{session}.jsonl")));
        let long_ago = SystemTime::now() - Duration::from_secs(31 * 24 * 60 * 60);
        for file in &files {
            fs::write(file, "{}\n").unwrap();
            fs::File::options().append(true).open(file).unwrap().set_modified(long_ago).unwrap();
        }

        let mut core = if is_trial {
            before.taken_over(&folder, thread).await
        } else {
            before.left();
            Core::start(&folder).await
        };
        if !is_trial {
            all_here(&folder).await;
        }
        core.ask::<settings::Set>(json!({ "transcriptStorage": { "mode": "storage", "unlinked": true } })).await;
        core.hear::<transcripts::Progress>(|progress| !progress.running).await;
        assert_eq!(files.map(|file| file.exists()), [is_trial; 2]);
        core.stop().await;
    }
}

/// The files that the Boite before this one has in its folder, and what is in each.
fn files(folder: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = vec![];
    let mut left = vec![folder.to_path_buf()];
    while let Some(folder) = left.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                left.push(path)
            } else if path.is_file() {
                found.push((path.to_string_lossy().into(), fs::read(path).unwrap()))
            }
        }
    }
    found.sort();
    found
}

/// From the Boite of today to this one, and back, where that one is installed.
#[tokio::test]
async fn a_person_can_go_back() {
    let folder = Folder::new();
    let Some(mut core) = Core::shipped(&folder).await else { return };
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "said there").await;
    let whole = async |core: &Core| core.ask::<AsItIs<threads::Get>>(json!({ "threadId": thread })).await;
    // Its test agent repeats all that it was told.
    let last = async |core: &Core| {
        let said = whole(core).await["messages"].as_array().unwrap().last().unwrap()["parts"].clone();
        said.as_array().unwrap().iter().filter_map(|part| part["text"].as_str()).collect::<String>()
    };
    let (token, row, said) = (core.token.clone(), whole(&core).await, last(&core).await);
    assert!(said.contains("said there"), "{said}");
    core.stop().await;
    let old = files(&folder.data());

    let mut core = Core::start(&folder).await;
    assert_eq!(core.token, token);
    let shown = |row: &Value| json!([row["title"], row["accountId"], row["cwd"], row["createdAt"]]);
    assert_eq!(shown(&whole(&core).await), shown(&row));
    assert_eq!(last(&core).await, said);
    core.turn(thread, "said here").await;
    let here = last(&core).await;
    assert!(here.contains("said here"), "{here}");
    all_here(&folder).await;
    core.stop().await;
    let changed = files(&folder.data());
    for (name, bytes) in &old {
        let is_ours = ["core.json", "core.lock", "journal.db-shm", ".log"].iter().any(|end| name.ends_with(end));
        let now = changed.iter().find(|(other, _)| other == name);
        assert!(is_ours || now.is_some_and(|(_, now)| now == bytes), "{name} is not as it was");
    }

    let mut core = Core::shipped(&folder).await.unwrap();
    assert_eq!(last(&core).await, said, "without what was said here");
    core.turn(thread, "said there again").await;
    core.stop().await;
    let core = Core::start(&folder).await;
    assert!(last(&core).await.contains("said there again"), "it went on in both");
    assert!(whole(&core).await["messages"].to_string().contains("said here"), "and nothing is lost");
    core.stop().await;
}
