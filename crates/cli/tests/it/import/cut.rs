//! The power goes while a first start is under way: nothing that runs says goodbye. After the next start all of it is
//! here, once.

use super::{
    Before,
    kept::a_mochi,
    next::{MINUTE, all_here, is_whole, long, to_come, until},
    people::contact,
};
use crate::core::{Core, Folder, soon, words as words_of};
use api::{
    Empty, ThreadId, Time, contacts,
    messages::Role,
    turns::{Turn, TurnStatus},
};
use rusqlite::params;
use serde_json::json;
use std::{fs, time::Instant};

const CUTS: u32 = 10;
const LONG: i64 = 30;
const WORDS: i64 = 40;

struct There {
    long: Vec<ThreadId>,
    /// One with a prompt that waits, one with a turn that was cut, a mochi that is yet to be told something, one that
    /// got a letter, and one in the trash.
    others: [ThreadId; 5],
    journal: Vec<u8>,
}

fn there(folder: &Folder) -> There {
    let before = Before::in_place(folder);
    let long = long(&before, LONG, WORDS);
    let others = [101, 102, 103, 104, 105].map(|number| before.thread(number, 500 - number));
    let [waits, cut, own, reader, deleted] = others;
    before.turn(waits, 10_001, "queued", "what waited");
    before.turn(cut, 10_002, "running", "long work");
    a_mochi(&before, own);
    before.turn(reader, 10_003, "done", "good morning");
    before.turn(deleted, 10_004, "done", "it was put away");
    before.deleted(deleted, deleted, 2);
    let sql = "CREATE TABLE coordination_letters (id, thread_id, direction, status, created_at, data)";
    before.db.execute_batch(sql).unwrap();
    let from = json!({ "coreId": "local", "threadId": waits, "title": "", "machine": "", "resources": "",
        "status": "idle", "mode": "brief" });
    let letter = json!({ "id": "letter", "from": from, "to": { "coreId": "local", "threadId": reader }, "toTitle": "",
        "toMachine": "", "text": "the only letter", "replyTo": null, "createdAt": Time::now(),
        "expiresAt": Time::now().0 + 60 * MINUTE, "status": "received", "error": null });
    let sql = "INSERT INTO coordination_letters VALUES ('letter', ?1, 'in', 'received', 1, ?2)";
    before.db.execute(sql, params![reader.to_string(), letter.to_string()]).unwrap();
    before.keep("contacts", &json!([contact(&"b".repeat(64))]));
    let usage = json!({ "inputTokens": 1, "outputTokens": 1, "cacheReadTokens": 0, "cacheWriteTokens": 0,
        "costUsdEquivalent": null });
    let sql = "INSERT INTO removed_turn_usage VALUES (5, 'echo', NULL, ?1, 0)";
    before.db.execute(sql, [usage.to_string()]).unwrap();
    There { long, others, journal: before.left() }
}

/// How far it came.
fn far(folder: &Folder) -> String {
    let file = folder.data().join("boite.db");
    let has_rows = || folder.journal().query_row("SELECT count(*) FROM documents", [], |row| row.get::<_, i64>(0));
    if !file.exists() || has_rows().is_err() {
        return "no journal".into();
    }
    let journal = folder.journal();
    let count = |sql: &str| journal.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
    let (listed, whole) = (
        count("SELECT count(*) FROM documents WHERE id LIKE 'imported:thr%'"),
        count("SELECT count(*) FROM documents WHERE id = 'imported'"),
    );
    format!("{listed} on the list, {} without their words, whole: {}", to_come(folder), whole == 1)
}

async fn all_of_it_is_here(core: &Core, folder: &Folder, there: &There) {
    let [waits, cut, own, reader, deleted] = there.others;
    for (at, thread) in there.long.iter().enumerate() {
        is_whole(core, *thread, at, WORDS as usize).await;
    }
    // Its mochi may have started a conversation since.
    let mut listed = core.threads().await.into_iter().map(|thread| thread.id).collect::<Vec<_>>();
    listed.retain(|id| there.long.contains(id) || there.others.contains(id));
    assert_eq!(listed.len(), there.long.len() + 4, "each once, but for the one in the trash");
    assert!(!listed.contains(&deleted));
    for (thread, words) in [(waits, "what waited"), (cut, "long work")] {
        let is_done = |turns: &[Turn]| turns.last().is_some_and(|turn| turn.status == TurnStatus::Done);
        until(core, thread, "it goes on", is_done).await;
        let said = core.messages(thread).await;
        let asked = said.iter().filter(|said| said.head.role == Role::User && words_of(&said.parts).contains(words));
        assert_eq!(asked.count(), 1, "{words}");
    }
    for (thread, words) in [(own, "The printer was mended."), (reader, "the only letter")] {
        // A second time only if its turn was cut.
        soon(words, async || core.was_told(thread, words).await > 0).await;
    }
    assert_eq!(core.call::<contacts::Get>(Empty {}).await.contacts.len(), 1);
    let count = |sql: &str| folder.journal().query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!(count("SELECT count(*) FROM turns WHERE data ->> 'threadId' IS NULL"), 1, "what was spent, once");
    assert_eq!(count(&format!("SELECT count(*) FROM trash WHERE id = '{deleted}'")), 1);
    assert_eq!(count(&format!("SELECT count(*) FROM turns WHERE thread = '{deleted}'")), 1);
    assert_eq!(count("SELECT count(*) FROM pragma_foreign_key_check"), 0);
    let sound = folder.journal().query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0));
    assert_eq!(sound.unwrap(), "ok");
    assert!(!folder.data().join("core.starting.json").exists());
    assert!(fs::read(folder.data().join("journal.db")).unwrap() == there.journal, "the old one is as it was");
}

#[tokio::test]
async fn a_power_cut_at_any_moment_loses_nothing() {
    let folder = Folder::new();
    let first = there(&folder);
    let started = Instant::now();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    let whole = started.elapsed();
    all_of_it_is_here(&core, &folder, &first).await;
    core.stop().await;

    for cut in 0..CUTS {
        let folder = Folder::new();
        let there = there(&folder);
        let after = whole * (2 * cut + 1) / (2 * CUTS);
        Core::cut(&folder, after).await;
        println!("cut after {after:.0?} of {whole:.0?}: {}", far(&folder));
        let core = Core::start(&folder).await;
        all_here(&folder).await;
        all_of_it_is_here(&core, &folder, &there).await;
        core.stop().await;
    }
}
