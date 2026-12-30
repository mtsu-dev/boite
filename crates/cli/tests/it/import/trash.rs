//! What is in the trash of the Boite before this one stays in its journal until somebody asks for it.

use super::{
    Before,
    next::{MINUTE, all_here},
    work::started_a_run,
};
use crate::core::{Core, Folder, soon, tools};
use api::{
    Empty, ThreadId, Time,
    messages::Gone,
    projects,
    pulls::{Linked, LookParams},
    talk,
    threads::{AboutParams, ThreadParams},
    trash, usage,
    workflows::{self, RunStatus},
};
use rusqlite::params;
use serde_json::json;
use std::fs;

/// How many messages and turns of each of these are in the journal of this core.
fn here<const N: usize>(folder: &Folder, threads: [ThreadId; N]) -> [(i64, i64); N] {
    let journal = folder.journal();
    let count = |table: &str, thread: ThreadId| {
        let sql = format!("SELECT count(*) FROM {table} WHERE thread = ?1");
        journal.query_row(&sql, [thread.to_string()], |row| row.get(0)).unwrap()
    };
    threads.map(|thread| (count("messages", thread), count("turns", thread)))
}

async fn restore(core: &Core, thread: ThreadId) {
    core.ask::<trash::Restore>(json!({ "threadId": thread })).await;
}

async fn in_the_trash(core: &Core) -> usize {
    core.call::<trash::Deleted>(Empty {}).await.read().unwrap().len()
}

/// Four conversations, each with a word: the first lives, two were deleted together, and one so long ago that its time
/// has come.
fn four(before: &Before) -> [ThreadId; 4] {
    let threads = [1, 2, 3, 4].map(|number| before.thread(number, 900 - number));
    let [_, deleted, helper, old] = threads;
    before.set(helper, &format!("parent_thread_id = '{deleted}'"));
    for (number, thread) in (1..).zip(threads) {
        before.turn(thread, number, "done", &format!("words of {number}"));
    }
    let used = json!({ "inputTokens": 100, "outputTokens": 5, "cacheReadTokens": 0, "cacheWriteTokens": 0 });
    before.db.execute("UPDATE turns SET usage = ?1", [used.to_string()]).unwrap();
    for (thread, root, days) in [(deleted, deleted, 1), (helper, deleted, 1), (old, old, 100)] {
        before.deleted(thread, root, days);
    }
    threads
}

#[tokio::test]
async fn what_is_in_the_trash_comes_when_somebody_takes_it_out() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let [lives, deleted, helper, old] = four(&before);
    let journal = before.left();

    let mut core = Core::start(&folder).await;
    all_here(&folder).await;
    for _ in 0..2 {
        let words = here(&folder, [lives, deleted, helper, old]);
        assert_eq!(words, [(1, 1), (0, 1), (0, 1), (0, 0)], "their words stay there");
        assert_eq!(in_the_trash(&core).await, 1, "the one from long ago is forgotten");
        let used = core.call::<usage::Get>(AboutParams::default()).await.total.input_tokens;
        assert_eq!(used, 400, "what each of them used was used all the same");
        core.stop().await;
        core = Core::start(&folder).await;
    }

    restore(&core, deleted).await;
    for (thread, words) in [(deleted, "words of 2"), (helper, "words of 3")] {
        assert_eq!(core.last_words(thread).await, words);
    }
    core.turn(deleted, "and more").await;
    core.stop().await;
    assert!(fs::read(folder.data().join("journal.db")).unwrap() == journal);
    // By now nobody needs that journal.
    fs::remove_file(folder.data().join("journal.db")).unwrap();
    let core = Core::start(&folder).await;
    assert_eq!(core.last_words(helper).await, "words of 3");
    let used = core.call::<usage::Get>(AboutParams::default()).await.total.input_tokens;
    assert!((400..500).contains(&used), "each turn once: {used}");
    core.stop().await;
}

/// A person who turned to thirty days there by mistake has as long to come back from it.
#[tokio::test]
async fn what_was_in_the_trash_when_a_person_turned_to_thirty_days_there_stays() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    four(&before);
    before.keep("thirty-days", &json!(Time::now()));
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    assert_eq!(in_the_trash(&core).await, 2);
    core.stop().await;
}

/// By then others that are newer were gone through.
#[tokio::test]
async fn what_nobody_reads_any_more_of_one_that_is_taken_out_leaves() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let [_, deleted, ..] = four(&before);
    let call = json!({ "type": "tool", "toolId": "t", "name": "Read", "input": {}, "output": "read ".repeat(200),
        "status": "done" });
    let its_call = "UPDATE messages SET parts = ?1 WHERE thread_id = ?2";
    before.db.execute(its_call, params![json!([call]).to_string(), deleted.to_string()]).unwrap();
    let ended = "UPDATE turns SET finished_at = ?1 - (thread_id = ?2)";
    let week = Time::now().0 - 8 * 24 * 60 * MINUTE;
    before.db.execute(ended, params![week, deleted.to_string()]).unwrap();
    // One that no conversation has any more counts for what it used, and has no name.
    let used = "INSERT INTO removed_turn_usage SELECT ?1, 'echo', NULL, usage, 0 FROM turns LIMIT 1";
    before.db.execute(used, [week]).unwrap();
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    let journal = folder.journal();
    let week = "SELECT count(*) FROM documents WHERE id = 'faded/turns' AND data ->> 'week' > 0";
    core.stop().await;
    journal.execute("UPDATE timers SET at = 0", []).unwrap();
    let core = Core::start(&folder).await;
    let is_through = || journal.query_row(week, [], |row| row.get::<_, i64>(0)).unwrap() == 1;
    soon("the others are gone through", async || is_through()).await;

    restore(&core, deleted).await;
    let gone = async || tools(core.parts(deleted).await).iter().map(|call| call.gone).collect::<Vec<_>>();
    soon("what its call read leaves", async || gone().await == [Some(Gone::Details)]).await;
    core.stop().await;
}

/// The one a person took out is here with its words. Those that came out with it follow, also after a restart.
#[tokio::test]
async fn a_restart_strands_nothing_that_was_taken_out_of_the_trash() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let [_, deleted, helper, _] = four(&before);
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    core.stop().await;
    // As a core leaves it that was cut right after somebody took them out.
    let cut = "INSERT INTO threads (id, data) SELECT id, data FROM trash; DELETE FROM trash";
    folder.journal().execute_batch(cut).unwrap();
    let (journal, aside) = (folder.data().join("journal.db"), folder.data().join("aside.db"));
    fs::rename(&journal, &aside).unwrap();
    let core = Core::start(&folder).await;
    assert!(core.messages(helper).await.is_empty(), "it lives, so it opens even without what was said in it");
    core.stop().await;
    fs::rename(&aside, &journal).unwrap();
    let core = Core::start(&folder).await;
    assert_eq!(core.last_words(helper).await, "words of 3");
    soon("the other comes by itself", async || here(&folder, [deleted]) == [(1, 1)]).await;
    core.stop().await;
}

#[tokio::test]
async fn whoever_asks_for_words_that_are_gone_is_told() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let [_, deleted, ..] = four(&before);
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    core.stop().await;
    let (journal, aside) = (folder.data().join("journal.db"), folder.data().join("aside.db"));
    fs::rename(&journal, &aside).unwrap();

    let core = Core::start(&folder).await;
    let asked = json!({ "threadId": deleted });
    let said = core.refused::<trash::Restore>(asked.clone()).await.message;
    assert!(said.contains("journal.db, which is not there any more. Put it back first."), "{said}");
    assert_eq!(in_the_trash(&core).await, 1, "it is not lost");
    fs::write(&journal, "no journal".repeat(1000)).unwrap();
    let said = core.refused::<trash::Restore>(asked).await.message;
    assert!(said.contains("journal.db cannot be read"), "{said}");
    fs::remove_file(&journal).unwrap();
    fs::rename(&aside, &journal).unwrap();
    restore(&core, deleted).await;
    assert_eq!(core.last_words(deleted).await, "words of 2");
    core.stop().await;
}

#[tokio::test]
async fn a_letter_is_there_whatever_became_of_its_other_end() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let [writer, deleted, ..] = four(&before);
    let sql = "CREATE TABLE coordination_letters (id, thread_id, direction, status, created_at, data)";
    before.db.execute_batch(sql).unwrap();
    let letter = json!({ "id": "letter", "from": { "coreId": "local", "threadId": writer, "title": "", "machine": "",
        "resources": "", "status": "idle", "mode": "brief" }, "to": { "coreId": "local", "threadId": deleted },
        "toTitle": "", "toMachine": "", "text": "hello", "replyTo": null, "createdAt": Time::now(), "expiresAt": Time::now(),
        "status": "delivered", "error": null });
    let mut nowhere = letter.clone();
    (nowhere["id"], nowhere["text"]) = (json!("other"), json!("from a mochi without a conversation"));
    (nowhere["from"]["threadId"], nowhere["to"]["threadId"]) = (json!(""), json!(writer));
    for (thread, direction, letter) in [(writer, "out", &letter), (deleted, "in", &letter), (writer, "in", &nowhere)] {
        let sql = "INSERT INTO coordination_letters VALUES (?1, ?2, ?3, 'delivered', 1, ?4)";
        let letter = params![letter["id"].as_str(), thread.to_string(), direction, letter.to_string()];
        before.db.execute(sql, letter).unwrap();
    }
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    let letters = async |thread: ThreadId| {
        let talk = core.ask::<talk::Get>(json!({ "threadId": thread })).await;
        talk.messages.into_iter().map(|seen| seen.letter.text).collect::<Vec<_>>()
    };
    let all = ["hello", "from a mochi without a conversation"];
    assert_eq!(letters(writer).await, all);
    restore(&core, deleted).await;
    assert_eq!((letters(writer).await, letters(deleted).await), (all.map(String::from).to_vec(), vec!["hello".into()]));
    core.stop().await;
}

/// What a core of the days before this one left: words are to come, and nobody has the conversation any more.
#[tokio::test]
async fn no_words_come_without_their_conversation() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let [_, deleted, helper, _] = four(&before);
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    core.stop().await;
    let lost = format!(
        "DELETE FROM turns WHERE thread IN ('{deleted}', '{helper}'); DELETE FROM trash;
         UPDATE documents SET data = '0' WHERE id IN ('imported:{deleted}', 'imported:{helper}');
         DELETE FROM documents WHERE id = 'imported'"
    );
    folder.journal().execute_batch(&lost).unwrap();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    assert_eq!(here(&folder, [deleted, helper]), [(0, 0); 2]);
    core.stop().await;
}

/// What is kept beside a conversation: a goal, a pull request, and who may write to it.
fn beside(before: &Before, thread: ThreadId) {
    let goal = json!({ "objective": "Paint the shed", "status": "active", "iterations": 1, "error": null });
    let activity = json!({ "goal": goal, "loop": null, "tasks": [], "tasksDismissed": false });
    before.keep(&format!("activity:{thread}"), &activity);
    let link = json!({ "url": "https://github.com/o/r/pull/7", "host": "github.com", "repository": "o/r", "number": 7,
        "title": "", "state": "MERGED", "draft": false, "head": "a", "base": "main", "headRepository": "o/r",
        "checkedAt": 1 });
    before.keep(&format!("linked-pull-requests:{thread}"), &json!([link]));
    let talk = json!({ "mode": "team", "resources": "the shed", "remote": true, "paused": false });
    before.keep(&format!("coordination:{thread}"), &talk);
}

/// The same as this core has it. A goal waits for a person, who was not there.
async fn assert_beside(core: &Core, thread: ThreadId) {
    let goal = core.open(thread).await["activity"]["goal"].take();
    assert_eq!((&goal["objective"], &goal["status"]), (&json!("Paint the shed"), &json!("paused")), "{thread}");
    let links = core.call::<Linked>(LookParams { thread_id: thread, refresh: false }).await;
    assert_eq!(links.iter().map(|link| link.number).collect::<Vec<_>>(), [7], "{thread}");
    let talk = core.ask::<talk::Get>(json!({ "threadId": thread })).await;
    assert_eq!(talk.config.resources, "the shed", "{thread}");
}

#[tokio::test]
async fn a_conversation_leaves_the_trash_with_what_was_kept_beside_it() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let [_, deleted, helper, _] = four(&before);
    [deleted, helper].iter().for_each(|thread| beside(&before, *thread));
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    restore(&core, deleted).await;
    assert_beside(&core, deleted).await;
    assert_beside(&core, helper).await;
    core.stop().await;
}

/// A person may take a project off the list while what was said in it is still to come. What was under way there ends.
#[tokio::test]
async fn a_project_off_the_list_loses_nothing_of_what_was_to_come() {
    let folder = Folder::new();
    let path = folder.path().join("project");
    fs::create_dir_all(&path).unwrap();
    let before = Before::in_place(&folder);
    let [thread, step] = [1, 2].map(|number| before.thread(number, 900 - number));
    before.turn(thread, 1, "done", "words of 1");
    beside(&before, thread);
    before.set(step, &format!("parent_thread_id = '{thread}'"));
    started_a_run(&before, thread, step);
    let watch = json!([{ "url": "https://github.com/o/r/pull/8", "repository": "o/r", "number": 8, "since": 5,
        "seen": null, "memory": {} }]);
    before.keep(&format!("pr-watches:{thread}"), &watch);
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    core.ask::<projects::Remove>(json!({ "projectId": "prj_00000000000000000001" })).await;
    core.stop().await;
    // As a core leaves it that had only the row by then.
    let cut = format!(
        "DELETE FROM messages; DELETE FROM turns; DELETE FROM workflows;
         DELETE FROM documents WHERE id LIKE '%/{thread}' OR id = 'imported';
         UPDATE documents SET data = '0' WHERE id = 'imported:{thread}'"
    );
    folder.journal().execute_batch(&cut).unwrap();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    assert_eq!(here(&folder, [thread]), [(1, 1)], "its words come while it is off the list");
    core.ask::<projects::Add>(json!({ "path": path })).await;
    assert_eq!(core.last_words(thread).await, "words of 1");
    assert_beside(&core, thread).await;
    let runs = core.call::<workflows::List>(ThreadParams { thread_id: thread }).await;
    assert_eq!(runs.iter().map(|run| run.status).collect::<Vec<_>>(), [RunStatus::Stopped]);
    assert_eq!(core.row(thread).await.pull_request_watches, []);
    core.stop().await;
}
